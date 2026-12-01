// failed-handoff-retry (autonomy/failed-handoff-retry/brief.md; Mira's phone-day pass, fix 2): a failed hand-off's
// Inbox row gets a Retry that reruns its board task (POST /api/tasks/:id/retry → delegation.rs carry_on, which sends
// the result back to the lead). Inside the hand-off's thread the notice's Retry reruns the same task, or isn't offered;
// it never sends the message again there. A finished hand-off has none; the expired-approval Retry is unchanged.
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/inbox', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLTextAreaElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
let calls = [];
let reply = () => ({ ok: true, status: 200, json: async () => ({ ok: true }) });
g.fetch = async (url, init = {}) => (calls.push({ url: String(url), method: init.method ?? 'GET' }), reply(String(url)));

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export * as away from './src/away';
  export * as fx from './src/doneAwayFixture';
  export * as store from './src/inboxStore';
  export { InboxNew } from './src/components/InboxNew';
  export { InterruptedNotice } from './src/components/SystemNotice';
  export { ChatView } from './src/components/ChatView';
`);
const { React, createRoot, away: a, fx, store: s } = m;
const h = React.createElement;
const settle = async (n = 12) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const clone = (x) => JSON.parse(JSON.stringify(x));
const click = async (b) => {
  b.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};

const at = (t) => `2026-11-05T${t}Z`;
const FAILED = {
  kind: 'delegation', id: 'd-venues', kwant_id: 'k-res', kwant_name: 'Researcher', title: 'Compare three venues',
  summary: 'Researcher couldn’t finish.', status: 'failed', timestamp: at('23:10:00'),
  link: { thread_id: 'th-venues', channel_id: null, direct_kwant_id: null }, group: 'failed_or_stuck',
  sort_key: [1, 0, 1, 'Researcher', 'd-venues'], task_id: 't-venues', action: 'retry', dismissable: true,
};
const NO_TASK = { ...FAILED, id: 'd-notask', title: 'Book the room', task_id: undefined, action: null, sort_key: [1, 0, 2, 'Researcher', 'd-notask'] };
const EXPIRED = {
  kind: 'stopped', id: 's-exp', kwant_id: 'k-cody', kwant_name: 'Cody', title: 'Send the newsletter', summary: 'The approval ran out.',
  status: 'waiting', timestamp: at('23:05:00'), link: { thread_id: null, channel_id: null, direct_kwant_id: 'k-cody' },
  group: 'waiting_on_you', sort_key: [0, 0, 1, 'Cody', 's-exp'], retry: { type: 'approval', approval_id: 'ap-exp' },
};

function inboxData() {
  const d = clone(fx.AWAY_INBOX);
  d.items = [EXPIRED, FAILED, NO_TASK, ...d.items.filter((i) => i.id !== FAILED.id), clone(fx.AWAY_HANDOFF)];
  return d;
}

async function mountInbox(data = inboxData()) {
  document.body.innerHTML = '';
  sessionStorage.clear();
  window.history.replaceState(null, '', '/inbox');
  s.inboxStore.reset();
  s.inboxSource.get = async () => data;
  s.inboxStore.patch({ data });
  const el = document.createElement('div');
  document.body.appendChild(el);
  const root = createRoot(el);
  root.render(h(m.InboxNew, { onOpen: () => {}, noLoad: true, wide: false, now: Date.parse(data.now), placeName: fx.awayPlaceName }));
  await settle();
  return { el, root, q: (x) => el.querySelector(x), qa: (x) => [...el.querySelectorAll(x)] };
}

test('handOffRetryTask: only a failed or interrupted hand-off that names its task', () => {
  assert.equal(a.handOffRetryTask(FAILED), 't-venues');
  assert.equal(a.handOffRetryTask({ ...FAILED, status: 'interrupted' }), 't-venues');
  assert.equal(a.handOffRetryTask(NO_TASK), null, 'no board task: nothing to rerun');
  assert.equal(a.handOffRetryTask({ ...FAILED, status: 'completed' }), null, 'a finished hand-off');
  assert.equal(a.handOffRetryTask({ ...FAILED, status: 'stuck' }), null, 'stuck is decided, not retried');
  assert.equal(a.handOffRetryTask({ ...FAILED, kind: 'routine_run' }), null, 'a routine run has Run again');
});

test('the failed hand-off row has Retry, saying where the result goes; a finished one and one with no task have none', async () => {
  const { q, root } = await mountInbox();
  const b = q('[data-handoff-retry="d-venues"]');
  assert.ok(b, 'Retry on the failed hand-off row');
  assert.equal(b.textContent.trim(), 'Retry');
  assert.equal(b.tagName, 'BUTTON');
  assert.match(b.className, /\bh-11\b/, '44 px tap target on the phone');
  const hint = document.getElementById(b.getAttribute('aria-describedby'));
  assert.equal(hint.textContent, 'The result goes back to the chat that asked.');
  assert.equal(q('[data-handoff-retry="d-spring"]'), null, 'a finished hand-off has no Retry');
  assert.equal(q('[data-handoff-retry="d-notask"]'), null, 'no board task: no Retry');
  assert.ok(q('[data-stopped-retry="s-exp"]'), 'the expired-approval Retry is unchanged');
  root.unmount();
});

test('Retry calls retryTask with the row task_id, then the row says Sent again', async () => {
  calls = [];
  reply = () => ({ ok: true, status: 200, json: async () => ({ ok: true }) });
  const { q, root } = await mountInbox();
  await click(q('[data-handoff-retry="d-venues"]'));
  assert.deepEqual(calls.filter((c) => c.method === 'POST'), [{ url: '/api/tasks/t-venues/retry', method: 'POST' }]);
  const b = q('[data-handoff-retry="d-venues"]');
  assert.equal(b.textContent.trim(), 'Sent again');
  assert.equal(b.disabled, true, 'not sent twice');
  assert.ok(q('[data-inbox-notice], [role="status"]')?.textContent.includes('Sent again: “Compare three venues”'), 'the notice says it too');
  root.unmount();
});

test('a 409 keeps the line on the row and drops Retry, because tapping again can only 409 again', async () => {
  calls = [];
  reply = () => ({ ok: false, status: 409, json: async () => ({ error: 'That task is already running.' }) });
  const { q, root } = await mountInbox();
  await click(q('[data-handoff-retry="d-venues"]'));
  assert.equal(q('[data-handoff-retry]'), null, 'no dead-end Retry after a 409');
  const hint = q('[data-handoff-retry-wrap="d-venues"] [data-handoff-retry-hint]');
  assert.ok(hint, 'the line still shows');
  assert.equal(hint.getAttribute('role'), 'alert');
  assert.match(hint.className, /text-rose-300/);
  assert.match(q('[data-handoff-retry-wrap="d-venues"]').className, /pl-\[54px\]/, 'at the row text inset');
  assert.equal(hint.textContent, 'Already running again or finished, so there’s nothing to retry.', 'not the approval wording “expired”');
  assert.ok(q('[data-inbox-notice], [role="status"]')?.textContent.includes('Already running again or finished, so there’s nothing to retry. (“Compare three venues”)'), 'the notice reuses the line');
  root.unmount();
});

test('a 404 also drops Retry and says the task is gone', async () => {
  calls = [];
  reply = () => ({ ok: false, status: 404, json: async () => ({ error: 'not found' }) });
  const { q, root } = await mountInbox();
  await click(q('[data-handoff-retry="d-venues"]'));
  assert.equal(q('[data-handoff-retry]'), null);
  assert.equal(q('[data-handoff-retry-wrap="d-venues"] [data-handoff-retry-hint]').textContent, 'Its task is gone, so there’s nothing to run again.');
  root.unmount();
});

test('any other failed Retry shows the error on the row and the button comes back', async () => {
  calls = [];
  reply = () => ({ ok: false, status: 502, json: async () => ({ error: 'The server is restarting.' }) });
  const { q, root } = await mountInbox();
  await click(q('[data-handoff-retry="d-venues"]'));
  const b = q('[data-handoff-retry="d-venues"]');
  assert.equal(b.textContent.trim(), 'Retry');
  assert.equal(b.disabled, false);
  const hint = q('[data-handoff-retry-wrap="d-venues"] [data-handoff-retry-hint]');
  assert.equal(hint.getAttribute('role'), 'alert');
  assert.match(hint.className, /text-rose-300/);
  assert.match(hint.textContent, /^Couldn’t retry: /);
  root.unmount();
});

test('the expired-approval Retry still asks again through its approval', async () => {
  calls = [];
  reply = () => ({ ok: true, status: 200, json: async () => ({ ok: true }) });
  const { q, root } = await mountInbox();
  await click(q('[data-stopped-retry="s-exp"]'));
  assert.deepEqual(calls.filter((c) => c.method === 'POST').map((c) => c.url), ['/api/approvals/ap-exp/retry']);
  root.unmount();
});

// ---------- In the hand-off's thread ----------
const failedTurn = { id: 'n1', sender_role: 'kwant', sender_id: 'Researcher', text: 'Researcher couldn’t finish.', meta: JSON.stringify({ kind: 'turn_failed', kwant_name: 'Researcher' }), created_at: at('23:10:00') };
const ask = { id: 'u1', sender_role: 'user', sender_id: 'Assistant', text: 'Compare three venues', meta: null, created_at: at('23:00:00') };
const chatProps = (extra = {}) => ({
  title: 'Researcher', messages: [ask, failedTurn], streamingText: '', streamingThinking: '', isStreaming: false,
  pendingApprovals: [], onSendMessage: async () => true, onResolveApproval: () => {},
  kwants: [{ id: 'k-res', name: 'Researcher', status: 'idle' }], teams: [], ...extra,
});
const notice = (html) => {
  const i = html.indexOf('data-interrupted="failed"');
  assert.ok(i > 0, 'the failed notice renders');
  return html.slice(i, html.indexOf('</section>', i));
};

test('notice: a hand-off says where the result goes instead of "sends your message again"', () => {
  const html = m.renderToStaticMarkup(h(m.InterruptedNotice, { messageId: 'n1', interruption: { kind: 'failed', botName: 'Researcher' }, retry: { text: 'x', attachments: [] }, onRetry: () => {}, handOff: true }));
  assert.match(html, /Retry: the result goes back to the chat that asked\./);
  assert.doesNotMatch(html, /sends your message again/);
  const plain = m.renderToStaticMarkup(h(m.InterruptedNotice, { messageId: 'n1', interruption: { kind: 'failed', botName: 'Ben' }, retry: { text: 'x', attachments: [] }, onRetry: () => {} }));
  assert.match(plain, /Retry sends your message again\./, 'a plain chat keeps its line');
});

test('chat: a hand-off thread with a task offers the hand-off Retry; with none it offers no Retry; a plain chat is unchanged', () => {
  const withTask = notice(m.renderToStaticMarkup(h(m.ChatView, chatProps({ threadKind: 'delegation', handOffTaskId: 't-venues' }))));
  assert.match(withTask, /Retry: the result goes back to the chat that asked\./);
  assert.match(withTask, /<button/);
  const noTask = notice(m.renderToStaticMarkup(h(m.ChatView, chatProps({ threadKind: 'delegation', handOffTaskId: null }))));
  assert.doesNotMatch(noTask, /<button/, 'resending here never reaches the lead, so no Retry');
  assert.doesNotMatch(noTask, /sends your message again/);
  const plain = notice(m.renderToStaticMarkup(h(m.ChatView, chatProps({ threadKind: 'chat' }))));
  assert.match(plain, /Retry sends your message again\./);
  assert.match(plain, /<button/);
});

test('chat: the hand-off Retry reruns its task and sends no message', async () => {
  calls = [];
  reply = () => ({ ok: true, status: 200, json: async () => ({ ok: true }) });
  const sent = [];
  document.body.innerHTML = '';
  const el = document.createElement('div');
  document.body.appendChild(el);
  const root = createRoot(el);
  root.render(h(m.ChatView, chatProps({ threadKind: 'delegation', handOffTaskId: 't-venues', onSendMessage: async (t) => (sent.push(t), true) })));
  await settle();
  const b = el.querySelector('[data-interrupted="failed"] button');
  assert.ok(b, 'Retry in the notice');
  await click(b);
  assert.deepEqual(calls.filter((c) => c.method === 'POST').map((c) => c.url), ['/api/tasks/t-venues/retry']);
  assert.deepEqual(sent, [], 'the message is not sent again');
  assert.match(el.querySelector('[data-interrupted="failed"] button').textContent, /Sent again/);
  root.unmount();
});
