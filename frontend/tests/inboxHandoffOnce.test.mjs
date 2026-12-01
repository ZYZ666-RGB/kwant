// inbox-handoff-once (autonomy/inbox-handoff-once/brief.md, Mira's phone-day fix 4): a finished hand-off's own Done
// row folds into the review task the board made for it (same bot, same title, within 15 minutes), the review row
// shows the hand-off's result instead of "No required checks yet.", and the Inbox count says 1 for it, not 2.
// fixtures/inboxHandoffOnce.json is GET /api/inbox from a 0.10.0 kwnt (same inbox code as main b18fb423) seeded
// with Mira's scenario: Writer finished two hand-offs from Assistant, Researcher's failed. All names are made up.
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/inbox', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLTextAreaElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
g.fetch = async () => ({ ok: false, status: 404, json: async () => ({}) });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export * as away from './src/doneAway';
  export * as fx from './src/doneAwayFixture';
  export * as store from './src/inboxStore';
  export { InboxNew } from './src/components/InboxNew';
`);
const { React, createRoot, away: a, fx, store: s } = m;
const h = React.createElement;
const clone = (x) => JSON.parse(JSON.stringify(x));
const REAL = JSON.parse(readFileSync(new URL('./fixtures/inboxHandoffOnce.json', import.meta.url), 'utf8'));
const settle = async (n = 12) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const byId = (r, id) => r.items.find((i) => i.id === id);
const minutes = (ts, n) => new Date(Date.parse(ts) + n * 60_000).toISOString();

test('the real response: each finished hand-off folds into its review, the failed one stays in Needs you', () => {
  const r = a.sectionItems(REAL);
  assert.deepEqual(r.needs.map((i) => i.id), ['d-venues']);
  assert.deepEqual(r.done.map((i) => i.id), ['t-invite', 't-hold'], 'two rows, not four');
  assert.equal(r.handoffFor['t-invite'].id, 'd-invite');
  assert.equal(r.handoffFor['t-hold'].id, 'd-hold');
  assert.deepEqual(r.runFor, {}, 'no routine fold');
});

test('the review row reads the hand-off’s result, not "No required checks yet."', () => {
  const r = a.sectionItems(REAL);
  assert.equal(a.foldedLine(r, byId(REAL, 't-invite')), 'Subject: Team offsite on Fri Dec 12 at Vila Zlatica');
  assert.match(a.foldedLine(r, byId(REAL, 't-hold')), /^Dec 12 is held at Vila Zlatica/);
  // A review with required checks keeps its own line
  const req = clone(REAL);
  byId(req, 't-hold').summary = '2 of 3 required checks passed.';
  byId(req, 't-hold').verdict.line = '2 of 3 required checks passed.';
  assert.equal(a.foldedLine(a.sectionItems(req), byId(req, 't-hold')), null);
  assert.equal(a.sectionItems(req).handoffFor['t-hold'].id, 'd-hold', 'still one row');
  // Nothing folded: no line of its own
  assert.equal(a.foldedLine({ runFor: {}, handoffFor: {} }, byId(REAL, 't-hold')), null);
});

test('count: one finished hand-off counts once (5 → 3 in Mira’s scenario; 2 → 1 for one hand-off)', () => {
  assert.equal(REAL.counts.badge, 5);
  assert.equal(a.inboxCount(REAL, null), 3, 'the failed hand-off and the two results');
  const one = clone(REAL);
  one.items = one.items.filter((i) => i.id === 't-invite' || i.id === 'd-invite');
  one.counts.badge = 2;
  assert.equal(a.inboxCount(one, null), 1);
  // A read hand-off was not in the badge, so nothing is taken off
  byId(one, 'd-invite').unread = false;
  one.counts.badge = 1;
  assert.equal(a.inboxCount(one, null), 1);
});

test('no fold: another bot, another title, 16 minutes apart, still running or failed', () => {
  const cases = {
    'another bot': (d) => (d.kwant_id = 'k-other'),
    'another title': (d) => (d.title = 'Draft the offsite invite v2'),
    '16 minutes apart': (d) => (d.timestamp = minutes(byId(REAL, 't-invite').timestamp, 16)),
    'still running': (d) => ((d.status = 'running'), (d.group = 'failed_or_stuck')),
    failed: (d) => ((d.status = 'failed'), (d.group = 'failed_or_stuck')),
    'done group but not completed': (d) => (d.status = 'failed'),
  };
  for (const [why, edit] of Object.entries(cases)) {
    const r = clone(REAL);
    edit(byId(r, 'd-invite'));
    const sec = a.sectionItems(r);
    assert.equal(sec.handoffFor['t-invite'], undefined, why);
    assert.ok([...sec.needs, ...sec.done].some((i) => i.id === 'd-invite'), `${why}: keeps its own row`);
  }
  // 15 minutes is still the same run
  const r = clone(REAL);
  byId(r, 'd-invite').timestamp = minutes(byId(REAL, 't-invite').timestamp, 15);
  assert.equal(a.sectionItems(r).handoffFor['t-invite'].id, 'd-invite');
});

test('nearest first, and each hand-off folds at most once', () => {
  const r = clone(REAL);
  r.items = r.items.filter((i) => i.id !== 'd-hold' && i.id !== 't-hold' && i.id !== 'd-venues');
  const rev = byId(r, 't-invite');
  const near = { ...clone(byId(r, 'd-invite')), id: 'd-near', timestamp: minutes(rev.timestamp, 2), summary: 'near' };
  byId(r, 'd-invite').timestamp = minutes(rev.timestamp, -9);
  r.items.push(near);
  const sec = a.sectionItems(r);
  assert.equal(sec.handoffFor['t-invite'].id, 'd-near');
  assert.deepEqual(sec.done.map((i) => i.id).sort(), ['d-invite', 't-invite'], 'the farther one keeps its row');
  // Two reviews with the same bot and title take one hand-off each
  const two = clone(r);
  two.items.push({ ...clone(rev), id: 't-invite-2', timestamp: minutes(rev.timestamp, -9) });
  const s2 = a.sectionItems(two);
  assert.deepEqual(new Set(Object.values(s2.handoffFor).map((i) => i.id)), new Set(['d-near', 'd-invite']));
  assert.equal(s2.done.length, 2);
});

test('a routine run still folds as before, and only into runFor', () => {
  const r = a.sectionItems(fx.AWAY_INBOX);
  assert.equal(r.runFor['r-prices'].id, 'run-1');
  assert.deepEqual(r.handoffFor, {});
  assert.deepEqual(r.done.map((i) => i.id), ['r-prices', 'tj-spring']);
  assert.equal(a.foldedLine(r, byId(fx.AWAY_INBOX, 'r-prices')), byId(fx.AWAY_INBOX, 'run-1').summary || null);
  // A routine's review never takes a hand-off, even one with its title
  const mixed = clone(fx.AWAY_INBOX);
  const rev = byId(mixed, 'r-prices');
  mixed.items.push({ kind: 'delegation', id: 'd-x', kwant_id: rev.kwant_id, kwant_name: rev.kwant_name, title: rev.title, summary: 'x', status: 'completed', timestamp: rev.timestamp, group: 'finished', link: { thread_id: 't', channel_id: null, direct_kwant_id: null }, sort_key: [4, 0, 0, 'x', 'd-x'] });
  const sm = a.sectionItems(mixed);
  assert.deepEqual(sm.handoffFor, {});
  assert.ok(sm.done.some((i) => i.id === 'd-x'));
});

test('the Inbox draws two Done rows with the results, and the header says 3 new', async () => {
  document.body.innerHTML = '';
  sessionStorage.clear();
  s.inboxStore.reset();
  const data = clone(REAL);
  s.inboxSource.get = async () => data;
  s.inboxStore.patch({ data });
  const el = document.createElement('div');
  document.body.appendChild(el);
  const root = createRoot(el);
  root.render(h(m.InboxNew, { onOpen: () => {}, noLoad: true, wide: false, now: Date.parse(data.now) }));
  await settle();
  const done = el.querySelector('[data-section="done"]') ?? [...el.querySelectorAll('[data-section]')].pop();
  const text = done.textContent;
  assert.equal((text.match(/Draft the offsite invite/g) || []).length, 1);
  assert.equal((text.match(/Hold Dec 12 at Vila Zlatica/g) || []).length, 1);
  assert.doesNotMatch(text, /No required checks yet/);
  assert.match(text, /Subject: Team offsite on Fri Dec 12 at Vila Zlatica/);
  assert.match(text, /Dec 12 is held at Vila Zlatica/);
  assert.match(el.textContent, /3 new/);
  root.unmount();
});

// inbox-keeps-checker-line (Rigel's finding 1 on #1485): a hand-off's text replaces only "No required checks yet."
// Once a checker ran, the server's review line is the checker's own summary (verdict_of, src/server/inbox.rs), and it stays.
const CHECKER_LINE = 'Checked against the ask: hold is real, deposit unpaid as asked.';
const checkedHold = () => {
  const r = clone(REAL);
  const t = byId(r, 't-hold');
  t.summary = CHECKER_LINE;
  Object.assign(t.verdict, { line: CHECKER_LINE, result: 'pass', id: 'v-hold', confidence: 'high', checked_at: t.timestamp });
  t.checked = { state: 'checked', items: [], items_dropped: 0, line: CHECKER_LINE };
  return r;
};

test('the three review lines: a checker summary stays, "No required checks yet." is replaced, "2 of 2 required checks passed." stays', () => {
  // (a) a checker's own summary: kept, the hand-off still folds (one row)
  const ck = checkedHold();
  const sk = a.sectionItems(ck);
  assert.equal(sk.handoffFor['t-hold'].id, 'd-hold', 'still one row');
  assert.equal(a.foldedLine(sk, byId(ck, 't-hold')), null, 'no hand-off text over the checker’s line');
  // Only verdict.line set (no summary): same
  const vl = checkedHold();
  byId(vl, 't-hold').summary = '';
  assert.equal(a.foldedLine(a.sectionItems(vl), byId(vl, 't-hold')), null);
  // (b) "No required checks yet." (with stray spaces): the hand-off's result, as before
  const no = clone(REAL);
  byId(no, 't-hold').summary = '  No required checks yet. ';
  assert.match(a.foldedLine(a.sectionItems(no), byId(no, 't-hold')), /^Dec 12 is held at Vila Zlatica/);
  assert.match(a.foldedLine(a.sectionItems(REAL), byId(REAL, 't-hold')), /^Dec 12 is held at Vila Zlatica/);
  // (c) "2 of 2 required checks passed.": kept
  const req = clone(REAL);
  byId(req, 't-hold').summary = '2 of 2 required checks passed.';
  byId(req, 't-hold').verdict.line = '2 of 2 required checks passed.';
  byId(req, 't-hold').verdict.result = 'pass';
  assert.equal(a.foldedLine(a.sectionItems(req), byId(req, 't-hold')), null);
  // A routine run's summary still wins for its own review
  assert.equal(a.foldedLine({ runFor: { 't-hold': { summary: 'Ran' } }, handoffFor: {} }, byId(ck, 't-hold')), 'Ran');
});

test('the Inbox row of a checked hand-off shows the checker’s sentence, not the hand-off’s text', async () => {
  document.body.innerHTML = '';
  sessionStorage.clear();
  s.inboxStore.reset();
  const data = checkedHold();
  s.inboxSource.get = async () => data;
  s.inboxStore.patch({ data });
  const el = document.createElement('div');
  document.body.appendChild(el);
  const root = createRoot(el);
  root.render(h(m.InboxNew, { onOpen: () => {}, noLoad: true, wide: false, now: Date.parse(data.now) }));
  await settle();
  const done = el.querySelector('[data-section="done"]') ?? [...el.querySelectorAll('[data-section]')].pop();
  const text = done.textContent;
  assert.equal((text.match(/Hold Dec 12 at Vila Zlatica/g) || []).length, 1, 'still one row');
  assert.match(text, /Checked against the ask: hold is real, deposit unpaid as asked\./);
  assert.doesNotMatch(text, /Dec 12 is held at Vila Zlatica/);
  assert.match(text, /Subject: Team offsite on Fri Dec 12 at Vila Zlatica/, 'the unchecked review still reads its hand-off');
  root.unmount();
});
