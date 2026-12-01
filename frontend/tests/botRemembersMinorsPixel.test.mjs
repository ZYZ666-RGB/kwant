// bot-remembers-minors-pixel (Mira's UX pass "a bot that remembers you", Pixel's Minor rows):
// (a) a pending delete is sent when the page is left (pagehide / hidden), never after Undo;
// (b) Space docs shows its server folder only to the person at this computer;
// (c) desktop's "New" on "@" keeps 4 px clear of the Needs-you card above the field;
// (d) a bot blocked on the person's answer gets "Answer <bot>" (focuses the composer), never Retry.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://127.0.0.1:7720/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'Element', 'Node', 'Event', 'KeyboardEvent', 'MutationObserver', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'CSS']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
const store = new Map();
const ls = { getItem: (k) => (store.has(k) ? store.get(k) : null), setItem: (k, v) => void store.set(k, String(v)), removeItem: (k) => void store.delete(k) };
Object.defineProperty(globalThis, 'localStorage', { value: ls, configurable: true, writable: true });
Object.defineProperty(dom.window, 'localStorage', { value: ls, configurable: true });
dom.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
globalThis.matchMedia = dom.window.matchMedia;
const observers = new Set();
globalThis.ResizeObserver = class {
  constructor(cb) { this.cb = cb; }
  observe() { observers.add(this); }
  unobserve() { observers.delete(this); }
  disconnect() { observers.delete(this); }
};
dom.window.ResizeObserver = globalThis.ResizeObserver;
globalThis.IntersectionObserver ??= class { observe() {} unobserve() {} disconnect() {} };
dom.window.HTMLElement.prototype.scrollIntoView ??= function () {};
dom.window.HTMLElement.prototype.scrollTo ??= function () {};
globalThis.IS_REACT_ACT_ENVIRONMENT = false;

const m = await loadBundled(`
  import React from 'react';
  import { flushSync } from 'react-dom';
  import { createRoot } from 'react-dom/client';
  import { useUndoableDelete } from './src/undoDelete';
  export { React, flushSync, createRoot };
  export * from './src/undoDelete';
  export { showsDocsFolder } from './src/spaceDocs';
  export { SpaceDocsTab } from './src/components/SpaceDocsTab';
  export { askAction, askKind, askHint, actionName, isBlockedOnPerson, replyPlaceholder, replyButtonLabel } from './src/askHere';
  export { continuityApi } from './src/continuity';
  export { NeedsYouStrip } from './src/components/NeedsYouStrip';
  export { ChatView } from './src/components/ChatView';
  export const DeleteProbe = ({ run, api }) => {
    const d = useUndoableDelete();
    api.start = () => d.start(run);
    api.undo = d.undo;
    return React.createElement('p', { 'data-pending': String(d.pending) }, d.pending ? 'Memory deleted.' : 'note');
  };
`);
const h = m.React.createElement;
const tick = () => new Promise((r) => setTimeout(r, 0));
const mount = (el) => {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  const render = (e) => m.flushSync(() => root.render(e));
  render(el);
  return { host, render, unmount: () => { m.flushSync(() => root.unmount()); host.remove(); } };
};

// ---- (a) a delete waiting out its Undo goes when the page goes ----

const fakeTarget = () => {
  const on = new Map();
  return {
    visibilityState: 'visible',
    addEventListener: (t, f) => on.set(t, [...(on.get(t) ?? []), f]),
    removeEventListener: (t, f) => on.set(t, (on.get(t) ?? []).filter((x) => x !== f)),
    fire: (t) => (on.get(t) ?? []).forEach((f) => f()),
    count: (t) => (on.get(t) ?? []).length,
  };
};
const manualTimers = { set: () => 1, clear: () => {} };

