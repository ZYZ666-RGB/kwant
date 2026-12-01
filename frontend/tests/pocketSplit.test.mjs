// Split costs Pocket card (trip-split-kit, autonomy/trip-split-kit/design.md §1 "Card", card-brief.md): validSplit
// mirrors validate.rs check_split (no top-level join, kit and part agree, no secret key at any depth, a known
// currency, at most 30 people); the card renders C1 Just made, C2 Trip on, C3 Lock asks first, C4 Locked, C5 Ended
// and settled (the one holo), C6 Ended with payments open (no holo) and C7 People with the server's refusal.
// Fixtures come from settle.py's Lisbon trip (genfix.py). Times are UTC; the card shows them in Berlin here.
process.env.TZ = 'Europe/Berlin';
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'InputEvent', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.matchMedia = g.window.matchMedia;
const clipboard = { text: null, writeText: async (t) => (clipboard.text = t) };
Object.defineProperty(g.navigator, 'clipboard', { value: clipboard, configurable: true });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { MarkdownRenderer } from './src/components/MarkdownRenderer';
  export { validPocket, kitLabel } from './src/components/results/Pocket';
  export { validSplit, money, splitWhen, earnedAllSettled, findSplitSecret, SPLIT_MONEY_LINE } from './src/components/results/PocketSplit';
  export { SPLIT_VIEWS, splitBlock, SPLIT_JOIN } from './src/components/results/splitFixtures';
