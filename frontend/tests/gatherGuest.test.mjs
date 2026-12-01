// pa10b gather guest page (autonomy/pocket-apps/pa10b/guest-brief.md): the view mapping from Lin's gather API
// (names-so-far, guest-impl.md), the screen for each face and phase, and the G1-G11 flows against the fake gather box
// (guest/fake/gather.mjs). The browser half (G1-G11 in Chrome under pa1's CSP, 390 px shots) is guest/e2e/csp.mjs.
import { withLocale } from './pinLocale.mjs'; // en-US default, whatever the machine's locale
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';
import { GatherBox, gatherScenarios, gatherEnvelope } from '../guest/fake/gather.mjs';

const dom = new JSDOM('<!doctype html><html><body><div id="app"></div></body></html>', { url: 'http://localhost/p/gather-rsvp', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'HTMLButtonElement', 'HTMLTextAreaElement', 'Element', 'Node', 'Event', 'MouseEvent', 'SVGElement']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}

const m = await loadBundled(`
  export { gatherFrom, screenOf, whoSees, nth, move, FOOD_LABELS } from './guest/src/gather/view';
  export { GatherApp, avatarFor, eachPrice, letGoLines } from './guest/src/gather/app';
  export { Ballots, newToken } from './guest/src/gather/ballot';
`);
const settle = () => new Promise((r) => setTimeout(r, 0));
const flush = async () => {
  for (let i = 0; i < 8; i++) await settle();
};

const MIA = { id: 'p1', name: 'Mia', avatar: 'visor', notices: [] };
/** A v1 state for the mapping tests. */
const env1 = (view, { me = MIA, kit = 'gather', ended = false } = {}) => {
  const e = gatherEnvelope({ code: 't', version: 3, me: me ?? undefined, view, ended });
  e.pocket.kit = kit;
  return e;
};
const S = gatherScenarios;
const viewOf = (name) => (S[name].state ?? S[name].join).view;
const map = (view, o) => m.gatherFrom(env1(view, o))?.view;

// ---------- view mapping ----------

test('view: only a gather pocket with a known face and phase maps; junk is dropped', () => {
  const v = viewOf('gather-rsvp-in');
  assert.equal(m.gatherFrom(env1(v, { kit: 'santa' })), undefined);
  assert.equal(m.gatherFrom(env1({ ...v, face: 'party' })), undefined);
  assert.equal(m.gatherFrom(env1({ ...v, phase: 'later' })), undefined);
  assert.equal(m.gatherFrom(null), undefined);
  const x = map({ ...v, joined: -1, price: '  ', food_choices: ['vegan', 'pizza', 3], people: [v.people[0], { id: 'x' }, 7, { ...v.people[1], answer: 'perhaps' }] });
  assert.equal(x.facts.joined, undefined);
  assert.equal(x.facts.price, undefined);
  assert.deepEqual(x.facts.food_choices, ['vegan']);
  assert.deepEqual(x.people.map((p) => p.name), ['Sam']);
  assert.equal(m.gatherFrom(env1(v)).version, 3);
  assert.equal(x.keep_days, 7);
});

test('view: fields the host did not choose stay absent, whatever the box sends', () => {
  const v = viewOf('gather-rsvp-in');
  const x = map({ ...v, fields: ['name', 'answer'] });
  assert.deepEqual(x.facts.food_choices, []);
  assert.equal(x.facts.max_plus_ones, 0);
  assert.equal(x.mine.plus_ones, undefined);
  assert.deepEqual(x.mine.food, []);
  assert.equal(x.mine.answer, 'yes');
});

test('view: names only with show_names === true (RSVP people, slot people and waiting people)', () => {
  assert.equal(map({ ...viewOf('gather-rsvp-in'), show_names: 'yes' }).people, null);
  const s = map({ ...viewOf('gather-waiting'), show_names: false });
  assert.ok(s.facts.slots.every((x) => x.people === null && x.waiting_people === null));
  assert.ok(map(viewOf('gather-waiting')).facts.slots[2].waiting_people.length === 2);
});

test('view: paid only on an RSVP with a paid.at; live only seated and open', () => {
  assert.deepEqual(map(viewOf('gather-rsvp-in')).mine.paid, { at: '2026-12-04T09:00:00Z' });
  assert.equal(map({ ...viewOf('gather-rsvp-in'), me: { ...viewOf('gather-rsvp-in').me, paid: { at: 5 } } }).mine.paid, undefined);
  assert.equal(map({ ...viewOf('gather-rsvp-in'), me: { ...viewOf('gather-rsvp-in').me, paid: true } }).mine.paid, undefined);
  assert.equal(map(viewOf('gather-voted')).live.length, 4);
  assert.equal(map(viewOf('gather-voted'), { me: null }).live, null);
  assert.equal(map({ ...viewOf('gather-voted'), phase: 'closed' }).live, null);
});

test('view: waiting position, moved-up and ranked order are read, unknown slots and options dropped', () => {
  const w = map(viewOf('gather-waiting'));
  assert.deepEqual(w.mine.waiting, { slot: 2, position: 1 });
  assert.equal(map({ ...viewOf('gather-waiting'), me: { waiting: { slot: 9, position: 1 } } }).mine.waiting, undefined);
  assert.equal(map({ ...viewOf('gather-waiting'), me: { waiting: { slot: 2, position: 0 } } }).mine.waiting, undefined);
  const mv = map(viewOf('gather-moved'));
  assert.deepEqual(mv.mine.moved_up, { slot: 2, at: '2026-12-05T12:00:00Z', new: true });
  const v = map({ ...viewOf('gather-voted'), me: { voted: true, ballot: [2, 99, 'x', 0] } });
  assert.deepEqual(v.mine.ballot, [2, 0]);
  const r = map(viewOf('gather-result')).result;
  assert.equal(r.outcome, 'winner');
  assert.equal(r.rounds.length, 3);
  assert.deepEqual(r.rounds[0].dropped, [{ option: 3, name: 'Pizza Nonna' }]);
  assert.equal(map({ ...viewOf('gather-result'), result: { outcome: 'winner', winner: null } }).result, null, 'a winner with no winner is junk');
});

test('view: each face and phase gives its screen', () => {
  const at = (name, o = {}, opts) => m.screenOf(map((S[name].state ?? S[name].join ?? S[name]).view ?? S[name].info, opts), o);
  assert.equal(m.screenOf(map(S['gather-rsvp'].info, { me: null })), 'join');
  assert.equal(m.screenOf(map(S['gather-rsvp'].info, { me: null }), { rejoin: true }), 'rejoin');
  assert.equal(at('gather-rsvp'), 'join', 'seated with no answer yet');
  assert.equal(at('gather-rsvp-in'), 'in');
  assert.equal(at('gather-rsvp-in', { edit: true }), 'join');
  assert.equal(at('gather-signup'), 'join');
  assert.equal(at('gather-signup-in'), 'in');
  assert.equal(at('gather-waiting'), 'waiting');
  assert.equal(at('gather-moved'), 'moved');
  assert.equal(at('gather-vote'), 'join');
  assert.equal(at('gather-voted'), 'voted');
  assert.equal(at('gather-result'), 'result');
  assert.equal(at('gather-tie'), 'result');
  assert.equal(m.screenOf(map(S['gather-closed'].info, { me: null })), 'closed');
});