test('(a) pagehide sends the waiting delete at once, with leaving=true, and only once', async () => {
  const sent = [];
  const d = new m.DeferredDelete(() => {}, m.UNDO_MS, manualTimers);
  const win = fakeTarget();
  const doc = fakeTarget();
  d.start(async (leaving) => sent.push(leaving));
  const off = m.flushDeleteOnPageLeave(d, win, doc);
  win.fire('pagehide');
  win.fire('pagehide');
  await tick();
  assert.deepEqual(sent, [true], 'sent once, asking the browser to keep the request alive');
  assert.equal(d.pending, false);
  off();
  assert.equal(win.count('pagehide'), 0, 'cleanup takes the listener off');
  assert.equal(doc.count('visibilitychange'), 0);
});

test('(a) the page going to the background (visibilitychange → hidden) sends it; becoming visible does not', async () => {
  const sent = [];
  const d = new m.DeferredDelete(() => {}, m.UNDO_MS, manualTimers);
  const win = fakeTarget();
  const doc = fakeTarget();
  d.start(async (leaving) => sent.push(leaving));
  m.flushDeleteOnPageLeave(d, win, doc);
  doc.visibilityState = 'visible';
  doc.fire('visibilitychange');
  await tick();
  assert.deepEqual(sent, [], 'still visible: the Undo window stays open');
  doc.visibilityState = 'hidden';
  doc.fire('visibilitychange');
  await tick();
  assert.deepEqual(sent, [true]);
});

test('(a) after Undo, leaving the page sends nothing', async () => {
  const sent = [];
  const d = new m.DeferredDelete(() => {}, m.UNDO_MS, manualTimers);
  const win = fakeTarget();
  const doc = fakeTarget();
  d.start(async (leaving) => sent.push(leaving));
  m.flushDeleteOnPageLeave(d, win, doc);
  assert.equal(d.undo(), true);
  win.fire('pagehide');
  doc.visibilityState = 'hidden';
  doc.fire('visibilitychange');
  await tick();
  assert.deepEqual(sent, []);
});

test('(a) the window running out still sends with leaving=false (unchanged path), 6 s window unchanged', async () => {
  assert.equal(m.UNDO_MS, 6000);
  const sent = [];
  let fire = null;
  const d = new m.DeferredDelete(() => {}, m.UNDO_MS, { set: (fn) => ((fire = fn), 1), clear: () => {} });
  d.start(async (leaving) => sent.push(leaving));
  fire();
  await tick();
  assert.deepEqual(sent, [false]);
});

test('(a) the hook: pagehide on the real window sends a pending delete; after Undo it sends nothing; no listener when idle', async () => {
  const sent = [];
  const api = {};
  const v = mount(h(m.DeleteProbe, { run: async (leaving) => sent.push(leaving), api }));
  try {
    window.dispatchEvent(new window.Event('pagehide'));
    await tick();
    assert.deepEqual(sent, [], 'nothing pending: nothing sent');
    m.flushSync(() => api.start());
    assert.equal(v.host.querySelector('[data-pending]').dataset.pending, 'true');
    m.flushSync(() => api.undo());
    window.dispatchEvent(new window.Event('pagehide'));
    await tick();
    assert.deepEqual(sent, [], 'undone: leaving sends nothing');
    m.flushSync(() => api.start());
    window.dispatchEvent(new window.Event('pagehide'));
    await tick();
    await tick();
    assert.deepEqual(sent, [true], 'pending: leaving sends it, kept alive');
    assert.equal(v.host.querySelector('[data-pending]').dataset.pending, 'false');
  } finally {
    v.unmount();
  }
  assert.deepEqual(sent, [true], 'unmount after the send sends nothing more');
});

// ---- (b) the docs folder only for the person at this computer ----

test('(b) showsDocsFolder: loopback (the Mac app, a local install) yes; a phone, a guest or a hosted server no', () => {
  for (const host of ['localhost', '127.0.0.1', '[::1]', 'kwant.localhost']) assert.equal(m.showsDocsFolder(host), true, host);
  for (const host of ['192.168.1.20', 'kwant.example.com', 'maus.jumpin.games', '']) assert.equal(m.showsDocsFolder(host), false, host || '(none)');
});

