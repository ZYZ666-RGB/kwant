// proposed-fact-inbox-row (Ada's brief, Mira's ux-pass-bot-remembers fix #2): a bot's proposed team or space
// fact shows in the Inbox as a Needs-you row with Confirm and Not true, counts in Needs you, the Inbox badge and
// the tab title, and `fact_proposed` gets its settings label, toast and tap.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/s1', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'Event', 'KeyboardEvent', 'MouseEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
globalThis.IS_REACT_ACT_ENVIRONMENT = false;

const b = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { ProposedFactsNeedYou } from './src/components/ProposedFactsNeedYou';
  export * from './src/proposedFacts';
  export { MissionError, emitMission } from './src/missions';
  export { needsYouCount } from './src/tabSignal';
  export { NOTIFY_KINDS, TOAST_KINDS } from './src/continuity';
`);

const src = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), 'utf8');
const settle = async (ms = 0) => {
  if (ms) await new Promise((r) => setTimeout(r, ms));
  for (let i = 0; i < 10; i++) await new Promise((r) => setTimeout(r, 0));
};
const fact = (over = {}) => ({
  id: 'f1', space_id: 's1', scope: 'space', scope_id: 's1', statement: 'Shop open Tue–Sat 7:00–15:00', subject: null, source_kind: 'bot', source_ref: null,
  author_kwant_id: 'k_shop', trust: 'bot', status: 'proposed', superseded_by: null, valid_from: '2026-11-29T10:00:00Z', valid_until: null, memory_id: null,
  pinned: false, decided_by: null, decided_at: null, created_at: '2026-11-29T10:00:00Z', updated_at: '2026-11-29T10:00:00Z', ...over,
});
const names = { k_shop: 'ShopHelper', k_ana: 'Ana' };

async function mount(props) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = b.createRoot(host);
  const render = async (p) => (root.render(b.React.createElement(b.ProposedFactsNeedYou, p)), await settle());
  await render(props);
  return { host, render, done: () => (root.unmount(), host.remove()) };
}
const click = async (el) => (el.dispatchEvent(new window.MouseEvent('click', { bubbles: true })), await settle());

test('the row’s words per scope, and the subline', () => {
  assert.equal(b.proposedFactLine(fact(), names), 'ShopHelper wants everyone to know: Shop open Tue–Sat 7:00–15:00');
  assert.equal(b.proposedFactLine(fact({ scope: 'team' }), names), 'ShopHelper wants your team to know: Shop open Tue–Sat 7:00–15:00');
  assert.equal(b.proposedFactLead(fact({ author_kwant_id: 'gone' }), names), 'A bot wants everyone to know');
  assert.equal(b.proposedFactLead(fact({ author_kwant_id: null }), names), 'A bot wants everyone to know');
  assert.equal(b.PROPOSED_FACT_SUB, 'Your other bots will use it after you confirm');
  assert.equal(b.FACT_OUTCOME_TEXT.accepted, 'Confirmed');
  assert.equal(b.FACT_OUTCOME_TEXT.rejected, 'Marked not true');
  assert.equal(b.factActionError('accepted', 'Network down.'), 'Couldn’t confirm it: Network down.');
  assert.equal(b.factActionError('rejected', 'boom'), 'Couldn’t mark it not true: boom.');
});

test('only proposed team and space facts wait on the person, oldest first', () => {
  const list = [
    fact({ id: 'b', created_at: '2026-11-29T11:00:00Z', scope: 'team' }),
    fact({ id: 'own', scope: 'bot' }),
    fact({ id: 'ok', status: 'accepted' }),
    fact({ id: 'a', created_at: '2026-11-29T09:00:00Z' }),
  ];
  assert.deepEqual(b.factsWaitingOnYou(list).map((f) => f.id), ['a', 'b']);
});

test('nothing proposed: no row, no Needs-you marker', async () => {
  const m = await mount({ facts: [], names });
  assert.equal(m.host.innerHTML, '');
  m.done();
});

test('Confirm calls accept with an idempotency key, settles to “Confirmed”, and re-reads', async () => {
  const calls = [];
  let changed = 0;
  const api = { accept: async (id, key) => (calls.push(['accept', id, key]), fact({ id, status: 'accepted' })), reject: async () => assert.fail('no reject') };
  const m = await mount({ facts: [fact()], names, api, onChanged: () => changed++ });
  const row = m.host.querySelector('[data-needs-fact="f1"]');
  assert.ok(m.host.querySelector('section[data-needs-you]'), 'counts as Needs you while open');
  assert.match(row.querySelector('[data-needs-fact-line]').textContent, /^ShopHelper wants everyone to know: Shop open Tue–Sat 7:00–15:00$/);
  assert.equal(row.querySelector('[data-needs-fact-sub]').textContent, 'Your other bots will use it after you confirm');
  await click(row.querySelector('[data-fact-confirm]'));
  assert.equal(calls.length, 1);
  assert.equal(calls[0][1], 'f1');
  assert.ok(calls[0][2], 'sends an idempotency key');
  assert.equal(changed, 1);
  // The app's re-read no longer has it: the row stays, settled, for this visit.
  await m.render({ facts: [], names, api, onChanged: () => changed++ });
  const done = m.host.querySelector('[data-needs-fact="f1"]');
  assert.equal(done.dataset.state, 'accepted');
  assert.equal(done.querySelector('[data-needs-fact-done]').textContent, 'Confirmed');
  assert.equal(done.querySelector('[data-fact-confirm]'), null);
  assert.equal(m.host.querySelector('section').hasAttribute('data-needs-you'), false, 'all settled: the all-clear line can come back');
  m.done();
});

test('while saving, the button keeps keyboard focus (aria-disabled, not disabled) and a second press does nothing', async () => {
  let release;
  const calls = [];
  const api = { accept: (id) => (calls.push(id), new Promise((r) => (release = () => r(fact({ id, status: 'accepted' }))))), reject: async () => assert.fail('no reject') };
  const m = await mount({ facts: [fact()], names, api });
  const confirm = m.host.querySelector('[data-fact-confirm]');
  confirm.focus();
  await click(confirm);
  const saving = m.host.querySelector('[data-fact-confirm]');
  assert.equal(saving.textContent, 'Confirming…');
  assert.equal(saving.disabled, false, 'never disabled, so focus is not dropped');
  assert.equal(saving.getAttribute('aria-disabled'), 'true');
  assert.equal(m.host.querySelector('[data-fact-reject]').getAttribute('aria-disabled'), 'true');
  assert.equal(document.activeElement, saving, 'focus stays on the button');
  await click(saving);
  await click(m.host.querySelector('[data-fact-reject]'));
  assert.deepEqual(calls, ['f1'], 'a press while saving is ignored');
  release();
  await settle();
  m.done();
});

test('Not true calls reject and settles to “Marked not true”', async () => {
  const calls = [];
  const api = { accept: async () => assert.fail('no accept'), reject: async (id) => (calls.push(id), fact({ id })) };
  const m = await mount({ facts: [fact({ scope: 'team' })], names, api });
  assert.match(m.host.textContent, /ShopHelper wants your team to know:/);
  await click(m.host.querySelector('[data-fact-reject]'));
  assert.deepEqual(calls, ['f1']);
  const row = m.host.querySelector('[data-needs-fact="f1"]');
  assert.equal(row.dataset.state, 'rejected');
  assert.equal(row.querySelector('[data-needs-fact-done]').textContent, 'Marked not true');
  m.done();
});

test('a failed accept keeps the row, says why, and Try again reuses the key', async () => {
  const keys = [];
  let fail = true;
  const api = {
    accept: async (_id, key) => {
      keys.push(key);
      if (fail) throw new Error('Network down');
      return fact({ status: 'accepted' });
    },
    reject: async () => assert.fail('no reject'),
  };
  const m = await mount({ facts: [fact()], names, api });
  await click(m.host.querySelector('[data-fact-confirm]'));
  const row = m.host.querySelector('[data-needs-fact="f1"]');
  assert.equal(row.dataset.state, 'failed');
  assert.equal(row.querySelector('[data-needs-fact-error]').textContent, 'Couldn’t confirm it: Network down.');
  assert.equal(row.querySelector('[data-fact-confirm]').textContent, 'Try again');
  assert.equal(row.querySelector('[data-fact-reject]').textContent, 'Not true');
  assert.ok(m.host.querySelector('section[data-needs-you]'), 'still waits');
  fail = false;
  await click(row.querySelector('[data-fact-confirm]'));
  assert.equal(keys.length, 2);
  assert.equal(keys[0], keys[1], 'the retry is the same request');
  assert.equal(m.host.querySelector('[data-needs-fact="f1"]').dataset.state, 'accepted');
  m.done();
});

test('a 409 (already confirmed elsewhere) says so and keeps the row after the re-read', async () => {
  let changed = 0;
  const api = { accept: async () => { throw new b.MissionError('conflict', 409, 'accepted'); }, reject: async () => undefined };
  const m = await mount({ facts: [fact()], names, api, onChanged: () => changed++ });
  await click(m.host.querySelector('[data-fact-confirm]'));
  assert.equal(changed, 1, 're-reads the list');
  await m.render({ facts: [], names, api });
  assert.equal(m.host.querySelector('[data-needs-fact-error]').textContent, 'Couldn’t confirm it: Someone got there first: it’s already confirmed.');
  m.done();
});

test('the count: tab title, Inbox badge and Needs you add the waiting facts', () => {
  assert.equal(b.needsYouCount({ a: 'needs_you', b: 'working' }, 1), 2);
  assert.equal(b.needsYouCount({ a: 'needs_you' }, 1, 2), 4);
  const app = src('App.tsx');
  assert.match(app, /needsYouCount\(botStatus, pendingApprovals\.length, factsWaiting\)/);
  assert.match(app, /prepushWaiting \+ factsWaiting/);
  assert.match(app, /extraNeeds=\{factsWaiting\}/);
  assert.match(app, /<ProposedFactsNeedYou key=\{space\.id\}/);
  const inbox = src('components/InboxNew.tsx');
  assert.match(inbox, /rows\.length \+ deskRows\.length \+ extra/);
  // The board's own counts are untouched.
  assert.doesNotMatch(src('components/MissionBoardView.tsx'), /proposedFacts|factsWaiting/);
});

test('fact_proposed: settings label, toast with Review, tap opens the Inbox', () => {
  assert.deepEqual(b.NOTIFY_KINDS.find((k) => k.id === 'fact_proposed'), { id: 'fact_proposed', label: 'A bot proposes a shared fact' });
  assert.ok(b.TOAST_KINDS.includes('fact_proposed'));
  const app = src('App.tsx');
  assert.match(app, /n\.kind === 'fact_proposed'\s*\?\s*\{ label: 'Review', onClick: \(\) => showPage\('inbox'\) \}/);
  assert.match(app, /n\.kind === 'fact_proposed'\) showPage\('inbox'\)/);
  // A dispute is still settled on the board
  assert.match(app, /n\.kind === 'fact_disputed'\) openBoardForTier\(\)/);
  assert.match(app, /n\.kind === 'fact_proposed'\) setFactProposedSeq/);
});
