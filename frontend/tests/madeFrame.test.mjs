// pa12 P1: the frame page's static half (autonomy/pocket-apps/pa12/P1/brief.md). The guest CSP in the fake server is
// guest.rs's own (G2: frame-src 'self', object-src 'none', worker-src 'self'); the view keeps L5's numeric version and
// P1's `custom`/`by`/`from`; the frame is handed only the pocket/1 keys; the frame's attributes are exactly the three;
// the fake app document is versions.rs's (same prelude, same hashes). The browser half is guest/e2e/made-frame.mjs.
import './pinLocale.mjs';
import assert from 'node:assert/strict';
import test from 'node:test';
import { createHash } from 'node:crypto';
import { JSDOM } from 'jsdom';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';
import { CSP } from '../guest/fake/views.mjs';
import { appDocument, serveApp, PRELUDE } from '../guest/fake/made-app.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/p/made-custom' });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'SVGElement', 'MessageEvent']) {
  if (k in dom.window) Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
const m = await loadBundled(`
  export { madeFrom } from './guest/src/made/view';
  export { stateFor, messageSize, FRAME_ATTRS, AppFrame, MAX_MESSAGE, MAX_PER_SECOND, phoneStrip, screenStrip, stoppedPanel, updatedLine } from './guest/src/made/frame';
`);
const rs = (p) => readFileSync(new URL(`../../${p}`, import.meta.url), 'utf8');

test('G2: the fake server serves guest.rs CSP, which names frames, objects and workers', () => {
  const rust = rs('src/pocket/guest.rs').match(/pub const CSP: &str =\s*"([^"]+)";/)[1];
  assert.equal(CSP, rust);
  const parts = CSP.split('; ');
  for (const d of ["frame-src 'self'", "object-src 'none'", "worker-src 'self'", "frame-ancestors 'none'", "default-src 'self'"]) assert.ok(parts.includes(d), d);
});

test('view: L5 numeric version, custom surfaces, by and from', () => {
  const env = (app) => ({ api: 'pocket/1', version: 1, viewer: 'guest', pocket: { kit: 'made' }, view: { title: 'T', blocks: [], app } });
  const v = m.madeFrom(env({ version: 3, custom: ['phone', 'screen', 'remote', 7], by: 'Oleks', from: 'file' })).view;
  assert.equal(v.version, '3');
  assert.deepEqual(v.custom, ['phone', 'screen']);
  assert.equal(v.by, 'Oleks');
  assert.equal(v.from, 'file');
  const w = m.madeFrom(env({ version: 0, custom: 'phone', from: 'evil' })).view;
  assert.equal(w.version, '');
  assert.deepEqual(w.custom, []);
  assert.equal(w.by, null);
  assert.equal(w.from, 'bot');
});

test('bridge: the frame gets only type/api/version/viewer/pocket/me/view', () => {
  const s = m.stateFor({ api: 'pocket/1', version: 2, viewer: 'guest', pocket: {}, me: { id: 'g1' }, view: {}, notices: ['x'], key: 'secret', type: 'other' });
  assert.deepEqual(Object.keys(s).sort(), ['api', 'me', 'pocket', 'type', 'version', 'view', 'viewer']);
  assert.equal(s.type, 'state');
  assert.equal(m.stateFor(null), null);
  assert.equal(m.stateFor([1]), null);
  assert.deepEqual(m.FRAME_ATTRS, { sandbox: 'allow-scripts', allow: '', referrerpolicy: 'no-referrer' });
  assert.equal(m.MAX_MESSAGE, 4096);
  assert.equal(m.MAX_PER_SECOND, 10);
});