const LIST = { folder: '/tmp/mira-remembers/data-kw/docs', docs: [], more: false };
const withDocsFetch = async (fn) => {
  const real = globalThis.fetch;
  globalThis.fetch = async (url) => {
    if (String(url).includes('/docs/page')) return new Response(JSON.stringify({ error: 'name' }), { status: 400 });
    return new Response(JSON.stringify(LIST), { status: 200, headers: { 'Content-Type': 'application/json' } });
  };
  try {
    await fn();
  } finally {
    globalThis.fetch = real;
  }
};
const docsTab = async (url, isPhone = false) => {
  dom.reconfigure({ url });
  const v = mount(h(m.SpaceDocsTab, { spaceId: 'spc_bakery', spaceName: 'Bakery', isPhone }));
  for (let i = 0; i < 6; i++) await tick();
  const out = {
    folder: v.host.querySelector('[data-docs-folder]')?.textContent ?? null,
    copy: [...v.host.querySelectorAll('button')].filter((b) => /Copy folder/.test(b.textContent)).length,
    text: v.host.textContent,
  };
  v.unmount();
  return out;
};

test('(b) Space docs on this computer keeps "Files you put in … show here too" and Copy folder', async () => {
  await withDocsFetch(async () => {
    const d = await docsTab('http://127.0.0.1:7720/');
    assert.match(d.folder ?? '', /Files you put in \/tmp\/mira-remembers\/data-kw\/docs show here too\./);
    assert.equal(d.copy, 1);
    const p = await docsTab('http://localhost:7720/', true);
    assert.equal(p.copy, 1, 'phone on this computer: its own Copy folder row');
  });
});

test('(b) Space docs from anywhere else shows no server path and no Copy folder', async () => {
  await withDocsFetch(async () => {
    for (const isPhone of [false, true]) {
      const d = await docsTab('https://maus.jumpin.games/', isPhone);
      assert.equal(d.folder, null, 'no folder line');
      assert.equal(d.copy, 0, 'no Copy folder');
      assert.doesNotMatch(d.text, /mira-remembers|Files you put in/);
    }
  });
  dom.reconfigure({ url: 'http://127.0.0.1:7720/' });
});

// ---- (d) blocked on the person's answer ----

const link = { thread_id: null, channel_id: null, direct_kwant_id: 'shop' };
const ask = (over = {}) => ({
  kind: 'stopped', id: 'w-1', kwant_id: 'shop', kwant_name: 'ShopHelper', title: '', summary: '', status: 'open',
  timestamp: '2026-11-29T09:52:00Z', link, retry: null, message_id: 'm-1', ...over,
});
const BLOCKED = 'Blocked: your opening hours; the bun’s price (I can’t see your price list in this chat).';
const blocked = ask({ title: BLOCKED, summary: BLOCKED, action: 'retry', dismissable: true });
const restart = ask({ id: 'w-2', title: 'kwant restarted while ShopHelper was replying.', summary: 'kwant restarted while ShopHelper was replying. Retry in the chat sends your message again.', action: 'retry', dismissable: true });
const stall = ask({ id: 'w-3', title: 'The model sent nothing for 120 s, so this reply was stopped.', summary: 'The model sent nothing for 120 s, so this reply was stopped.', dismissable: true });

