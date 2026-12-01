// df6a QA F1 (Rigel): the Framework sheet is portalled out of Manage team, but its submit must not reach Manage team's form.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';
const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_demo', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window','document','navigator','HTMLElement','HTMLInputElement','Element','Node','Event','MouseEvent','KeyboardEvent','FocusEvent','requestAnimationFrame','cancelAnimationFrame','getComputedStyle','localStorage','sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = g.window.matchMedia || ((q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {} }));
g.IS_REACT_ACT_ENVIRONMENT = false;
const calls = [];
const KW = { id:'kwant', name:'kwant default', available:true, best_for:'x', steps:[], short_steps:null, roles:[], files_line:null, source_line:null, cost_line:null };
const BM = { ...KW, id:'bmad', name:'BMad Method' };
g.fetch = g.window.fetch = async (url, init = {}) => {
  const u = String(url).split('?')[0]; const method = init.method ?? 'GET';
  calls.push([method, u, init.body]);
  const json = (b, s = 200) => new Response(JSON.stringify(b), { status: s, headers: { 'Content-Type': 'application/json' } });
  if (u === '/api/frameworks') return json([KW, BM]);
  if (u.startsWith('/api/teams/') && method === 'PUT') return json({ framework_id: 'bmad', stop_mode: 'before_build', hats: [], missing_roles: [], previous: null });
  return json({});
};
const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { ManageTeamModal } from './src/components/ManageTeamModal';
  export { frameworksApi } from './src/frameworks';
  export { devStore } from './src/devMode';
`);
const settle = async (n = 15) => { for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0)); };
const TEAM = { id:'t1', name:'web', lead_kwant_id:'k1', member_kwants:['k1'], created_from_template:'coding', framework_id:'kwant', stop_mode:'before_build' };
const renderModal = (updates = [], onClose = () => {}) => {
  const host = document.createElement('div'); document.body.appendChild(host);
  const root = m.createRoot(host);
  root.render(m.React.createElement(m.ManageTeamModal, { isOpen:true, team: TEAM, kwants:[{id:'k1',name:'Ada',avatar_sprite:'tech_lead'}], onClose, onUpdateTeam: async (id, b)=>{updates.push([id,b])}, onDeleteTeam: async()=>{} }));
  return () => { root.unmount(); host.remove(); };
};
// Mira fix 2: Frameworks are a Dev mode feature, so Manage team hides the row while Dev mode is off.
test('Manage team has no Framework row while Dev mode is off', async () => {
  m.devStore._reset(); m.devStore.setCurrent('spc_demo');
  const done = renderModal(); await settle();
  assert.equal(document.querySelector('[data-team-framework-row]'), null, 'no row with Dev mode off');
  m.devStore.setOn('spc_demo', true); await settle();
  assert.ok(document.querySelector('[data-team-framework-row]'), 'the row appears when Dev mode turns on');
  done();
});
test('saving the Framework sheet inside Manage team must not also save the team', async () => {
  m.devStore._reset(); m.devStore.setCurrent('spc_demo'); m.devStore.setOn('spc_demo', true);
  const updates = []; let closed = 0;
  const host = document.createElement('div'); document.body.appendChild(host);
  const team = { id:'t1', name:'web', lead_kwant_id:'k1', member_kwants:['k1'], created_from_template:'coding', framework_id:'kwant', stop_mode:'before_build' };
  m.createRoot(host).render(m.React.createElement(m.ManageTeamModal, { isOpen:true, team, kwants:[{id:'k1',name:'Ada',avatar_sprite:'tech_lead'}], onClose:()=>{closed++}, onUpdateTeam: async (id, b)=>{updates.push([id,b])}, onDeleteTeam: async()=>{} }));
  await settle();
  const row = document.querySelector('[data-team-framework-row]');
  assert.ok(row, 'row shows');
  row.querySelector('button').dispatchEvent(new MouseEvent('click', { bubbles: true })); await settle();
  const sheet = document.querySelector('[data-framework-sheet]'); assert.ok(sheet, 'sheet open');
  const bm = sheet.querySelector('input[value="bmad"]'); bm.click(); await settle();
  const save = sheet.querySelector('[data-framework-save]');
  save.click(); await settle(30);
  assert.equal(updates.length, 0, 'the sheet submit must not save the team');
  assert.equal(closed, 0, 'Manage team stays open');
  assert.ok(calls.some((c) => c[0] === 'PUT' && c[1] === '/api/teams/t1/framework'), 'the sheet PUTs the Framework');
});
