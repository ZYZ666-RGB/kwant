// deny-row-stays (autonomy/deny-row-stays/brief.md; Mira's phone-day UX pass, fix #3): after the person's Deny the
// chat keeps "✕ You said no · “{reason}”" like "✓ You allowed once", and a reply whose only stopped steps are the
// person's own no reads "Details · you said no to 1 step" with no "A step failed" line under it.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

process.env.TZ = 'UTC';
globalThis.localStorage ??= { getItem: () => null, setItem: () => {}, removeItem: () => {} };

const a = await loadBundled(`export * from './src/approvals';`);
const o = await loadBundled(`
  export * from './src/replyOutcome';
  export { parseActivityMeta, DENIED_STEP_DETAIL } from './src/activity';
`);
const ui = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { ChatView } from './src/components/ChatView';
  import { ReplyMeta } from './src/components/ReplyMeta';
  import { ReplyCheckLine } from './src/components/ReplyCheckLine';
  export { DENIED_IN_APP, ALLOWED_IN_APP } from './src/components/TelegramMarks';
  export const chat = (props) => renderToStaticMarkup(React.createElement(ChatView, props));
  export const meta = (props) => renderToStaticMarkup(React.createElement(ReplyMeta, props));
  export const line = (props) => renderToStaticMarkup(React.createElement(ReplyCheckLine, props));
`);

const LINK = { thread_id: 'th_hold', channel_id: null, direct_kwant_id: null };
const card = (id = 'ap_pay', tool = 'mcp__kwnt_tools__browser_act') => ({
  id, tool_name: tool, details: { kwant_name: 'Writer', kwant_id: 'k_writer' }, kwant_id: 'k_writer', link: LINK, asked_at: '2026-11-29T01:11:52Z', waiting: false,
});
const REASON = "Don't pay anything yet. The free hold is enough until I check the budget with finance.";
const chatProps = (settledApprovals) => ({
  title: 'Writer', subtitle: '', messages: [], streamingText: '', streamingThinking: '', isStreaming: false,
  pendingApprovals: [], settledApprovals, onSendMessage: () => {}, onResolveApproval: () => {}, kwants: [], teams: [],
});
const HERE = { kind: 'kwant', kwantId: 'k_writer', threadId: 'th_hold' };

test('keepDenied keeps a Deny (with or without words) once; Allow once and Always allow are unchanged', () => {
  assert.deepEqual(a.keepDenied([], card(), 'allow_once', 'x'), []);
  assert.deepEqual(a.keepDenied([], card(), 'always_allow', 'x'), []);
  assert.deepEqual(a.keepDenied([], undefined, 'deny', 'x'), []);
  assert.deepEqual(a.keepAllowedOnce([], card(), 'deny'), [], 'keepAllowedOnce still keeps only allow_once');
  assert.deepEqual(a.keepAllowedOnce([], card(), 'always_allow'), []);

  const said = a.keepDenied([], card(), 'deny', `  ${REASON}  `);
  assert.equal(said.length, 1);
  assert.equal(said[0].via, 'app');
  assert.equal(said[0].waiting, undefined);
  assert.deepEqual(said[0].denied, { reason: REASON });
  assert.equal(a.keepDenied(said, card(), 'deny', REASON).length, 1, 'once only');

  assert.deepEqual(a.keepDenied([], card(), 'deny', undefined)[0].denied, { reason: null });
  assert.deepEqual(a.keepDenied([], card(), 'deny', '   ')[0].denied, { reason: null }, 'blank words are no words');

  // Both answers in one chat, each its own line, in the chat they were asked in only.
  const both = a.keepDenied(a.keepAllowedOnce([], card('ap_open', 'mcp__kwnt_tools__browser_open'), 'allow_once'), card(), 'deny', REASON);
  assert.deepEqual(both.map((c) => [c.id, !!c.denied]), [['ap_open', false], ['ap_pay', true]]);
  assert.equal(a.approvalsForChat(both, HERE).length, 2);
  assert.deepEqual(a.approvalsForChat(both, { kind: 'kwant', kwantId: 'k_writer', threadId: null }), []);
});

test('the chat draws "✕ You said no" then “reason” as plain text on its own clipped line, the full words in title', () => {
  assert.equal(ui.DENIED_IN_APP, '✕ You said no');
  const evil = '<img src=x onerror=alert(1)> and "quotes"';
  const html = ui.chat(chatProps(a.keepDenied([], card(), 'deny', REASON)));
  assert.equal((html.match(/data-answer="denied"/g) ?? []).length, 1);
  // Line 1 is the verdict (no "·" left hanging), line 2 her words, clipped on one line.
  assert.match(html, /Writer wanted to use the browser · <b[^>]*>✕ You said no<\/b><\/p><p[^>]*class="[^"]*\btruncate\b[^"]*"[^>]*data-deny-reason=""[^>]*>“Don&#x27;t pay anything yet\./);
  assert.doesNotMatch(html, /You said no<\/b> ·/);
  assert.match(html, /title="Don&#x27;t pay anything yet\. The free hold is enough until I check the budget with finance\."/);
  assert.doesNotMatch(html, /You allowed once/);
  assert.doesNotMatch(html.slice(html.indexOf('data-answer="denied"')), /^[^]*?<button[^>]*>[^<]*(Allow|Deny)/, 'nothing to answer');

  const plain = ui.chat(chatProps(a.keepDenied([], card(), 'deny', null)));
  assert.match(plain, /<b[^>]*>✕ You said no<\/b><\/p>/, 'no words: the line ends at "You said no"');
  assert.doesNotMatch(plain, /data-deny-reason/);

  const bad = ui.chat(chatProps(a.keepDenied([], card(), 'deny', evil)));
  assert.doesNotMatch(bad, /<img/, 'the words are text, never HTML');
  assert.match(bad, /&lt;img src=x onerror=alert\(1\)&gt;/);

  // Beside "✓ You allowed once", the Deny row is its own line in time order and the allow line is unchanged.
  const mix = ui.chat(chatProps(a.keepDenied(a.keepAllowedOnce([], { ...card('ap_open'), asked_at: '2026-11-29T01:10:00Z' }, 'allow_once'), card(), 'deny', REASON)));
  assert.ok(mix.indexOf('✓ You allowed once') >= 0 && mix.indexOf('✓ You allowed once') < mix.indexOf('✕ You said no'));
});

const T0 = '2026-11-29T01:12:00Z';
const step = (id, status, tool, extra = {}) => ({ id, kind: 'tool', status, title: `Using ${tool}`, tool, started_at: T0, ...extra });
const DENIED_CLI = "The user denied this tool call. Don't try it again or another way unless the person asks.";
const DENIED_MCP = `The user denied this tool call. They said why: "${REASON}". Don't make this same call again.`;

