// phone-day-minors-pixel (autonomy/phone-day-minors-pixel/brief.md; Mira's phone-day pass, Minor rows):
// 1 only the newest setup card shows, 2 phone toasts sit above the chat box, 3 a photo's composer chip shows a
// thumbnail, 4 docs/phone.html names the installed icon "kwant", 5 the thread sub-header steps aside while a
// phone keyboard is up (never on desktop).
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLTextAreaElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
g.fetch = async () => ({ ok: true, status: 200, json: async () => ({}) });

// A screen we can size: width drives the phone query, height and the visual viewport the keyboard.
let screen = { w: 390, h: 844, vv: 844 };
const vvListeners = new Set();
const setScreen = (next) => {
  screen = { ...screen, ...next };
  window.dispatchEvent(new window.Event('resize'));
  vvListeners.forEach((l) => l());
};
Object.defineProperty(window, 'innerWidth', { get: () => screen.w, configurable: true });
Object.defineProperty(window, 'innerHeight', { get: () => screen.h, configurable: true });
Object.defineProperty(window, 'visualViewport', {
  configurable: true,
  value: {
    get height() { return screen.vv; },
    scale: 1,
    addEventListener: (_t, l) => vvListeners.add(l),
    removeEventListener: (_t, l) => vvListeners.delete(l),
  },
});
window.matchMedia = (q) => {
  const max = /max-width:\s*(\d+)px/.exec(q);
  const min = /min-width:\s*(\d+)px/.exec(q);
  const matches = max ? screen.w <= +max[1] : min ? screen.w >= +min[1] : false;
  return { matches, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} };
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { flushSync } from 'react-dom';
  export { ChatView } from './src/components/ChatView';
  export { newestSetupId } from './src/components/SetupNeededCard';
  export { Toasts, phoneToastBottom } from './src/components/Toasts';
  export { UploadChip } from './src/components/Attachments';
  export { ThreadHeader } from './src/components/ThreadBar';
  export { keyboardUpNow, resetKeyboardBaseline } from './src/keyboard';
