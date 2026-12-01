// Split costs guest page (autonomy/trip-split-kit/guest-brief.md): the view mapping from Juno's split API (impl.md),
// money in the trip's own currency, the page's words, and the flows against the fake split box (guest/fake/split.mjs):
// join, a resend that keeps one cost, settle_changed redrawn from extra.settle, locked and ended. The browser half (G1-G22
// in Chrome under pa1's CSP, the shots) is guest/e2e/split.mjs.
import { withLocale } from './pinLocale.mjs'; // en-US default, whatever the machine's locale
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { readFileSync, readdirSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';
import { SplitBox } from '../guest/fake/split.mjs';

void withLocale;
const dom = new JSDOM('<!doctype html><html><body><div id="app"></div></body></html>', { url: 'http://localhost/p/split-costs', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'HTMLButtonElement', 'HTMLTextAreaElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'SVGElement']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
if (!g.queueMicrotask) g.queueMicrotask = (f) => Promise.resolve().then(f);

const m = await loadBundled(`
  export { splitFrom, screenOf, money, parseAmount, previewShares, currencyFrom, settleFrom } from './guest/src/split/view';
  export { costErr, joinErr, splitWords, whoMayMark } from './guest/src/split/copy';
  export { Outbox, clientId } from './guest/src/split/outbox';
  export { SplitApp, RESEND_S } from './guest/src/split/app';
`);
const tick = () => new Promise((r) => setTimeout(r, 0));
const flush = async () => {
  for (let i = 0; i < 10; i++) await tick();
};

const EUR = { code: 'EUR', symbol: '€', minor: 2, after: false };
const PLN = { code: 'PLN', symbol: ' zł', minor: 2, after: true };
const JPY = { code: 'JPY', symbol: '¥', minor: 0, after: false };

// ---------- view, money ----------

test('money: the trip currency formats every amount (settle.py fmt vectors); U+2212 for a minus', () => {
  assert.equal(m.money(4210, EUR), '€42.10');
  assert.equal(m.money(123456, PLN), '1,234.56 zł');
  assert.equal(m.money(1500, JPY), '¥1,500');
  assert.equal(m.money(-15062, EUR), '−€150.62');
  assert.equal(m.money(40795, EUR, '+'), '+€407.95');
  assert.equal(m.money(0, EUR, '+'), '€0.00');
});

test('parseAmount mirrors split.rs parse_amount (settle.py vectors)', () => {
  assert.deepEqual(m.parseAmount('12,5', EUR), { cents: 1250 });
  assert.deepEqual(m.parseAmount('€ 0.07', EUR), { cents: 7 });
  assert.deepEqual(m.parseAmount('1.234,50', EUR), { error: 'amount_bad' });
  assert.deepEqual(m.parseAmount('12.345', EUR), { error: 'amount_bad' });
  assert.deepEqual(m.parseAmount('0', EUR), { error: 'amount_zero' });
  assert.deepEqual(m.parseAmount('1000000.01', EUR), { error: 'amount_too_big' });
  assert.deepEqual(m.parseAmount('1500', JPY), { cents: 1500 });
  assert.deepEqual(m.parseAmount('15.5', JPY), { error: 'amount_bad' });
  assert.deepEqual(m.parseAmount('  ', EUR), { error: 'amount_empty' });
});

test('previewShares: the payer takes the leftover cent, else one each from the top (settle.py)', () => {
  const order = ['m1', 'm2', 'm3', 'm4', 'm5'];
  assert.deepEqual(m.previewShares(10000, 'm3', ['m1', 'm3', 'm5'], order), { m1: 3333, m3: 3334, m5: 3333 });
  assert.deepEqual(m.previewShares(100, 'm1', ['m2', 'm3', 'm4'], order), { m2: 34, m3: 33, m4: 33 });
  assert.deepEqual(m.previewShares(4723, 'm4', order, order), { m1: 944, m2: 944, m3: 944, m4: 947, m5: 944 });
});

test('view: the Lisbon trip read as the server sends it; junk is dropped, never drawn', () => {
  const box = new SplitBox('split-costs', { code: 't' });
  const env = box.env();
  env.view.costs.push({ id: 'cx', what: '<b>x</b>', cents: -1, paid_by: 'm1', split: ['m1'] }, { id: 'cy', what: 'No payer', cents: 100, paid_by: 'm9', split: ['m1'] }, null, 'x');
  env.view.settle.push({ from: 'm9', to: 'm1', cents: 5 });
  env.view.notices.push({ id: 9, kind: 'party', text: 'x' });
  const { view: v } = m.splitFrom(env);
  assert.equal(v.title, 'Lisbon trip');
  assert.equal(v.host, 'Oleks');
  assert.equal(v.me, 'm2');
  assert.equal(v.seated, true);
  assert.equal(v.costs.length, 8);
  assert.equal(v.total.cents, 103943);
  assert.deepEqual(v.settle.map((l) => [l.from, l.to, l.cents]), [['m2', 'm1', 15062], ['m4', 'm1', 9378], ['m4', 'm3', 1534], ['m5', 'm1', 16355]]);
  assert.equal(v.members.find((x) => x.id === 'm1').net, 40795);
  assert.equal(v.notices.length, 0);
  assert.equal(m.screenOf(v), 'trip');
  // The lobby: no seat, the trip's public facts only.
  const lobby = m.splitFrom(new SplitBox('split-join', { code: 't' }).env(false)).view;
  assert.equal(lobby.seated, false);
  assert.equal(lobby.costs.length, 0);
  assert.equal(m.screenOf(lobby), 'join');
  // A currency the page doesn't know the shape of falls back, never throws.
  assert.deepEqual(m.currencyFrom({ code: 'X' }), EUR);
});

test('copy: G8 field errors, join errors, by-lines', () => {
  assert.deepEqual(m.costErr('amount_bad', EUR), { field: 'amount', text: 'Type the amount like 47.23 or 47,23: one decimal mark, two digits after it at most.' });
  assert.equal(m.costErr('amount_too_big', EUR).text, "That's more than €1,000,000.00 for one cost.");
  assert.equal(m.costErr('amount_too_big', JPY).text, "That's more than ¥100,000,000 for one cost.");
  assert.equal(m.costErr('split_empty', EUR).field, 'split');
  assert.equal(m.joinErr({ ok: false, status: 403, error: 'not_on_list' }, 'Oleks').sub, 'Ask Oleks to add you.');
  const ms = [{ id: 'm1', name: 'Oleks' }, { id: 'm2', name: 'Ana' }, { id: 'm3', name: 'Ben' }, { id: 'm4', name: 'Kai' }];
  assert.equal(m.splitWords(['m1', 'm2', 'm3', 'm4'], ms, 'm2'), 'split everyone');
  assert.equal(m.splitWords(['m1', 'm3', 'm4'], ms, 'm2'), 'split 3 ways, not you');
  assert.equal(m.whoMayMark('Kai', 'Oleks', 'Oleks', true), 'Only Kai or Oleks can mark this paid.');
  assert.equal(m.whoMayMark('Kai', 'Ben', 'Oleks', false), 'Only Kai, Ben or Oleks (the host) can mark this paid.');
});

test('client ids: fresh for each new cost, 1-40 characters', () => {
  const a = m.clientId(1000);
  const b = m.clientId(1000);
  assert.notEqual(a, b);
  assert.ok(a.length >= 1 && a.length <= 40);
});

// ---------- flows against the fake box ----------

function harness(name, { store = new Map() } = {}) {
  const calls = [];
  let now = Date.UTC(2026, 5, 15, 12);
  let timers = [];
  let nextId = 1;
  const box = new SplitBox(name, { code: 't' });
  box.up = true;
  const fetch = async (url, init = {}) => {
    const path = url.split('/api/pocket/t/')[1] ?? '';
    const body = init.body ? JSON.parse(init.body) : undefined;
    calls.push({ path, body });
    if (!box.up) throw new TypeError('Failed to fetch');
    const r = box.handle(path, body ?? {});
    return { ok: r.status < 400, status: r.status, json: async () => (r.body === null ? Promise.reject(new SyntaxError('empty')) : r.body) };
  };
  const env = {
    fetch,
    WebSocket: undefined,
    setTimeout: (f, ms) => {
      timers.push({ id: nextId, at: now + ms, f });
      return nextId++;
    },
    clearTimeout: (id) => (timers = timers.filter((t) => t.id !== id)),
    setInterval: (f, ms) => {
      timers.push({ id: nextId, at: now + ms, f, every: ms });
      return nextId++;
    },
    clearInterval: (id) => (timers = timers.filter((t) => t.id !== id)),
    now: () => now,
    location: { pathname: '/p/t', protocol: 'http:', host: 'localhost' },
    store: { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, String(v)), removeItem: (k) => store.delete(k) },
  };
  const root = document.getElementById('app');
  root.replaceChildren();
  const app = new m.SplitApp(root, env, 't');
  const advance = async (ms) => {
    const end = now + ms;
    for (;;) {
      timers.sort((a, b) => a.at - b.at);
      const t = timers[0];
      if (!t || t.at > end) break;
      now = t.at;
      if (t.every) t.at += t.every;
      else timers.shift();
      t.f();
      await flush();
    }
    now = end;
    await flush();
  };
  const $ = (s) => root.querySelector(s);
  const click = async (s) => {
    const el = typeof s === 'string' ? $(s) : s;
    assert.ok(el, `element ${s}`);
    el.dispatchEvent(new dom.window.MouseEvent('click', { bubbles: true }));
    await flush();
  };
  return { app, root, box, calls, store, env, advance, $, click, screen: () => $('[data-screen]')?.getAttribute('data-screen'), text: () => root.textContent.replace(/\s+/g, ' '), acts: (n) => calls.filter((c) => c.path === 'action' && (!n || c.body.name === n)) };
}
async function open(name, opts) {
  const t = harness(name, opts);
  await t.app.start(null);
  await flush();
  return t;
}
const type = async (el, v) => {
  assert.ok(el, 'element to type in');
  el.value = v;
  el.dispatchEvent(new dom.window.Event('input', { bubbles: true }));
  await flush();
};
const submit = async (form) => {
  assert.ok(form, 'form');
  form.dispatchEvent(new dom.window.Event('submit', { bubbles: true, cancelable: true }));
  await flush();
};

test('G1 join: pick a name on the list, a look and a PIN; the trip opens with my balance', async () => {
  const t = await open('split-join');
  assert.equal(t.screen(), 'join');
  assert.match(t.text(), /Kept on Oleks's computer while the trip is on, then 30 days\. Names and costs only\./);
  assert.match(t.text(), /3 of 5 joined/);
  assert.match(t.$('.bar').textContent, /€ · 5 people/);
  const tiles = [...t.root.querySelectorAll('[role="radio"][data-name]')];
  assert.equal(tiles.length, 5);
  assert.equal(tiles.find((x) => x.dataset.name === 'm1').getAttribute('aria-disabled'), 'true', 'a joined name is not a pick');
  assert.equal(t.$('[data-join]').disabled, true);
  await t.click('[data-name="m2"]');
  assert.equal(t.$('[data-name="m2"]').getAttribute('aria-checked'), 'true');
  assert.equal(t.$('[data-join]').textContent, 'Join as Ana');
  for (const [i, d] of ['1', '2', '3', '4'].entries()) await type(t.root.querySelectorAll('.pin input, input[inputmode="numeric"]')[i] ?? t.$('#sp-pin'), d);
  if (t.$('[data-join]').disabled) {
    // PinInput variants: one field of 4 digits.
    await type(t.$('#sp-pin'), '1234');
  }
  await submit(t.$('form'));
  const join = t.calls.find((c) => c.path === 'join');
  assert.equal(join.body.name, 'Ana');
  assert.match(join.body.pin, /^\d{4}$/);
  assert.equal(t.screen(), 'trip');
  assert.match(t.$('[data-me-sum]').textContent, /You owe/);
  assert.equal(t.$('[data-net]').textContent, '€150.62');
  assert.equal(t.root.querySelectorAll('[role="tab"]').length, 3);
  t.app.stop();
});

test('G3 name taken: plain notice and a way back to my own page', async () => {
  const t = await open('split-taken');
  await t.click('[data-name="m5"]');
  await type(t.$('#sp-pin'), '1234');
  await submit(t.$('form'));
  assert.match(t.$('[data-taken]').textContent, /Zoe has already joined, on another phone\./);
  await t.click('[data-taken-me]');
  assert.equal(t.$('#sp-bname').value, 'Zoe');
  t.app.stop();
});

test('G5/G6/G7: the list; the form previews shares in the trip currency and adds the cost with a client_id', async () => {
  const t = await open('split-costs');
  assert.equal(t.screen(), 'trip');
  assert.equal(t.root.querySelectorAll('[data-cost]').length, 8);
  assert.match(t.$('[data-cost="c4"]').textContent, /Tram 28/);
  assert.match(t.$('[data-cost="c4"]').textContent, /you €10\.60/);
  await t.click('[data-add]');
  assert.equal(t.screen(), 'form');
  await type(t.$('#sp-what'), 'Fado tickets again');
  await type(t.$('#sp-amt'), '100');
  // Ben paid; Oleks, Ben, Zoe in.
  const paid = t.$('[data-k="sp-paid-m3"]');
  paid.checked = true;
  paid.dispatchEvent(new dom.window.Event('change', { bubbles: true }));
  await flush();
  for (const id of ['m2', 'm4']) {
    const box = t.$(`[data-k="sp-in-${id}"]`);
    box.checked = false;
    box.dispatchEvent(new dom.window.Event('change', { bubbles: true }));
    await flush();
  }
  await flush();
  assert.equal(t.$('[data-share="m3"]').textContent, '€33.34');
  assert.equal(t.$('[data-share="m2"]').textContent, 'not in');
  assert.match(t.$('[data-eq]').textContent, /€100\.00 ÷ 3 = €33\.33 each · Ben's share is €33\.34: the leftover cent goes to whoever paid/);
  await submit(t.$('form'));
  const [add] = t.acts('add_cost');
  assert.deepEqual({ ...add.body.body, client_id: 'x' }, { client_id: 'x', what: 'Fado tickets again', amount: '100', paid_by: 'm3', split: ['m1', 'm3', 'm5'] });
  assert.match(add.body.body.client_id, /^.{1,40}$/);
  assert.equal(t.screen(), 'trip');
  assert.equal(t.root.querySelectorAll('[data-cost]').length, 9);
  // The next cost gets a fresh client_id.
  await t.click('[data-add]');
  await type(t.$('#sp-what'), 'Coffee');
  await type(t.$('#sp-amt'), '4');
  await submit(t.$('form'));
  const [, add2] = t.acts('add_cost');
  assert.notEqual(add2.body.body.client_id, add.body.body.client_id);
  t.app.stop();
});

test('G8: the page says what is wrong under the field before sending, and focuses it', async () => {
  const t = await open('split-costs');
  await t.click('[data-add]');
  await type(t.$('#sp-what'), 'Taxi');
  await type(t.$('#sp-amt'), '1.234,50');
  await submit(t.$('form'));
  assert.equal(t.acts('add_cost').length, 0);
  assert.match(t.$('#sp-err-amount').textContent, /one decimal mark, two digits after it at most/);
  assert.equal(t.$('#sp-amt').getAttribute('aria-invalid'), 'true');
  assert.equal(document.activeElement, t.$('#sp-amt'));
  t.app.stop();
});

test('G19: no answer keeps the cost; the resend uses the same client_id and the trip gets it once', async () => {
  const store = new Map();
  const t = await open('split-offline', { store });
  await t.click('[data-add]');
  await type(t.$('#sp-what'), 'Ice cream');
  await type(t.$('#sp-amt'), '9,60');
  await submit(t.$('form'));
  assert.equal(t.screen(), 'form', 'the form stays filled');
  assert.ok(t.$('[data-not-saved]'));
  assert.match(t.$('[data-save]').textContent, /Saving when it's back/);
  assert.equal(t.$('[data-save]').disabled, true);
  assert.equal(t.$('#sp-what').value, 'Ice cream');
  assert.ok([...store.keys()].some((k) => k.startsWith('kp-split-out:t:m2')), 'kept on this phone');
  // 20 s later it goes again (the box is still asleep), then again: saved.
  await t.advance(m.RESEND_S * 1000);
  await t.advance(m.RESEND_S * 1000);
  const adds = t.acts('add_cost');
  assert.equal(adds.length, 3);
  assert.equal(new Set(adds.map((a) => a.body.body.client_id)).size, 1, 'one client_id for every try');
  assert.equal(t.screen(), 'trip');
  assert.equal(t.box.costs.filter((c) => c.what === 'Ice cream').length, 1);
  assert.equal([...store.keys()].filter((k) => k.startsWith('kp-split-out:') && store.get(k)).length, 0, 'the outbox is empty again');
  // A resend of the same id after it was saved still makes one cost (the box is idempotent on client_id).
  const again = t.box.handle('action', { name: 'add_cost', body: adds[0].body.body });
  assert.equal(again.status, 200);
  assert.equal(t.box.costs.filter((c) => c.what === 'Ice cream').length, 1);
  t.app.stop();
});

test('G19 after a reload: the kept cost comes back filled and is sent with its client_id', async () => {
  const store = new Map();
  const t = await open('split-offline', { store });
  await t.click('[data-add]');
  await type(t.$('#sp-what'), 'Ice cream');
  await type(t.$('#sp-amt'), '9.60');
  await submit(t.$('form'));
  const first = t.acts('add_cost')[0].body.body.client_id;
  t.app.stop();
  const t2 = harness('split-offline', { store });
  t2.box.addFails = 0;
  await t2.app.start(null);
  await flush();
  const [resent] = t2.acts('add_cost');
  assert.equal(resent.body.body.client_id, first);
  assert.equal(t2.box.costs.filter((c) => c.what === 'Ice cream').length, 1);
  assert.equal(t2.screen(), 'trip');
  t2.app.stop();
});

test('G14-G16: mark my line paid through the sheet; it moves under Marked paid with Undo', async () => {
  const t = await open('split-costs');
  await t.click('[data-tab="settle"]');
  assert.match(t.text(), /4 payments square everyone/);
  assert.match(t.$('[data-pay="m2-m1"]').textContent, /You pay Oleks €150\.62/);
  assert.match(t.$('[data-pay="m4-m3"]').textContent, /Only Kai, Ben or Oleks \(the host\) can mark this paid\./);
  await t.click('[data-mark="m2-m1"]');
  const sheet = t.$('[role="dialog"]');
  assert.equal(sheet.getAttribute('aria-modal'), 'true');
  assert.match(sheet.textContent, /Did you pay Oleks €150\.62\?/);
  assert.equal(document.activeElement, t.$('#sp-sheet-h'));
  assert.ok(t.$('.bar').hasAttribute('inert'), 'the page behind is inert');
  await t.click('[data-yes]');
  assert.deepEqual(t.acts('mark_paid')[0].body.body, { from: 'm2', to: 'm1', cents: 15062 });
  assert.equal(t.$('[role="dialog"]'), null);
  assert.match(t.text(), /3 payments left/);
  assert.match(t.$('[data-paid]').textContent, /You paid Oleks €150\.62/);
  assert.match(t.$('[data-me-sum]').textContent, /You're square/);
  assert.ok(t.$('[data-undo]'));
  t.app.stop();
});

test('settle_changed: not a failure; the list is drawn again from extra.settle and nothing is marked', async () => {
  const t = await open('split-settleChanged');
  await t.click('[data-tab="settle"]');
  const before = t.root.querySelectorAll('[data-pay]').length;
  await t.click('[data-mark="m4-m1"]');
  await t.click('[data-yes]');
  const band = t.$('[data-band]');
  assert.equal(band.getAttribute('role'), 'status');
  // The server's own words (split.rs, copy fix 3), shown as a status line, never as an error (qa.md finding 3).
  assert.match(band.textContent, /The list just changed: someone changed a cost or marked a payment\. Here it is again\. Nothing was marked paid\./);
  assert.equal(t.$('[role="alert"]'), null, 'not an error');
  assert.doesNotMatch(t.text(), /Not marked paid\./);
  assert.ok(document.activeElement?.hasAttribute('data-band'), 'focus moves to the status line');
  assert.equal(t.$('[role="dialog"]'), null);
  assert.equal(t.root.querySelectorAll('[data-pay]').length, before - 1, 'drawn from extra.settle');
  assert.equal(t.$('[data-pay="m2-m1"]'), null, 'the line someone else marked is gone');
  // No poll has run (no timer advanced), so the new list can only be the 409's extra.settle.
  assert.equal(t.app.view.settle.length, before - 1);
  assert.equal(t.acts('mark_paid').length, 1, 'nothing marked again');
  t.app.stop();
});

test('G11: someone else\'s cost names the host once, like split.rs not_yours', async () => {
  for (const [id, words] of [
    ['c1', /Only Kai \(who added it\) or Oleks \(the host\) can change this cost\. Something wrong\? Tell them\./],
    ['c2', /Only Oleks \(the host\) can change this cost\. Something wrong\? Tell Oleks\./],
  ]) {
    const t = await open('split-costs');
    await t.click(`[data-cost="${id}"]`);
    assert.match(t.text(), words);
    assert.doesNotMatch(t.text(), /Oleks \(who added it\)|Oleks or Oleks/);
    t.app.stop();
  }
});

test('Mira design check at ea0e1818: Host tag and back arrow on the cost page; framed read-only note; no toast over Undo', async () => {
  const h = await open('split-host');
  await h.click('[data-cost="c3"]');
  assert.equal(h.$('[data-host-tag]')?.textContent, 'Host', 'fix 2: Host tag in the header');
  assert.equal(h.$('[data-close]').getAttribute('aria-label'), 'Back to costs');
  assert.ok(h.$('[data-close] svg.back'), 'fix 3: the arrow, flipped by CSS');
  h.app.stop();
  const g = await open('split-costs');
  await g.click('[data-cost="c3"]');
  assert.equal(g.$('[data-host-tag]'), null, 'a guest has no Host tag');
  assert.ok(g.$('div.notice[data-who-can] svg'), 'fix 7: the read-only note is a framed notice with an icon');
  assert.match(g.text(), /Kai · paid/, 'fix 6: the payer row says paid');
  await g.click('[data-close]');
  await g.click('[data-tab="settle"]');
  await g.click('[data-mark="m2-m1"]');
  await g.click('[data-yes]');
  assert.ok(g.$('[data-undo]'));
  assert.equal(g.$('.toast'), null, 'fix 1: no toast over the focused Undo');
  g.app.stop();
});

test('G18 locked: no Add, the dock is Settle up, rows open read-only', async () => {
  const t = await open('split-locked');
  assert.match(t.$('[data-locked]').textContent, /Oleks locked the trip on/);
  assert.equal(t.$('[data-add]'), null);
  assert.ok(t.$('[data-to-settle]'));
  await t.click('[data-cost="c4"]');
  assert.equal(t.screen(), 'cost');
  assert.equal(t.$('[data-edit]'), null);
  assert.match(t.$('[data-who-can]').textContent, /Oleks locked the trip: no changes\./);
  t.app.stop();
});

test('G20: a cost someone deleted shows once, as a status line', async () => {
  const store = new Map();
  const t = await open('split-changed', { store });
  const band = t.$('[data-band]');
  assert.equal(band.getAttribute('role'), 'status');
  assert.match(band.textContent, /Ben deleted "Groceries"\. Your balance is updated\./);
  await t.click('[data-band-ok]');
  assert.equal(t.$('[data-band]'), null);
  t.app.stop();
  const t2 = await open('split-changed', { store });
  assert.equal(t2.$('[data-band]'), null, 'seen notices stay seen');
  t2.app.stop();
});

test('G17/G22 ended and settled: one holo, read-only list, the delete date; unsettled: no holo', async () => {
  const t = await open('split-ended');
  assert.equal(t.screen(), 'ended');
  assert.match(t.text(), /The Lisbon trip has ended/);
  assert.match(t.$('[data-ended-line]').textContent, /8 costs · €1,039\.43 · everyone is square\./);
  assert.equal(t.root.querySelectorAll('[data-sticker="holo"]').length, 1);
  assert.equal(t.root.querySelectorAll('button[data-cost]').length, 0, 'read-only');
  assert.match(t.$('[data-show-all]').textContent, /Show all 8/);
  assert.equal(t.$('[data-undo]'), null);
  assert.match(t.$('[data-delete-on]').textContent, /Names and costs are deleted on/);
  t.app.stop();
  const u = await open('split-endedOpen');
  assert.equal(u.root.querySelectorAll('[data-sticker="holo"]').length, 0);
  assert.match(u.$('[data-open-lines]').textContent, /Not marked paid yet: Kai pays Oleks €93\.78/);
  u.app.stop();
});

test('410 on an action shows the ended page', async () => {
  const t = await open('split-costs');
  t.box.s = { ...t.box.s, ended: true };
  await t.click('[data-tab="settle"]');
  await t.click('[data-mark="m2-m1"]');
  await t.click('[data-yes]');
  assert.equal(t.screen(), 'ended');
  t.app.stop();
});

test('a zloty trip shows złoty everywhere, never a euro sign', async () => {
  const t = await open('split-zloty');
  assert.doesNotMatch(t.text(), /€/);
  assert.match(t.$('[data-net]').textContent, /^150\.62 zł$/);
  await t.click('[data-add]');
  assert.match(t.text(), /złoty/);
  t.app.stop();
});

test('source: no innerHTML, no style attributes, no hex colours, no emoji in the split chunk', () => {
  const dir = new URL('../guest/src/split/', import.meta.url);
  for (const f of readdirSync(dir)) {
    const src = readFileSync(new URL(f, dir), 'utf8');
    assert.doesNotMatch(src, /innerHTML|outerHTML|insertAdjacentHTML|dangerouslySetInnerHTML/, f);
    if (f.endsWith('.ts')) assert.doesNotMatch(src, /setAttribute\(\s*'style'|\bstyle:\s*['`{]/, f);
    if (f.endsWith('.css') || f === 'app.ts' || f === 'look.ts') assert.doesNotMatch(src, /#[0-9a-fA-F]{3,8}\b/, f);
    assert.doesNotMatch(src, /\p{Extended_Pictographic}/u, f);
  }
});
