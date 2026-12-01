import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';
import ts from 'typescript';

// display-name-spaces: the same vectors as the server's mention_handle (src/router/tags.rs).
const source = await readFile(new URL('../src/mentionHandle.ts', import.meta.url), 'utf8');
const { outputText } = ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.ESNext } });
const { mentionHandle } = await import(`data:text/javascript;base64,${Buffer.from(outputText).toString('base64')}`);

test('a name without spaces is its own handle', () => {
  for (const name of ['Growth', 'TechLead', 'devops', 'qa_bot', 'Ann-Marie', 'Zoë', 'x']) {
    assert.equal(mentionHandle(name), name);
  }
});

test('a handle joins the words of a name', () => {
  assert.equal(mentionHandle('Shop helper'), 'ShopHelper');
  assert.equal(mentionHandle('data  bot'), 'dataBot');
  assert.equal(mentionHandle(' Data Bot '), 'DataBot');
  assert.equal(mentionHandle('my shop helper'), 'myShopHelper');
  assert.equal(mentionHandle('Café über'), 'CaféÜber');
  assert.equal(mentionHandle(''), '');
});

test('the picker inserts the handle and the new-bot form shows it', async () => {
  const chat = await readFile(new URL('../src/components/ChatView.tsx', import.meta.url), 'utf8');
  assert.match(chat, /const mentionText = `@\$\{item\.handle \?\? item\.name\} `;/);
  assert.match(chat, /handle: mentionHandle\(k\.name\)/);
  const popover = await readFile(new URL('../src/components/MentionPopover.tsx', import.meta.url), 'utf8');
  assert.match(popover, /@\{item\.handle \?\? item\.name\}/);
  const modal = await readFile(new URL('../src/components/NewAgentModal.tsx', import.meta.url), 'utf8');
  assert.match(modal, /Teammates @mention it as @\{mentionHandle\(name\)\}\./);
  assert.doesNotMatch(modal, /cannot contain spaces/);
  // "Wrong bot?" asks the other bot by its handle, and the bot chat's label shows the handle
  const app = await readFile(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(app, /handleSendMessage\(`@\$\{handle\} \$\{question\.text\}`\)/);
  assert.match(app, /`@\$\{mentionHandle\(currentKwant\.name\)\}`/);
});