test('view: whoSees follows the fields and show_names; nth and move', () => {
  const said = (f) => m.whoSees(f).map(([a, b]) => a + b).join(' ');
  assert.match(said(map(viewOf('gather-rsvp-in')).facts), /Dana/);
  assert.equal(m.nth(1), '1st');
  assert.equal(m.nth(2), '2nd');
  assert.equal(m.nth(3), '3rd');
  assert.equal(m.nth(11), '11th');
  assert.equal(m.nth(22), '22nd');
  assert.deepEqual(m.move([0, 1, 2], 1, 'up'), [1, 0, 2]);
  assert.deepEqual(m.move([0, 1, 2], 1, 'down'), [0, 2, 1]);
  assert.deepEqual(m.move([0, 1, 2], 2, 'down'), [0, 1], 'moving the last down leaves it out');
  const o = [0, 1, 2];
  assert.equal(m.move(o, 0, 'up'), o, 'top edge: unchanged');
});

// ---------- the app against the fake gather box ----------

/** A phone's localStorage. */
const phoneStore = () => {
  const m = new Map();
  return { m, getItem: (k) => (m.has(k) ? m.get(k) : null), setItem: (k, v) => void m.set(k, String(v)) };
};
const TOKEN = /^[0-9a-f]{32}$/;
/** The action bodies with the token checked and taken out (it is random per phone). */
const sentVotes = (t) =>
  t.acts().map((b) => {
    const { token, ...rest } = b.body;
    assert.match(token, TOKEN, 'every vote carries this phone token');
    return { name: b.name, body: rest };
  });

function harness(name, { store } = {}) {
  const calls = [];
  let now = Date.parse('2026-12-02T12:00:00Z');
  let timers = [];
  let nextId = 1;
  const box = new GatherBox(name, { code: 't' });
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
    store,
  };
  const root = document.getElementById('app');
  root.replaceChildren();
  document.querySelectorAll('.toast').forEach((t) => t.remove());
  const app = new m.GatherApp(root, env, 't');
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
  return { app, root, box, calls, advance, $, screen: () => $('[data-screen]')?.getAttribute('data-screen'), text: () => root.textContent.replace(/\s+/g, ' '), actions: () => calls.filter((c) => c.path === 'action').map((c) => c.body.name), acts: () => calls.filter((c) => c.path === 'action').map((c) => c.body) };
}
async function open(name, o) {
  const t = harness(name, o);
  await t.app.start(null);
  await flush();
  return t;
}
const click = async (el) => {
  assert.ok(el, 'element to click');
  el.dispatchEvent(new dom.window.MouseEvent('click', { bubbles: true }));
  await flush();
};
const type = async (el, v) => {
  assert.ok(el, 'element to type in');
  el.value = v;
  el.dispatchEvent(new dom.window.Event('input', { bubbles: true }));
  await flush();
};
const pick = async (el) => {
  assert.ok(el, 'input to pick');
  el.checked = !el.checked || el.type === 'radio';
  el.dispatchEvent(new dom.window.Event('change', { bubbles: true }));
  await flush();
};
const submit = async (form) => {
  form.dispatchEvent(new dom.window.Event('submit', { bubbles: true, cancelable: true }));
  await flush();
};
const holo = (t) => t.root.querySelectorAll('.kw-sticker-holo, [data-sticker="holo"]').length;