test('replyOutcome: the person\'s no alone is "you said no to N", no check line; a real failure still reads failed', () => {
  const cli = [step('s1', 'ok', 'browser_open'), step('s2', 'failed', 'Bash', { detail: DENIED_CLI })];
  assert.deepEqual(o.replyOutcome(cli), { kind: 'denied', count: 1, stepId: 's2' });
  assert.equal(o.detailsLabel(o.replyOutcome(cli)), 'Details · you said no to 1 step');
  assert.equal(o.checkLine(o.replyOutcome(cli)), null);

  // kwant's own MCP gate with Say-why words
  const mcp = [step('s4', 'failed', 'mcp__kwnt_tools__browser_act', { detail: DENIED_MCP })];
  assert.deepEqual(o.replyOutcome(mcp), { kind: 'denied', count: 1, stepId: 's4' });

  // Already read as the person's no (28a/28b), alone and with a failed CLI one: counted together.
  const two = [step('s1', 'declined', 'Bash', { detail: o.DENIED_STEP_DETAIL }), step('s2', 'failed', 'Write', { detail: DENIED_CLI })];
  assert.equal(o.detailsLabel(o.replyOutcome(two)), 'Details · you said no to 2 steps');
  assert.equal(o.checkLine(o.replyOutcome(two)), null);

  // A real failure beside the no still reads as failed, and opens on the real failure.
  const mixed = [step('s1', 'failed', 'Bash', { detail: DENIED_CLI }), step('s2', 'failed', 'web_fetch', { detail: 'HTTP 500' })];
  assert.deepEqual(o.replyOutcome(mixed), { kind: 'failed', stepId: 's2' });
  assert.equal(o.checkLine(o.replyOutcome(mixed)), 'A step failed, so check this before relying on it.');
  // The no doesn't count as a failure that later "worked".
  const recovered = [step('s1', 'failed', 'Bash', { detail: DENIED_CLI }), step('s2', 'failed', 'web_fetch', { detail: 'x' }), step('s3', 'ok', 'web_fetch')];
  assert.deepEqual(o.replyOutcome(recovered), { kind: 'recovered', count: 1, stepId: 's2' });
  // Unanswered still wins.
  assert.equal(o.replyOutcome([...cli, step('s9', 'unanswered', 'x')]).kind, 'unanswered');

  // kwant's own block is not the person's no: it stays failed.
  assert.equal(o.replyOutcome([step('s4', 'failed', 'mcp__kwnt_tools__browser_act', { detail: 'kwant blocked this; nothing ran' })]).kind, 'failed');
  // An approval step's decline alone isn't a tool step: nothing to tell.
  assert.equal(o.replyOutcome([{ ...step('a1', 'declined', 'Bash'), kind: 'approval' }]), null);
  // The customer's refused call keeps its own words when there is no no.
  assert.equal(o.replyOutcome([step('s1', 'failed', 'x', { detail: o.CUSTOMER_REFUSED_DETAIL })]).kind, 'refused');
});

test('the reply\'s Details chip reads the no in plain tone, and no check line is drawn', () => {
  const told = o.replyOutcome([step('s2', 'failed', 'Bash', { detail: DENIED_CLI })]);
  const html = ui.meta({ name: 'Writer', at: T0, outcome: told, children: 'steps' });
  assert.match(html, /data-details-outcome="denied"/);
  assert.match(html, />Details · you said no to 1 step</);
  assert.doesNotMatch(html, /text-rose-300|text-amber-300/);
  assert.equal(ui.line({ outcome: told, onDetails: () => {} }), '');
});