test('(d) a "Blocked: …" reply is answered, whatever the server says; restart, stall, continue, approval and browser keep theirs', () => {
  assert.equal(m.isBlockedOnPerson(blocked), true);
  assert.equal(m.askAction(blocked), 'reply', "the server's retry gives way");
  assert.equal(m.askAction({ ...blocked, action: undefined }), 'reply', 'older server, no action');
  assert.equal(m.askAction(restart), 'retry');
  assert.equal(m.askAction(stall), 'retry');
  assert.equal(m.askAction({ ...blocked, retry: { type: 'continue' }, action: 'continue' }), 'continue');
  assert.equal(m.askAction({ ...blocked, retry: { type: 'approval', approval_id: 'a1' }, action: 'ask_again' }), 'ask_again');
  assert.equal(m.askAction({ ...blocked, human_step_id: 'hs1', action: 'browser' }), 'browser');
  assert.equal(m.askAction({ ...blocked, kind: 'delegation', status: 'failed', task_id: 't1' }), 'retry', 'a failed hand-off is not a blocked reply');
  assert.equal(m.askAction(ask({ title: 'Blocked by the site’s CAPTCHA', summary: 'Blocked by the site’s CAPTCHA' })), 'retry', 'only the reply prefix "Blocked: "');
  assert.equal(m.actionName('reply', 'ShopHelper'), 'Answer ShopHelper');
  assert.equal(m.askKind(blocked, 'reply'), 'Waiting for your answer');
  assert.equal(m.askHint(blocked, 'reply', 'ShopHelper'), 'Write it in the message box and send it. ShopHelper carries on from there.');
  assert.equal(m.replyPlaceholder('ShopHelper'), 'Answer ShopHelper…');
});

test('(d) the strip: "ShopHelper needs you" with "Answer ShopHelper" (no Retry) that focuses the composer and sends nothing', async () => {
  const ta = document.createElement('textarea');
  ta.setAttribute('data-composer', '');
  document.body.append(ta);
  const acted = [];
  const v = mount(h(m.NeedsYouStrip, { asks: [blocked], onAction: (it, a) => void acted.push(a), onDismiss: async () => {}, now: Date.parse('2026-11-29T10:00:00Z') }));
  try {
    const s = v.host.querySelector('[data-needs-you-strip]');
    assert.equal(s.getAttribute('data-action'), 'reply');
    assert.equal(s.querySelector('h2').textContent, 'ShopHelper needs you');
    assert.match(s.querySelector('[data-strip-kind]').textContent, /^Waiting for your answer · /);
    const btns = [...s.querySelectorAll('[data-strip-buttons] button')].map((b) => b.textContent);
    assert.deepEqual(btns, ['Done, clear it', 'Answer ShopHelper']);
    assert.ok(!/Retry/.test(s.textContent), 'no Retry anywhere on the strip');
    const go = s.querySelector('[data-strip-action="reply"]');
    assert.equal(go.getAttribute('aria-label'), 'Answer ShopHelper');
    go.click();
    await tick();
    assert.equal(document.activeElement, ta, 'the composer takes focus');
    assert.deepEqual(acted, [], 'nothing sent again');
  } finally {
    v.unmount();
    ta.remove();
  }
});

test('(d) the strip: a restart still has Retry', () => {
  const v = mount(h(m.NeedsYouStrip, { asks: [restart], onAction: () => {}, onDismiss: async () => {} }));
  try {
    const btn = v.host.querySelector('[data-strip-action]');
    assert.equal(btn.getAttribute('data-strip-action'), 'retry');
    assert.match(btn.textContent, /Retry/);
  } finally {
    v.unmount();
  }
});

// ---- (c) + (d) in the chat ----

