// bot-remembers-minors (autonomy/bot-remembers-minors-iris/brief.md, Mira's "bot that remembers you" pass): a saved
// note says what was saved ("Saved a note: “Never post on Sundays”"), and a reply whose only work was note tools gets
// no "Not checked" marker or line when nothing checked it.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`
  export * from './src/replyDone';
  export { noteTool, noteCallTitle, clipAtWord, readableStepTitle, toolLabel, toolAction } from './src/toolLabel';
`);
const ui = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { DoneMarker, DoneCheckLine } from './src/components/DoneMarker';
  import { ToolCallsList } from './src/components/ToolCallsList';
  export const html = (C, p) => renderToStaticMarkup(React.createElement(C, p));
  export { DoneMarker, DoneCheckLine, ToolCallsList };
`);

const LONG = 'Harvest Flour delivers on Tuesdays before 6:00; ring the back door and wait for Ana';

test('a memory_add call reads "Saved a note: “<text>”", a long note clipped at a word with …', () => {
  assert.equal(m.noteCallTitle('memory_add', 'kwnt_tools', { text: 'Never post on Sundays', pinned: true }, 'ok'), 'Saved a note: “Never post on Sundays”');
  assert.equal(m.noteCallTitle('mcp__kwnt_tools__memory_add', null, JSON.stringify({ text: 'Never post on Sundays' }), 'ok'), 'Saved a note: “Never post on Sundays”');
  const long = m.noteCallTitle('memory_add', 'kwnt_tools', { text: LONG }, 'ok');
  assert.equal(long, 'Saved a note: “Harvest Flour delivers on Tuesdays before 6:00; ring the…”');
  const inner = long.slice('Saved a note: “'.length, -'”'.length);
  assert.ok(inner.length <= 61, inner);
  assert.ok(LONG.startsWith(inner.slice(0, -1)), 'a prefix of the note, nothing made up');
  // Clipping: exactly 60 stays whole; a word boundary at 60 keeps every word; one long word is cut with …
  assert.equal(m.clipAtWord('x'.repeat(60)), 'x'.repeat(60));
  assert.equal(m.clipAtWord(`${'a'.repeat(30)} ${'b'.repeat(29)} tail`), `${'a'.repeat(30)} ${'b'.repeat(29)}…`);
  assert.equal(m.clipAtWord('y'.repeat(80)), `${'y'.repeat(59)}…`);
  assert.equal(m.clipAtWord('  two\n\nlines  '), 'two lines');
  // Updates say so; one that only pins has no text; a running or failed call isn't "Saved".
  assert.equal(m.noteCallTitle('memory_update', 'kwnt_tools', { id: 'n1', text: 'Flour supplier: Mill & Co' }, 'ok'), 'Updated a note: “Flour supplier: Mill & Co”');
  assert.equal(m.noteCallTitle('memory_update', 'kwnt_tools', { id: 'n1', pinned: false }, 'ok'), 'Updated a note');
  // Design check C1: a failed or denied call says it tried; "Saving…" is only for one still running.
  assert.equal(m.noteCallTitle('memory_add', 'kwnt_tools', { text: 'x' }, 'error'), 'Tried to save a note: “x”');
  assert.equal(m.noteCallTitle('memory_update', 'kwnt_tools', { text: 'x' }, 'denied'), 'Tried to update a note: “x”');
  assert.equal(m.noteCallTitle('memory_add', 'kwnt_tools', { text: 'x' }, 'running'), 'Saving a note: “x”');
  assert.equal(m.noteCallTitle('memory_add', 'kwnt_tools', undefined, 'ok'), 'Saved a note');
  assert.equal(m.noteCallTitle('memory_delete', 'kwnt_tools', { id: 'n1' }, 'ok'), 'Deleted a note');
  // Not kwant's: another server's memory_add, or any other tool.
  assert.equal(m.noteCallTitle('memory_add', 'someones_mcp', { text: 'x' }, 'ok'), null);
  assert.equal(m.noteCallTitle('read_attachment', 'kwnt_tools', {}, 'ok'), null);
});

