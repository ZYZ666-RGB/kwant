// #1473: a channel (or space) a bot makes, changes or undoes shows in the sidebar without a reload.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`
  export { changesChannels, changesSpaces } from './src/botActions';
  export { debouncedReload, reloadListsFor } from './src/liveLists';
  export { normalizeChannels } from './src/botDelete';
`);

const card = (over = {}) => ({
  kind: 'bot_action', action_id: 'a1', action: 'channel_create', kwant_id: 'k1', target_kind: 'channel', target_id: 'c9',
  summary: 'created channel #launch', details: { channel_id: 'c9', name: 'launch' },
  status: 'applied', can_undo: true, needs_confirmation: false, created_at: '2026-11-30T06:00:00Z', resolved_at: null, ...over,
});
const updated = (over) => ({ action: { id: 'a1', card: card(over) } });
const added = (over) => ({ message: { id: 'm1', meta: card(over) } });
const tick = (ms) => new Promise((r) => setTimeout(r, ms));

test('changesChannels: a channel action that was applied, undone or confirmed reloads the channel list', () => {
  assert.equal(m.changesChannels('bot_action_updated', updated({})), true);
  assert.equal(m.changesChannels('BotActionUpdated', updated({ status: 'undone' })), true);
  assert.equal(m.changesChannels('bot_action_updated', updated({ status: 'confirmed' })), true);
  assert.equal(m.changesChannels('bot_action_updated', updated({ action: 'channel_update', summary: 'renamed #launch to #ship' })), true);
  // The card can land before its update event.
  assert.equal(m.changesChannels('message_added', added({})), true);
  assert.equal(m.changesChannels('MessageAdded', added({ action: 'channel_update' })), true);
});

test('changesChannels: not a channel, or nothing changed yet: leave the list', () => {
  assert.equal(m.changesChannels('bot_action_updated', updated({ status: 'pending' })), false);
  assert.equal(m.changesChannels('bot_action_updated', updated({ status: 'declined' })), false);
  assert.equal(m.changesChannels('bot_action_updated', updated({ action: 'bot_create', target_kind: 'bot' })), false);
  assert.equal(m.changesChannels('bot_action_updated', updated({ action: 'routine_create', target_kind: 'routine' })), false);
  assert.equal(m.changesChannels('message_added', added({ target_kind: 'routine' })), false);
  assert.equal(m.changesChannels('message_added', { message: {} }), false);
  assert.equal(m.changesChannels('turn_ended', updated({})), false);
  assert.equal(m.changesChannels('bot_action_updated', null), false);
});

test('changesSpaces: a bot’s space_create / space_update (or its undo) reloads the space switcher', () => {
  assert.equal(m.changesSpaces('bot_action_updated', updated({ action: 'space_create', target_kind: 'space' })), true);
  assert.equal(m.changesSpaces('message_added', added({ action: 'space_update', target_kind: 'space' })), true);
  assert.equal(m.changesSpaces('bot_action_updated', updated({ action: 'space_create', target_kind: 'space', status: 'undone' })), true);
  assert.equal(m.changesSpaces('bot_action_updated', updated({ action: 'space_create', target_kind: 'space', status: 'pending' })), false);
  assert.equal(m.changesSpaces('bot_action_updated', updated({})), false);
});

test('a bot creating a channel re-reads /api/channels once per burst, and the new channel is applied', async () => {
  const calls = [];
  const prevFetch = globalThis.fetch;
  globalThis.fetch = async (url) => {
    calls.push(String(url));
    return { ok: true, json: async () => [{ id: 'c1', name: 'general', member_kwants: ['k1'] }, { id: 'c9', name: 'launch', member_kwants: ['k1', 'k2'] }] };
  };
  try {
    const applied = [];
    const spaces = [];
    const lists = {
      channels: m.debouncedReload(async () => m.normalizeChannels(await (await fetch('/api/channels')).json()), (fresh) => applied.push(fresh), 10),
      spaces: m.debouncedReload(async () => undefined, () => spaces.push(1), 10),
    };
    // The card and the update event arrive together: one read.
    m.reloadListsFor('message_added', added({}), lists);
    m.reloadListsFor('bot_action_updated', updated({}), lists);
    // A bot or routine card doesn't touch the channel list.
    m.reloadListsFor('bot_action_updated', updated({ target_kind: 'bot' }), lists);
    await tick(40);
    assert.deepEqual(calls, ['/api/channels']);
    assert.equal(applied.length, 1);
    assert.deepEqual(applied[0].map((c) => c.id), ['c1', 'c9']);
    assert.deepEqual(applied[0][1].member_kwants, ['k1', 'k2']);
    assert.equal(spaces.length, 0);
    // Undone elsewhere: read again; a space card reloads the switcher.
    m.reloadListsFor('bot_action_updated', updated({ status: 'undone' }), lists);
    m.reloadListsFor('bot_action_updated', updated({ action: 'space_create', target_kind: 'space' }), lists);
    await tick(40);
    assert.equal(calls.length, 2);
    assert.equal(spaces.length, 1);
  } finally {
    globalThis.fetch = prevFetch;
  }
});

test('a failed read leaves the list as it is; a late reply never overwrites a newer one', async () => {
  const applied = [];
  const failing = m.debouncedReload(async () => { throw new Error('offline'); }, (v) => applied.push(v), 5);
  failing.schedule();
  await tick(20);
  assert.deepEqual(applied, []);

  let n = 0;
  const slow = m.debouncedReload(() => { const mine = ++n; return tick(mine === 1 ? 40 : 1).then(() => mine); }, (v) => applied.push(v), 1);
  slow.schedule();
  await tick(10); // the first read is in flight
  slow.schedule();
  await tick(60);
  assert.deepEqual(applied, [2]);

  const cancelled = m.debouncedReload(async () => 'x', (v) => applied.push(v), 5);
  cancelled.schedule();
  cancelled.cancel();
  await tick(20);
  assert.deepEqual(applied, [2]);
});
