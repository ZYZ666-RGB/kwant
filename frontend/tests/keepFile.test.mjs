// keep-file-for-bot (autonomy/keep-file-for-bot/brief.md): "Keep for <bot>" on a chat file puts it in Space docs.
// Which files get it, the who-label per chat kind, the add outcomes' words, and the "can't see it in this chat" matcher.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const k = await loadBundled(`export * from './src/keepFile'; export { problemText } from './src/components/SpaceDocsTab';`);
const ui = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { FileTiles, KeepAction } from './src/components/Attachments';
  export const tiles = (files, keep) => renderToStaticMarkup(React.createElement(FileTiles, { files, keep }));
  export const action = (file, keep, initial) => renderToStaticMarkup(React.createElement(KeepAction, { file, keep, initial }));
`);

const MB = 1024 * 1024;
const ID = '0b6f3c1e-2a4d-4e5f-8a9b-1c2d3e4f5a6b';
const file = (name, size, mime = 'text/plain') => ({ id: ID, name, size, mime });
const shop = { space: 'spc_shop', bot: 'ShopHelper' };

test('canKeep: doc kinds up to 2 MB, nothing else', () => {
  for (const [name, size, want] of [
    ['price-list.csv', 4096, true],
    ['notes.md', 10, true],
    ['notes.markdown', 10, true],
    ['readme.txt', 2 * MB, true],
    ['plan.pdf', 300 * 1024, true],
    ['photo.png', 4096, false],
    ['brief.docx', 4096, false],
    ['clip.mp4', 4096, false],
    ['big.csv', 3 * MB, false],
    ['edge.csv', 2 * MB + 1, false],
    ['.hidden.md', 10, false],
  ])
    assert.equal(k.canKeep({ name, size }), want, name);
});

test('the label names the chat’s bot, or "your bots" in a channel', () => {
  assert.equal(k.keepLabel('ShopHelper'), 'Keep for ShopHelper');
  assert.equal(k.keepSubline('ShopHelper'), 'ShopHelper and your other bots can read it in any chat');
  assert.equal(k.keepLabel(null), 'Keep for your bots');
  assert.equal(k.keepSubline(null), 'Your bots can read it in any chat');
  assert.equal(k.keepChipLabel('ShopHelper'), 'Keep files for ShopHelper');
  assert.equal(k.keepChipLabel(null), 'Keep files for your bots');
});

test('keepOutcome: success, exists and the Documents tab’s refusal words', () => {
  const f = { name: 'price-list.csv', size: 3 * MB };
  assert.deepEqual(k.keepOutcome({ ok: true, doc: { name: f.name, size: 1, modified: '' } }, f), { state: 'kept' });
  assert.deepEqual(k.keepOutcome({ ok: false, kind: 'exists' }, f), { state: 'exists' });
  assert.deepEqual(k.keepOutcome({ ok: false, kind: 'no_route' }, f), { state: 'hide' });
  assert.deepEqual(k.keepOutcome({ ok: false, kind: 'person_only' }, f), { state: 'hide' });
  for (const kind of ['wrong_kind', 'too_large', 'no_text', 'limit', 'archived']) {
    const o = k.keepOutcome({ ok: false, kind }, f);
    assert.equal(o.state, 'problem', kind);
    assert.equal(o.text, k.problemText(kind, f), `${kind}: the tab's own words`);
    assert.equal(o.retry, false, kind);
  }
  assert.match(k.keepOutcome({ ok: false, kind: 'wrong_kind' }, f).text, /Bots read \.md, \.txt, \.csv and \.pdf/);
  assert.match(k.keepOutcome({ ok: false, kind: 'too_large' }, f).text, /over the 2 MB bots can read/);
  const failed = k.keepOutcome({ ok: false, kind: 'failed' }, f);
  assert.equal(failed.retry, true);
  assert.match(failed.text, /Try again/);
});