// Layout from a real 1440 × 900 window: the field's top at 800, "New" 6 px above it (24 px box, top 771). The
// composer is pinned to the bottom, so its room pushes what is above the field (the Needs-you card) up.
const room = () => Number(document.querySelector('[data-new-tag-room]')?.dataset.newTagRoom ?? 0);
const rect = (top, hgt) => ({ top, bottom: top + hgt, height: hgt, left: 0, right: 40, width: 40, x: 0, y: top, toJSON() {} });
const realRect = dom.window.HTMLElement.prototype.getBoundingClientRect;
dom.window.HTMLElement.prototype.getBoundingClientRect = function () {
  if (this.matches?.('[data-new-tag="mention"]')) return this.classList.contains('hidden') ? rect(0, 0) : rect(771, 24);
  if (this.matches?.('[data-needs-you-strip]')) return rect(692 - room(), 100);
  if (this.querySelector?.(':scope > form[data-composer-form]')) return rect(680 - room(), 220 + room());
  if (this.matches?.('form[data-composer-form]')) return rect(800, 54);
  return realRect.call(this);
};
const chat = (strip) => ({
  title: 'ShopHelper', subtitle: 'Bakery helper',
  messages: [{ id: 'm1', sender_role: 'user', sender_id: 'u', text: 'Write this week’s special post: cardamom buns.', created_at: '2026-11-29T09:52:00Z' }],
  streamingText: '', streamingThinking: '', isStreaming: false, pendingApprovals: [],
  onSendMessage: () => {}, onResolveApproval: () => {}, onCancelDiscussion: () => {}, kwants: [], teams: [],
  needsYouStrip: strip,
});
const stripEl = (asks) => h(m.NeedsYouStrip, { asks, onAction: () => {}, onDismiss: async () => {} });

test('(c) desktop: "New" on "@" keeps 4 px clear of the Needs-you card above the field', () => {
  const v = mount(h(m.ChatView, chat(stripEl([blocked]))));
  try {
    const tag = v.host.querySelector('[data-new-tag="mention"]');
    assert.ok(tag, 'the tag shows');
    const card = v.host.querySelector('[data-needs-you-strip]').getBoundingClientRect();
    assert.equal(room(), 25, '792 (card bottom) + 4 - 771 (tag top)');
    assert.ok(tag.getBoundingClientRect().top >= card.bottom + 4, 'the tag top is 4 px below the card');
    const form = v.host.querySelector('form[data-composer-form]');
    assert.equal(form.previousElementSibling?.hasAttribute('data-new-tag-room'), true, 'the room sits right above the field');
  } finally {
    v.unmount();
  }
});

test('(d) the composer asks for the answer: placeholder "Answer ShopHelper…"; other stops keep "Message …"', () => {
  const v = mount(h(m.ChatView, chat(stripEl([blocked]))));
  try {
    assert.equal(v.host.querySelector('textarea[data-composer]').getAttribute('placeholder'), 'Answer ShopHelper…');
    v.render(h(m.ChatView, chat(stripEl([restart]))));
    assert.match(v.host.querySelector('textarea[data-composer]').getAttribute('placeholder'), /^Message/);
  } finally {
    v.unmount();
  }
});

