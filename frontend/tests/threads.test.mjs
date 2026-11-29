import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import ts from 'typescript';
import { build } from 'esbuild';

const load = async (path) => {
  const source = await readFile(new URL(path, import.meta.url), 'utf8');
  const { outputText } = ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.ESNext } });
  return import(`data:text/javascript;base64,${Buffer.from(outputText).toString('base64')}`);
};

const t = await load('../src/threads.ts');

// ---------------------------------------------------------------------------
// Deltas only reach the chat they belong to

test('a tagged delta renders only in its own chat', () => {
  const delta = { type: 'TextDelta', data: 'hi', turn_id: 'u1', kwant_id: 'cto', context_id: 'thread-1', thread_id: 'thread-1' };
  assert.equal(t.shouldRenderDelta(delta, 'thread-1', null), true);
  // The specialist's direct chat is open while it works on the delegated thread: nothing leaks in.
  assert.equal(t.shouldRenderDelta(delta, 'cto', 'cto'), false);
  assert.equal(t.shouldRenderDelta(delta, 'general', 'thread-1'), false, 'the tag wins over the fallback');
  assert.equal(t.streamTarget(delta, 'cto'), 'thread-1');
});

test('untagged deltas (older servers, team discussions) go to the chat that started the stream', () => {
  const delta = { type: 'TextDelta', data: 'hi' };
  assert.equal(t.eventContextId(delta), null);
  assert.equal(t.shouldRenderDelta(delta, 'general', 'general'), true);
  assert.equal(t.shouldRenderDelta(delta, 'cto', 'general'), false);
  assert.equal(t.shouldRenderDelta(delta, 'cto', null), false);
  assert.equal(t.shouldRenderDelta(delta, '', ''), false, 'nothing open, nothing drawn');
});

test('lifecycle events carry their chat in data', () => {
  assert.equal(t.eventContextId({ type: 'turn_started', data: { context_id: 'c1' } }), 'c1');
  assert.equal(t.eventContextId({ type: 'TurnComplete', context_id: 'top', data: { context_id: 'inner' } }), 'top');
  assert.equal(t.eventContextId({ type: 'TextDelta', data: 'context_id' }), null, 'string data is not a tag');
  assert.equal(t.contextOf({ selectedId: 'cto', threadId: 'th' }), 'th');
  assert.equal(t.contextOf({ selectedId: 'cto', threadId: null }), 'cto');
});

// ---------------------------------------------------------------------------
// Turns and the queue

const ev = (type, data) => ({ type, data });

test('turns move queued -> running -> gone, and the queue counts down', () => {
  let m = t.hydrateTurns([{ turn_id: 'a', kwant_id: 'cto', context_id: 'th', thread_id: 'th', state: 'running', since: '1' }]);
  m = t.applyTurnEvent(m, ev('turn_queued', { turn_id: 'b', kwant_id: 'cto', context_id: 'cto', position: 1, reason: 'agent_busy' }));
  m = t.applyTurnEvent(m, ev('turn_queued', { turn_id: 'c', kwant_id: 'cto', context_id: 'cto', position: 2, reason: 'agent_busy' }));
  m = t.applyTurnEvent(m, ev('turn_queued', { turn_id: 'd', kwant_id: 'ellis', context_id: 'ellis', position: 1, reason: 'agent_busy' }));
  assert.equal(t.queuePosition(m, 'b'), 1);
  assert.equal(t.queuePosition(m, 'c'), 2);
  assert.equal(t.queuePosition(m, 'd'), 1, 'another agent has its own line');
  assert.equal(t.queuePosition(m, 'a'), null, 'running turns have no position');

  m = t.applyTurnEvent(m, ev('turn_started', { turn_id: 'b', kwant_id: 'cto', context_id: 'cto' }));
  assert.equal(m.b.state, 'running');
  assert.equal(t.queuePosition(m, 'c'), 1, 'moves up when the one ahead starts');
  m = t.applyTurnEvent(m, ev('turn_ended', { turn_id: 'a', kwant_id: 'cto', context_id: 'th', outcome: 'completed' }));
  assert.equal(m.a, undefined);
  const same = t.applyTurnEvent(m, ev('turn_ended', { turn_id: 'zzz' }));
  assert.equal(same, m, 'unknown turns leave the map alone');
  assert.equal(t.applyTurnEvent(m, ev('TextDelta', 'x')), m);
});

test('server-wide queue counts every agent', () => {
  let m = t.hydrateTurns([]);
  m = t.applyTurnEvent(m, ev('turn_queued', { turn_id: 'x', kwant_id: 'a', context_id: 'a', position: 1, reason: 'server_busy' }));
  m = t.applyTurnEvent(m, ev('turn_queued', { turn_id: 'y', kwant_id: 'b', context_id: 'b', position: 2, reason: 'server_busy' }));
  assert.equal(t.queuePosition(m, 'y'), 2);
});