`);
const { React, createRoot } = m;
const h = React.createElement;
const settle = async (n = 8) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const mount = () => {
  const el = document.createElement('div');
  document.body.appendChild(el);
  return { el, root: createRoot(el) };
};

// ---------- 1. One setup card ----------
const at = (t) => `2026-11-29T${t}Z`;
const SETUP = JSON.stringify({ kind: 'setup_needed', reason: 'no_account' });
const msgs = [
  { id: 'u1', sender_role: 'user', sender_id: 'me', text: 'Plan the evening', meta: null, created_at: at('19:00:00') },
  { id: 's1', sender_role: 'kwant', sender_id: 'Assistant', text: '', meta: SETUP, created_at: at('19:00:01') },
  { id: 'u2', sender_role: 'user', sender_id: 'me', text: 'Plan the evening', meta: null, created_at: at('19:01:00') },
  { id: 's2', sender_role: 'kwant', sender_id: 'Assistant', text: '', meta: SETUP, created_at: at('19:01:01') },
];

test('1: newestSetupId picks the last setup message, or none', () => {
  assert.equal(m.newestSetupId(msgs), 's2');
  assert.equal(m.newestSetupId(msgs.slice(0, 2)), 's1');
  assert.equal(m.newestSetupId([msgs[0]]), null);
  assert.equal(m.newestSetupId([]), null);
});

test('1: a chat with two failed turns shows one setup card, the newest', () => {
  const html = m.renderToStaticMarkup(
    h(m.ChatView, {
      title: 'Assistant', messages: msgs, streamingText: '', streamingThinking: '', isStreaming: false, canRun: true,
      pendingApprovals: [], onSendMessage: async () => true, onResolveApproval: () => {}, onOpenAccounts: () => {},
      kwants: [{ id: 'k-a', name: 'Assistant', status: 'idle' }], teams: [],
    }),
  );
  assert.equal(html.match(/can answer now/g)?.length, 1, 'one "can answer now" card');
  assert.match(html, /data-message-id="s2"/);
  assert.doesNotMatch(html, /data-message-id="s1"/, 'the older card does not render');
  assert.match(html, /Plan the evening/, 'the person’s messages still show');
});

// ---------- 2. Toasts above the chat box ----------
const composerAt = (top, height = 64) => {
  document.body.innerHTML = '';
  const f = document.createElement('form');
  f.setAttribute('data-composer-form', '');
  f.getBoundingClientRect = () => ({ top, height, bottom: top + height, left: 0, right: 390, width: 390, x: 0, y: top });
  document.body.appendChild(f);
  return f;
};

test('2: on a phone the stack sits 8 px above the chat box; wide, or with no chat box, it keeps bottom-4', () => {
  setScreen({ w: 390, h: 844, vv: 844 });
  composerAt(760);
  assert.equal(m.phoneToastBottom(), '92px', '844 − 760 + 8');
  setScreen({ vv: 508 });
  composerAt(424);
  assert.equal(m.phoneToastBottom(), '92px', 'follows the keyboard: 508 − 424 + 8');
  document.body.innerHTML = '';
  assert.equal(m.phoneToastBottom(), null, 'no chat box');
  setScreen({ w: 1280, h: 800, vv: 800 });
  composerAt(700);
  assert.equal(m.phoneToastBottom(), null, 'desktop stays as is');
  setScreen({ w: 390, h: 844, vv: 844 });
});

test('2: the rendered bottom stack carries the phone offset; the top stack never does', async () => {
  setScreen({ w: 390, h: 844, vv: 844 });
  composerAt(760);
  const { el, root } = mount();
  const toasts = [{ id: 1, title: 'Writer finished a task' }];
  root.render(h(React.Fragment, null, h(m.Toasts, { toasts, onDismiss: () => {} }), h(m.Toasts, { toasts, onDismiss: () => {}, position: 'top' })));
  await settle();
  assert.equal(el.querySelector('[data-toasts="bottom"]').style.bottom, '92px');
  assert.equal(el.querySelector('[data-toasts="top"]').style.bottom, '');
  root.unmount();
  setScreen({ w: 1280, h: 800, vv: 800 });
  composerAt(700);
  const wide = mount();
  wide.root.render(h(m.Toasts, { toasts, onDismiss: () => {} }));
  await settle();
  const box = wide.el.querySelector('[data-toasts="bottom"]');
  assert.equal(box.style.bottom, '', 'desktop: no inline offset');
  assert.match(box.className, /bottom-4 right-4 left-4 sm:left-auto/);
  wide.root.unmount();
  setScreen({ w: 390, h: 844, vv: 844 });
});

// ---------- 3. Photo thumbnail in the composer chip ----------
test('3: a photo chip shows a 40 px thumbnail from the local file, then the uploaded copy; the object URL is revoked', async () => {
  const made = [];
  const revoked = [];
  g.URL.createObjectURL = () => (made.push(`blob:local-${made.length}`), made[made.length - 1]);
  g.URL.revokeObjectURL = (u) => revoked.push(u);
  const file = new window.Blob(['x'], { type: 'image/jpeg' });
  const base = { key: 'p1', name: 'venue.jpg', size: 58368, mime: 'image/jpeg', file };
  const { el, root } = mount();
  root.render(h('ul', null, h(m.UploadChip, { item: { ...base, progress: 0.4, state: 'uploading' }, onRemove: () => {} })));
  await settle();
  let img = el.querySelector('[data-chip-thumb] img');
  assert.ok(img, 'thumbnail while uploading');
  assert.equal(img.getAttribute('src'), 'blob:local-0');
  assert.match(el.querySelector('[data-chip-thumb]').className, /w-10 h-10 rounded-md/);
  assert.match(img.className, /object-cover/);
  assert.match(el.textContent, /venue\.jpg/);
  root.render(h('ul', null, h(m.UploadChip, { item: { ...base, progress: 1, state: 'done', attachment: { id: 'att-9', mime: 'image/jpeg' } }, onRemove: () => {} })));
  await settle();
  img = el.querySelector('[data-chip-thumb] img');
  assert.match(img.getAttribute('src'), /att-9/, 'the uploaded copy once done');
  assert.match(el.textContent, /57 KB/, 'name and size stay');
  assert.ok(el.querySelector('button[aria-label="Remove venue.jpg"]'), 'remove stays');
  root.unmount();
  assert.deepEqual(revoked, ['blob:local-0'], 'revoked on unmount');
});

test('3: a PDF keeps the file icon, a failed photo keeps the alert icon', () => {
  const pdf = m.renderToStaticMarkup(h(m.UploadChip, { item: { key: 'd', name: 'menu.pdf', size: 1000, mime: 'application/pdf', progress: 1, state: 'done', attachment: { id: 'a', mime: 'application/pdf' } }, onRemove: () => {} }));
  assert.doesNotMatch(pdf, /data-chip-thumb/);
  const failed = m.renderToStaticMarkup(h(m.UploadChip, { item: { key: 'f', name: 'x.png', size: 1, mime: 'image/png', progress: 0, state: 'error', error: 'Too big' }, onRemove: () => {} }));
  assert.doesNotMatch(failed, /data-chip-thumb/);
});

// ---------- 4. Docs ----------
test('4: docs/phone.html names the Home Screen icon "kwant", as index.html does', () => {
  const docs = readFileSync(new URL('../../site/docs/phone.html', import.meta.url), 'utf8');
  assert.match(docs, /Open "kwant" from the Home Screen/);
  assert.doesNotMatch(docs, /"kwant bots"/);
  const index = readFileSync(new URL('../index.html', import.meta.url), 'utf8');
  assert.match(index, /apple-mobile-web-app-title" content="kwant"/);
});

// ---------- 5. Thread sub-header and the keyboard ----------
test('5: keyboardUpNow needs a phone, a focused field and a much shorter screen', () => {
  assert.equal(m.keyboardUpNow({ phone: true, editing: true, height: 508, baseline: 844 }), true);
  assert.equal(m.keyboardUpNow({ phone: false, editing: true, height: 508, baseline: 844 }), false, 'never on desktop');
  assert.equal(m.keyboardUpNow({ phone: true, editing: false, height: 508, baseline: 844 }), false);
  assert.equal(m.keyboardUpNow({ phone: true, editing: true, height: 790, baseline: 844 }), false, 'browser bars, not a keyboard');
});

test('5: the thread header hides while the phone keyboard is up and comes back when it closes; desktop never hides it', async () => {
  m.resetKeyboardBaseline();
  setScreen({ w: 390, h: 844, vv: 844 });
  document.body.innerHTML = '';
  const field = document.createElement('input');
  document.body.appendChild(field);
  const { el, root } = mount();
  const thread = { id: 'th1', title: 'Hold Dec 12 at Vila Zlatica', kind: 'delegation', archived: false };
  root.render(h(m.ThreadHeader, { thread, badge: { kind: 'working', label: 'Working' }, delegatedBy: 'Assistant', onBack: () => {}, onStop: async () => {}, onArchive: async () => {} }));
  await settle();
  const head = () => el.querySelector('[data-thread-header]');
  assert.equal(head().hidden, false);
  field.focus();
  setScreen({ h: 508, vv: 508 }); // Android: the page shrinks too
  await settle();
  assert.equal(head().hidden, true, 'keyboard up: hidden');
  assert.match(head().className, /\bhidden\b/);
  assert.ok(head().querySelector('button'), 'still mounted');
  setScreen({ h: 844, vv: 844 });
  field.blur();
  await settle();
  assert.equal(head().hidden, false, 'keyboard closed: back');
  setScreen({ h: 844, vv: 508 }); // iOS: only the visual viewport shrinks
  field.focus();
  await settle();
  assert.equal(head().hidden, true, 'iOS keyboard up: hidden');
  field.blur();
  setScreen({ vv: 844 });
  await settle();
  setScreen({ w: 1280, h: 800, vv: 800 });
  field.focus();
  setScreen({ vv: 400 });
  await settle();
  assert.equal(head().hidden, false, 'desktop: never hidden');
  root.unmount();
  setScreen({ w: 390, h: 844, vv: 844 });
});