test('G1 RSVP join: keep line first, facts, plus-ones and food only for Yes, sends only chosen fields, then G2', async () => {
  const t = await open('gather-rsvp');
  assert.equal(t.screen(), 'join');
  const form = t.$('form');
  assert.ok(form.firstElementChild.matches('[data-keep]'), 'keep line first under the bar');
  assert.match(t.text(), /Kept on Dana's computer until .*Dec 19.* \(7 days after the event\), then deleted\./);
  assert.match(t.text(), /Club winter dinner/);
  assert.match(t.text(), /14 answered/);
  assert.match(t.text(), /Each\s*€15/);
  assert.ok(t.$('[data-whosees]'));
  assert.equal(t.$('[data-send]').disabled, true);
  assert.equal(t.$('.stepper'), null, 'no plus-ones before Yes');
  await type(t.$('#g-name'), 'Ana');
  await type(t.$('#g-pin'), '1234');
  assert.equal(t.$('[data-send]').disabled, true, 'nothing picked yet');
  await pick(t.$('input[name="answer"][value="yes"]'));
  assert.equal(t.$('[data-send]').disabled, false);
  assert.ok(t.$('.opt.on input[value="yes"]'));
  assert.equal(t.$('[data-k="plus-less"]').getAttribute('aria-label'), 'One fewer');
  assert.equal(t.$('[data-k="plus-less"]').getAttribute('aria-disabled'), 'true');
  await click(t.$('[data-k="plus-more"]'));
  assert.match(t.$('[data-plus]').textContent, /^1plus-one$/);
  assert.equal(t.$('[data-plus]').getAttribute('aria-live'), 'polite');
  await pick(t.$('[data-k="food-vegetarian"]'));
  assert.ok(t.$('.tchips label.on [data-k="food-vegetarian"]'));
  await submit(t.$('form'));
  assert.equal(t.screen(), 'in');
  const join = t.calls.find((c) => c.path === 'join');
  assert.deepEqual(Object.keys(join.body).sort(), ['avatar', 'name', 'pin']);
  assert.deepEqual(t.acts(), [{ name: 'answer', body: { answer: 'yes', names: true, plus_ones: 1, food: ['vegetarian'] } }]);
  assert.match(t.text(), /You're in, Ana!/);
  assert.match(t.$('[data-summary]').textContent, /Yes · \+1 · vegetarian/);
  assert.equal(t.$('[data-paid]'), null, 'never paid until the host ticks it');
  t.app.stop();
});

test('G1 a No sends no plus-ones or food', async () => {
  const t = await open('gather-rsvp');
  await type(t.$('#g-name'), 'Ana');
  await type(t.$('#g-pin'), '1234');
  await pick(t.$('input[name="answer"][value="yes"]'));
  await click(t.$('[data-k="plus-more"]'));
  await pick(t.$('input[name="answer"][value="no"]'));
  assert.equal(t.$('.stepper'), null);
  await submit(t.$('form'));
  assert.deepEqual(t.acts(), [{ name: 'answer', body: { answer: 'no', names: true } }]);
  assert.match(t.text(), /Thanks, Ana/);
  t.app.stop();
});

test('G2 in: summary, paid line only for them, who is coming, change my answer starts from what was sent', async () => {
  const t = await open('gather-rsvp-in');
  assert.equal(t.screen(), 'in');
  assert.match(t.text(), /You're in, Mia!/);
  assert.match(t.$('[data-paid]').textContent, /Dana marked you as paid · Dec 4 · only you see this/);
  assert.equal(t.$('#lbl-who small').textContent, '12, incl. 3 plus-ones', 'the heading already says coming');
  assert.equal(t.root.querySelectorAll('.who-grid li:not([data-who-more])').length, 4);
  assert.equal(t.$('[data-who-more] .empty').textContent, '+5', 'the fake counts 9 yes and names 4');
  assert.match(t.text(), /Maybe: Ana/);
  assert.equal(holo(t), 0);
  await click(t.$('[data-change]'));
  assert.equal(t.screen(), 'join');
  assert.ok(t.$('input[name="answer"][value="yes"]').checked);
  assert.match(t.$('[data-plus]').textContent, /^1/);
  assert.equal(t.$('#g-pin'), null, 'seated: no PIN again');
  await click(t.$('[data-cancel]'));
  assert.equal(t.screen(), 'in');
  t.app.stop();
});

test('G2 without names: counts only', async () => {
  const t = await open('gather-rsvp-counts');
  assert.equal(t.$('.who-grid'), null);
  assert.match(t.text(), /Yes\s*9.*Maybe\s*3.*No\s*2/);
  assert.match(t.text(), /Got it, Mia/);
  t.app.stop();
});

// Rigel F1 on #1326: names on, but the people who said yes are still unnamed. The yes count is the server's.
for (const [yes, people, want, more] of [
  [2, 0, '2 people said yes. Their names are hidden.', null],
  [1, 0, '1 person said yes. Their name is hidden.', null],
  [3, 2, null, '+1'],
  [5, 2, null, '+3'],
  [1200, 2, null, '+1,198'],
  [2, 2, null, null],
  [0, 0, null, null],
]) {
  test(`G2 names on: ${yes} said yes, ${people} named`, async () => {
    const t = harness('gather-rsvp-in');
    const v = t.box.seat.view;
    const named = v.people.filter((p) => p.answer === 'yes').slice(0, people);
    assert.equal(named.length, people, 'the fake has enough named people');
    v.people = [...named, ...v.people.filter((p) => p.answer !== 'yes')];
    v.counts = { ...v.counts, yes, coming: yes };
    await t.app.start(null);
    await flush();
    assert.equal(t.screen(), 'in');
    const nobody = /Nobody has said yes yet\./.test(t.text());
    assert.equal(nobody, yes === 0, 'the old line only when nobody said yes');
    const line = t.$('[data-who-hidden]');
    assert.equal(line?.textContent ?? null, want);
    const tile = t.$('[data-who-more]');
    assert.equal(tile ? tile.querySelector('.empty').textContent : null, more);
    if (more) {
      assert.equal(tile.parentElement, t.$('.who-grid'), 'the +N tile ends the grid');
      const n = more.slice(1);
      assert.equal(tile.querySelector('.vh').textContent, n === '1' ? '1 more person said yes. Their name is hidden.' : `${n} more people said yes. Their names are hidden.`);
    }
    t.app.stop();
  });
}

// m8 (signup-coming-count): `coming` already counts plus-ones, so name plus-ones only when there are some.
// Names on, the heading "Who's coming" already says the verb, so the count drops it (Mira, copy-check.md 1).
for (const [names, name, small] of [
  [true, 'gather-rsvp-in', '#lbl-who small'],
  [false, 'gather-rsvp-counts', '.lbl small'],
]) {
  for (const [yes, coming, want] of [
    [1, 1, '1 coming'],
    [9, 10, '10 coming, incl. 1 plus-one'],
    [9, 11, '11 coming, incl. 2 plus-ones'],
    [0, 0, '0 coming'],
    [3, 2, '2 coming'], // odd counts: never "incl. -1"
    [1200, 1203, '1,203 coming, incl. 3 plus-ones'],
  ]) {
    const line = names ? want.replace(' coming', '') : want;
    test(`G2 names ${names ? 'on' : 'off'}: ${yes} yes, ${coming} coming says "${line}"`, async () => {
      const t = harness(name);
      t.box.seat.view.counts = { ...t.box.seat.view.counts, yes, coming };
      await t.app.start(null);
      await flush();
      assert.equal(t.screen(), 'in');
      assert.equal(t.$(small).textContent, line);
      assert.doesNotMatch(t.text(), /with plus-ones/);
      t.app.stop();
    });
  }
}
test('G3 sign-up: slot cards, full one is dashed with the waiting line, button says waiting list', async () => {
  const t = await open('gather-signup');
  assert.equal(t.screen(), 'join');
  const cards = t.root.querySelectorAll('.gslot');
  assert.equal(cards.length, 4);
  assert.ok(cards[2].classList.contains('full'));
  assert.match(cards[2].textContent, /Full: you'd be 1st in line/);
  assert.match(cards[3].textContent, /Nobody yet/);
  assert.match(cards[0].textContent, /2 of 4/);
  assert.doesNotMatch(t.text(), /spots? left/i, 'no computed spots left');
  await type(t.$('#g-name'), 'Ana');
  await type(t.$('#g-pin'), '1234');
  await pick(t.$('input[name="slot"][value="2"]'));
  assert.equal(t.$('[data-send]').textContent, 'Join the waiting list');
  await pick(t.$('input[name="slot"][value="3"]'));
  assert.equal(t.$('[data-send]').textContent, 'Sign me up');
  await type(t.$('#g-note'), 'lemonade');
  await submit(t.$('form'));
  assert.deepEqual(t.acts(), [{ name: 'take', body: { slot: 3, names: true, note: 'lemonade' } }]);
  assert.equal(t.screen(), 'in');
  assert.match(t.text(), /You're in: Drinks/);
  t.app.stop();
});

test('sign-up in: let the spot go asks twice', async () => {
  const t = await open('gather-signup-in');
  assert.equal(t.screen(), 'in');
  await click(t.$('[data-let-go]'));
  assert.equal(t.actions().length, 0);
  assert.equal(document.activeElement, t.$('[data-let-go-yes]'));
  await click(t.$('[data-keep-it]'));
  assert.equal(t.actions().length, 0);
  await click(t.$('[data-let-go]'));
  await click(t.$('[data-let-go-yes]'));
  assert.deepEqual(t.actions(), ['let_go']);
  assert.equal(t.screen(), 'let-go', 'what happened, not the empty form');
  t.app.stop();
});

async function openWith(name, tweak) {
  const t = harness(name);
  tweak(t.box);
  await t.app.start(null);
  await flush();
  return t;
}
const letGo = async (t) => {
  await click(t.$('[data-let-go]'));
  await click(t.$('[data-let-go-yes]'));
};

test('let go with someone waiting (names on): the done panel names who moved up, one button, no dead form', async () => {
  const t = await open('gather-moved');
  assert.equal(t.screen(), 'moved');
  await letGo(t);
  assert.deepEqual(t.actions(), ['seen', 'let_go']);
  assert.equal(t.screen(), 'let-go');
  assert.equal(t.$('[data-let-go-done] h2').textContent, 'You let your Desserts spot go.');
  assert.equal(document.activeElement, t.$('[data-let-go-done] h2'), 'focus on what happened');
  assert.equal(t.$('[data-let-go-done] [role="status"]').textContent, 'Tom moved up.');
  assert.equal(t.root.querySelectorAll('[data-let-go-done] button').length, 1);
  assert.equal(t.$('[data-again]').textContent, 'Sign up for something else');
  assert.equal(t.$('form'), null, 'no form');
  assert.doesNotMatch(t.text(), /Keep my answer as it was/);
  assert.equal(t.$('[data-bar]').textContent, 'Mia');
  // The box pushes the same view again: still the done panel.
  t.app.show(t.app.view);
  assert.equal(t.screen(), 'let-go');
  await click(t.$('[data-again]'));
  assert.equal(t.screen(), 'join');
  assert.equal(t.$('#g-note').value, '', 'typed note cleared');
  assert.equal(t.root.querySelector('input[name="slot"]:checked'), null, 'no slot picked');
  assert.equal(t.$('[data-cancel]'), null, 'no Keep my answer without a slot or place');
  assert.equal(t.$('[data-to-rejoin]'), null, 'and no "joined before": they have a seat');
  assert.equal(document.activeElement, t.$('input[name="slot"]'));
  await pick(t.$('input[name="slot"][value="3"]'));
  await submit(t.$('form'));
  assert.equal(t.screen(), 'in');
  assert.match(t.text(), /You're in: Drinks/);
  t.app.stop();
});

test('let go with someone waiting (names off): the first person waiting has it now', async () => {
  const t = await openWith('gather-moved', (b) => (b.seat.view.show_names = false));
  await letGo(t);
  assert.equal(t.screen(), 'let-go');
  assert.equal(t.$('[data-let-go-done] h2').textContent, 'You let your Desserts spot go.');
  assert.equal(t.$('[data-let-go-done] [role="status"]').textContent, 'The first person waiting has it now.');
  assert.doesNotMatch(t.text(), /Tom/);
  t.app.stop();
});

test('let go with nobody waiting: Nobody was waiting.', async () => {
  const t = await open('gather-signup-in');
  await letGo(t);
  assert.equal(t.screen(), 'let-go');
  assert.equal(t.$('[data-let-go-done] h2').textContent, 'You let your Drinks spot go.');
  assert.equal(t.$('[data-let-go-done] [role="status"]').textContent, 'Nobody was waiting.');
  t.app.stop();
});

test('leave a waiting list: the done line, one button; a refused let-go keeps the old screen', async () => {
  const t = await open('gather-waiting');
  await letGo(t);
  assert.deepEqual(t.actions(), ['leave']);
  assert.equal(t.screen(), 'let-go');
  assert.equal(t.$('[data-let-go-done] h2').textContent, 'You left the waiting list for Desserts.');
  assert.equal(t.$('[data-let-go-done] [role="status"]'), null);
  assert.equal(t.root.querySelectorAll('[data-let-go-done] button').length, 1);
  t.app.stop();
  const r = await openWith('gather-signup-in', (b) => {
    const real = b.handle.bind(b);
    b.handle = (path, body, o) => (path === 'action' && body?.name === 'let_go' ? { status: 409, body: { error: 'not_now', message: 'Not now.' } } : real(path, body, o));
  });
  await letGo(r);
  assert.notEqual(r.screen(), 'let-go');
  r.app.stop();
});

test('letGoLines: a new name in the slot moved up; no count is made up', () => {
  const before = map(viewOf('gather-moved'));
  const after = structuredClone(before);
  const s = after.facts.slots.find((x) => x.slot === 2);
  s.people = s.people.filter((p) => p.id !== before.seat.id).concat([{ id: 'p9', name: 'Tom', avatar: 'visor' }]);
  assert.deepEqual(m.letGoLines(before, after), { title: 'You let your Desserts spot go.', line: 'Tom moved up.' });
  assert.deepEqual(m.letGoLines(before, undefined), { title: 'You let your Desserts spot go.', line: 'The first person waiting has it now.' });
});

test('m2 and m7: the price tile has no doubled "each"; slot names come before Full and the waiting count', async () => {
  assert.equal(m.eachPrice('EUR 15 each'), 'EUR 15');
  assert.equal(m.eachPrice('€15 Each.'), '€15');
  assert.equal(m.eachPrice('€15, each'), '€15');
  assert.equal(m.eachPrice('€15'), '€15');
  assert.equal(m.eachPrice('each'), 'each', 'never empty');
  assert.equal(m.eachPrice('€10 at the beach'), '€10 at the beach');
  const r = await openWith('gather-rsvp', (b) => (b.s = { ...b.s, info: { ...b.s.info, price: 'EUR 15 each' } }));
  const tiles = [...r.root.querySelectorAll('.fact')].map((x) => x.textContent);
  assert.ok(tiles.includes('EachEUR 15'), tiles.join(' | '));
  assert.doesNotMatch(tiles.join(' '), /15 each/i);
  r.app.stop();
  const s = await openWith('gather-signup', (b) => {
    const slots = b.s.info.slots.map((x) => (x.slot === 2 ? { ...x, waiting: 1, waiting_people: [{ id: 'p7', name: 'Mae', avatar: 'visor' }] } : x));
    b.s = { ...b.s, info: { ...b.s.info, slots } };
  });
  const line = s.root.querySelectorAll('.gslot')[2].textContent;
  assert.match(line, /Leo, Ana · Full · 1 waiting/);
  assert.doesNotMatch(line, /waiting · Leo/);
  s.app.stop();
});

test('G4 waiting: the server position, the list, leave sends leave', async () => {
  const t = await open('gather-waiting');
  assert.equal(t.screen(), 'waiting');
  assert.equal(t.$('[data-position]').textContent, '1st');
  assert.match(t.text(), /You're on the Desserts waiting list/);
  assert.match(t.text(), /in line · Desserts is 2 of 2/);
  assert.match(t.$('.gi.me').textContent, /you · waiting 1st/);
  assert.match(t.text(), /Mains, Salads and Drinks still have room\./);
  await click(t.$('[data-let-go]'));
  await click(t.$('[data-let-go-yes]'));
  assert.deepEqual(t.actions(), ['leave']);
  t.app.stop();
});

test('G5 moved up: ink New, never holo, seen sent once', async () => {
  const t = await open('gather-moved');
  assert.equal(t.screen(), 'moved');
  assert.ok(t.$('[data-sticker="ink"]'));
  assert.equal(holo(t), 0);
  assert.match(t.text(), /You're in: Desserts/);
  assert.match(t.text(), /You moved up from the waiting list/);
  assert.match(t.text(), /Let the spot go, and Tom moves up\./);
  assert.deepEqual(t.actions(), ['seen']);
  assert.equal(t.box.seat.view.me.moved_up.new, false);
  t.app.paint(true);
  assert.ok(t.$('[data-sticker="ink"]'), 'still New on this page load');
  t.app.stop();
});

test('G6 one pick: radio rows, sends one', async () => {
  const t = await open('gather-vote');
  assert.equal(t.screen(), 'join');
  assert.equal(t.root.querySelectorAll('input[name="pick"]').length, 4);
  await type(t.$('#g-name'), 'Ana');
  await type(t.$('#g-pin'), '1234');
  await pick(t.$('input[name="pick"][value="1"]'));
  assert.ok(t.$('.ans.pick .radio'));
  await submit(t.$('form'));
  assert.deepEqual(sentVotes(t), [{ name: 'vote', body: { ranking: [1] } }]);
  assert.equal(t.screen(), 'voted');
  // The box shows no order back (secret-ballot-open-phase): "your pick" is this phone's copy
  assert.equal(t.box.seat.view.me.ballot, null);
  assert.equal(t.$('[data-ballot]').textContent, 'Casa Verde');
  assert.ok(t.$('[data-change]'));
  t.app.stop();
});

test('G7 ranked: add, move with focus staying on the row, leave the last out', async () => {
  const t = await open('gather-ranked');
  assert.equal(t.root.querySelectorAll('.rk.un').length, 4);
  assert.match(t.$('[data-k="add-0"]').textContent, /Tap to rank it 1st/);
  await click(t.$('[data-k="add-0"]'));
  await click(t.$('[data-k="add-1"]'));
  await click(t.$('[data-k="add-2"]'));
  assert.match(t.$('[data-k="add-3"]').textContent, /Tap to rank it 4th, or leave it out/);
  const order = () => [...t.root.querySelectorAll('.ranks .rk[data-opt]')].map((r) => Number(r.dataset.opt));
  assert.deepEqual(order(), [0, 1, 2]);
  const up0 = t.$('[data-k="up-0"]');
  assert.equal(up0.getAttribute('aria-disabled'), 'true');
  assert.equal(up0.getAttribute('aria-label'), 'Move The Old Mill up');
  assert.equal(t.$('[data-k="down-2"]').getAttribute('aria-label'), 'Leave Sushi Bar Ko out');
  // Move Casa Verde up: focus stays on its up button, on its new row.
  t.$('[data-k="up-1"]').focus();
  await click(t.$('[data-k="up-1"]'));
  assert.deepEqual(order(), [1, 0, 2]);
  assert.equal(document.activeElement, t.$('[data-k="up-1"]'));
  assert.ok(document.activeElement.closest('.rk').classList.contains('slide-up'));
  // At the top the up button does nothing and keeps focus.
  await click(t.$('[data-k="up-1"]'));
  assert.deepEqual(order(), [1, 0, 2]);
  assert.equal(document.activeElement, t.$('[data-k="up-1"]'));
  // The last one down leaves it out; focus goes to its add row.
  await click(t.$('[data-k="down-2"]'));
  assert.deepEqual(order(), [1, 0]);
  assert.equal(document.activeElement, t.$('[data-k="add-2"]'));
  await type(t.$('#g-name'), 'Ana');
  await type(t.$('#g-pin'), '1234');
  await submit(t.$('form'));
  assert.deepEqual(sentVotes(t), [{ name: 'vote', body: { ranking: [1, 0] } }]);
  assert.equal(t.screen(), 'voted');
  t.app.stop();
});

// ---------- secret-ballot-open-phase: the order lives on the phone that voted ----------

test('ballot token: same seat keeps its token, a new seat or pocket gets a new one; 32 lowercase hex', () => {
  const store = phoneStore();
  let n = 0;
  const random = (b) => b.fill(++n);
  const a = new m.Ballots(store, 'XK4P', random);
  const t1 = a.token('p1');
  assert.match(t1, TOKEN);
  assert.equal(t1, '01'.repeat(16));
  assert.equal(a.token('p1'), t1, 'same seat, same token');
  assert.equal(new m.Ballots(store, 'XK4P', random).token('p1'), t1, 'after a reload too');
  const t2 = a.token('p2');
  assert.notEqual(t2, t1, 'a new seat, a new token');
  assert.notEqual(new m.Ballots(store, 'OTHER', random).token('p1'), t1, 'another pocket, another token');
  assert.match(m.newToken((b) => b.fill(255)), /^f{32}$/);
  // The order is kept per round: "vote again" makes the round-0 order old
  a.sent('p1', 0, [2, 0]);
  assert.deepEqual(a.mine('p1', 0), [2, 0]);
  assert.equal(a.mine('p1', 1), undefined);
  assert.equal(a.token('p1'), t1, 'sending keeps the token');
  assert.deepEqual(JSON.parse(store.m.get('kp-ballot:XK4P:p1')), { token: t1, revotes: 0, ranking: [2, 0] });
  // A broken copy is ignored; no store (private mode) still works for this page load
  store.setItem('kp-ballot:XK4P:p3', '{"token":"NOT-HEX","ranking":[1]}');
  assert.equal(a.mine('p3', 0), undefined);
  assert.match(a.token('p3'), TOKEN);
  const throwing = { getItem: () => { throw new Error('denied'); }, setItem: () => { throw new Error('denied'); } };
  const p = new m.Ballots(throwing, 'XK4P', random);
  const tp = p.token('p1');
  p.sent('p1', 0, [1]);
  assert.equal(p.token('p1'), tp);
  assert.deepEqual(p.mine('p1', 0), [1]);
});

test('done page on the phone that voted: its own order and Change my vote, from the copy, after a reload too', async () => {
  const store = phoneStore();
  const t = await open('gather-ranked', { store });
  for (const o of [2, 0]) await click(t.$(`[data-k="add-${o}"]`));
  await type(t.$('#g-name'), 'Ana');
  await type(t.$('#g-pin'), '1234');
  await submit(t.$('form'));
  assert.equal(t.screen(), 'voted');
  assert.equal(t.$('[data-ballot]').textContent, '1 Sushi Bar Ko · 2 The Old Mill');
  assert.equal(t.$('[data-secret]'), null);
  const token = t.acts()[0].body.token;
  assert.equal(JSON.parse(store.m.get('kp-ballot:t:p8')).token, token);
  // Change my vote starts from this phone's order and sends the same token
  await click(t.$('[data-change]'));
  assert.deepEqual([...t.root.querySelectorAll('.ranks .rk[data-opt]')].map((r) => Number(r.dataset.opt)), [2, 0]);
  await click(t.$('[data-k="add-1"]'));
  await submit(t.$('form'));
  assert.deepEqual(t.acts().map((b) => b.body), [{ ranking: [2, 0], token }, { ranking: [2, 0, 1], token }]);
  assert.equal(t.$('[data-ballot]').textContent, '1 Sushi Bar Ko · 2 The Old Mill · 3 Casa Verde');
  t.app.stop();
  // The same phone opens the page again: the box shows nothing back, the copy does
  const again = harness('gather-ranked', { store });
  again.box.seat = t.box.seat;
  again.box.token = t.box.token;
  await again.app.start(null);
  await flush();
  assert.equal(again.screen(), 'voted');
  assert.equal(again.$('[data-ballot]').textContent, '1 Sushi Bar Ko · 2 The Old Mill · 3 Casa Verde');
  again.app.stop();
});

test('done page on another phone: secret, no order, no Change my vote', async () => {
  const t = await open('gather-voted-secret', { store: phoneStore() });
  assert.equal(t.screen(), 'voted');
  assert.equal(t.$('[data-secret]').textContent, "It's secret, so only the phone you voted on can show or change it.");
  assert.equal(t.$('[data-ballot]'), null);
  assert.equal(t.$('[data-change]'), null);
  t.app.stop();
});

test('a vote this page sends after the guest voted on another phone: the box refusal shows as is, by Send', async () => {
  const t = await open('gather-vote-elsewhere', { store: phoneStore() });
  await click(t.$('[data-k="add-1"]'));
  await type(t.$('#g-name'), 'Mia');
  await type(t.$('#g-pin'), '1234');
  await submit(t.$('form'));
  assert.equal(t.screen(), 'join', 'the form stays, with what was picked');
  assert.equal(t.$('[data-problem]').textContent.trim(), 'You already voted on another phone. Your vote is secret, so only that phone can change it.');
  // Right by Send, where every refusal on this page goes (the RSVP and sign-up forms share the spot)
  assert.equal(t.$('[data-problem]').nextElementSibling, t.$('button[data-send]'));
  t.app.stop();
});

test('an older (salted) vote still shows the order the box sends back, and a stale round on the phone is ignored', async () => {
  const t = await open('gather-voted', { store: phoneStore() });
  assert.match(t.$('[data-ballot]').textContent, /1 The Old Mill · 2 Casa Verde · 3 Sushi Bar Ko/);
  t.app.stop();
  const store = phoneStore();
  store.setItem('kp-ballot:t:p1', JSON.stringify({ token: 'b'.repeat(32), revotes: 0, ranking: [3] }));
  const v = harness('gather-voted-secret', { store });
  v.box.seat.view.ballot.revotes = 1;
  await v.app.start(null);
  await flush();
  assert.equal(v.$('[data-ballot]'), null, 'an order from before "vote again" is not this round');
  assert.ok(v.$('[data-secret]'));
  v.app.stop();
});

test('G8 voted: own order, live bars from the server counts as width classes, no holo', async () => {
  const t = await open('gather-voted');
  assert.equal(t.screen(), 'voted');
  assert.match(t.$('[data-ballot]').textContent, /1 The Old Mill · 2 Casa Verde · 3 Sushi Bar Ko/);
  const bars = t.root.querySelectorAll('.vb');
  assert.equal(bars.length, 4);
  assert.ok(bars[0].classList.contains('lead'));
  assert.equal(bars[0].querySelector('.tr').getAttribute('aria-label'), 'The Old Mill: 5 of 11');
  assert.ok(bars[0].querySelector('.tr i').classList.contains('w9'));
  assert.ok(bars[3].querySelector('.tr i').classList.contains('w0'));
  assert.equal(t.root.querySelectorAll('[style]').length, 0, 'no style attributes (CSP)');
  assert.equal(holo(t), 0);
  assert.ok(t.$('[data-change]'));
  t.app.stop();
});

test('G9 result: the winner earns the one holo; rounds read from the server', async () => {
  const t = await open('gather-result');
  assert.equal(t.screen(), 'result');
  assert.equal(holo(t), 1);
  assert.match(t.$('.matchcard').textContent, /The vote picked.*The Old Mill.*7 of 11 in the final round.*Picked/);
  assert.match(t.text(), /Round 1: The Old Mill 5 · Casa Verde 4 · Sushi Bar Ko 2 · Pizza Nonna 1\. Pizza Nonna drops out\./);
  assert.match(t.text(), /Round 3: .* 1 ballot had no choice left\./);
  assert.match(t.text(), /Ballots are deleted on .*Dec 19/);
  t.app.stop();
});

test('G9 a tie for last: two or more out in one round say so (vote-ties-and-members, m9)', async () => {
  let t = await open('gather-result-tie2');
  assert.match(t.text(), /Round 1: The Old Mill 5 · Casa Verde 4 · Sushi Bar Ko 1 · Pizza Nonna 1\. Sushi Bar Ko and Pizza Nonna tied for last, so both drop out\./);
  assert.doesNotMatch(t.text(), /Pizza Nonna drop out/);
  t.app.stop();
  t = await open('gather-result-tie3');
  assert.match(t.text(), /Round 1: .*Casa Verde, Sushi Bar Ko and Pizza Nonna tied for last, so all drop out\.\s?Round 2:/);
  t.app.stop();
});

test('G9 tie: plain notice, no holo', async () => {
  const t = await open('gather-tie');
  assert.equal(t.screen(), 'result');
  assert.equal(holo(t), 0);
  assert.match(t.text(), /Tie: Dana picks/);
  assert.match(t.text(), /The Old Mill and Casa Verde are level\./);
  t.app.stop();
});

test('G10 rejoin: a wrong PIN says the server tries left and empties the PIN', async () => {
  const t = await open('gather-wrongpin');
  await click(t.$('[data-to-rejoin]'));
  assert.equal(t.screen(), 'rejoin');
  assert.match(t.text(), /Welcome back/);
  assert.match(t.$('[data-rejoin]').textContent, /Open my answer/);
  await type(t.$('#g-bname'), 'Mia');
  await type(t.$('#g-bpin'), '0000');
  await submit(t.$('form'));
  assert.equal(t.screen(), 'rejoin');
  assert.match(t.$('[data-problem]').textContent, /That name and PIN don't match\./);
  assert.match(t.$('[data-problem]').textContent, /3/);
  t.app.stop();
});

test('G10 rejoin opens the answer', async () => {
  const t = await open('gather-rsvp');
  await click(t.$('[data-to-rejoin]'));
  await type(t.$('#g-bname'), 'Mia');
  await type(t.$('#g-bpin'), '1234');
  await submit(t.$('form'));
  assert.equal(t.screen(), 'in');
  assert.ok(t.$('[data-paid]'));
  t.app.stop();
});

// ---------- rsvp-names-switch (Juno #1324 contract, Mira copy-check.md 4 and 6, Lin S1) ----------

test('names switch: names_notice is read only for a seated guest on an RSVP or sign-up with names on', () => {
  const v = viewOf('gather-rsvp-unnamed');
  assert.equal(map(v).names_notice, true);
  assert.equal(map({ ...v, names_notice: 'true' }).names_notice, false, 'only a real true');
  assert.equal(map({ ...v, show_names: false }).names_notice, false, 'names off: no notice');
  assert.equal(map(v, { me: null }).names_notice, false, 'no seat: no notice');
  assert.equal(map({ ...viewOf('gather-voted'), names_notice: true }).names_notice, false, 'never on a vote');
  assert.equal(map(viewOf('gather-signup-unnamed')).names_notice, true);
  assert.equal(map(viewOf('gather-rsvp-in')).names_notice, false, 'absent key: no notice');
});

test('names switch: while unnamed, the who-sees line reads as names off (RSVP and sign-up)', () => {
  const said = (v, u) => m.whoSees(map(v).facts, u).map(([a, b]) => a + b).join(' ');
  const r = viewOf('gather-rsvp-unnamed');
  assert.match(said(r, false), /Other members see only your name and Yes \/ Maybe \/ No\./);
  assert.match(said(r, true), /Other members see only the totals, never your name\./);
  const s = viewOf('gather-signup-unnamed');
  assert.match(said(s, false), /^Everyone sees your name, your slot and what you bring\.$/);
  assert.equal(said(s, true), 'Dana sees your name, your slot and what you bring. Other members see only how full each slot is.');
  assert.match(said({ ...r, show_names: false }, true), /only the totals/, 'names off stays names off');
});

test('names switch: RSVP notice, Show my name sends {} once, then "Your name shows now." in place', async () => {
  const t = await open('gather-rsvp-unnamed');
  assert.equal(t.screen(), 'in');
  const n = t.$('[data-names-notice]');
  assert.ok(n, 'the notice shows');
  assert.equal(n.querySelector('span').firstChild.textContent, 'Dana now shows names here. Yours stays hidden until you tap Show my name or answer again.');
  assert.equal(n.querySelectorAll('svg').length, 1, 'the eye icon');
  assert.equal(n.closest('[class*="warn"], [class*="bad"], .kw-sticker'), null);
  assert.equal(holo(t), 0, 'information, never holo');
  assert.ok(!/Mia/.test(t.$('.who-grid').textContent), 'not on the list yet');
  const btn = t.$('[data-show-name]');
  assert.equal(btn.tagName, 'BUTTON');
  assert.equal(btn.getAttribute('type'), 'button');
  assert.equal(btn.textContent, 'Show my name');
  await click(btn);
  assert.deepEqual(t.acts(), [{ name: 'show_my_name', body: {} }]);
  assert.equal(t.$('[data-names-notice]'), null, 'the notice goes with names_notice false');
  const said = t.$('[data-names-said]');
  assert.equal(said.textContent, 'Your name shows now.');
  assert.equal(said.getAttribute('aria-live'), 'polite');
  assert.equal(document.activeElement, said, 'focus lands on the confirmation, not on the body');
  assert.match(t.$('.who-grid').textContent, /Mia/);
  t.app.stop();
});

test('names switch: the button is disabled with a spinner while the tap is in flight', async () => {
  const t = harness('gather-rsvp-unnamed');
  await t.app.start(null);
  await flush();
  let release;
  // Hold the action so the request stays pending.
  const api = t.app.api;
  const act = api.act.bind(api);
  api.act = (name, body) => new Promise((r) => (release = () => r(act(name, body))));
  void click(t.$('[data-show-name]'));
  await flush();
  const b = t.$('[data-show-name]');
  assert.ok(b.disabled);
  assert.equal(b.getAttribute('aria-busy'), 'true');
  assert.ok(b.querySelector('.spin[aria-hidden="true"]'));
  assert.equal(b.textContent, 'Show my name');
  release();
  await flush();
  t.app.stop();
});

test('names switch: host turned names off before the tap landed: the 409 sentence replaces the notice', async () => {
  const t = await open('gather-rsvp-unnamed-off');
  await click(t.$('[data-show-name]'));
  assert.equal(t.$('[data-names-notice]'), null);
  assert.equal(t.$('[data-show-name]'), null);
  assert.equal(t.$('[data-names-said]').textContent, 'Names are hidden now, so only the host sees who answered.');
  assert.ok(t.calls.some((c) => c.path.startsWith('state')), 'refreshed the view');
  assert.match(t.text(), /So far/, 'counts only now');
  t.app.stop();
});

test('names switch: answering again from the form sends names: true and names the guest; the form shows the notice', async () => {
  const t = await open('gather-rsvp-unnamed');
  await click(t.$('[data-change]'));
  assert.equal(t.screen(), 'join');
  assert.match(t.$('[data-whosees]').textContent, /only the totals, never your name/);
  const n = t.$('[data-names-notice]');
  assert.ok(n);
  assert.equal(n.previousElementSibling, t.$('[data-whosees]'), 'directly under the who-sees line');
  await submit(t.$('form'));
  assert.deepEqual(t.acts().at(-1), { name: 'answer', body: { answer: 'yes', names: true, plus_ones: 1, food: ['vegetarian'] } });
  assert.equal(t.screen(), 'in');
  assert.equal(t.$('[data-names-notice]'), null);
  assert.match(t.$('.who-grid').textContent, /Mia/);
  t.app.stop();
});

test('names switch: names off sends names: false (a page showing totals never opts anyone in)', async () => {
  const t = await open('gather-rsvp-counts');
  await click(t.$('[data-change]'));
  await submit(t.$('form'));
  assert.equal(t.acts().at(-1).body.names, false);
  t.app.stop();
});

test('names switch: sign-up notice says "change your sign-up"; Show my name lists the guest in the slot', async () => {
  const t = await open('gather-signup-unnamed');
  assert.equal(t.screen(), 'in');
  assert.equal(t.$('[data-names-notice] span').firstChild.textContent, 'Dana now shows names here. Yours stays hidden until you tap Show my name or change your sign-up.');
  await click(t.$('[data-show-name]'));
  assert.deepEqual(t.acts(), [{ name: 'show_my_name', body: {} }]);
  assert.equal(t.$('[data-names-said]').textContent, 'Your name shows now.');
  assert.match(t.$('.glist').textContent, /Mia/);
  t.app.stop();
});

test('names switch: any other failure keeps the notice and adds the server sentence; a dropped line says so', async () => {
  const t = await open('gather-rsvp-unnamed');
  t.box.up = false;
  await click(t.$('[data-show-name]'));
  assert.ok(t.$('[data-names-notice]'), 'still there to try again');
  assert.match(t.$('[data-names-notice] [data-names-said]').textContent, /Couldn't reach Dana's computer\. Try again\./);
  t.box.up = true;
  await click(t.$('[data-show-name]'));
  assert.equal(t.$('[data-names-said]').textContent, 'Your name shows now.');
  t.app.stop();
});

test('names switch: closed RSVP shows the short sentence, never "answer again"; Show my name still works', async () => {
  const t = await open('gather-rsvp-unnamed-closed');
  assert.equal(t.screen(), 'closed');
  assert.equal(t.$('[data-names-notice] span').firstChild.textContent, 'Dana now shows names here. Yours stays hidden until you tap Show my name.');
  assert.doesNotMatch(t.text(), /answer again|change your sign-up/);
  assert.match(t.text(), /Need to change something\? Ask Dana\./);
  await click(t.$('[data-show-name]'));
  assert.deepEqual(t.acts(), [{ name: 'show_my_name', body: {} }]);
  assert.equal(t.$('[data-names-said]').textContent, 'Your name shows now.');
  t.app.stop();
});

test('names switch: css keeps the notice quiet, 44 px button, spinner still under reduced motion', () => {
  const css = readFileSync(new URL('../guest/src/guest.css', import.meta.url), 'utf8');
  assert.match(css, /\.ga \.namesnote \.gbtn \{[^}]*min-width: 176px; justify-content: center;[^}]*min-height: 44px/);
  assert.match(css, /\.ga \.namesnote > span \{ flex: 1 1 0;/, 'wrapping never depends on the text length');
  assert.match(css, /@media \(max-width: 520px\) \{ \.ga \.namesnote \.gbtn \{ flex-basis: 100%; \} \}/);
  assert.match(css, /@media \(prefers-reduced-motion: reduce\) \{ \.ga \.spin \{ animation: none; \} \}/);
  const block = css.slice(css.indexOf('.ga .namesnote'), css.indexOf('@keyframes ga-spin'));
  assert.doesNotMatch(block, /#[0-9a-f]{3,8}\b|--kw-(warn|bad)/i, 'tokens only, no warning colours');
});

test('G11 closed: Tally, the server count, the deletion day', async () => {
  const t = await open('gather-closed');
  assert.equal(t.screen(), 'closed');
  assert.match(t.text(), /RSVPs are closed/);
  assert.match(t.text(), /12 are coming on .*Need to change something\? Ask Dana\./);
  assert.match(t.text(), /Answers and food needs are deleted on .*Dec 19/);
  t.app.stop();
});

test('host asleep: Tally, try now, the answer is safe; comes back by itself', async () => {
  const t = await open('gather-rsvp-in');
  t.box.up = false;
  t.app.wake();
  await t.advance(3000);
  assert.equal(t.screen(), 'away');
  assert.match(t.text(), /Your answer is safe\./);
  assert.match(t.text(), /Dana's computer is asleep/);
  assert.ok(t.$('[data-try]'));
  assert.match(t.$('[data-away]').textContent, /Trying again in \d+ s · tried \d+ time/);
  t.box.up = true;
  await t.advance(60_000);
  assert.equal(t.screen(), 'in');
  t.app.stop();
});

test('avatar follows the name, from the eight', () => {
  assert.equal(m.avatarFor('Ana'), m.avatarFor(' ana '));
  assert.ok(['antenna', 'ears', 'visor', 'spikes', 'beret', 'goggles', 'bulb', 'horns'].includes(m.avatarFor('Zoë')));
});

// ---------- css ----------

test('css: gather motion as specified and static under reduced motion; bar buckets; holo tokens match modern.css', () => {
  const css = readFileSync(new URL('../guest/src/guest.css', import.meta.url), 'utf8');
  const ga = css.slice(css.indexOf('pa10b gather'), css.indexOf('pa10a Secret Santa'));
  assert.match(ga, /\.vb \.tr i \{[^}]*transition: transform 160ms var\(--kw-ease\)/);
  assert.match(ga, /@keyframes ga-pick \{ from \{ transform: scale\(0\.98\); \} \}/);
  assert.match(ga, /\.opt\.on, \.gslot\.on, \.ans\.pick \{ animation: ga-pick 120ms/);
  assert.match(ga, /@keyframes ga-up \{ from \{ transform: translateY\(64px\); \} \}/);
  assert.match(ga, /\.rk\.slide-up \{ animation: ga-up 160ms/);
  const reduced = ga.slice(ga.lastIndexOf('prefers-reduced-motion'));
  for (const s of ['.vb .tr i', '.opt.on', '.rk.slide-up', '.rk.slide-down', '.kw-sticker-holo::before']) assert.ok(reduced.includes(s), s);
  for (let i = 0; i <= 20; i++) assert.match(ga, new RegExp(`\\.ga \\.vb \\.tr i\\.w${i} \\{ transform: scaleX\\(`));
  assert.doesNotMatch(ga, /#[0-9a-fA-F]{3,8}\b/, 'no hex outside :root');
  const modern = readFileSync(new URL('../src/styles/modern.css', import.meta.url), 'utf8');
  const foil = modern.slice(modern.indexOf('.kw-sticker-holo::before {'));
  const stops = [...foil.slice(0, foil.indexOf('}')).matchAll(/#[0-9a-f]{6}/g)].map((x) => x[0]).slice(0, 5);
  const v = (k) => css.match(new RegExp(`--${k}:\\s*([^;]+);`))[1].trim();
  assert.deepEqual([1, 2, 3, 4, 5].map((i) => v(`holo-${i}`)), stops);
});

test("locale: Gather, Desk and Queue date helpers use the phone's own locale; en-US reads as before", async () => {
  const L = await loadBundled(`
    export { shortDay, closesShort, at } from './guest/src/gather/app';
    export { dayLabel } from './guest/src/desk/app';
    export { hm } from './guest/src/queue/tv';
  `);
  const seen = [];
  const P = { d: Date.prototype.toLocaleDateString, t: Date.prototype.toLocaleTimeString };
  Date.prototype.toLocaleDateString = function (loc, o) { seen.push(['date', loc]); return P.d.call(this, loc, o); };
  Date.prototype.toLocaleTimeString = function (loc, o) { seen.push(['time', loc]); return P.t.call(this, loc, o); };
  const iso = '2026-12-10T12:00:00Z';
  const now = Date.UTC(2026, 11, 4, 12);
  try {
    L.shortDay(iso);
    L.closesShort(iso);
    L.at(iso);
    L.dayLabel(iso, now);
    L.hm(iso);
  } finally {
    Object.assign(Date.prototype, { toLocaleDateString: P.d, toLocaleTimeString: P.t });
  }
  assert.ok(seen.length >= 5);
  for (const [k, loc] of seen) assert.equal(loc, undefined, `${k} formatted with ${loc}`);
  // en-US is byte-for-byte what it was with the hard-coded 'en-US'.
  assert.equal(withLocale('en-US', () => L.shortDay(iso)), 'Dec 10');
  assert.equal(withLocale('en-US', () => L.at(iso)), `${new Date(iso).toLocaleDateString('en-US', { weekday: 'short', month: 'short', day: 'numeric' })} at ${new Date(iso).toLocaleTimeString('en-US', { hour: 'numeric', minute: '2-digit' })}`);
  // An en-GB phone gets one format, not "Thu, Dec 10 at 20:00".
  assert.equal(withLocale('en-GB', () => L.shortDay(iso)), '10 Dec');
  assert.match(withLocale('en-GB', () => L.at(iso)), /^Thu 10 Dec at \d{2}:\d{2}$/);
  assert.doesNotMatch(withLocale('en-GB', () => L.dayLabel(iso, now)), /Dec 10/);
});