test('background turns are the agent’s work outside its direct chat', () => {
  const m = t.hydrateTurns([
    { turn_id: '1', kwant_id: 'cto', context_id: 'cto', thread_id: null, state: 'running', since: '1' },
    { turn_id: '2', kwant_id: 'cto', context_id: 'th', thread_id: 'th', state: 'running', since: '2' },
    { turn_id: '3', kwant_id: 'ellis', context_id: 'th2', thread_id: 'th2', state: 'running', since: '3' },
  ]);
  assert.deepEqual(t.backgroundTurns(m, 'cto').map((x) => x.turn_id), ['2']);
  assert.deepEqual(t.turnsIn(m, 'cto').map((x) => x.turn_id), ['1']);
});

// ---------------------------------------------------------------------------
// Thread list

const thread = (id, extra = {}) => ({
  id,
  kwant_id: 'cto',
  title: id,
  kind: 'chat',
  team_id: null,
  created_by: 'user',
  archived: false,
  created_at: '2026-10-01',
  updated_at: '2026-10-01',
  ...extra,
});
const delegation = (status) => ({ id: 'd1', thread_id: 'th', status, error: null });

test('thread badges: live turns first, then the delegation record', () => {
  const none = t.hydrateTurns([]);
  assert.equal(t.threadBadge(thread('th'), none), null, 'idle user threads have no badge');
  assert.deepEqual(t.threadBadge(thread('th', { delegation: delegation('completed') }), none), { kind: 'done', label: 'Done' });
  assert.equal(t.threadBadge(thread('th', { delegation: delegation('interrupted') }), none).kind, 'interrupted');
  assert.equal(t.threadBadge(thread('th', { delegation: delegation('cancelled') }), none).kind, 'cancelled');
  let m = t.applyTurnEvent(none, ev('turn_queued', { turn_id: 'q', kwant_id: 'cto', context_id: 'th', position: 3, reason: 'agent_busy' }));
  assert.deepEqual(t.threadBadge(thread('th', { delegation: delegation('queued') }), m), { kind: 'queued', label: 'Queued · #1' });
  m = t.applyTurnEvent(m, ev('turn_started', { turn_id: 'q', kwant_id: 'cto', context_id: 'th' }));
  assert.equal(t.threadBadge(thread('th', { delegation: delegation('completed') }), m).kind, 'working');
});

test('threads sort delegated first, newest first, archived hidden unless asked', () => {
  const list = [
    thread('old-chat', { updated_at: '2026-10-01' }),
    thread('new-chat', { updated_at: '2026-10-05' }),
    thread('task', { kind: 'delegation', updated_at: '2026-09-01' }),
    thread('gone', { archived: true, updated_at: '2026-10-09' }),
  ];
  assert.deepEqual(t.sortThreads(list).map((x) => x.id), ['task', 'new-chat', 'old-chat']);
  assert.deepEqual(t.sortThreads(list, true).map((x) => x.id), ['task', 'new-chat', 'old-chat', 'gone']);
});

test('thread updates keep the delegation the list route sent', () => {
  const d = delegation('running');
  const list = [thread('th', { delegation: d })];
  const next = t.upsertThread(list, thread('th', { title: 'Renamed' }));
  assert.equal(next[0].title, 'Renamed');
  assert.equal(next[0].delegation, d);
  assert.equal(t.upsertThread(list, thread('other')).length, 2);
  assert.equal(t.applyDelegation(list, { ...d, status: 'completed' })[0].delegation.status, 'completed');
  assert.equal(t.applyDelegation(list, { ...d, thread_id: 'unknown' }), list);
});

// ---------------------------------------------------------------------------
// Delegation notes

const metaJson = (extra = {}) =>
  JSON.stringify({
    kind: 'delegation_result',
    delegation_id: 'd1',
    thread_id: 'th',
    specialist_id: 'cto',
    specialist_name: 'CTO',
    lead_id: 'ellis',
    status: 'completed',
    title: 'Research vector DBs',
    ...extra,
  });

test('meta arrives as a JSON string and anything else is ignored safely', () => {
  const m = t.parseDelegationMeta(metaJson());
  assert.equal(m.kind, 'delegation_result');
  assert.equal(m.specialist_name, 'CTO');
  assert.equal(m.thread_id, 'th');
  assert.equal(t.parseDelegationMeta(JSON.parse(metaJson())).delegation_id, 'd1', 'objects work too');
  for (const bad of [null, undefined, '', '   ', '{not json', '"str"', '42', metaJson({ kind: 'routine' }), metaJson({ delegation_id: 5 })]) {
    assert.equal(t.parseDelegationMeta(bad), null, String(bad));
  }
  const sparse = t.parseDelegationMeta(JSON.stringify({ kind: 'delegation_started', delegation_id: 'd', thread_id: 't' }));
  assert.equal(sparse.specialist_name, 'The specialist');
  assert.equal(sparse.title, 'Delegated task');
});