test('bridge: message size is bounded before any stringify (P1/qa.md F1)', () => {
  const ok = { type: 'act', name: 'vote', body: { collection: 'picks', values: { pick: 's2' } } };
  assert.equal(m.messageSize(ok), JSON.stringify(ok).length);
  const t0 = Date.now();
  assert.equal(m.messageSize({ type: 'act', body: { a: new Array(2 ** 26) } }), Infinity, 'sparse huge array');
  assert.ok(Date.now() - t0 < 100, 'refused without walking it');
  assert.equal(m.messageSize({ a: [1, , 3] }), Infinity, 'holes');
  assert.equal(m.messageSize({ a: new ArrayBuffer(8) }), Infinity, 'ArrayBuffer');
  assert.equal(m.messageSize({ a: new Map() }), Infinity, 'Map');
  assert.equal(m.messageSize({ a: new Date(0) }), Infinity, 'Date');
  assert.equal(m.messageSize({ a: NaN }), Infinity, 'NaN');
  assert.equal(m.messageSize({ a: 'x'.repeat(5000) }), Infinity, 'long string');
  let deep = {};
  for (let i = 0; i < 10; i++) deep = { d: deep };
  assert.equal(m.messageSize(deep), Infinity, 'deeper than 8');
  assert.equal(m.messageSize({ a: Array.from({ length: 1001 }, () => 0) }), Infinity, 'over 1000 items');
  const cyc = {};
  cyc.self = cyc;
  assert.equal(m.messageSize(cyc), Infinity, 'cycle');
  assert.equal(m.messageSize({ a: 1n }), Infinity, 'BigInt');
});

test('frame: built with exactly the three attributes, src set last; destroy removes it', () => {
  const f = new m.AppFrame('/p/c/app/3/phone', 'phone', 'Book swap', { act: async () => null, stopped: () => {}, opened: () => {} });
  const names = [...f.el.attributes].map((a) => a.name);
  assert.deepEqual(names, ['sandbox', 'allow', 'referrerpolicy', 'title', 'class', 'src']);
  assert.ok(!f.el.getAttribute('sandbox').includes('same-origin'));
  document.body.append(f.el);
  f.destroy();
  assert.equal(f.el.isConnected, false);
  assert.equal(f.alive, false);
});

test('words: the strip, the stopped panel and the update line', () => {
  assert.equal(m.phoneStrip('Oleks', 'bot').textContent, "Made by Oleks's bot.Never type a password here.");
  assert.equal(m.phoneStrip(null, 'bot').textContent, "Made by the host's bot.Never type a password here.");
  assert.equal(m.phoneStrip('Oleks', 'file').textContent, 'From an app file Oleks added.Never type a password here.');
  assert.equal(m.screenStrip('Oleks', 'bot').textContent, "Made by Oleks's bot");
  assert.equal(m.phoneStrip('<b>x</b>', 'bot').querySelectorAll('b b').length, 0, 'a name is text');
  const s = m.stoppedPanel('Oleks');
  assert.equal(s.getAttribute('role'), 'alert');
  assert.equal(s.textContent, "This app stopped: it tried something it isn't allowed to.kwant closed it. Nothing else on this page changed.");
  assert.equal(m.stoppedPanel(null).textContent, s.textContent, 'the same sentence with or without a host name');
  assert.equal(m.updatedLine(null), "The host's bot updated this app.");
});

test('fake app document: versions.rs prelude and hash-only policy; only for an iframe and the live version', () => {
  const { doc, csp } = appDocument('phone');
  const sha = createHash('sha256').update(PRELUDE, 'utf8').digest('base64');
  assert.ok(doc.includes(`<script>${PRELUDE}</script>`));
  assert.ok(csp.startsWith('sandbox allow-scripts;'));
  assert.ok(csp.includes(`'sha256-${sha}'`));
  assert.ok(!/unsafe|\*/.test(csp));
  const box = { appLive: { version: 3, custom: ['phone'] } };
  assert.ok(serveApp(box, '3', 'phone', 'iframe'));
  assert.equal(serveApp(box, '3', 'phone', 'document'), null);
  assert.equal(serveApp(box, '2', 'phone', 'iframe'), null);
  assert.equal(serveApp(box, '3', 'screen', 'iframe'), null);
  assert.equal(serveApp(box, '03', 'phone', 'iframe'), null);
});
