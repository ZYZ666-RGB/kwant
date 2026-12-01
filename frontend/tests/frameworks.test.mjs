// df6a Frameworks picker (autonomy/frameworks-ui-picker/brief.md, Pixel): the card in Settings › This space,
// the picker sheet (PUT /api/teams/:id/framework, Save vs Use {Framework}, the failed-save line) and the words.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_demo', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = g.window.matchMedia || ((q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {} }));
g.IS_REACT_ACT_ENVIRONMENT = false;

const KWANT = {
  id: 'kwant', name: 'kwant default', available: true, best_for: 'Quick changes and small teams. A short plan, then build.',
  steps: [{ id: 'plan', label: 'Plan', role_id: 'lead', asks_person: true }, { id: 'build', label: 'Build', role_id: 'dev', asks_person: false }],
  short_steps: null, roles: [{ role_id: 'lead', label: 'Lead' }, { role_id: 'dev', label: 'Developer' }, { role_id: 'qa', label: 'QA' }],
  files_line: 'Writes no extra files. The plan stays in the chat.', source_line: null, cost_line: 'the baseline',
};
const BMAD = {
  id: 'bmad', name: 'BMad Method', available: true, best_for: 'Bigger features.', steps: [{ id: 'brief', label: 'Brief', role_id: 'analyst', asks_person: true }, { id: 'build', label: 'Build', role_id: 'dev', asks_person: false }],
  short_steps: ['build'], roles: [{ role_id: 'analyst', label: 'Analyst' }, { role_id: 'dev', label: 'Developer' }, { role_id: 'ux', label: 'UX designer' }],
  files_line: 'Writes its files in _bmad-output/.', source_line: 'Compatible with BMad Method v7', cost_line: null,
};
const STUB = { id: 'openspec', name: 'OpenSpec', available: false, best_for: '', steps: [], short_steps: null, roles: [], files_line: null, source_line: 'x', cost_line: null };