test('(c) phone: "New" sits on the "@" column above the field (lift measured), and the card makes room too', () => {
  const real = window.matchMedia;
  window.matchMedia = globalThis.matchMedia = (q) => ({ matches: /max-width/.test(q), media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
  const realBtn = dom.window.HTMLButtonElement.prototype.getBoundingClientRect;
  dom.window.HTMLButtonElement.prototype.getBoundingClientRect = function () {
    return this.getAttribute('aria-label') === 'Mention a bot' ? rect(809, 44) : realBtn.call(this);
  };
  try {
    const v = mount(h(m.ChatView, chat(stripEl([blocked]))));
    try {
      const tag = v.host.querySelector('[data-new-tag="mention"]');
      assert.ok(tag?.closest('button[aria-label="Mention a bot"]'), 'phone: the tag stays on the "@" button');
      assert.match(tag.className, /bottom-\[calc\(100%\+var\(--kw-at-lift,9px\)\+4px\)\]/, 'above the field by the measured lift + 4 px');
      assert.equal(v.host.querySelector('form[data-composer-form]').style.getPropertyValue('--kw-at-lift'), '9px', '"@" 9 px below the field top');
      assert.equal(room(), 25, 'the card moves up so the tag keeps 4 px from it');
    } finally {
      v.unmount();
    }
  } finally {
    window.matchMedia = globalThis.matchMedia = real;
    dom.window.HTMLButtonElement.prototype.getBoundingClientRect = realBtn;
  }
});

// ---- Round 2 ----

test('(a) Rigel round 2: removeMemory/removeRoutine(…, true) ask the browser to keep the request alive; without it, no keepalive', async () => {
  const real = globalThis.fetch;
  const inits = [];
  globalThis.fetch = async (url, init = {}) => {
    inits.push({ url: String(url), method: init.method, keepalive: init.keepalive });
    return new Response('{}', { status: 200, headers: { 'Content-Type': 'application/json' } });
  };
  try {
    await m.continuityApi.removeMemory('shop', 'mem-1', true);
    await m.continuityApi.removeRoutine('rt-1', true);
    await m.continuityApi.removeMemory('shop', 'mem-2');
    await m.continuityApi.removeRoutine('rt-2', false);
  } finally {
    globalThis.fetch = real;
  }
  assert.equal(inits.length, 4);
  assert.deepEqual(inits.map((i) => i.method), ['DELETE', 'DELETE', 'DELETE', 'DELETE']);
  assert.deepEqual(inits.map((i) => i.keepalive), [true, true, undefined, undefined]);
});

const asPhone = (fn) => {
  const real = window.matchMedia;
  window.matchMedia = globalThis.matchMedia = (q) => ({ matches: /max-width/.test(q), media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
  try {
    return fn();
  } finally {
    window.matchMedia = globalThis.matchMedia = real;
  }
};

test('(c) Mira round 2: phone with the tools stacked under the text hides "New" and drops its room; back at rest, both return', () =>
  asPhone(() => {
    const v = mount(h(m.ChatView, chat(stripEl([blocked]))));
    try {
      const tag = () => v.host.querySelector('[data-new-tag="mention"]');
      const form = () => v.host.querySelector('form[data-composer-form]');
      assert.equal(form().dataset.stacked, 'false');
      assert.equal(room(), 25, 'at rest: room for the tag');
      assert.ok(!tag().classList.contains('hidden'));
      const ta = v.host.querySelector('textarea[data-composer]');
      m.flushSync(() => ta.focus());
      assert.equal(form().dataset.stacked, 'true', 'focused: the tools drop under the text');
      assert.ok(tag().classList.contains('hidden'), 'the tag hides');
      assert.equal(room(), 0, 'and its room goes');
      assert.equal(v.host.querySelector('[data-new-tag-room]'), null);
      m.flushSync(() => ta.blur());
      assert.equal(form().dataset.stacked, 'false');
      assert.ok(!tag().classList.contains('hidden'), 'back at rest: the tag returns');
      assert.equal(room(), 25, 'with its room');
    } finally {
      v.unmount();
    }
  }));

test('(d) Mira round 2: on a phone a long bot name reads just "Answer" (aria-label keeps the name); short names and desktop keep "Answer <bot>"', () => {
  const NAME = 'Booktun.ing Marketer'; // 20 characters, a real bot on the team
  assert.equal(NAME.length, 20);
  assert.equal(m.replyButtonLabel(NAME, true), 'Answer');
  assert.equal(m.replyButtonLabel(NAME, false), `Answer ${NAME}`);
  assert.equal(m.replyButtonLabel('ShopHelper', true), 'Answer ShopHelper');
  assert.equal(m.replyButtonLabel('Twelve Chars', true), 'Answer Twelve Chars', '12 still fits');
  const long = { ...blocked, kwant_name: NAME };
  for (const phone of [true, false]) {
    const v = mount(h(m.NeedsYouStrip, { asks: [long], onAction: () => {}, onDismiss: async () => {}, phone }));
    try {
      const go = v.host.querySelector('[data-strip-action="reply"]');
      assert.equal(go.textContent.trim(), phone ? 'Answer' : `Answer ${NAME}`);
      assert.equal(go.getAttribute('aria-label'), `Answer ${NAME}`);
      assert.match(v.host.querySelector('h2').textContent, /Booktun\.ing Marketer needs you/);
    } finally {
      v.unmount();
    }
  }
});