test('saysCantSeeFile: the bot saying it can’t see a file in this chat', () => {
  for (const t of [
    'I can’t see your price list in this chat.',
    "I can't see your price list in this chat",
    'I cannot see that file in this chat',
    'Sorry, I don’t see any file in this conversation. Could you attach it?',
    'I’m unable to see the CSV in this chat.',
    "I can't see price-list.csv in this chat.",
    "I couldn't see price-list.csv in this thread",
    'I can’t see Q3.report.v2.xlsx in this conversation.',
  ])
    assert.equal(k.saysCantSeeFile(t), true, t);
  for (const t of [
    'I can see your price list',
    'I can see your price list in this chat.',
    'You can’t see it yet',
    'You can’t see it in this chat yet',
    'I can’t see your price list. In this chat we can start over.',
    'I cannot see why not',
    "I can't see price-list.csv. In this chat we can start over.",
    '',
  ])
    assert.equal(k.saysCantSeeFile(t), false, t);
});

test('one file shown twice: each Keep row has its own subline id', () => {
  const html = ui.tiles([file('price-list.csv', 4096, 'text/csv'), file('price-list.csv', 4096, 'text/csv')], shop);
  const ids = [...html.matchAll(/<p id="(keep-sub-[^"]+)"/g)].map((m) => m[1]);
  assert.equal(ids.length, 2);
  assert.notEqual(ids[0], ids[1]);
  for (const id of ids) assert.ok(html.includes(`aria-describedby="${id}"`), id);
});

test('a .csv tile in the person’s chat gets "Keep for <bot>" with its subline', () => {
  const html = ui.tiles([file('price-list.csv', 4096, 'text/csv')], shop);
  assert.match(html, /data-keep-file=""/);
  assert.match(html, />Keep for ShopHelper</);
  assert.match(html, /ShopHelper and your other bots can read it in any chat/);
  assert.match(html, /aria-describedby="keep-sub-/);
  assert.match(html, /aria-label="Download price-list.csv"/, 'Download stays');
  assert.match(ui.tiles([file('notes.md', 10)], { space: 's', bot: null }), />Keep for your bots</);
});

test('no Keep for images, .docx, files over 2 MB, or a chat without a space', () => {
  assert.doesNotMatch(ui.tiles([file('photo.png', 4096, 'image/png')], shop), /data-keep-file/);
  assert.doesNotMatch(ui.tiles([file('brief.docx', 4096, 'application/vnd.openxmlformats-officedocument.wordprocessingml.document')], shop), /data-keep-file/);
  assert.doesNotMatch(ui.tiles([file('big.csv', 3 * MB, 'text/csv')], shop), /data-keep-file/);
  assert.doesNotMatch(ui.tiles([file('price-list.csv', 4096, 'text/csv')], undefined), /data-keep-file/);
});

test('the tile’s outcomes: Kept with a Space docs link, already there with Replace, and refusals', () => {
  const f = file('price-list.csv', 4096, 'text/csv');
  const kept = ui.action(f, shop, { state: 'kept' });
  assert.match(kept, /data-keep-state="kept"/);
  assert.match(kept, /Kept · in/);
  assert.match(kept, /<button[^>]*>Space docs<\/button>/);
  const exists = ui.action(f, shop, { state: 'exists' });
  assert.match(exists, /Already in Space docs/);
  assert.match(exists, /aria-label="Replace price-list.csv in Space docs"[^>]*>Replace</);
  const prob = ui.action(f, shop, { state: 'problem', text: k.problemText('no_text', f), retry: false });
  assert.match(prob, /no text bots can read/);
  assert.doesNotMatch(prob, /Try again<\/button>/);
  assert.match(ui.action(f, shop, { state: 'problem', text: 'x', retry: true }), /Try again<\/button>/);
  assert.equal(ui.action(f, shop, { state: 'hide' }), '');
  assert.match(ui.action(f, shop, { state: 'keeping' }), /Keeping…/);
  for (const html of [kept, exists, prob]) assert.match(html, /aria-live="polite"/);
  // Round 2 (Mira's design check): the row never widens the tile, and every control uses the shared focus ring.
  for (const html of [kept, exists, prob, ui.action(f, shop, { state: 'idle' })]) assert.match(html, /class="mt-1\.5 px-0\.5 w-0 min-w-full" aria-live="polite"/);
  assert.doesNotMatch(ui.action(f, shop, { state: 'idle' }) + kept + exists + ui.action(f, shop, { state: 'problem', text: 'x', retry: true }), /outline-sky-500/);
  for (const html of [kept, exists, ui.action(f, shop, { state: 'problem', text: 'x', retry: true })]) assert.match(html, /<button[^>]*class="[^"]*kw-focus/);
  const idle = ui.action(f, shop, { state: 'idle' });
  assert.match(idle, /class="flex flex-col items-start gap-1"/);
  assert.match(idle, /<button[^>]*class="[^"]*kw-focus[^"]*max-w-full"[^>]*>.*?<\/svg><span class="truncate">Keep for ShopHelper<\/span>/);
});