let server;
const roots = [];
g.fetch = g.window.fetch = async (url, init = {}) => {
  const u = String(url).split('?')[0];
  const method = init.method ?? 'GET';
  const body = init.body ? JSON.parse(init.body) : undefined;
  server.calls.push([method, u, body]);
  const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
  if (u === '/api/frameworks') return server.listFails ? json({ error: 'down' }, 500) : json([KWANT, BMAD, STUB]);
  if (u.endsWith('/dev_mode')) return json({ on: server.devOn, repo: 'a/b', branch: null, deploy_hint: null, backup_command: null, last_seen_sha: null, polled_at: null, poll_error: null, calls_today: null, calls_cap: null });
  if (u.startsWith('/api/spaces/') && u.endsWith('/framework')) return json({ space_id: 'spc_demo', default_framework_id: method === 'PUT' ? body.default_framework_id : 'kwant' });
  if (u.startsWith('/api/teams/') && method === 'PUT') {
    if (server.putStatus === 400) return json({ error: 'stop_mode "x" must be "every", "before_build" or "never".' }, 400);
    if (server.putStatus === 403) return json({ error: 'person_only' }, 403);
    return json({ id: 't1', name: 'web', framework_id: body.framework_id ?? 'kwant', stop_mode: body.stop_mode ?? 'before_build', hats: [], missing_roles: [], previous: { framework_id: 'kwant', stop_mode: 'before_build' } });
  }
  return json({});
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export * from './src/frameworks';
  export { FrameworkSettings, FrameworkSheet } from './src/components/FrameworkSettings';
  export { devStore } from './src/devMode';
`);
const { React, createRoot } = m;
const h = React.createElement;
const settle = async (n = 12) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const reset = (over = {}) => {
  server = { calls: [], devOn: true, putStatus: 200, listFails: false, ...over };
  m.frameworksApi.reset();
  m.devStore._reset();
  localStorage.clear();
  while (roots.length) roots.pop().unmount();
  document.body.innerHTML = '';
};
const mount = async (el) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  roots.push(root);
  root.render(el);
  await settle();
  return host;
};
const click = async (el) => {
  el.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};
const puts = () => server.calls.filter(([meth, u]) => meth === 'PUT' && u.startsWith('/api/teams/')).map(([, u, b]) => [u, b]);

const team = { id: 't1', name: 'web', lead_kwant_id: 'b1', repo_url: 'https://github.com/acme/web', framework_id: 'kwant', stop_mode: 'before_build', hats: [{ bot_id: 'b1', role_ids: ['lead'] }, { bot_id: 'b2', role_ids: ['dev'] }, { bot_id: 'b3', role_ids: ['dev'] }], missing_roles: [] };
const bots = [{ id: 'b1', name: 'Otto', avatar_sprite: 'tech_lead' }, { id: 'b2', name: 'Pip', avatar_sprite: 'frontend' }, { id: 'b3', name: 'Bea', avatar_sprite: 'backend' }];

test('words: stop lines, step line, Coming later, Save vs Use, changed body', () => {
  assert.equal(m.STOP_LINE.never, 'Stops only to merge');
  assert.equal(m.stepLine(BMAD), 'Brief → Build');
  assert.equal(m.stepLine(BMAD, BMAD.short_steps), 'Build');
  assert.equal(m.comingLater([KWANT, STUB]), 'Coming later: OpenSpec');
  assert.equal(m.comingLater([KWANT]), null);
  const cur = { framework_id: 'kwant', stop_mode: 'before_build' };
  assert.equal(m.changedBody(cur, cur), null);
  assert.deepEqual(m.changedBody(cur, { framework_id: 'kwant', stop_mode: 'never' }), { stop_mode: 'never' });
  assert.equal(m.primaryLabel({ stop_mode: 'never' }, 'kwant default'), 'Save');
  assert.equal(m.primaryLabel({ framework_id: 'bmad' }, 'BMad Method'), 'Use BMad Method');
  assert.equal(m.primaryLabel(null, 'kwant default'), 'Use kwant default');
});

test('who does what groups bots with the same roles, the lead first', () => {
  const lines = m.hatLines(KWANT, team.hats, 'b1');
  assert.deepEqual(lines.map((l) => [l.bot_ids, l.lead, l.roles]), [[['b1'], true, 'Lead'], [['b2', 'b3'], false, 'Developer']]);
});

test('coding teams: from the Coding ready team or with a repo link', () => {
  assert.equal(m.isCodingTeam({ created_from_template: 'coding' }), true);
  assert.equal(m.isCodingTeam({ repo_url: 'https://github.com/a/b' }), true);
  assert.equal(m.isCodingTeam({ created_from_template: 'sales' }), false);
});

test('card: one row per coding team with its Framework and stop line, the select, nothing while Dev mode is off', async () => {
  reset();
  const other = { id: 't2', name: 'sales', lead_kwant_id: 'b1', created_from_template: 'sales' };
  let host = await mount(h(m.FrameworkSettings, { spaceId: 'spc_demo', teams: [team, other], bots }));
  const rows = host.querySelectorAll('[data-framework-team]');
  assert.equal(rows.length, 1, 'only the coding team');
  assert.match(rows[0].textContent, /web.*kwant default · Stops before building/);
  assert.equal(rows[0].querySelector('b')?.textContent, 'kwant default', 'Mira fix 4: the Framework name is bold');
  assert.equal(host.querySelector('#fw-default').value, 'kwant');
  assert.ok(host.querySelector('[data-new-tag="frameworks"]'), 'New sticker until the first sheet open');
  await click(rows[0].querySelector('button'));
  assert.ok(document.querySelector('[data-framework-sheet]'));
  assert.equal(localStorage.getItem('kwant:new:0.10.3:frameworks') !== null, true, 'opening the sheet marks it seen');

  reset({ devOn: false });
  host = await mount(h(m.FrameworkSettings, { spaceId: 'spc_demo', teams: [team], bots }));
  assert.equal(host.querySelector('[data-framework-settings]'), null);
});

test('card: no coding teams and a failed list', async () => {
  reset();
  let host = await mount(h(m.FrameworkSettings, { spaceId: 'spc_demo', teams: [], bots, onNewTeam: () => {} }));
  assert.match(host.querySelector('[data-framework-state="empty"]').textContent, /No coding teams yet\.Add a Coding team and pick its Framework here\.\s*Add a Coding team/);
  reset({ listFails: true });
  host = await mount(h(m.FrameworkSettings, { spaceId: 'spc_demo', teams: [team], bots }));
  assert.match(host.querySelector('[data-framework-state="error"]').textContent, /Can’t load Frameworks/);
});

const openSheet = async (save) => {
  let closed = 0;
  await mount(h(m.FrameworkSheet, { team, frameworks: [KWANT, BMAD, STUB], bots, onClose: () => closed++, ...(save ? { save } : {}) }));
  const sheet = document.querySelector('[data-framework-sheet]');
  return { sheet, closed: () => closed };
};

test('sheet: Framework cards, Coming later line, 3 stop cards with Before building checked, who does what', async () => {
  reset();
  const { sheet } = await openSheet();
  assert.equal(sheet.querySelector('h2').textContent, 'Framework for web');
  assert.deepEqual([...sheet.querySelectorAll('[data-framework-card]')].map((c) => c.dataset.frameworkCard), ['kwant', 'bmad'], 'unavailable ones are not cards');
  assert.equal(sheet.querySelector('[data-coming-later]').textContent, 'Coming later: OpenSpec');
  assert.deepEqual([...sheet.querySelectorAll('[data-stop-card]')].map((c) => c.dataset.stopCard), ['every', 'before_build', 'never']);
  assert.equal(sheet.querySelector('input[name="fw-stop"]:checked').value, 'before_build');
  assert.match(sheet.querySelector('[data-framework-card="kwant"]').textContent, /Otto \(lead\): Lead.*Pip and Bea: Developer/);
  assert.match(sheet.querySelector('[data-framework-card="bmad"]').textContent, /Cost: Not measured yet/);
  // Mira fix 6: the other cards name the roles and say the lead covers the gaps.
  assert.match(sheet.querySelector('[data-framework-card="bmad"]').textContent, /Roles: .+\. The lead covers any role nobody on web has\./);
  // Mira fix 3: a hat line shows every named bot's avatar (up to 3).
  const pipBea = [...sheet.querySelectorAll('[data-framework-card="kwant"] li')].find((li) => /Pip and Bea/.test(li.textContent));
  assert.equal(pipBea.querySelector('span.shrink-0').children.length, 2, 'Pip and Bea each get an avatar');
  // Mira fix 1: "· Default" is one no-wrap piece beside the title.
  const def = [...sheet.querySelectorAll('[data-stop-card="before_build"] span')].find((el) => el.textContent === '· Default');
  assert.ok(def && def.className.includes('whitespace-nowrap'), '· Default never splits');
  assert.equal(sheet.querySelector('[data-framework-save]').textContent, 'Use kwant default');
});

test('sheet: a stop-only change says Save and PUTs only stop_mode', async () => {
  reset();
  const { sheet, closed } = await openSheet();
  await click(sheet.querySelector('input[name="fw-stop"][value="never"]'));
  const btn = sheet.querySelector('[data-framework-save]');
  assert.equal(btn.textContent, 'Save');
  await click(btn);
  assert.deepEqual(puts(), [['/api/teams/t1/framework', { stop_mode: 'never' }]]);
  assert.equal(closed(), 1, 'closes after saving');
});

test('sheet: picking another Framework says Use {Framework} and PUTs framework_id', async () => {
  reset();
  const { sheet } = await openSheet();
  await click(sheet.querySelector('input[name="fw-framework"][value="bmad"]'));
  assert.equal(sheet.querySelector('[data-framework-save]').textContent, 'Use BMad Method');
  await click(sheet.querySelector('[data-framework-save]'));
  assert.deepEqual(puts(), [['/api/teams/t1/framework', { framework_id: 'bmad' }]]);
});

for (const status of [400, 403]) {
  test(`sheet: a ${status} shows "Couldn’t save. Try again." and the sheet stays open`, async () => {
    reset({ putStatus: status });
    const { sheet, closed } = await openSheet();
    await click(sheet.querySelector('input[name="fw-stop"][value="every"]'));
    await click(sheet.querySelector('[data-framework-save]'));
    const line = sheet.querySelector('[data-framework-error]');
    assert.ok(line, 'error line');
    assert.equal(line.getAttribute('role'), 'alert');
    assert.match(line.textContent, /^Couldn’t save\. Try again\./);
    if (status === 400) assert.match(line.textContent, /must be "every"/);
    else assert.match(line.textContent, /Only you can change this/);
    assert.equal(closed(), 0);
    assert.equal(sheet.querySelector('[data-framework-save]').disabled, false, 'can try again');
  });
}

test('sheet: saving shows Saving… and disables the button', async () => {
  reset();
  let release;
  const save = () => new Promise((r) => (release = r));
  const { sheet } = await openSheet(save);
  await click(sheet.querySelector('input[name="fw-stop"][value="every"]'));
  await click(sheet.querySelector('[data-framework-save]'));
  const btn = sheet.querySelector('[data-framework-save]');
  assert.equal(btn.textContent, 'Saving…');
  assert.equal(btn.disabled, true);
  release({ framework_id: 'kwant', stop_mode: 'every', hats: [], missing_roles: [], previous: null });
  await settle();
});
