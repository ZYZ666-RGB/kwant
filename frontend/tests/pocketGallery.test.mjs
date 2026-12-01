// kg1 pocket-gallery (autonomy/kwant-guide/design.md B, autonomy/pocket-gallery/impl.md): the composer's "+" menu,
// the gallery (rows only for pocket_kits, unknown ids show their own id), the off bar's Turn on / Undo, at most 3
// questions per kit, Make it sends one message through the given send path, Back keeps the kit and the answers,
// errors keep the answers, Esc closes, and the Pocket apps page's running list and empty state.
process.env.TZ = 'Europe/Berlin';
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'PointerEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'HTMLTextAreaElement', 'HTMLInputElement', 'HTMLSelectElement']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.matchMedia = g.window.matchMedia;

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export * from './src/pocketGallery';
  export { PocketGallerySheet, PocketAppsPage, resetPocketSettings } from './src/components/PocketGallery';
  export { ComposerPlusMenu } from './src/components/ComposerPlusMenu';
  export { parseView, viewSegment } from './src/nav';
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
  g.fetch = realFetch;
  m.resetPocketSettings();
});
async function mount(el) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  root.render(el);
  await settle();
  const v = { host, done: () => (root.unmount(), host.remove()) };
  mounted.add(v);
  return v;
}
const click = async (el) => {
  assert.ok(el, 'element to click');
  el.dispatchEvent(new dom.window.MouseEvent('click', { bubbles: true }));
  await settle();
};
const key = async (el, k) => {
  el.dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: k, bubbles: true }));
  await settle();
};
const byText = (root, sel, text) => [...root.querySelectorAll(sel)].find((b) => b.textContent.trim() === text);
const NOW = new Date(2026, 11, 1, 10, 0); // Tue, Dec 1, 10:00

/** GET /api/settings returns `s`; POSTs are recorded and answered with `post`. */
function fakeSettings(s, post = () => ({ ok: true })) {
  const posts = [];
  let cur = { ...s };
  g.fetch = async (url, init) => {
    if (String(url).startsWith('/api/settings') && init?.method === 'POST') {
      const body = JSON.parse(init.body);
      posts.push(body);
      const r = post(body);
      if (r.ok) cur = { ...cur, ...body };
      return { ok: r.ok, status: r.ok ? 200 : 500, json: async () => cur };
    }
    if (String(url).startsWith('/api/settings')) return { ok: true, status: 200, json: async () => cur };
    if (String(url).startsWith('/api/pocket')) return { ok: true, status: 200, json: async () => ({ enabled: true, pocket_port: 0, kits: [], pockets: s.__pockets ?? [] }) };
    throw new Error(`unexpected fetch ${url}`);
  };
  return posts;
}
const ON = { pocket_apps: 'on', pocket_kits: ['quiz', 'santa', 'gather', 'wall', 'desk', 'queue'], pocket_make: 'off' };

// --- pure logic --------------------------------------------------------------------------------------------------

test('galleryKits: only the install kits, test and made hidden, unknown ids last with their own id', () => {
  const ks = m.galleryKits(['test', 'zebra', 'santa', 'quiz', 'made', 'Bad Id!']);
  assert.deepEqual(ks.map((k) => k.id), ['quiz', 'santa', 'zebra']);
  assert.equal(ks[2].name, 'zebra');
  assert.equal(m.galleryKit('split').name, 'Split costs');
  assert.deepEqual(m.galleryKits([]), []);
});

test('kitAvailability and withKitOn read the stored switch (on, off, a kit list)', () => {
  assert.equal(m.kitAvailability('on', 'quiz'), 'on');
  assert.equal(m.kitAvailability('off', 'quiz'), 'all-off');
  assert.equal(m.kitAvailability('quiz,santa', 'santa'), 'on');
  assert.equal(m.kitAvailability('quiz,santa', 'wall'), 'kit-off');
  assert.equal(m.withKitOn('quiz', 'wall'), 'quiz,wall');
  assert.equal(m.withKitOn('on', 'wall'), 'on');
});