test('keepFile: fetches the chat file and posts it raw to the space’s docs under its name', async () => {
  const calls = [];
  const saved = globalThis.fetch;
  const answers = [];
  globalThis.fetch = async (url, init = {}) => {
    calls.push({ url: String(url), method: init.method ?? 'GET', body: init.body });
    if (!init.method) return new Response('sku,price\na,1\n', { status: 200 });
    return answers.shift();
  };
  try {
    const f = file('price-list.csv', 14, 'text/csv');
    answers.push(new Response(JSON.stringify({ name: f.name, size: 14, modified: '2026-11-29T21:00:00Z' }), { status: 201 }));
    assert.deepEqual(await k.keepFile('spc_shop', f), { state: 'kept' });
    assert.equal(calls[0].url, `/api/attachments/${ID}/content`);
    assert.equal(calls[1].method, 'POST');
    assert.equal(calls[1].url, '/api/spaces/spc_shop/docs?name=price-list.csv');
    assert.equal(calls[1].body.name, 'price-list.csv');
    assert.equal(await calls[1].body.text(), 'sku,price\na,1\n');

    answers.push(new Response(JSON.stringify({ error: 'exists', code: 'exists' }), { status: 409 }));
    assert.deepEqual(await k.keepFile('spc_shop', f), { state: 'exists' });
    answers.push(new Response(JSON.stringify({ name: f.name, size: 14, modified: '' }), { status: 200 }));
    assert.deepEqual(await k.keepFile('spc_shop', f, true), { state: 'kept' });
    assert.equal(calls.at(-1).url, '/api/spaces/spc_shop/docs?name=price-list.csv&replace=1');

    answers.push(new Response(JSON.stringify({ error: 'too big', code: 'too_large' }), { status: 413 }));
    const big = await k.keepFile('spc_shop', f);
    assert.equal(big.state, 'problem');
    assert.match(big.text, /over the 2 MB bots can read/);

    globalThis.fetch = async () => new Response('gone', { status: 404 });
    const gone = await k.keepFile('spc_shop', f);
    assert.equal(gone.state, 'problem');
    assert.equal(gone.retry, true);
  } finally {
    globalThis.fetch = saved;
  }
});

test('the chip under a reply names the replying bot', async () => {
  const c = await loadBundled(`
    import React from 'react';
    import { renderToStaticMarkup } from 'react-dom/server.browser';
    import { KeepFilesChip } from './src/components/Attachments';
    export const chip = (bot) => renderToStaticMarkup(React.createElement(KeepFilesChip, { bot }));
  `);
  assert.match(c.chip('ShopHelper'), /<button type="button"[^>]*data-keep-chip=""[^>]*>.*Keep files for ShopHelper<\/button>/);
  assert.match(c.chip(null), /Keep files for your bots/);
});
