// 0.10.0 pocket-default-on (release-0100/copy-pocket-default-on.md (a), Mira): the Pocket apps switch in
// Settings › All spaces › Bots. On, off and a kit list each have their own hint (kit names, never ids); a flip
// saves at once with only `pocket_apps`, a failed save puts the switch back with a rose line, and turning it
// off while pockets are open says how many guests can't play.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'Event', 'MouseEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
localStorage.setItem('kwnt_sfx_muted', 'true');
// The app wraps window.fetch when it loads; every call goes through `impl`, which each test's server sets.
let impl = async () => ({ ok: false, status: 404, json: async () => ({}) });
dom.window.fetch = (...a) => impl(...a);
g.fetch = (...a) => impl(...a);

const b = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { PocketAppsSetting } from './src/components/SettingsModal';
  export * from './src/pocketSetting';
`);

const KITS = ['quiz', 'santa', 'gather', 'wall', 'desk', 'queue'];
const settle = async () => {
  for (let i = 0; i < 12; i++) await new Promise((r) => setTimeout(r, 0));
};
const pocket = (code, over = {}) => ({ code, kit: 'santa', title: code, state: 'open', opens_at: null, closes_at: null, ended_at: null, expires_at: null, players: 3, max_players: null, needs_pin: false, retention: null, ...over });

/** A fake server: `/api/pockets` lists `pockets`; `/api/settings` answers `saveStatus` (or throws for 0). */
function server({ pockets = [], saveStatus = 200 } = {}) {
  const calls = [];
  impl = async (url, init = {}) => {
    const u = String(url);
    calls.push({ url: u, method: init.method ?? 'GET', body: init.body ? JSON.parse(init.body) : undefined });
    const json = (status, body) => ({ ok: status < 400, status, json: async () => body });
    if (u.startsWith('/api/pockets')) return json(200, { enabled: true, pocket_port: 8788, kits: KITS, pockets });
    if (u.startsWith('/api/settings')) {
      if (saveStatus === 0) throw new TypeError('Failed to fetch');
      return saveStatus === 200 ? json(200, { status: 'saved' }) : json(saveStatus, { error: 'Could not save pocket_apps' });
    }
    return json(404, {});
  };
  return calls;
}

async function mount(value, kits = KITS) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = b.createRoot(host);
  root.render(b.React.createElement(b.PocketAppsSetting, { value, kits }));
  await settle();
  const sw = () => host.querySelector('[role="switch"]');
  return {
    host,
    sw,
    text: () => host.textContent.replace(/\s+/g, ' ').trim(),
    hint: () => host.querySelector('#pocket-apps-hint').textContent,
    click: async (sel = '[role="switch"]') => {
      const el = host.querySelector(sel);
      assert.ok(el, `no ${sel}`);
      el.dispatchEvent(new dom.window.MouseEvent('click', { bubbles: true }));
      await settle();
    },
    done: () => {
      root.unmount();
      host.remove();
    },
  };
}

test('on: the switch is on, labelled and described as Mira wrote it', async () => {
  server();
  const v = await mount('on');
  assert.equal(v.sw().getAttribute('aria-checked'), 'true');
  assert.equal(v.sw().getAttribute('aria-labelledby'), 'pocket-apps-label');
  assert.equal(v.sw().getAttribute('aria-describedby'), 'pocket-apps-hint');
  assert.equal(v.host.querySelector('#pocket-apps-label').textContent, 'Pocket apps');
  assert.equal(v.hint(), 'Guests join your quizzes, Secret Santas and other pocket apps from their phones, with no account. Off, guests can’t join and bots can’t make pocket apps.');
  assert.equal(v.host.querySelector('[data-pocket-all-on]'), null);
  assert.equal(v.host.querySelector('.holo, [data-sticker]'), null, 'a plain row, no sticker');
  v.done();
});

test('off: the switch is off with the off hint, and nothing else under it', async () => {
  const calls = server();
  const v = await mount('off');
  assert.equal(v.sw().getAttribute('aria-checked'), 'false');
  assert.equal(v.hint(), 'Off: guests can’t join and bots can’t make pocket apps. Turn on to let guests join from their phones.');
  assert.equal(v.host.querySelector('[role="status"]'), null);
  assert.equal(calls.filter((c) => c.url.startsWith('/api/pockets')).length, 0, 'no pockets to count while off');
  v.done();
});

test('a kit list shows on, names the kits in build order with user names, and Turn all on sends on', async () => {
  const calls = server();
  const v = await mount('santa,quiz');
  assert.equal(v.sw().getAttribute('aria-checked'), 'true');
  assert.equal(v.hint(), 'Only Quiz and Secret Santa are on. Guests can join those from their phones; bots can’t make other pocket apps.');
  for (const id of ['santa', 'quiz']) assert.ok(!new RegExp(`\\b${id}\\b`).test(v.text()), `raw id ${id} shows`);
  await v.click('[data-pocket-all-on]');
  assert.deepEqual(calls.filter((c) => c.method === 'POST').map((c) => [c.url, c.body]), [['/api/settings', { pocket_apps: 'on' }]]);
  assert.equal(v.host.querySelector('[data-pocket-all-on]'), null);
  assert.match(v.hint(), /^Guests join your quizzes/);
  v.done();
});

test('kit names: one is "is", three join with commas and "and", never ids', () => {
  assert.equal(b.pocketHint('santa', KITS), 'Only Secret Santa is on. Guests can join those from their phones; bots can’t make other pocket apps.');
  assert.equal(b.pocketHint('wall,gather,desk', KITS), 'Only Sign-up, Photo wall and Guest Guide are on. Guests can join those from their phones; bots can’t make other pocket apps.');
  assert.equal(b.pocketHint('queue', KITS), 'Only Queue ticket is on. Guests can join those from their phones; bots can’t make other pocket apps.');
  assert.equal(b.pocketSwitchState(''), 'off');
  assert.equal(b.pocketSwitchState('ON'), 'on');
});

test('flipping saves at once with only pocket_apps, off then on', async () => {
  const calls = server();
  const v = await mount('on');
  await v.click();
  assert.equal(v.sw().getAttribute('aria-checked'), 'false');
  await v.click();
  assert.equal(v.sw().getAttribute('aria-checked'), 'true');
  const posts = calls.filter((c) => c.method === 'POST');
  assert.deepEqual(posts.map((c) => c.body), [{ pocket_apps: 'off' }, { pocket_apps: 'on' }]);
  assert.ok(posts.every((c) => c.url === '/api/settings'));
  v.done();
});

test('from a kit list, flipping off stores off (the list is not kept)', async () => {
  const calls = server();
  const v = await mount('quiz');
  await v.click();
  assert.deepEqual(calls.filter((c) => c.method === 'POST').map((c) => c.body), [{ pocket_apps: 'off' }]);
  v.done();
});

for (const [why, status] of [['a 500', 500], ['no answer', 0]]) {
  test(`a failed save (${why}) puts the switch back and says so in rose`, async () => {
    server({ saveStatus: status, pockets: [pocket('a1')] });
    const v = await mount('on');
    await v.click();
    assert.equal(v.sw().getAttribute('aria-checked'), 'true', 'rolled back to on');
    const err = v.host.querySelector('#pocket-apps-error');
    assert.equal(err.textContent, 'Couldn’t save. Pocket apps are still on. Try again.');
    assert.match(err.className, /text-rose-300/);
    assert.equal(v.host.querySelector('#pocket-apps-warn'), null, 'no amber line once it is back on');
    v.done();
    const off = await mount('off');
    await off.click();
    assert.equal(off.sw().getAttribute('aria-checked'), 'false');
    assert.equal(off.host.querySelector('#pocket-apps-error').textContent, 'Couldn’t save. Pocket apps are still off. Try again.');
    off.done();
  });
}

test('a kit list that fails to save goes back to the kit list', async () => {
  server({ saveStatus: 500 });
  const v = await mount('santa');
  await v.click();
  assert.equal(v.sw().getAttribute('aria-checked'), 'true');
  assert.match(v.hint(), /^Only Secret Santa is on/);
  assert.equal(v.host.querySelector('#pocket-apps-error').textContent, 'Couldn’t save. Pocket apps are still on. Try again.');
  v.done();
});

test('turning it off with open pockets shows the amber line with the count, until it is turned back on', async () => {
  server({ pockets: [pocket('a1'), pocket('a2', { kit: 'quiz' }), pocket('gone', { state: 'ended', ended_at: '2026-11-28T10:00:00Z' })] });
  const v = await mount('on');
  assert.equal(v.host.querySelector('#pocket-apps-warn'), null, 'nothing while on');
  await v.click();
  const warn = v.host.querySelector('#pocket-apps-warn');
  assert.equal(warn.textContent, 'Guests in 2 open pocket apps can’t play until you turn this back on.');
  assert.equal(warn.getAttribute('role'), 'status');
  assert.match(warn.className, /text-amber-300/);
  assert.equal(v.sw().getAttribute('aria-describedby'), 'pocket-apps-hint pocket-apps-warn');
  await v.click();
  assert.equal(v.host.querySelector('#pocket-apps-warn'), null);
  assert.equal(v.sw().getAttribute('aria-describedby'), 'pocket-apps-hint');
  v.done();
});

test('one open pocket is "1 open pocket app"; none means no line; an unknown count says it plainly', async () => {
  server({ pockets: [pocket('a1')] });
  let v = await mount('on');
  await v.click();
  assert.equal(v.host.querySelector('#pocket-apps-warn').textContent, 'Guests in 1 open pocket app can’t play until you turn this back on.');
  v.done();
  server({ pockets: [] });
  v = await mount('on');
  await v.click();
  assert.equal(v.host.querySelector('#pocket-apps-warn'), null);
  v.done();
  assert.equal(b.pocketOffWarning(null), 'Guests in open pocket apps can’t play until you turn this back on.');
});

test('B1: the frontend fallback points at Settings › All spaces › Bots', () => {
  const src = readFileSync(new URL('../src/pocketApi.ts', import.meta.url), 'utf8');
  assert.match(src, /pocket_apps_off: 'Pocket apps are off\. Turn them on in Settings › All spaces › Bots\.'/);
});

test('the dialog renders the row under "Bots can use their own tools" and leaves pocket_apps out of its Save', () => {
  const src = readFileSync(new URL('../src/components/SettingsModal.tsx', import.meta.url), 'utf8');
  const tools = src.indexOf('id="agent-tools-label"');
  const row = src.indexOf('<PocketAppsSetting');
  const next = src.indexOf('data-testid="proactive-settings"');
  assert.ok(tools > 0 && row > tools && row < next, 'right under the tools row');
  const save = src.slice(src.indexOf('const handleSave'), src.indexOf('const handleSave') + 4000);
  assert.ok(!/pocket_apps/.test(save), 'the server answers pocket_apps alone, so Save must not send it');
});