`);
const { React, createRoot } = m;
const h = React.createElement;
const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
const mounted = new Set();
const realFetch = g.fetch;
afterEach(() => {
  for (const v of mounted) v.done();
  mounted.clear();
  clipboard.text = null;
  g.fetch = realFetch;
});

/** The box: GET read answers with `read`, POST action answers per `actions[name]` ({status, body}). */
function box(read, actions = {}) {
  const calls = [];
  g.fetch = async (url, init = {}) => {
    const body = init.body ? JSON.parse(init.body) : null;
    calls.push([init.method ?? 'GET', String(url), body]);
    const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
    if (String(url).endsWith('/action')) {
      const a = actions[body.name];
      return a ? json(a.body, a.status ?? 200) : json({ error: 'bad', message: 'No.' }, 400);
    }
    if ((init.method ?? 'GET') === 'GET') return read ? json(read) : json({ error: 'offline', message: 'x' }, 503);
    return json({ pocket: { code: 'lisbon', state: 'ended' } });
  };
  return calls;
}
/** A read's answer for a fixture view: core pocket row, host_summary, host_view, join. */
const readOf = (which, pocket = {}) => {
  const v = structuredClone(m.SPLIT_VIEWS[which]);
  const { summary, ...host_view } = v;
  return {
    pocket: { code: 'lisbon', kit: 'split', title: 'Lisbon trip', state: v.ended ? 'ended' : 'live', ended_at: null, expires_at: null, ...pocket },
    summary,
    removed: 0,
    host_view,
    join: v.ended ? null : { ...m.SPLIT_JOIN },
  };
};

async function mount(el) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  root.render(el);
  await settle();
  const v = { host, root, done: () => (root.unmount(), host.remove()) };
  mounted.add(v);
  return v;
}
const card = (which, block = m.splitBlock(which)) => mount(h(m.MarkdownRenderer, { content: 'Your Lisbon trip is open.', results: { version: 1, blocks: [block] }, messageId: `m-${which}` }));
const button = (v, text) => [...v.host.querySelectorAll('button, a')].find((b) => b.textContent.trim() === text);
const click = async (el) => {
  el.dispatchEvent(new dom.window.MouseEvent('click', { bubbles: true }));
  await settle();
};
const holos = (v) => v.host.querySelectorAll('.kw-sticker-holo, [data-sticker="holo"]').length;
const ok = (b) => assert.ok(m.validPocket(b), 'should validate');
const bad = (b, why) => assert.equal(m.validPocket(b), null, why);
const blk = (which) => structuredClone(m.splitBlock(which));

// ---------------------------------------------------------------------------------------------------
// The validator

test('validSplit accepts the impl.md block in every state', () => {
  for (const which of ['made', 'on', 'locked', 'settled', 'open_end']) {
    const b = blk(which);
    ok(b);
    const s = m.validPocket(b).split;
    assert.equal(s.ended, which === 'settled' || which === 'open_end', which);
    assert.equal(s.members.length, 5);
    assert.equal(s.currency.code, 'EUR');
  }
  const live = m.validPocket(blk('on')).split;
  assert.equal(live.join.anywhere_url, m.SPLIT_JOIN.anywhere_url, 'the join rides inside split while live');
  assert.equal(live.summary.my_net, 40795);
  assert.equal(m.kitLabel('split'), 'Split costs');
});

test('it refuses a top-level join, a kit/part mismatch and a state that disagrees with ended', () => {
  const top = blk('on');
  top.join = { mode: 'anywhere', anywhere_url: 'https://x.ts.net/p/lisbon', wifi_url: null };
  bad(top, 'a top-level join');
  const noPart = blk('on');
  delete noPart.split;
  bad(noPart, 'kit split without its part');
  bad({ ...blk('on'), kit: 'gather' }, 'a split part on another kit');
  bad({ ...blk('on'), results: { winner: null } }, 'results on a split');
  bad({ ...blk('on'), state: 'ended' }, 'ended state with a live split');
  bad({ ...blk('settled'), state: 'live' }, 'live state with an ended split');
  const endedJoin = blk('settled');
  endedJoin.split.join = { ...m.SPLIT_JOIN };
  bad(endedJoin, 'no join once ended');
  const noEnded = blk('on');
  delete noEnded.split.ended;
  bad(noEnded, 'ended must be a bool');
});

test('it refuses a secret key at any depth', () => {
  const at = (fn) => {
    const b = blk('on');
    fn(b.split);
    return b;
  };
  bad(at((s) => (s.members[1].player_id = 'p-ana')), 'a member with a player id');
  bad(at((s) => (s.costs[0].shares = [{ id: 'm1', token: 'x' }])), 'a token deep in a cost');
  bad(at((s) => (s.join.PIN = '1234')), 'a PIN in the join, any case');
  bad(at((s) => (s.summary.host_key = 'k')), 'a host key in the summary');
  bad(at((s) => (s.guest_key = 'g')), 'a guest key at the top');
  bad(at((s) => (s.payments = [{ id: 'p1', from: 'm2', to: 'm1', cents: 1, at: null, marked_by: { guest_id: 'g' } }])), 'a guest id in a payment');
  assert.equal(m.findSplitSecret({ a: [{ b: { Key: 1 } }] }), 'Key');
});

test('it refuses an unknown currency, more than 30 members and lines naming strangers', () => {
  const cur = blk('on');
  cur.split.currency = { code: 'BTC', symbol: '₿', minor: 8, after: false };
  bad(cur, 'unknown currency');
  const noCur = blk('on');
  delete noCur.split.currency;
  bad(noCur, 'no currency');
  const many = blk('made');
  many.split.members = Array.from({ length: 31 }, (_, i) => ({ ...many.split.members[1], id: `m${i + 1}`, name: `P${i + 1}`, host: i === 0 }));
  bad(many, '31 people');
  const thirty = blk('made');
  thirty.split.members = many.split.members.slice(0, 30);
  ok(thirty);
  const long = blk('on');
  long.split.members[1].name = 'A'.repeat(41);
  bad(long, 'a name over 40');
  const stranger = blk('on');
  stranger.split.settle[0].from = 'm9';
  bad(stranger, 'a settle line from someone not on the trip');
  const costs = blk('on');
  costs.split.costs = Array.from({ length: 501 }, (_, i) => ({ ...costs.split.costs[0], id: `c${i}` }));
  bad(costs, 'more than 500 costs');
  // Guest words are plain text: a "<" a guest typed doesn't refuse the host's card.
  const lt = blk('on');
  lt.split.costs[0].what = '<b>Tapas</b> <3';
  ok(lt);
  // A cost name is counted in characters like the server: 60 emoji (120 UTF-16 units) pass, 61 don't.
  const emoji = blk('on');
  emoji.split.costs[0].what = '🍷'.repeat(60);
  emoji.split.summary.last.what = '🍷'.repeat(60);
  ok(emoji);
  const tooMany = blk('on');
  tooMany.split.costs[0].what = '🍷'.repeat(61);
  bad(tooMany, 'a cost name over 60 characters');
  // The currency table wins over a symbol that disagrees.
  const sym = blk('on');
  sym.split.currency.symbol = '$';
  assert.equal(m.validPocket(sym).split.currency.symbol, '€');
});

test('money follows settle.py fmt', () => {
  const c = (code) => m.validSplit({ ...structuredClone(m.SPLIT_VIEWS.made), currency: { code } }).currency;
  assert.equal(m.money(103943, c('EUR')), '€1,039.43');
  assert.equal(m.money(-1534, c('EUR')), '−€15.34');
  assert.equal(m.money(123456, c('PLN')), '1,234.56 zł');
  assert.equal(m.money(1500, c('JPY')), '¥1,500');
  assert.equal(m.money(1500, c('HUF')), '1,500 Ft');
  assert.equal(m.money(5, c('CHF')), 'CHF 0.05');
});

// ---------------------------------------------------------------------------------------------------
// The card

test('C1 Just made: names, no costs yet, the money line, the full join box and Copy invite first', async () => {
  box(readOf('made'));
  const v = await card('made');
  const el = v.host.querySelector('[data-split]');
  assert.equal(el.dataset.split, 'made');
  const t = el.textContent;
  assert.match(t, /Pocket app · Split costs/);
  assert.match(t, /Lisbon trip/);
  assert.match(t, /5 people · euros \(€\) · costs split equally/);
  assert.match(t, /1 of 5 joined · Oleks, Ana, Ben, Kai, Zoe/);
  assert.match(t, /No costs yet\. Anyone on the list can add one, even before everyone has joined\./);
  assert.ok(t.includes(m.SPLIT_MONEY_LINE));
  assert.ok(v.host.querySelector('[data-join="full"]'), 'the full join box');
  assert.match(t, /How people join/);
  const actions = [...v.host.querySelectorAll('[data-action]')].map((b) => b.dataset.action);
  assert.deepEqual(actions.filter((a) => ['copy-invite', 'my-page', 'people', 'lock', 'end'].includes(a)), ['copy-invite', 'my-page', 'people', 'lock', 'end']);
  assert.ok(button(v, 'Join as Oleks'));
  assert.match(v.host.querySelector('.kw-chip').textContent, /Open/);
  assert.match(t, /About 2 bot calls to set this up, about \$0\.01\. Adding costs and the maths use none\./);
  assert.equal(holos(v), 0);
  await click(button(v, 'Copy invite'));
  assert.match(clipboard.text, /^You're invited to split costs for Lisbon trip\. .*https:\/\/oleks-mac\.tail1234\.ts\.net\/p\/lisbon$/);
});

test('C2 Trip on: counts, the last cost, my balance in ok, a compact join and Open my page first', async () => {
  box(readOf('on'));
  const v = await card('on');
  const el = v.host.querySelector('[data-split]');
  assert.equal(el.dataset.split, 'on');
  const t = el.textContent;
  assert.match(t, /5 of 5 joined/);
  assert.doesNotMatch(t, /joined · Oleks/, 'everyone joined: no name list');
  assert.ok(v.host.querySelector('[data-stack]'), 'the creature stack');
  assert.equal(v.host.querySelector('[data-stack]').children.length, 5, 'one face per joined person, host seat included');
  assert.ok(v.host.querySelector('[data-stack]').children[0].querySelector('[data-creature="brand"]'), 'the host comes first, as the brand creature');
  assert.equal(v.host.querySelectorAll('[data-stack] [data-creature="brand"]').length, 1, 'only the host wears the brand creature');
  assert.equal(v.host.querySelector('[data-stack] .bg-sky-600'), null, 'no lettered host disc');
  assert.match(t, /8 costs · €1,039\.43 in all · last: Train to Sintra, added by Zoe, Sun 8:40 PM/);
  assert.match(t, /To settle up now: 4 payments\. You get back €407\.95/);
  assert.ok(v.host.querySelector('[data-my-net="back"] .text-ok'), 'gets back uses the ok token');
  assert.ok(v.host.querySelector('[data-join="compact"]'));
  assert.equal(v.host.querySelector('[data-settle-list]'), null, 'no settle-up list before the lock');
  const first = v.host.querySelector('[data-action]');
  assert.equal(first.dataset.action, 'my-page');
  assert.equal(first.textContent.trim(), 'Open my page');
  assert.equal(holos(v), 0);
});

test('owing is plain, square says so', async () => {
  box(null);
  const owe = blk('on');
  owe.split.summary.my_net = -9378;
  let v = await card('on', owe);
  assert.match(v.host.textContent, /You owe €93\.78/);
  assert.equal(v.host.querySelector('[data-my-net="owe"] .text-ok, [data-my-net="owe"] .text-bad'), null);
  v.done();
  const sq = blk('on');
  sq.split.summary.my_net = 0;
  v = await card('on', sq);
  assert.match(v.host.textContent, /You're square\./);
});

test('C3 Lock asks first, then C4 Locked shows the settle-up list', async () => {
  const calls = box(readOf('on'), { lock: { body: readOf('locked') } });
  const v = await card('on');
  await click(button(v, 'Lock trip'));
  const dlg = v.host.querySelector('[role="alertdialog"][data-confirm="lock"]');
  assert.ok(dlg);
  assert.match(dlg.textContent, /Lock Lisbon trip\? Nobody can add, change or delete costs, you included\. The settle-up list stops moving, and people can still mark payments as paid\. You can unlock it\./);
  assert.equal(document.activeElement.textContent.trim(), 'Lock the trip');
  assert.equal(v.host.querySelector('[data-join]'), null, 'the confirm replaces the join box');
  await click(button(v, 'Lock the trip'));
  assert.deepEqual(calls.find((c) => c[0] === 'POST'), ['POST', '/api/pockets/lisbon/action', { name: 'lock' }]);
  const el = v.host.querySelector('[data-split]');
  assert.equal(el.dataset.split, 'locked');
  const t = el.textContent;
  assert.match(t, /Locked Mon, Jun 15 at 10:02 AM · 8 costs · €1,039\.43\. No new costs\./);
  assert.match(t, /Settle up · 1 of 4 paid/);
  assert.match(t, /Everyone sees this list/);
  assert.match(t, /Ana pays Oleks €150\.62\s*Paid · Mon 11:20 AM/);
  assert.equal(v.host.querySelectorAll('[data-line="open"]').length, 3);
  assert.ok(v.host.querySelector('[data-line="open"] strong.text-zinc-50'), 'an open amount is stressed');
  assert.equal(v.host.querySelector('[data-line="paid"] strong.text-zinc-50'), null, 'a paid row steps back');
  assert.ok(v.host.querySelector('[data-settle-list] ul.divide-y'), 'divided rows');
  assert.match(t, /Kai pays Ben €15\.34\s*Not marked yet/);
  assert.equal(v.host.querySelector('[role="progressbar"]').getAttribute('aria-valuenow'), '25');
  assert.match(t, /When every payment is marked paid, the trip ends by itself and I post the summary here\./);
  assert.ok(t.includes(m.SPLIT_MONEY_LINE));
  assert.ok(button(v, 'Unlock') && button(v, 'End now') && button(v, 'Open my page'));
  assert.match(v.host.querySelector('.kw-chip').textContent, /Locked/);
});

test('C5 Ended and all settled: the one holo, the deletion date, See all costs and a quiet delete', async () => {
  box(readOf('settled', { ended_at: '2026-06-16T08:15:00Z', expires_at: '2026-07-16T08:15:00Z' }));
  const v = await card('settled');
  const el = v.host.querySelector('[data-split]');
  assert.equal(el.dataset.split, 'settled');
  const t = el.textContent;
  assert.match(v.host.querySelector('.kw-chip').textContent, /Ended Tue, Jun 16/);
  assert.match(t, /Everyone is square: all 4 payments marked paid · 8 costs · €1,039\.43/);
  assert.equal(holos(v), 1, 'exactly one holo');
  assert.match(t, /All settled/);
  assert.match(t, /The trip's page is deleted on Thu, Jul 16\. This summary stays in the chat\./);
  assert.ok(!t.includes(m.SPLIT_MONEY_LINE), 'no money line once ended');
  assert.equal(v.host.querySelector('[data-join]'), null);
  assert.ok(m.earnedAllSettled(m.validPocket(blk('settled')).split));
  await click(button(v, 'See all costs'));
  assert.equal(v.host.querySelectorAll('[data-costs] li').length, 8);
  assert.match(v.host.querySelector('[data-costs]').textContent, /Train to Sintra/);
  await click(button(v, 'Delete it all now'));
  assert.match(v.host.querySelector('[data-confirm="delete"]').textContent, /Delete it all now\?/);
});

test('C6 Ended with payments open: what is not marked paid, and no holo', async () => {
  box(readOf('open_end', { ended_at: '2026-06-16T08:15:00Z', expires_at: '2026-07-16T08:15:00Z' }));
  const v = await card('open_end');
  const el = v.host.querySelector('[data-split]');
  assert.equal(el.dataset.split, 'open_end');
  const t = el.textContent;
  assert.match(t, /8 costs · €1,039\.43 · 2 of 4 payments marked paid/);
  assert.doesNotMatch(t, /Jun 16 · 8 costs/, 'the chip alone carries the end date');
  assert.match(v.host.querySelector('.kw-chip').textContent, /Ended Tue, Jun 16/);
  assert.match(t, /Not marked paid: Kai pays Ben €15\.34 · Zoe pays Oleks €163\.55/);
  assert.match(t, /deleted on Thu, Jul 16/);
  assert.equal(holos(v), 0, 'no sticker');
  assert.ok(button(v, 'See all costs') && button(v, 'Delete it all now'));
  assert.equal(m.earnedAllSettled(m.validPocket(blk('open_end')).split), false);
});

test('End now: the card says it, so the done note is for screen readers only', async () => {
  box(readOf('locked'), { end: { body: readOf('open_end', { ended_at: '2026-06-16T08:15:00Z', expires_at: '2026-07-16T08:15:00Z' }) } });
  const v = await card('locked');
  await click(button(v, 'End now'));
  await click(button(v, 'End it'));
  const done = v.host.querySelector('[data-done="ok"]');
  assert.ok(done, 'the done note is there');
  assert.equal(done.getAttribute('role'), 'status');
  assert.ok(done.classList.contains('sr-only'), 'quiet on screen');
});

test('C7 People: who joined, a refusal in the server words, and Add', async () => {
  const added = readOf('on');
  added.host_view.members.push({ ...added.host_view.members[1], id: 'm6', name: 'Mia', joined: false, avatar: null, in_costs: 0 });
  const refusal = "Kai is in 7 costs, so removing Kai would change everyone's share. Take Kai out of those costs first (you can edit any cost); then Kai can go.";
  const calls = box(readOf('on'), { remove_person: { status: 409, body: { error: 'has_costs', message: refusal } }, add_person: { body: added } });
  const v = await card('on');
  await click(button(v, 'People'));
  const panel = v.host.querySelector('[data-people]');
  assert.ok(panel);
  assert.equal(v.host.querySelector('[data-join]'), null, 'People replaces the join box');
  assert.match(panel.textContent, /People · 5/);
  assert.match(panel.textContent, /Only you can add or remove names/);
  assert.match(panel.querySelector('[data-person="m1"]').textContent, /Oleks\s*you · host/);
  assert.match(panel.querySelector('[data-person="m4"]').textContent, /Kai\s*joined · \d+ costs/);
  assert.equal(panel.querySelector('[data-person="m1"] [data-action="person-menu"]'), null, 'no menu on the host seat');
  await click(panel.querySelector('[data-person="m4"] [data-action="person-menu"]'));
  await click(button(v, 'Remove Kai'));
  assert.deepEqual(calls.filter((c) => c[0] === 'POST')[0][2], { name: 'remove_person', body: { id: 'm4' } });
  const box409 = v.host.querySelector('[data-refused]');
  assert.ok(box409);
  assert.equal(box409.textContent.replace('OK', '').trim(), `Kai can't be removed. ${refusal}`);
  await click(button(v, 'OK'));
  assert.equal(v.host.querySelector('[data-refused]'), null);
  const input = v.host.querySelector('[data-add] input');
  const setter = Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'value').set;
  setter.call(input, 'Mia');
  input.dispatchEvent(new dom.window.Event('input', { bubbles: true }));
  await settle();
  v.host.querySelector('[data-add]').dispatchEvent(new dom.window.Event('submit', { bubbles: true, cancelable: true }));
  await settle();
  assert.deepEqual(calls.filter((c) => c[0] === 'POST')[1][2], { name: 'add_person', body: { name: 'Mia' } });
  assert.match(v.host.querySelector('[data-people]').textContent, /People · 6/);
  assert.match(v.host.querySelector('[data-person="m6"]').textContent, /Mia\s*not joined/);
});

test('a gone trip says so plainly', async () => {
  g.fetch = async () => new Response(JSON.stringify({ error: 'not_found', message: 'gone' }), { status: 404 });
  const v = await card('on');
  assert.match(v.host.textContent, /This trip is gone: it was deleted or its keep time ended\./);
  assert.equal(v.host.querySelector('[data-action="lock"]'), null);
});