test('status lines read as sentences', () => {
  assert.equal(t.delegationStatusLine('queued', 'CTO', { queuePos: 2 }), 'Waiting for CTO · #2 in line');
  assert.equal(t.delegationStatusLine('queued', 'CTO'), 'Waiting for CTO to start');
  assert.equal(t.delegationStatusLine('running', 'CTO'), 'CTO is working on it');
  assert.equal(t.delegationStatusLine('failed', 'CTO', { error: 'quota' }), "CTO couldn't finish: quota");
  assert.equal(t.delegationStatusLine('interrupted', 'CTO'), 'Interrupted by a restart');
});

test('messages are placed by thread, channel, then direct chat', () => {
  assert.equal(t.messageContextId({ thread_id: 'th', channel_id: 'c', direct_kwant_id: 'k' }), 'th');
  assert.equal(t.messageContextId({ channel_id: 'c', direct_kwant_id: 'k' }), 'c');
  assert.equal(t.messageContextId({ direct_kwant_id: 'k' }), 'k');
  assert.equal(t.messageContextId({}), null);
});

test('limit fields accept whole numbers in range only', () => {
  assert.equal(t.limitError('max_turns_per_agent', '4'), null);
  assert.equal(t.limitError('max_turns_per_agent', '0'), 'Use 1–16.');
  assert.equal(t.limitError('max_turns_global', '65'), 'Use 1–64.');
  assert.equal(t.limitError('delegation_follow_up_minutes', '0'), null);
  assert.equal(t.limitError('delegation_follow_up_minutes', '1441'), 'Use 0–1440.');
  for (const bad of ['', ' ', '2.5', '-1', 'abc', '1e2']) {
    assert.match(t.limitError('max_turns_per_agent', bad), /whole number/, bad);
  }
});

// ---------------------------------------------------------------------------
// The delegation card, rendered

// The card's imports touch browser storage (sound settings) when they load.
globalThis.localStorage ??= { getItem: () => null, setItem: () => {}, removeItem: () => {} };

const card = await (async () => {
  const root = fileURLToPath(new URL('..', import.meta.url));
  const out = await build({
    stdin: {
      contents: `
        import React from 'react';
        import { renderToStaticMarkup } from 'react-dom/server.browser';
        import { DelegationCard } from './src/components/DelegationCard';
        export const render = (props) => renderToStaticMarkup(React.createElement(DelegationCard, props));
      `,
      resolveDir: root,
      loader: 'tsx',
    },
    bundle: true,
    write: false,
    format: 'esm',
    platform: 'node',
    jsx: 'automatic',
    logLevel: 'silent',
    define: { 'process.env.NODE_ENV': '"production"' },
  });
  return import(`data:text/javascript;base64,${Buffer.from(out.outputFiles[0].text).toString('base64')}`);
})();

const props = (extra = {}) => ({
  meta: t.parseDelegationMeta(metaJson({ kind: 'delegation_started', status: 'queued' })),
  text: 'CTO is on it.',
  messageId: 'm1',
  onOpenThread: () => {},
  onCancel: async () => {},
  ...extra,
});