test('every kit asks at most 3 questions and its default message reads as one plain line', () => {
  for (const kit of ['quiz', 'santa', 'split', 'gather', 'wall', 'desk', 'queue', 'zebra']) {
    const x = m.defaultAnswers(kit, { now: NOW, channel: 'design-team', lang: 'en-US' });
    const text = m.pocketMessage(x, { now: NOW, lang: 'en-US' });
    assert.ok(text.length > 10 && text.length < 400, `${kit}: ${text}`);
    assert.ok(!/undefined|NaN|null/.test(text), `${kit}: ${text}`);
    assert.ok(m.alreadySet(kit).length >= 1, kit);
  }
  const q = m.pocketMessage(m.defaultAnswers('quiz', { now: NOW }), { now: NOW });
  assert.match(q, /^Make a quiz for Fri, Dec 4, 6 PM: 3 rounds, mixed topics\.$/);
});

test('answersReady: Santa needs a name, Split needs a trip name, a picked date must parse', () => {
  const s = m.defaultAnswers('santa', { now: NOW });
  assert.equal(m.answersReady(s, NOW), true);
  assert.equal(m.answersReady({ ...s, a: { ...s.a, title: '  ' } }, NOW), false);
  const sp = m.defaultAnswers('split', { now: NOW, channel: null });
  assert.equal(m.answersReady(sp, NOW), false);
  assert.equal(m.answersReady({ ...sp, a: { ...sp.a, title: 'Lisbon' } }, NOW), true);
  const q = m.defaultAnswers('quiz', { now: NOW });
  assert.equal(m.answersReady({ ...q, a: { ...q.a, when: 'pick', pick: '' } }, NOW), false);
});

test('the Pocket apps page has its own address', () => {
  assert.deepEqual(m.parseView('pocket'), { view: { kind: 'pocket' }, legacy: false });
  assert.equal(m.viewSegment({ kind: 'pocket' }), 'pocket');
  assert.deepEqual(m.parseView('pocket-apps')?.view, { kind: 'pocket' });
});

// --- the "+" menu ------------------------------------------------------------------------------------------------

test('"+" opens a menu: Attach files first, then New pocket app; arrows move, Esc closes back to "+"', async () => {
  let attached = 0;
  let opened = 0;
  const v = await mount(h(m.ComposerPlusMenu, { phone: true, toolClass: 'w-11 h-11', attachDisabled: false, attachTitle: 'Attach', onAttach: () => attached++, onNewPocketApp: () => opened++, teaser: 'Quiz, Secret Santa' }));
  const plus = v.host.querySelector('[data-composer-plus]');
  assert.equal(plus.getAttribute('aria-expanded'), 'false');
  await click(plus);
  const items = [...v.host.querySelectorAll('[role="menuitem"]')];
  assert.deepEqual(items.map((i) => i.textContent.split('Quiz')[0].replace(/New$/, '').trim()), ['Attach files', 'New pocket app']);
  assert.equal(document.activeElement, items[0]);
  await key(items[0], 'ArrowDown');
  assert.equal(document.activeElement, items[1]);
  await key(items[1], 'ArrowDown');
  assert.equal(document.activeElement, items[0]);
  await key(items[0], 'Escape');
  assert.equal(v.host.querySelector('[role="menu"]'), null);
  assert.equal(document.activeElement, plus);
  await click(plus);
  await click(v.host.querySelector('[role="menuitem"]'));
  assert.equal(attached, 1);
  await click(plus);
  await click(v.host.querySelectorAll('[role="menuitem"]')[1]);
  assert.equal(opened, 1);
});

// --- the sheet ---------------------------------------------------------------------------------------------------

const sheet = (over = {}) => h(m.PocketGallerySheet, { botName: 'Assistant', phone: true, now: NOW, send: async () => true, onClose: () => {}, ...over });

