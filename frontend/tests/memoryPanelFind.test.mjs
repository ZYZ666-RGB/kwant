// memory-panel-find (autonomy/memory-panel-find/brief.md): "Find a note" above a long Memory list, its count line,
// the no-match line and Escape; and an edited note listed at the top.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'KeyboardEvent', 'MouseEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {} });
g.IS_REACT_ACT_ENVIRONMENT = false;

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { MemoryPanel } from './src/components/MemoryPanel';
`);
const h = m.React.createElement;
const settle = (ms = 10) => new Promise((r) => setTimeout(r, ms));

const day = (d) => `2026-11-${String(d).padStart(2, '0')}T09:00:00Z`;
// Oldest first, as the API sends it. Note 2 (the flour supplier) was made early and edited today.
const notes = (n) =>
  Array.from({ length: n }, (_, i) => ({
    id: `m${i + 1}`,
    text: i === 1 ? 'Flour supplier: Mill & Co' : i === 5 ? 'Café hours: 7 to 15' : `Note number ${i + 1} about the bakery`,
    source: i % 3 ? 'agent' : 'user',
    pinned: i === 0,
    created_at: day(1 + Math.floor(i / 4)),
    updated_at: i === 1 ? day(28) : day(1 + Math.floor(i / 4)),
  }));
let list = notes(72);
g.fetch = g.window.fetch = async (url) => {
  if (String(url).endsWith('/memories')) return new Response(JSON.stringify(list), { status: 200, headers: { 'content-type': 'application/json' } });
  return new Response('{"error":"not found"}', { status: 404 });
};

async function mount() {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  m.flushSync(() => root.render(h(m.MemoryPanel, { kwantId: 'k1', kwantName: 'Bun' })));
  await settle(30);
  return { host, done: () => { root.unmount(); host.remove(); } };
}
const field = (host) => host.querySelector('[data-memory-find] input');
const rows = (host) => [...host.querySelectorAll('#memory-list > li')].map((li) => li.querySelector('p').textContent);
const countLine = (host) => host.querySelector('[data-memory-count]');
function type(input, value) {
  Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set.call(input, value);
  input.dispatchEvent(new window.Event('input', { bubbles: true }));
}

test('72 notes: the field shows, the pinned note leads and the edited note comes next', async () => {
  list = notes(72);
  const { host, done } = await mount();
  const f = field(host);
  assert.ok(f, 'Find a note is there');
  assert.equal(f.placeholder, 'Find a note');
  assert.equal(f.getAttribute('aria-label'), "Find a note in Bun's memory");
  assert.equal(rows(host).length, 72);
  assert.equal(rows(host)[0], 'Note number 1 about the bakery', 'pinned first');
  assert.equal(rows(host)[1], 'Flour supplier: Mill & Co', 'the edit is at the top of the rest, not row 70');
  assert.match(countLine(host).textContent, /72 of 100 · 1 of 10 pinned · pinned, then last changed first/);
  done();
});

test('typing filters (case and accents ignored), the count says so, no match has its line, Escape clears', async () => {
  list = notes(72);
  const { host, done } = await mount();
  const f = field(host);
  type(f, 'cafe');
  await settle();
  assert.deepEqual(rows(host), ['Café hours: 7 to 15']);
  assert.equal(countLine(host).textContent, '1 of 72 notes matches');
  assert.equal(countLine(host).getAttribute('role'), 'status');
  type(f, 'number 7');
  await settle();
  assert.equal(countLine(host).textContent, '4 of 72 notes match');
  type(f, 'MILL');
  await settle();
  assert.deepEqual(rows(host), ['Flour supplier: Mill & Co']);
  type(f, 'sourdough');
  await settle();
  assert.equal(rows(host).length, 0);
  assert.match(host.textContent, /No note matches “sourdough”\./);
  assert.equal(countLine(host).textContent, '0 of 72 notes match');
  assert.equal(countLine(host).previousElementSibling, f.closest('[data-memory-find]'));
  const esc = new window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
  f.dispatchEvent(esc);
  await settle();
  assert.equal(esc.defaultPrevented, true, 'Escape cleared the search, so the panel stays open');
  assert.equal(f.value, '');
  assert.equal(rows(host).length, 72);
  const again = new window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
  f.dispatchEvent(again);
  assert.equal(again.defaultPrevented, false, 'on an empty field Escape goes on to close the panel as before');
  done();
});

test('the clear button empties the field; 8 notes or fewer: no field', async () => {
  list = notes(72);
  const one = await mount();
  type(field(one.host), 'flour');
  await settle();
  const clear = one.host.querySelector('[aria-label="Clear the search"]');
  assert.ok(clear);
  clear.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
  await settle();
  assert.equal(field(one.host).value, '');
  assert.equal(rows(one.host).length, 72);
  one.done();
  list = notes(8);
  const few = await mount();
  assert.equal(field(few.host), null);
  assert.equal(rows(few.host).length, 8);
  few.done();
  list = notes(9);
  const nine = await mount();
  assert.ok(field(nine.host));
  nine.done();
});