test('a running delegation card shows its status, the thread link and Stop', () => {
  const html = card.render(props({ live: { ...delegation('running'), id: 'd1' } }));
  assert.match(html, /Delegated to/);
  assert.match(html, /Research vector DBs/);
  assert.match(html, /role="status"[^>]*>.*CTO is working on it/s);
  assert.match(html, /Open CTO&#x27;s thread|Open CTO's thread/);
  assert.match(html, /aria-label="Stop “Research vector DBs”"/);
  assert.match(html, /aria-labelledby="dlg-m1"/);
});

test('a queued card shows its place in line, not an error', () => {
  const html = card.render(props({ queuePos: 2 }));
  assert.match(html, /Waiting for CTO · #2 in line/);
  assert.doesNotMatch(html, /role="alert"/);
});

test('a result card shows the answer and no Stop', () => {
  const html = card.render(props({ meta: t.parseDelegationMeta(metaJson()), text: 'Use **pgvector**.' }));
  assert.match(html, /Result from/);
  assert.match(html, /CTO finished/);
  assert.match(html, /<strong[^>]*>pgvector<\/strong>/);
  assert.doesNotMatch(html, /Stop “/);
  assert.match(html, /Open CTO/);
});

test('the live record wins over the status frozen in meta', () => {
  const html = card.render(props({ live: { ...delegation('cancelled'), id: 'd1' } }));
  assert.match(html, />Stopped</);
  assert.doesNotMatch(html, /Stop “/);
});

test('long answers collapse behind a toggle', () => {
  const html = card.render(props({ meta: t.parseDelegationMeta(metaJson()), text: 'x '.repeat(1000) }));
  assert.match(html, /aria-expanded="false"[^>]*>Show the whole answer/);
});

test('vm_busy (#446): its own line across bots, slots kept, cleared by the second turn_started', () => {
  let m = t.hydrateTurns([]);
  m = t.applyTurnEvent(m, ev('turn_queued', { turn_id: 'q1', kwant_id: 'a', context_id: 'a', position: 1, reason: 'vm_busy', slots: 2 }));
  m = t.applyTurnEvent(m, ev('turn_queued', { turn_id: 'q2', kwant_id: 'b', context_id: 'b', position: 2, reason: 'vm_busy', slots: 2 }));
  m = t.applyTurnEvent(m, ev('turn_queued', { turn_id: 'q3', kwant_id: 'b', context_id: 'b', position: 1, reason: 'agent_busy', slots: 9 }));
  assert.equal(m.q1.reason, 'vm_busy');
  assert.equal(m.q1.slots, 2);
  assert.equal(m.q3.slots, undefined, 'slots only with vm_busy');
  assert.equal(t.queuePosition(m, 'q2'), 2, 'the VM line spans bots');
  m = t.applyTurnEvent(m, ev('turn_started', { turn_id: 'q1', kwant_id: 'a', context_id: 'a' }));
  assert.equal(m.q1.state, 'running');
  assert.equal(m.q1.reason, undefined);
  assert.equal(t.queuePosition(m, 'q2'), 1);
  m = t.applyTurnEvent(m, ev('turn_queued', { turn_id: 'q4', kwant_id: 'c', context_id: 'c', reason: 'something_new' }));
  assert.equal(m.q4.reason, 'agent_busy', 'unknown reasons read as the bot being busy');
});

// ---------------------------------------------------------------------------
// After a stream drop, open hand-off cards refetch their status

test('delegationsToRefresh: open hand-offs and never-landed fetches, not finished ones', () => {
  const held = {
    q: { status: 'queued' },
    r: { status: 'running' },
    c: { status: 'completed' },
    f: { status: 'failed' },
    x: { status: 'cancelled' },
    i: { status: 'interrupted' },
  };
  assert.deepEqual(t.delegationsToRefresh(held), ['q', 'r']);
  // A note named "lost" but its first fetch failed (the drop itself): fetch it again. "c" is held and done.
  assert.deepEqual(t.delegationsToRefresh(held, new Set(['lost', 'c', 'q'])), ['lost', 'q', 'r']);
  assert.deepEqual(t.delegationsToRefresh({}), []);
  assert.deepEqual(t.delegationsToRefresh({ gone: undefined }, ['gone']), ['gone']);
});

test('isStaleDelegationFetch: a live update after the fetch went out wins; one before it does not', () => {
  // seq: live update #3 for "a", then the fetch goes out as #4: the fetch is newer.
  assert.equal(t.isStaleDelegationFetch({ a: 3 }, 'a', 4), false);
  // fetch #4 goes out, then live update #5 arrives before the fetch returns: keep the live one.
  assert.equal(t.isStaleDelegationFetch({ a: 5 }, 'a', 4), true);
  // No live update for this hand-off at all, or only for another one.
  assert.equal(t.isStaleDelegationFetch({}, 'a', 1), false);
  assert.equal(t.isStaleDelegationFetch({ b: 9 }, 'a', 1), false);
});

test('App refetches open hand-offs on a reconnect, and live updates and stops guard against older fetches', async () => {
  const app = await readFile(new URL('../src/App.tsx', import.meta.url), 'utf8');
  const onopen = app.slice(app.indexOf('sse.onopen'), app.indexOf('sse.onmessage'));
  assert.match(onopen, /if \(dropped\) \{[^}]*refreshOpenDelegations\(\);/, 'only after a drop');
  const refresh = app.slice(app.indexOf('const refreshOpenDelegations'), app.indexOf('// Connect to SSE stream'));
  assert.match(refresh, /delegationsToRefresh\(delegationsRef\.current, delegationsFetchedRef\.current\)/);
  assert.match(refresh, /isStaleDelegationFetch\(delegationSeqRef\.current\.live, d\.id, sent\)\) return;/);
  assert.match(refresh, /applyDelegation\(/, 'the specialist thread list gets the record too');
  const live = app.slice(app.indexOf("case 'DelegationUpdated'"), app.indexOf("case 'message_added'"));
  assert.match(live, /noteLiveDelegation\(dl\.id\);/);
  assert.equal(app.match(/noteLiveDelegation\(next\.id\);/g)?.length, 2, 'both Stop paths');
});

test('turn_started keeps an audit turn’s who-and-why (14a)', () => {
  const audit = { audit_id: 'a1', task_id: 't1', task_title: 'Routine: Daily digest', source_kind: 'routine', trigger: 'low_confidence', stage: 'challenge', challenger_kwant_id: 'ben', owner_kwant_id: 'ann' };
  let m = t.applyTurnEvent({}, ev('turn_started', { turn_id: 'x', kwant_id: 'ben', context_id: 'ben', audit }));
  assert.deepEqual(m.x.audit, audit);
  m = t.applyTurnEvent({}, ev('turn_started', { turn_id: 'y', kwant_id: 'ben', context_id: 'ben' }));
  assert.equal('audit' in m.y, false);
});

// ---------------------------------------------------------------------------
// 32j: a teammate waiting on the person says so on its delegation card

test('32j: waiting lines name the teammate and the ask; no ask keeps "working on it"', () => {
  assert.equal(t.delegationStatusLine('running', 'Writer', { waiting: 'approval', action: 'run a command' }), 'Writer needs your OK to run a command');
  assert.equal(t.delegationStatusLine('running', 'Writer', { waiting: 'approval', action: 'send an email' }), 'Writer needs your OK to send an email');
  assert.equal(t.delegationStatusLine('running', 'Writer', { waiting: 'approval' }), 'Writer needs your OK', 'no action: never guesses one');
  assert.equal(t.delegationStatusLine('running', 'Writer', { waiting: 'question', action: 'send an email' }), 'Writer asked you a question');
  assert.equal(t.delegationStatusLine('running', 'Writer', { waiting: 'question' }), 'Writer asked you a question');
  assert.equal(t.delegationStatusLine('running', 'Writer', { waiting: null }), 'Writer is working on it');
  assert.equal(t.delegationStatusLine('running', 'Writer'), 'Writer is working on it');
  // Only a running teammate can wait on an approval; a finished one can still have its question open.
  assert.equal(t.delegationStatusLine('completed', 'Writer', { waiting: 'approval' }), 'Writer finished');
  assert.equal(t.delegationStatusLine('completed', 'Writer', { waiting: 'question' }), 'Writer needs your answer to finish');
  assert.equal(t.delegationStatusLine('completed', 'Writer', { waiting: null }), 'Writer finished');
  assert.equal(t.delegationStatusLine('queued', 'Writer', { waiting: 'question' }), 'Waiting for Writer to start');
});

const wMeta = { kind: 'delegation_started', delegation_id: 'd1', thread_id: 'th-writer', specialist_id: 'writer', specialist_name: 'Writer', status: 'running', title: 'Draft the email' };
const appr = (extra = {}) => ({ id: 'a1', tool_name: 'Bash', details: {}, kwant_id: 'writer', link: { thread_id: 'th-writer' }, ...extra });
const ques = (extra = {}) => ({ id: 'q1', kwant_id: 'writer', thread_id: 'th-writer', status: 'open', ...extra });

test('32j: an approval in the teammate\'s thread, or a live one with no link yet from that teammate, means "approval"', () => {
  assert.equal(t.delegationWaiting(wMeta, [appr()], {}), 'approval');
  assert.equal(t.delegationWaiting(wMeta, [appr({ link: null })], {}), 'approval', 'live event: link is null until /api/away syncs');
  assert.equal(t.delegationWaiting(wMeta, [appr({ link: null, kwant_id: null, details: { kwant_id: 'writer' } })], {}), null, 'kwant_id is the field matched');
});

test('32j: delegationWaitingApproval returns the matched approval, so the card can name its action', () => {
  const a = appr({ id: 'a9', tool_name: 'mcp__github__create_pull_request' });
  assert.equal(t.delegationWaitingApproval(wMeta, [appr({ id: 'x', link: { thread_id: 'th-other' } }), a]), a);
  assert.equal(t.delegationWaitingApproval(wMeta, [appr({ link: { thread_id: 'th-other' } })]), null);
});

test('32j: an open question in the teammate\'s thread means "question"; an answered one does not', () => {
  assert.equal(t.delegationWaiting(wMeta, [], { q1: ques() }), 'question');
  assert.equal(t.delegationWaiting(wMeta, [], { q1: ques({ status: 'answered' }) }), null);
  assert.equal(t.delegationWaiting(wMeta, [], { q1: ques({ status: 'cancelled' }) }), null);
  assert.equal(t.delegationWaiting(wMeta, [appr()], { q1: ques() }), 'approval', 'an approval blocks the run first');
});

test('32j: another thread\'s ask never marks this card', () => {
  assert.equal(t.delegationWaiting(wMeta, [appr({ link: { thread_id: 'th-other' } })], {}), null);
  assert.equal(t.delegationWaiting(wMeta, [appr({ link: { channel_id: 'general' } })], {}), null, 'a linked ask elsewhere');
  assert.equal(t.delegationWaiting(wMeta, [appr({ link: null, kwant_id: 'researcher' })], {}), null, 'another bot\'s live ask');
  assert.equal(t.delegationWaiting(wMeta, [], { q1: ques({ thread_id: 'th-other' }) }), null);
  assert.equal(t.delegationWaiting(wMeta, [], { q1: ques({ thread_id: null }) }), null);
  assert.equal(t.delegationWaiting(wMeta, [appr({ refused: true })], {}), null, 'a refused line is not waiting');
  assert.equal(t.delegationWaiting(wMeta, [], {}), null);
});

test('32j: the card says the teammate is waiting, in amber with a hand, and its button reads "Go to it"', () => {
  for (const [waiting, line, waitingAction] of [['approval', 'Writer needs your OK to open a pull request on GitHub', 'open a pull request on GitHub'], ['approval', 'Writer needs your OK', null], ['question', 'Writer asked you a question', null]]) {
    const html = card.render(props({ meta: wMeta, live: { ...delegation('running'), id: 'd1' }, waiting, waitingAction }));
    assert.match(html, new RegExp(`role="status"[^>]*>.*${line}`, 's'));
    assert.doesNotMatch(html, /is working on it/);
    assert.doesNotMatch(html, /animate-spin/, 'no spinner while it waits');
    assert.match(html, /lucide-hand/, 'a hand icon');
    assert.match(html, /border-amber-500\/30/);
    assert.match(html, /text-amber-300/);
    assert.match(html, />Go to it</);
    assert.doesNotMatch(html, /Open Writer/);
    assert.match(html, /min-h-\[44px\]/, '44 px target on a phone');
    assert.match(html, /Stop “Draft the email”/, 'Stop stays');
    assert.doesNotMatch(html, /holo|kw-sticker/);
  }
});

test('32j: without an ask, or finished with no open question, the card is unchanged', () => {
  const working = card.render(props({ meta: wMeta, live: { ...delegation('running'), id: 'd1' }, waiting: null }));
  assert.match(working, /Writer is working on it/);
  assert.match(working, /animate-spin/);
  assert.match(working, /Open Writer&#x27;s thread|Open Writer's thread/);
  for (const waiting of ['approval', null]) {
    const done = card.render(props({ meta: wMeta, live: { ...delegation('completed'), id: 'd1' }, waiting }));
    assert.match(done, /Writer finished/);
    assert.doesNotMatch(done, /Go to it|needs your OK|needs your answer/);
    assert.doesNotMatch(done, /border-amber-500\/30|lucide-hand/);
    assert.match(done, /Open Writer&#x27;s thread|Open Writer's thread/);
  }
});

test('tnac: a finished teammate whose question is still open says it needs the answer, in amber, with "Go to it"', () => {
  const rMeta = { ...wMeta, kind: 'delegation_result', status: 'completed' };
  const html = card.render(props({ meta: rMeta, text: 'Blocked: the budget per person.', live: { ...delegation('completed'), id: 'd1' }, waiting: 'question' }));
  assert.match(html, /Result from/, 'the heading stays');
  assert.match(html, /Blocked: the budget per person\./, 'the result text stays');
  assert.match(html, /role="status"[^>]*>.*Writer needs your answer to finish/s);
  assert.doesNotMatch(html, /Writer finished/);
  assert.match(html, /lucide-hand/);
  assert.match(html, /border-amber-500\/30/);
  assert.match(html, /text-amber-300/);
  assert.match(html, />Go to it</);
  assert.match(html, /aria-label="Go to Writer&#x27;s thread"|aria-label="Go to Writer's thread"/);
  assert.doesNotMatch(html, /Stop “/, 'Stop only while it runs');
  assert.doesNotMatch(html, /holo|kw-sticker/);
});

// ---------------------------------------------------------------------------
// limit-wait-says-so (m3 card half): a hand-off a usage limit holds says when it's back

const NOW = Date.parse('2026-11-28T15:40:00Z');
const held = (retry_at) => ({ ...delegation('running'), id: 'd1', retry_at });

test('limit-wait-says-so: a live record with a future retry_at waits for the usage limit; past, unreadable or none does not', () => {
  assert.equal(t.delegationWaiting(wMeta, [], {}, held('2026-11-28T15:42:00Z'), NOW), 'usage_limit');
  assert.equal(t.delegationWaiting(wMeta, [], {}, held('2026-11-28T15:39:00Z'), NOW), null, 'the retry is starting: back to working');
  assert.equal(t.delegationWaiting(wMeta, [], {}, held('soon'), NOW), null, 'unreadable time');
  assert.equal(t.delegationWaiting(wMeta, [], {}, held(null), NOW), null);
  assert.equal(t.delegationWaiting(wMeta, [], {}, { ...delegation('running'), id: 'd1' }, NOW), null, 'no retry_at at all');
  assert.equal(t.delegationWaiting(wMeta, [], {}, undefined, NOW), null, 'no live record yet');
  // An ask to the person outranks the limit
  assert.equal(t.delegationWaiting(wMeta, [], { q1: ques() }, held('2026-11-28T15:42:00Z'), NOW), 'question');
  assert.equal(t.delegationWaiting(wMeta, [appr()], {}, held('2026-11-28T15:42:00Z'), NOW), 'approval');
  assert.equal(t.delegationRetryAt(held('2026-11-28T15:42:00Z'), NOW)?.toISOString(), '2026-11-28T15:42:00.000Z');
});

test('limit-wait-says-so: the line says the teammate waits for the usage limit and when it is back', () => {
  assert.equal(t.delegationStatusLine('running', 'Researcher', { waiting: 'usage_limit', back: '16:42' }), 'Researcher waits for the usage limit · back 16:42');
  assert.equal(t.delegationStatusLine('running', 'Researcher', { waiting: 'usage_limit' }), 'Researcher waits for the usage limit', 'no time: never guesses one');
  assert.equal(t.delegationStatusLine('completed', 'Researcher', { waiting: 'usage_limit', back: '16:42' }), 'Researcher finished');
});

test('limit-wait-says-so: the card shows the wait in quiet amber with a clock, no spinner, and keeps its thread button', () => {
  const at = new Date(Date.now() + 60 * 60_000);
  const html = card.render(props({ meta: wMeta, live: held(at.toISOString()), waiting: 'usage_limit' }));
  assert.match(html, /role="status"[^>]*>.*Writer waits for the usage limit · back (\w{3} )?\d{1,2}:\d{2}(\u00a0[AP]M)?</s, 'the time on the person\'s clock');
  assert.doesNotMatch(html, /is working on it/);
  assert.doesNotMatch(html, /animate-spin/, 'no spinner while it waits');
  assert.match(html, /lucide-clock/, 'a clock icon');
  assert.doesNotMatch(html, /lucide-hand/, 'not the hand: nothing for the person to do');
  assert.match(html, /text-amber-300/);
  assert.doesNotMatch(html, />Go to it</, 'not an ask');
  assert.match(html, /Open Writer&#x27;s thread|Open Writer's thread/);
  assert.match(html, /Stop “Draft the email”/, 'Stop stays');
  // Once the retry starts (no retry_at), the same card is back to working
  const working = card.render(props({ meta: wMeta, live: { ...delegation('running'), id: 'd1' }, waiting: null }));
  assert.match(working, /Writer is working on it/);
  assert.match(working, /animate-spin/);
});

test('32j: App passes the waiting state to the delegation card from pending approvals and questions', async () => {
  const app = await readFile(new URL('../src/App.tsx', import.meta.url), 'utf8');
  const fn = app.slice(app.indexOf('const renderDelegation'), app.indexOf('// Search result picked'));
  assert.match(fn, /delegationWaiting\(meta, pendingApprovals, questions, live\)/, 'limit-wait-says-so: with the live record');
  assert.match(fn, /const live = delegations\[meta\.delegation_id\]/);
  assert.match(fn, /delegationWaitingApproval\(meta, pendingApprovals\)/);
  assert.match(fn, /approvalAction\(/, 'the approval card\'s own words');
  assert.match(fn, /waiting=\{/);
  assert.match(fn, /waitingAction=\{/);
});

test('32j: a non-shell approval reads in the approval card\'s own words', async () => {
  const root = fileURLToPath(new URL('..', import.meta.url));
  const out = await build({
    stdin: { contents: "export { approvalAction } from './src/components/ModernApprovalCard';", resolveDir: root, loader: 'tsx' },
    bundle: true, write: false, format: 'esm', platform: 'node', jsx: 'automatic', logLevel: 'silent', define: { 'process.env.NODE_ENV': '"production"' },
  });
  const { approvalAction } = await import(`data:text/javascript;base64,${Buffer.from(out.outputFiles[0].text).toString('base64')}`);
  const pr = appr({ tool_name: 'mcp__github__create_pull_request', details: { kwant_id: 'writer' } });
  const action = approvalAction(t.delegationWaitingApproval(wMeta, [pr]));
  assert.equal(t.delegationStatusLine('running', 'Writer', { waiting: 'approval', action }), 'Writer needs your OK to open a pull request on GitHub');
  const sh = appr({ tool_name: 'Bash', details: { command: 'npm test' } });
  assert.equal(t.delegationStatusLine('running', 'Writer', { waiting: 'approval', action: approvalAction(sh) }), 'Writer needs your OK to run a command');
});

// ---------------------------------------------------------------------------
// 32m-ui: a teammate that switched account mid-run says so on its Result card

const fo = (extra = {}) => ({ to_name: 'Work Claude', from_name: 'Personal', class: 'quota', retry_at: '2026-11-21T08:49:00Z', ...extra });

test('32m: parse keeps a good failover and drops bad ones', () => {
  const m = t.parseDelegationMeta(metaJson({ failover: fo() }));
  assert.deepEqual(m.failover, { to_name: 'Work Claude', from_name: 'Personal', class: 'quota', retry_at: '2026-11-21T08:49:00Z' });
  assert.equal(t.parseDelegationMeta(metaJson({ failover: fo({ retry_at: null, class: 'auth' }) })).failover.retry_at, null);
  const sparse = t.parseDelegationMeta(metaJson({ failover: { to_name: 'Work Claude' } })).failover;
  assert.deepEqual(sparse, { to_name: 'Work Claude', from_name: '', class: '', retry_at: null }, 'only to_name is required');
  for (const bad of [null, [], [fo()], 'Work Claude', 42, {}, { to_name: '' }, { to_name: '   ' }, { to_name: 5 }, { from_name: 'Personal' }]) {
    const p = t.parseDelegationMeta(metaJson({ failover: bad }));
    assert.ok(p, `still parses with failover ${JSON.stringify(bad)}`);
    assert.equal(p.failover, undefined, JSON.stringify(bad));
  }
  assert.equal(t.parseDelegationMeta(metaJson()).failover, undefined, 'no key, no failover');
});

test('32m: the switch wording follows the class', () => {
  assert.equal(t.failoverText('Writer', fo()), 'Writer switched to Work Claude after Personal ran out of usage');
  assert.equal(t.failoverText('Writer', fo({ class: 'auth' })), 'Writer switched to Work Claude after Personal was signed out');
  assert.equal(t.failoverText('Writer', fo({ class: 'other' })), 'Writer switched to Work Claude');
  assert.equal(t.failoverText('Writer', fo({ from_name: '' })), 'Writer switched to Work Claude', 'never names an empty account');
});

const foMeta = (extra = {}) => t.parseDelegationMeta(metaJson({ specialist_name: 'Writer', title: 'Draft the email', failover: fo(), ...extra }));

test('32m: a result card with failover shows a quiet "on Work Claude" chip with the full wording', () => {
  for (const [cls, why] of [['quota', 'after Personal ran out of usage'], ['auth', 'after Personal was signed out']]) {
    const html = card.render(props({ meta: foMeta({ failover: fo({ class: cls }) }), text: 'Here is the draft.' }));
    assert.match(html, /data-failover-chip/);
    assert.match(html, /<span aria-hidden="true" class="min-w-0 \[overflow-wrap:anywhere\]">on Work Claude<\/span>/, "wraps a long name instead of clipping");
    assert.match(html, new RegExp(`title="Writer switched to Work Claude ${why}"`));
    assert.match(html, new RegExp(`class="sr-only">Writer switched to Work Claude ${why}<`));
    assert.match(html, /data-failover-chip[^>]*class="[^"]*text-\[11px\][^"]*text-zinc-400/, 'zinc, 11 px');
    assert.doesNotMatch(html, /holo|kw-sticker|amber|rose/, 'a plain chip');
    assert.match(html, /Writer finished/, 'card text unchanged');
    assert.match(html, /Here is the draft\./);
  }
});

test('32m: no chip without the key, or on started, stalled, failed or stopped cards', () => {
  const plain = card.render(props({ meta: foMeta({ failover: undefined }), text: 'Here is the draft.' }));
  assert.doesNotMatch(plain, /data-failover-chip|on Work Claude|switched to/);
  const cases = [
    props({ meta: foMeta({ kind: 'delegation_started', status: 'running' }) }),
    props({ meta: foMeta({ kind: 'delegation_stalled', status: 'running' }), text: 'still at it' }),
    props({ meta: foMeta({ status: 'failed' }), text: 'x' }),
    props({ meta: foMeta({ status: 'cancelled' }), text: 'x' }),
    props({ meta: foMeta(), text: 'x', live: { ...delegation('cancelled'), id: 'd1' } }),
  ];
  for (const p of cases) {
    const html = card.render(p);
    assert.doesNotMatch(html, /data-failover-chip|on Work Claude|switched to/, `${p.meta.kind} ${p.meta.status}`);
  }
});