test('the steps list and working strip say it in words, never "Using memory add"', () => {
  assert.equal(m.readableStepTitle('Using memory_add (kwnt_tools)', 'ok'), 'Saved a note');
  assert.equal(m.readableStepTitle('Using memory_add (kwnt_tools)', 'running'), 'Saving a note');
  assert.equal(m.readableStepTitle('Using memory_update (kwnt_tools)', 'done'), 'Updated a note');
  assert.equal(m.readableStepTitle('Using memory_search'), 'Looking through its notes');
  for (const st of ['failed', 'declined', 'stopped']) assert.equal(m.readableStepTitle('Using memory_add (kwnt_tools)', st), 'Tried to save a note');
  assert.equal(m.readableStepTitle('Using memory_delete (kwnt_tools)', 'failed'), 'Tried to delete a note');
  assert.equal(m.readableStepTitle('Using memory_search', 'declined'), 'Tried to look through its notes');
  assert.equal(m.readableStepTitle('Using memory_add (kwnt_tools)', 'waiting'), 'Saving a note');
  assert.equal(m.toolLabel('mcp__kwnt_tools__memory_add'), 'saving a note');
  assert.equal(m.toolAction('memory_add'), 'save a note');
  // Guard: another server's tool of that name keeps today's words.
  assert.equal(m.readableStepTitle('Using memory_add (other)', 'ok'), 'Using memory add (other)');
});

test('the tool-call row shows the note text and drops the "· kwnt_tools" tag; other rows are unchanged', () => {
  const calls = [
    { id: 'c1', name: 'memory_add', server: 'kwnt_tools', tool: 'memory_add', arguments: { text: 'Never post on Sundays' }, status: 'ok', duration_ms: 4 },
    { id: 'c2', name: 'read_attachment', server: 'kwnt_tools', tool: 'read_attachment', arguments: {}, status: 'ok', duration_ms: 11 },
  ];
  const out = ui.html(ui.ToolCallsList, { raw: calls });
  assert.match(out, /data-note-call="true">Saved a note: “Never post on Sundays”</);
  assert.equal((out.match(/· kwnt_tools/g) ?? []).length, 1, 'only the read attachment row keeps its server tag');
  assert.match(out, /read attachment/);
  assert.ok(!/memory add/.test(out));
  assert.ok(!/<script|dangerouslySetInnerHTML/.test(out));
  // Note text is drawn as text: markup in it is escaped.
  const evil = ui.html(ui.ToolCallsList, { raw: [{ ...calls[0], arguments: { text: '<b>hi</b>' } }] });
  assert.match(evil, /&lt;b&gt;hi&lt;\/b&gt;/);
});

const none = { state: 'not_checked', items: [], items_dropped: 0, line: 'Not checked: nothing verified this result.' };
const reply = (extra = {}) => ({ id: 'm1', sender_role: 'kwant', text: 'Updated: your flour supplier is Mill & Co now.\nDone: supplier note updated.', meta: null, ...extra });
const itemsWith = (checked) => m.doneItemsOf([{ group: 'finished', result_message_id: 'm1', checked }]);
const step = (kind, tool) => ({ id: `${kind}-${tool}`, kind, status: 'ok', title: 't', tool, started_at: '' });