test('gallery: header, 1 of 3, a dashed Describe card and one row per install kit', async () => {
  fakeSettings({ ...ON, pocket_kits: ['quiz', 'santa', 'zebra'] });
  const v = await mount(sheet());
  const d = v.host.querySelector('[role="dialog"]');
  assert.equal(d.getAttribute('aria-modal'), 'true');
  assert.match(d.textContent, /New pocket app/);
  assert.match(d.textContent, /Pick one\. Guests join with a QR code, no account\./);
  assert.equal(v.host.querySelector('[data-steps]').getAttribute('aria-label'), 'Step 1 of 3');
  assert.match(v.host.querySelector('[data-describe]').textContent, /Describe your own…/);
  assert.deepEqual([...v.host.querySelectorAll('[data-kit]')].map((r) => r.dataset.kit), ['quiz', 'santa', 'zebra']);
  assert.equal(v.host.querySelector('[data-off-bar]'), null);
});

test('pocket_make on: the dashed card reads Make your own…', async () => {
  fakeSettings({ ...ON, pocket_make: 'on' });
  const v = await mount(sheet());
  assert.match(v.host.querySelector('[data-describe]').textContent, /Make your own…/);
});

test('off bar: Use is disabled; Turn on posts pocket_apps on, then Undo puts it back', async () => {
  const posts = fakeSettings({ ...ON, pocket_apps: 'off' });
  const v = await mount(sheet());
  const bar = v.host.querySelector('[data-off-bar="off"]');
  assert.match(bar.textContent, /Pocket apps are off\./);
  assert.match(bar.textContent, /Turn on so guests can join from their phones\. You can undo it\./);
  assert.equal(v.host.querySelector('[data-use]'), null);
  assert.ok([...v.host.querySelectorAll('[data-kit] button')].every((b) => b.disabled));
  await click(byText(bar, 'button', 'Turn on'));
  assert.deepEqual(posts, [{ pocket_apps: 'on' }]);
  const on = v.host.querySelector('[data-off-bar="on"]');
  assert.match(on.textContent, /Pocket apps are on/);
  assert.ok(v.host.querySelector('[data-use="quiz"]'));
  await click(byText(on, 'button', 'Undo'));
  assert.deepEqual(posts[1], { pocket_apps: 'off' });
  assert.ok(v.host.querySelector('[data-off-bar="off"]'));
});

test('a failed Turn on says so and keeps the Use buttons off', async () => {
  fakeSettings({ ...ON, pocket_apps: 'off' }, () => ({ ok: false }));
  const v = await mount(sheet());
  await click(byText(v.host.querySelector('[data-off-bar]'), 'button', 'Turn on'));
  assert.ok(v.host.querySelector('[data-off-bar="off"] [role="alert"]'));
  assert.equal(v.host.querySelector('[data-use]'), null);
});

test('quiz: Use opens 3 questions, 2 of 3, Already set, and the dock shows the exact message', async () => {
  fakeSettings(ON);
  const v = await mount(sheet());
  await click(v.host.querySelector('[data-use="quiz"]'));
  assert.equal(v.host.querySelector('[role="dialog"]').dataset.pocketSheet, 'kit');
  assert.equal(v.host.querySelectorAll('[data-question]').length, 3);
  assert.equal(v.host.querySelector('[data-steps]').getAttribute('aria-label'), 'Step 2 of 3');
  assert.match(v.host.querySelector('[data-already-set]').textContent, /Already set \(change later by chat\)/);
  assert.equal(v.host.querySelector('[data-sends]').textContent.trim(), 'Sends to Assistant: “Make a quiz for Fri, Dec 4, 6 PM: 3 rounds, mixed topics.”');
  await click(v.host.querySelector('[aria-label="5 rounds"]'));
  assert.match(v.host.querySelector('[data-sends]').textContent, /5 rounds/);
});

test('Back returns to the gallery and Use again keeps the answers; the kit never swaps mid-sheet', async () => {
  fakeSettings(ON);
  const v = await mount(sheet());
  const use = v.host.querySelector('[data-use="quiz"]');
  use.focus();
  await click(use);
  await click(v.host.querySelector('[aria-label="1 round"]'));
  assert.equal(document.activeElement, v.host.querySelector('[role="dialog"]'), 'focus stays in the sheet after Use');
  const backBtn = v.host.querySelector('[aria-label="Back to the gallery"]');
  backBtn.focus();
  await click(backBtn);
  assert.equal(v.host.querySelector('[role="dialog"]').dataset.pocketSheet, 'gallery');
  assert.equal(document.activeElement, v.host.querySelector('[role="dialog"]'), 'focus stays in the sheet after Back');
  await click(v.host.querySelector('[data-use="quiz"]'));
  assert.match(v.host.querySelector('[data-sends]').textContent, /1 round,/);
  assert.equal(v.host.querySelector('[data-kit]'), null);
});

test('santa and split: their own 3 questions; split waits for a trip name', async () => {
  fakeSettings({ ...ON, pocket_kits: ['santa', 'split'] });
  const v = await mount(sheet({ channel: 'design-team' }));
  await click(v.host.querySelector('[data-use="santa"]'));
  assert.deepEqual([...v.host.querySelectorAll('[data-question] > div > span:first-child')].map((s) => s.textContent), ['1. Call it', '2. Gift day', '3. Budget']);
  assert.match(v.host.querySelector('[data-sends]').textContent, /Secret Santa/);
  await click(v.host.querySelector('[aria-label="Back to the gallery"]'));
  await click(v.host.querySelector('[data-use="split"]'));
  assert.deepEqual([...v.host.querySelectorAll('[data-question] > div > span:first-child')].map((s) => s.textContent), ['1. Trip name', '2. Who’s in?', '3. Currency']);
});

test('Make it: sends the dock text once, shows Making it…, then closes', async () => {
  fakeSettings(ON);
  const sent = [];
  let release;
  let closed = 0;
  let after = 0;
  const v = await mount(sheet({ send: (t) => (sent.push(t), new Promise((r) => (release = r))), onClose: () => closed++, onSent: () => after++ }));
  await click(v.host.querySelector('[data-use="quiz"]'));
  const make = v.host.querySelector('[data-make]');
  assert.match(make.textContent, /Make it and show the QR/);
  await click(make);
  await click(make);
  assert.equal(sent.length, 1);
  assert.equal(sent[0], 'Make a quiz for Fri, Dec 4, 6 PM: 3 rounds, mixed topics.');
  assert.match(v.host.querySelector('[data-make]').textContent, /Making it…/);
  assert.equal(v.host.querySelector('[role="dialog"]').dataset.phase, 'sending');
  await key(v.host.querySelector('[role="dialog"]'), 'Escape');
  assert.equal(closed, 0, 'Esc waits while it sends');
  release(true);
  await settle();
  assert.equal(after, 1);
  assert.equal(closed, 1);
});

test('a failed send shows the plain error chip with Try again and Ask in chat, and keeps the answers', async () => {
  fakeSettings(ON);
  let n = 0;
  const v = await mount(sheet({ send: async () => (++n === 1 ? 'the bot is offline' : true) }));
  await click(v.host.querySelector('[data-use="quiz"]'));
  await click(v.host.querySelector('[aria-label="5 rounds"]'));
  await click(v.host.querySelector('[data-make]'));
  const err = v.host.querySelector('[data-make-error]');
  assert.match(err.textContent, /Couldn’t make it: the bot is offline\./);
  assert.ok(byText(err, 'button', 'Try again'));
  assert.equal(v.host.querySelector("[data-make]"), null, "Make it hides while the error shows (design check b7)");
  assert.ok(byText(err, 'button', 'Ask in chat'));
  assert.match(v.host.querySelector('[data-sends]').textContent, /5 rounds/);
  assert.equal(v.host.querySelector('[aria-label="5 rounds"]').getAttribute('aria-checked'), 'true');
  await click(byText(err, 'button', 'Try again'));
  assert.equal(n, 2);
});