test('onlyNoteSteps: true only when every piece of work was a kwant note tool', () => {
  assert.equal(m.onlyNoteSteps([step('thinking'), step('tool', 'mcp__kwnt_tools__memory_update'), step('tool', 'memory_search')]), true);
  assert.equal(m.onlyNoteSteps([step('tool', 'mcp__kwnt_tools__memory_add'), step('tool', 'mcp__kwnt_tools__read_attachment')]), false);
  assert.equal(m.onlyNoteSteps([step('tool', 'mcp__kwnt_tools__memory_add'), step('tool', 'Bash')]), false);
  assert.equal(m.onlyNoteSteps([step('tool', 'mcp__kwnt_tools__memory_add'), step('approval', 'mcp__kwnt_tools__memory_add')]), false, 'an approval is more than a note');
  assert.equal(m.onlyNoteSteps([step('thinking')]), false, 'no work at all');
  assert.equal(m.onlyNoteSteps(null, [{ name: 'memory_add', server: 'kwnt_tools', tool: 'memory_add' }]), true, 'tool calls when there are no saved steps');
  assert.equal(m.onlyNoteSteps(null, [{ name: 'memory_add', server: 'kwnt_tools' }, { name: 'web_search' }]), false);
  assert.equal(m.onlyNoteSteps(null, null), false);
  assert.equal(m.onlyNoteSteps([step('tool', 'mcp__other__memory_add')]), false, "another server's memory_add isn't a note");
});

test('a memory-only reply that nothing checked draws no "Not checked" line or marker; it reads plain Done', () => {
  const done = m.doneOf(reply(), itemsWith(none), { notesOnly: true });
  assert.deepEqual(done, { text: 'supplier note updated.', checked: null });
  assert.equal(ui.html(ui.DoneCheckLine, { done }), '');
  assert.match(ui.html(ui.DoneMarker, { done }), /data-done-marker="done"/);
  assert.ok(!/Not checked/.test(ui.html(ui.DoneMarker, { done })));
});

test('memory + another tool, or a run check, keeps today\'s line', () => {
  // Not memory-only: the honest warning stays.
  const other = m.doneOf(reply(), itemsWith(none), { notesOnly: false });
  assert.match(ui.html(ui.DoneCheckLine, { done: other }), /data-done-check-line="not_checked"/);
  assert.match(ui.html(ui.DoneMarker, { done: other }), /data-done-marker="not_checked"/);
  // Memory-only, but a check ran: failed, partly and checked keep their words.
  for (const state of ['failed', 'partly', 'checked']) {
    const d = m.doneOf(reply(), itemsWith({ state, items: [], items_dropped: 0, line: '' }), { notesOnly: true });
    assert.equal(d.checked.state, state);
    assert.match(ui.html(ui.DoneCheckLine, { done: d }), new RegExp(`data-done-check-line="${state}"`));
  }
  // Memory-only and Not checked, but with a check that didn't run: it stays.
  const unrun = { ...none, items: [{ what: 'note saved', how: 'read it back', result: 'not_checked', evidence: null }] };
  const d = m.doneOf(reply(), itemsWith(unrun), { notesOnly: true });
  assert.match(ui.html(ui.DoneCheckLine, { done: d }), /data-done-check-line="not_checked"/);
});

test('a reply whose note failed, was denied or stopped is not note-only: it keeps "Not checked" (design check C2)', () => {
  for (const status of ['failed', 'declined', 'stopped']) {
    assert.equal(m.onlyNoteSteps([{ ...step('tool', 'mcp__kwnt_tools__memory_add'), status }]), false, status);
  }
  for (const status of ['error', 'denied']) {
    assert.equal(m.onlyNoteSteps(null, [{ name: 'memory_add', server: 'kwnt_tools', status }]), false, status);
  }
  assert.equal(m.onlyNoteSteps(null, [{ name: 'memory_add', server: 'kwnt_tools', status: 'ok' }]), true);
  const failed = [{ ...step('tool', 'mcp__kwnt_tools__memory_add'), status: 'failed' }];
  const d = m.doneOf(reply(), itemsWith(none), { notesOnly: m.onlyNoteSteps(failed) });
  assert.equal(d.checked.state, 'not_checked');
  assert.match(ui.html(ui.DoneMarker, { done: d }), /data-done-marker="not_checked"/);
  assert.match(ui.html(ui.DoneCheckLine, { done: d }), /data-done-check-line="not_checked"/);
});