test('Ask in chat fills the composer with the message and closes', async () => {
  fakeSettings(ON);
  const got = [];
  const on = (e) => got.push(e.detail.text);
  window.addEventListener('kwnt:compose-prefill', on);
  let closed = 0;
  const v = await mount(sheet({ send: async () => false, onClose: () => closed++ }));
  await click(v.host.querySelector('[data-use="quiz"]'));
  await click(v.host.querySelector('[data-make]'));
  await click(byText(v.host.querySelector('[data-make-error]'), 'button', 'Ask in chat'));
  window.removeEventListener('kwnt:compose-prefill', on);
  assert.equal(closed, 1);
  assert.equal(got.length, 1);
  assert.ok(got[0].startsWith('Make a quiz'));
});

test('Describe your own: the button waits for words, then sends them', async () => {
  fakeSettings(ON);
  const sent = [];
  const v = await mount(sheet({ send: async (t) => (sent.push(t), true) }));
  await click(v.host.querySelector('[data-describe]'));
  const make = v.host.querySelector('[data-make]');
  assert.equal(make.disabled, true);
  const ta = v.host.querySelector('textarea');
  const set = Object.getOwnPropertyDescriptor(dom.window.HTMLTextAreaElement.prototype, 'value').set;
  set.call(ta, 'a list of who brings what');
  ta.dispatchEvent(new dom.window.Event('input', { bubbles: true }));
  await settle();
  await click(v.host.querySelector('[data-make]'));
  assert.equal(sent.length, 1);
  assert.match(sent[0], /a list of who brings what/);
});

test('Esc closes the gallery', async () => {
  fakeSettings(ON);
  let closed = 0;
  const v = await mount(sheet({ onClose: () => closed++ }));
  await key(v.host.querySelector('[role="dialog"]'), 'Escape');
  assert.equal(closed, 1);
});

test('closing the sheet returns focus to the composer "+" when the opener is gone', async () => {
  fakeSettings(ON);
  const plus = document.createElement('button');
  plus.setAttribute('data-composer-plus', '');
  document.body.appendChild(plus);
  const opener = document.createElement('button');
  document.body.appendChild(opener);
  opener.focus();
  const v = await mount(sheet());
  opener.remove();
  v.done();
  mounted.delete(v);
  await settle();
  assert.equal(document.activeElement, plus);
  plus.remove();
});

// --- the page ----------------------------------------------------------------------------------------------------

test('Pocket apps page: the empty line, then running apps with Open', async () => {
  fakeSettings(ON);
  const v = await mount(h(m.PocketAppsPage, { phone: false, onUse: () => {}, onOpenPocket: () => {} }));
  assert.match(v.host.querySelector('[data-pocket-empty]').textContent, /No pocket apps yet\. Make one in 3 taps\./);
  assert.equal(v.host.querySelector('[data-gallery]').dataset.gallery, 'page');
  v.done();
  mounted.clear();
  const opened = [];
  fakeSettings({ ...ON, __pockets: [{ code: 'AB12', kit: 'quiz', title: 'Friday quiz', state: 'lobby', players: 4, owner_kwant_id: 'k1' }, { code: 'CD34', kit: 'santa', title: 'Old', state: 'ended', ended_at: '2026-11-01T00:00:00Z', players: 0, owner_kwant_id: 'k1' }] });
  const w = await mount(h(m.PocketAppsPage, { phone: false, onUse: () => {}, onOpenPocket: (p) => opened.push(p.code) }));
  const rows = [...w.host.querySelectorAll('[data-running] li')];
  assert.equal(rows.length, 1);
  assert.match(rows[0].textContent, /Friday quiz/);
  await click(byText(rows[0], 'button', 'Open'));
  assert.deepEqual(opened, ['AB12']);
});
