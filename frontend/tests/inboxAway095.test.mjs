// 0.9.5 F (release-095/inbox-away/brief.md): Inbox "Done while you were away". Sections, the done pane's
// order and copy (mockup 2), Looks good / Ask to redo, Roll back only when something changed, the 7-day
// footer, and the routine History link to a run's result.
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
const fetched = [];
const notFound = async (url) => (fetched.push(String(url)), { ok: false, status: 404, json: async () => ({}) });
g.fetch = notFound;

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export * as away from './src/doneAway';
  export * as fx from './src/doneAwayFixture';
  export * as store from './src/inboxStore';
  export { InboxNew } from './src/components/InboxNew';
  export { DoneItemView, useDoneDetail } from './src/components/DoneDetail';
  export { RoutinesPanel, runResultTarget } from './src/components/RoutinesPanel';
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

async function mountInbox(props = {}, data = clone(fx.AWAY_INBOX)) {
  document.body.innerHTML = '';
  sessionStorage.clear();
  window.history.replaceState(null, '', '/inbox');
  s.inboxStore.reset();
  s.inboxSource.get = async () => data;
  s.inboxStore.patch({ data });
  const el = document.createElement('div');
  document.body.appendChild(el);
  const root = createRoot(el);
  root.render(h(m.InboxNew, { onOpen: () => {}, noLoad: true, wide: true, now: Date.parse(data.now), placeName: fx.awayPlaceName, ...props }));
  await settle();
  return { el, root, q: (x) => el.querySelector(x), qa: (x) => [...el.querySelectorAll(x)] };
}

test('sections: Needs you holds waiting and failed, Done holds to review and finished; a routine run folds into its review', () => {
  const r = a.sectionItems(fx.AWAY_INBOX);
  assert.deepEqual(r.needs.map((i) => i.id), ['ap-1']);
  assert.deepEqual(r.done.map((i) => i.id), ['r-prices', 'tj-spring'], 'the run row is folded, the team job stays');
  assert.equal(r.runFor['r-prices'].id, 'run-1');
  // A run of another routine, or one far from the review's time, is not folded.
  const far = clone(fx.AWAY_INBOX);
  far.items.find((i) => i.id === 'run-1').timestamp = '2026-11-11T20:00:00Z';
  assert.deepEqual(a.sectionItems(far).done.map((i) => i.id), ['r-prices', 'run-1', 'tj-spring']);
  assert.equal(a.rowKicker(fx.AWAY_ROUTINE_REVIEW), 'Routine');
  assert.equal(a.doneTitle(fx.AWAY_ROUTINE_REVIEW), 'Competitor prices');
});

test('meta line: what ran, when, and why; without the run it leaves the why out', () => {
  const it = fx.AWAY_ROUTINE_REVIEW;
  const SAME_DAY = Date.parse('2026-11-11T23:30:00Z'); // the run's own day
  assert.equal(a.metaLine(it, fx.AWAY_ROUTINE, fx.AWAY_RUN, SAME_DAY), 'Ben · routine, every Mon 9:00\u00a0AM · ran 10:51\u00a0PM because you pressed Run now');
  assert.equal(a.metaLine(it, fx.AWAY_ROUTINE, { ...fx.AWAY_RUN, trigger: 'schedule' }, SAME_DAY), 'Ben · routine, every Mon 9:00\u00a0AM · ran 10:51\u00a0PM on schedule');
  assert.equal(a.metaLine({ ...it, source: undefined }, null, null, SAME_DAY), 'Ben · routine · ran 10:51\u00a0PM');
  // Part B's source.trigger, when the run isn't loaded; an app event says so (Needs B 5).
  assert.equal(a.metaLine(it, null, null, SAME_DAY), 'Ben · routine · ran 10:51\u00a0PM because you pressed Run now');
  assert.equal(a.metaLine({ ...it, source: { ...it.source, trigger: 'event' } }, null, null, SAME_DAY), 'Ben · routine · ran 10:51\u00a0PM on an app event');
  assert.equal(a.metaLine(it, fx.AWAY_ROUTINE, { ...fx.AWAY_RUN, trigger: 'event' }, SAME_DAY), 'Ben · routine, every Mon 9:00\u00a0AM · ran 10:51\u00a0PM on an app event');
  // 18d: read the next day (the fixture's own now), the time says its day; another year adds the year.
  const NEXT_DAY = Date.parse(fx.AWAY_INBOX.now);
  assert.equal(a.metaLine(it, fx.AWAY_ROUTINE, fx.AWAY_RUN, NEXT_DAY), 'Ben · routine, every Mon 9:00\u00a0AM · ran Nov 11, 10:51\u00a0PM because you pressed Run now');
  assert.equal(a.metaLine(fx.AWAY_HANDOFF, null, null, NEXT_DAY), 'Cody · finished Nov 11, 10:45\u00a0PM');
  assert.equal(a.metaLine(fx.AWAY_HANDOFF, null, null, Date.parse('2027-01-04T09:00:00Z')), 'Cody · finished Nov 11, 2026, 10:45\u00a0PM');
  assert.equal(a.metaLine({ ...fx.AWAY_HANDOFF, timestamp: 'nope' }, null, null, NEXT_DAY), 'Cody', 'a bad time drops the time');
  assert.equal(a.scheduleShort({ type: 'daily', time: '08:30', tz: 'UTC' }), 'every day 8:30\u00a0AM');
  assert.equal(a.scheduleShort({ type: 'interval', every_minutes: 120 }), 'every 2 h');
  assert.equal(a.scheduleShort(null), '');
});

test('trail: tool steps at their own time, thinking left out, then where the answer was written', () => {
  const rows = a.trailFrom(fx.AWAY_MESSAGE, '@Spring launch');
  assert.deepEqual(rows.map((r) => `${r.at} ${r.what}${r.detail ? ' · ' + r.detail : ''}`), [
    '10:51:02\u00a0PM Opened beanline.example.com · found House Blend 1 kg $24.00, 15% off until Mar 31',
    '10:51:05\u00a0PM Opened roastco.example.com · found 1 kg $27.00, free shipping over $40',
    '10:51:09\u00a0PM Compared with last Monday’s run · nothing changed',
    '10:51:10\u00a0PM Wrote the answer in @Spring launch',
  ]);
  assert.deepEqual(a.trailFrom({ ...fx.AWAY_MESSAGE, meta: null }, 'x'), [], 'no saved steps: no made-up trail');
  assert.deepEqual(a.trailFrom(null, 'x'), []);
});

test('changed: the item field wins, then meta.changed, then rollback_ok; Roll back hides when nothing changed', () => {
  const it = fx.AWAY_ROUTINE_REVIEW;
  assert.equal(a.changedState(it, null), false);
  const noField = { ...it, changed: undefined };
  assert.equal(a.changedState(noField, { ...fx.AWAY_MESSAGE, meta: { changed: false } }), false);
  assert.equal(a.changedState(noField, null), true, 'rollback_ok means there is something to roll back');
  assert.equal(a.changedState({ ...noField, rollback_ok: false }, null), null);
  assert.equal(a.rollbackShown(it, false), false);
  assert.equal(a.rollbackShown(it, null), true);
  assert.equal(a.rollbackShown({ ...it, rollback_ok: false }, true), false);
  assert.equal(a.noChecksSet(it), true);
});

test('queue: Needs you · 1 then Done while you were away · 2, kicker and place, unread dots, the 7-day footer', async () => {
  const { q, qa, root } = await mountInbox({ doneDetails: { 'r-prices': fx.AWAY_DETAIL } });
  assert.deepEqual(qa('[data-section]').map((x) => x.getAttribute('data-section')), ['needs', 'done']);
  const heads = qa('[data-section] > h3').map((x) => x.textContent.replace(/\s+/g, ' ').trim());
  assert.match(heads[0], /Needs you · 1/);
  assert.match(heads[1], /Done while you were away · 2/);
  assert.equal(q('[data-row="ap-1"]').textContent.includes('@Spring launch · Ann'), true);
  assert.equal(q('[data-row="r-prices"] [data-kicker]').textContent, 'Routine · ');
  assert.equal(q('[data-row="r-prices"] [data-done-summary]').textContent, 'No change since last week. Beanline still cheapest.');
  assert.equal(q('[data-row="run-1"]'), null, 'the run is folded into its review');
  assert.equal(q('[data-row="tj-spring"] [data-done-summary]').textContent, 'Ben checked 2 shops, Cody drafted the email, you picked 15%');
  // Needs B 2: a team job names the team's size where a row names its bot.
  assert.equal(q('[data-row="tj-spring"]').textContent.includes('@Spring launch · 3 bots'), true);
  // Needs B 1: the header counts what is new, unread rows get a dot with "New" for screen readers.
  assert.equal(q('[data-inbox-new] h2 + p').textContent, '2 new since you last looked, 2 h ago');
  assert.equal(q('[data-row="r-prices"] [data-unread]').textContent, 'New');
  assert.ok(q('[data-row="ap-1"] [data-unread]'));
  assert.equal(q('[data-row="tj-spring"] [data-unread]'), null, 'a read row has no dot');
  assert.equal(q('[data-done-footer]').textContent, 'Done items stay here for 7 days.');
  assert.equal(q('[data-earlier]'), null, 'Earlier this week is gone: the list already holds 7 days');
  root.unmount();
});

test('approval row: its own question when sent, else the card action; title alone is never used', async () => {
  const data = clone(fx.AWAY_INBOX);
  let r = await mountInbox({}, data);
  const title = (q) => q('[data-row="ap-1"]').textContent;
  assert.match(title(r.q), /Approve “Spring sale: 15% off”\?/);
  // F6: the subline still says what the bot wants to use.
  assert.equal(r.q('[data-row="ap-1"] [data-approval-use]').textContent, '· use gmail');
  r.root.unmount();
  const bare = clone(fx.AWAY_INBOX);
  const ap = bare.items.find((x) => x.id === 'ap-1');
  delete ap.question;
  ap.title = 'Use gmail (mail)';
  r = await mountInbox({}, bare);
  assert.equal(title(r.q).includes('Use gmail (mail)'), false, 'no raw server title');
  assert.equal(title(r.q).includes('Approve “Spring sale'), false);
  assert.equal(r.q('[data-row="ap-1"] [data-approval-use]'), null, 'no question: the title already names the tool');
  r.root.unmount();
});

test('pane order: meta, chips, answer with Open in chat, What Ben did, Why, then Looks good and Ask Ben to redo…', async () => {
  const opened = [];
  const edits = [];
  const { q, qa, root } = await mountInbox({ doneDetails: { 'r-prices': fx.AWAY_DETAIL }, onOpenMessage: (t) => opened.push(t), onEditRoutine: (id) => edits.push(id) });
  await click(q('[data-option="r-prices"]'));
  const pane = q('[data-done-answer]').closest('section[role="region"], [data-review-item], div');
  assert.ok(pane);
  const order = ['[data-done-meta]', '[data-done-chips]', '[data-done-answer]', '[data-done-trail]', '[data-done-why]', '[data-approve]'];
  const els = order.map((x) => q(x));
  els.forEach((e, i) => assert.ok(e, `${order[i]} is drawn`));
  for (let i = 1; i < els.length; i++) {
    assert.ok(els[i - 1].compareDocumentPosition(els[i]) & Node.DOCUMENT_POSITION_FOLLOWING, `${order[i - 1]} comes before ${order[i]}`);
  }
  assert.equal(q('[data-done-meta]').textContent, 'Ben · routine, every Mon 9:00\u00a0AM · ran Nov 11, 10:51\u00a0PM because you pressed Run now');
  assert.match(q('[data-chip="read-only"]').textContent, /Read only · changed nothing/);
  assert.match(q('[data-chip="no-checks"]').textContent, /No checks set · Add one/);
  // F2: a neutral chip, not amber; F1: the inline links stay compact and keep the 44 px tap area.
  assert.equal(/amber/.test(q('[data-chip="no-checks"]').className), false);
  for (const x of ['[data-add-check]', '[data-open-in-chat]', '[data-edit-routine]']) {
    assert.ok(q(x).hasAttribute('data-compact'), `${x} is compact`);
    assert.match(q(x).className, /kw-hit/);
  }
  // F5: the answer's scroller is a focusable, named region; on a phone its cells don't wrap.
  const ans = q('[data-answer-text]');
  assert.equal(ans.getAttribute('tabindex'), '0');
  assert.equal(ans.getAttribute('role'), 'region');
  assert.equal(ans.getAttribute('aria-label'), 'Ben’s answer');
  assert.match(ans.className, /max-sm:\[&_td\]:whitespace-nowrap/);
  assert.match(q('[data-done-answer] h3').textContent, /Ben’s answer/);
  assert.ok(q('[data-done-answer] table'), 'the answer is the message, table and all');
  assert.equal(q('[data-done-answer]').innerHTML.includes('<script'), false);
  assert.match(q('[data-done-trail] h3').textContent, /What Ben did/);
  assert.equal(qa('[data-trail-row]').length, 4);
  assert.match(q('[data-why-quote]').textContent, /^Check Beanline and RoastCo prices/);
  assert.match(q('[data-done-why]').textContent, /You set up this routine on Nov 11:/);
  assert.equal(q('[data-approve]').textContent.trim(), 'Looks good');
  assert.equal(q('[data-send-back]').textContent.trim(), 'Ask Ben to redo…');
  assert.equal(qa('kbd').length, 0, 'no letter hints on the buttons');
  assert.equal(q('[data-approve]').getAttribute('aria-keyshortcuts'), 'A', 'the shortcut stays');
  assert.equal(q('[data-roll-back]'), null, 'nothing changed: no Roll back');
  assert.equal(q('[data-verdict]'), null, 'no checks: no verdict box');
  await click(q('[data-open-in-chat]'));
  assert.deepEqual(opened, [fx.AWAY_TARGET]);
  await click(q('[data-edit-routine]'));
  await click(q('[data-add-check]'));
  assert.deepEqual(edits, ['rt-prices', 'rt-prices']);
  // Re-check 4: with no checks set, Ask Ben to redo promises no checker.
  await click(q('[data-send-back]'));
  const steps = q('[data-send-panel] ul').textContent;
  assert.match(steps, /Ben starts round \d+ with your note and the work so far\./);
  assert.equal(/checker/.test(steps), false);
  root.unmount();
});

test('a review that changed something keeps Roll back; a non-routine review keeps its old layout', async () => {
  const data = clone(fx.AWAY_INBOX);
  data.items.find((i) => i.id === 'r-prices').changed = true;
  const { q, root } = await mountInbox({ doneDetails: { 'r-prices': fx.AWAY_DETAIL } }, data);
  await click(q('[data-option="r-prices"]'));
  assert.ok(q('[data-roll-back]'), 'Roll back shows when something changed');
  assert.equal(q('[data-chip="read-only"]'), null);
  root.unmount();
});

test('a team job opens in the pane: led-by meta, the lead’s answer, the team’s trail with who, skipped and dropped steps, Why', async () => {
  const opened = [];
  const { q, qa, root } = await mountInbox({ onOpenMessage: (t) => opened.push(t) });
  await click(q('[data-option="tj-spring"]'));
  assert.equal(q('[data-done-meta]').textContent, 'Ann led Ben and Cody · finished Nov 11, 10:45\u00a0PM');
  assert.equal(q('[data-done-answer] h3').textContent, 'Ann’s answer');
  assert.match(q('[data-answer-text]').textContent, /^Done: Ben checked 2 shops/, 'the served excerpt, as text');
  assert.equal(q('[data-done-trail] h3').textContent, 'What the team did');
  assert.equal(q('[data-trail-dropped]').textContent.trim(), '3 more steps before these');
  const rows = qa('[data-trail-row]');
  assert.equal(rows.length, 5, 'four steps, then the answer');
  assert.equal(rows[0].querySelector('[data-trail-by]').textContent, 'Ben');
  assert.match(rows[0].textContent, /Ben · Opened beanline\.example\.com · House Blend/);
  assert.equal(rows[1].getAttribute('data-status'), 'error');
  assert.ok(rows[1].querySelector('[aria-label="Failed"]'));
  // Re-check 1: the bot's name leads, then the icon, then what happened and the word "failed".
  assert.equal(rows[1].querySelector('span').firstElementChild.hasAttribute('data-trail-by'), true, 'the name comes first');
  assert.match(rows[1].textContent, / · failed( · |$)/);
  assert.ok(rows[1].querySelector('[data-trail-by]').compareDocumentPosition(rows[1].querySelector('[aria-label="Failed"]')) & Node.DOCUMENT_POSITION_FOLLOWING);
  assert.equal(rows[3].getAttribute('data-status'), 'skipped');
  assert.match(rows[3].textContent, /Cody · Sent the draft to the list · skipped/);
  assert.equal(rows[3].querySelector('[aria-label="Failed"]'), null, 'skipped: no icon');
  assert.match(rows[3].lastElementChild.className, /text-zinc-400/);
  assert.match(rows[4].textContent, /Wrote the answer in @Spring launch/);
  assert.match(q('[data-done-why]').textContent.replace(/\s+/g, ' '), /You asked: Plan a spring sale for the house blend and draft the email\.$/);
  assert.equal(q('[data-done-why]').getAttribute('data-done-why'), 'request');
  assert.equal(q('[data-why-quote]').textContent, 'Plan a spring sale for the house blend and draft the email.');
  assert.equal(q('[data-redo]').textContent.trim(), 'Ask Ann to redo in chat');
  await click(q('[data-redo]'));
  assert.deepEqual(opened, [{ message_id: 'm-spring', channel_id: 'c-spring', kwant_id: 'k-ann', thread_id: null }], 'opens the lead’s answer');
  root.unmount();
});

test('done-rows-fold-handoffs: the team job’s pane lists its folded hand-offs, one line each, and Open opens that thread', async () => {
  const opened = [];
  const { q, qa, root } = await mountInbox({ onOpen: (i) => opened.push(i) });
  // Collapsed row: unchanged, no hand-off lines in it
  assert.equal(q('[data-row="tj-spring"] [data-folded-row]'), null);
  await click(q('[data-option="tj-spring"]'));
  assert.equal(q('[data-done-folded] h3').textContent, 'Hand-offs');
  const rows = qa('[data-folded-row]');
  assert.deepEqual(rows.map((r) => r.getAttribute('data-folded-row')), ['dl-1', 'dl-2']);
  assert.match(rows[0].textContent, /^Ben · Compare house blend prices · Nov 11, 10:34\u00a0PM\s*Open/);
  assert.equal(rows[0].querySelector('time').getAttribute('dateTime'), fx.AWAY_TEAM_JOB.folded[0].timestamp);
  const open = rows[1].querySelector('[data-open-folded="dl-2"]');
  assert.equal(open.getAttribute('aria-label'), 'Open Cody’s hand-off: Draft the spring sale email');
  // It sits after the trail and before Why
  assert.ok(q('[data-done-trail]').compareDocumentPosition(q('[data-done-folded]')) & Node.DOCUMENT_POSITION_FOLLOWING);
  assert.ok(q('[data-done-folded]').compareDocumentPosition(q('[data-done-why]')) & Node.DOCUMENT_POSITION_FOLLOWING);
  await click(open);
  assert.equal(opened.length, 1);
  assert.equal(opened[0].kind, 'delegation');
  assert.equal(opened[0].id, 'dl-2');
  assert.equal(opened[0].kwant_id, 'k-cody');
  assert.deepEqual(opened[0].link, { thread_id: 'th-cody', channel_id: null, direct_kwant_id: null });
  root.unmount();
});

test('done-rows-fold-handoffs: teamFolded keeps valid entries of team jobs only; none, none drawn', async () => {
  assert.equal(a.teamFolded(fx.AWAY_TEAM_JOB).length, 2);
  assert.deepEqual(a.teamFolded({ ...fx.AWAY_TEAM_JOB, folded: undefined }), []);
  assert.deepEqual(a.teamFolded({ ...fx.AWAY_TEAM_JOB, kind: 'delegation' }), [], 'only team jobs');
  const bad = [null, { delegation_id: 'x', kwant_name: 'B', title: '', link: { thread_id: 't' } }, { delegation_id: 'y', kwant_name: 'B', title: 'T', link: { thread_id: null, channel_id: null, direct_kwant_id: null } }, { delegation_id: 'z', kwant_name: 'B', title: 'T' }];
  assert.deepEqual(a.teamFolded({ ...fx.AWAY_TEAM_JOB, folded: [...bad, fx.AWAY_TEAM_JOB.folded[0]] }).map((f) => f.delegation_id), ['dl-1']);
  const data = clone(fx.AWAY_INBOX);
  delete data.items.find((i) => i.id === 'tj-spring').folded;
  const { q, root } = await mountInbox({}, data);
  await click(q('[data-option="tj-spring"]'));
  assert.equal(q('[data-done-folded]'), null, 'an older server sends no folded: no section');
  root.unmount();
});

test('done-rows-fold-handoffs round 2: on phone the time goes under the line with no hanging dot; m1+m2 is 3 rows, one Not checked', async () => {
  let r = await mountInbox();
  await click(r.q('[data-option="tj-spring"]'));
  const t = r.q('[data-folded-row="dl-1"] time');
  assert.match(t.parentElement.className, /\bblock\b/);
  assert.match(t.parentElement.className, /\bsm:inline\b/);
  const dot = t.previousElementSibling;
  assert.equal(dot.textContent, ' · ');
  assert.equal(dot.getAttribute('aria-hidden'), 'true');
  assert.match(dot.className, /\bhidden sm:inline\b/);
  r.root.unmount();
  r = await mountInbox({}, clone(fx.AWAY_M1M2_INBOX));
  assert.deepEqual(r.qa('[data-row]').map((x) => x.getAttribute('data-row')).sort(), ['r-ben', 'r-cody', 'tj-spring']);
  await click(r.q('[data-option="tj-spring"]'));
  assert.equal(r.qa('[data-done-check="not_checked"]').length, 1, 'one Not checked box, on the job');
  assert.equal(r.qa('[data-folded-row]').length, 2);
  r.root.unmount();
});

test('F7: a finished hand-off with no review and no part B fields: summary answer, Ask Cody to redo in chat opens its chat', async () => {
  const data = clone(fx.AWAY_INBOX);
  data.items.push(clone(fx.AWAY_HANDOFF));
  const chats = [];
  const { q, root } = await mountInbox({ onOpen: (i) => chats.push(i.id) }, data);
  await click(q('[data-option="d-spring"]'));
  assert.equal(q('[data-done-meta]').textContent, 'Cody · finished Nov 11, 10:45\u00a0PM');
  assert.match(q('[data-answer-text]').textContent, /Drafted the sale email/);
  assert.equal(q('[data-done-trail]'), null, 'no trail for a job the API has no steps for');
  assert.equal(q('[data-redo]').textContent.trim(), 'Ask Cody to redo in chat');
  await click(q('[data-redo]'));
  assert.deepEqual(chats, ['d-spring']);
  root.unmount();
});

test('Why for a task and a hand-off (Needs B 3)', () => {
  const base = { ...fx.AWAY_HANDOFF, why: 'Check the RoastCo price' };
  assert.equal(a.whyLead({ ...base, why_kind: 'task' }), 'The task said:');
  assert.equal(a.whyLead({ ...base, why_kind: 'ask' }), 'You asked Cody:');
  // Re-check 7: no date from the finish time; a date only from the ask's own time.
  assert.equal(a.whyLead({ ...base, why_kind: 'request' }), 'You asked:');
  assert.equal(a.whyLead({ ...base, why_kind: 'request', why_at: '2026-11-10T21:00:00Z' }), 'You asked on Nov 10:');
  assert.equal(a.whyLead({ ...base, why_kind: 'routine' }), null, 'routines keep their own copy');
  assert.equal(a.whyLead({ ...base, why: '  ', why_kind: 'task' }), null);
  assert.equal(a.ledLine({ ...fx.AWAY_TEAM_JOB, members: [1, 2, 3, 4].map((n) => ({ kwant_id: `k${n}`, kwant_name: `B${n}` })) }), 'Ann led B1, B2 and 2 more');
  assert.equal(a.teamSize({ ...fx.AWAY_TEAM_JOB, members: undefined }), null, 'no members field: no count');
});

test('the pane loads routine, run and message itself through the done api', async () => {
  const calls = [];
  const { q, root } = await mountInbox({ doneApi: fx.awayDoneApi(calls) });
  await click(q('[data-option="r-prices"]'));
  await settle(20);
  assert.deepEqual(calls, ['routines', 'runs:rt-prices', 'message:m-prices']);
  assert.equal(q('[data-done-meta]').textContent, 'Ben · routine, every Mon 9:00\u00a0AM · ran Nov 11, 10:51\u00a0PM because you pressed Run now');
  assert.equal(q('[data-chip="read-only"]') !== null, true);
  root.unmount();
});

test('header: n new, nothing new, and today’s window line on a server older than part B; Done’s empty line', async () => {
  const now = Date.parse(fx.AWAY_INBOX.now);
  assert.equal(a.unreadLine(fx.AWAY_INBOX, now), '2 new since you last looked, 2 h ago');
  const none = clone(fx.AWAY_INBOX);
  none.items.forEach((i) => (i.unread = false));
  none.items = none.items.filter((i) => i.group !== 'waiting_on_you');
  assert.equal(a.unreadLine(none, now), 'Nothing new since you last looked, 2 h ago');
  const old = clone(fx.AWAY_INBOX);
  old.items.forEach((i) => delete i.unread);
  old.since = old.last_seen;
  assert.equal(a.unreadLine(old, now), null);
  const empty = { ...clone(fx.AWAY_INBOX), items: [] };
  assert.equal(a.unreadLine(empty, now), 'Nothing new since you last looked, 2 h ago', 'a 7-day window with nothing in it');
  const doneless = clone(fx.AWAY_INBOX);
  doneless.items = doneless.items.filter((i) => i.group === 'waiting_on_you');
  const { q, root } = await mountInbox({}, doneless);
  assert.equal(q('[data-section="done"] p').textContent, 'Nothing finished in the last 7 days.');
  assert.equal(q('[data-done-footer]'), null, 'Re-check 5: no footer under an empty Done');
  assert.match(q('[data-section="done"] h3').textContent, /· 0/);
  root.unmount();
});

test('inbox-new-count-line: open Needs-you rows are named, never "Nothing new" above them (0.9.61)', () => {
  const now = Date.parse(fx.AWAY_INBOX.now);
  const ask = fx.AWAY_INBOX.items.find((i) => i.group === 'waiting_on_you');
  const done = fx.AWAY_INBOX.items.filter((i) => i.group !== 'waiting_on_you');
  const q = (id, unread) => ({ ...clone(ask), id, unread });
  // 1. Two open questions, both read (the Inbox was opened, so the seen marker moved past them).
  const read2 = { ...clone(fx.AWAY_INBOX), items: [q('ap-1', false), q('ap-2', false), ...clone(done).map((i) => ({ ...i, unread: false }))] };
  assert.equal(a.unreadLine(read2, now), '2 waiting on you · nothing new since you looked');
  assert.equal(a.unreadLine(read2, now), `${a.sectionItems(read2).needs.length} waiting on you · nothing new since you looked`, 'the Needs you heading’s own number');
  assert.equal(a.unreadLine(read2, now, 1), '3 waiting on you · nothing new since you looked', 'a front desk guest is a Needs you row too');
  const justNow = { ...clone(read2), last_seen: fx.AWAY_INBOX.now };
  assert.equal(a.unreadLine(justNow, now), '2 waiting on you · nothing new since you looked', 'the 0.9.60 shoot’s case, no "since just now"');
  // 2. One unread and one read question: the new one is what the line counts, as before.
  const mixed = { ...clone(read2), items: [q('ap-1', true), q('ap-2', false)] };
  assert.equal(a.unreadLine(mixed, now), '1 new since you last looked, 2 h ago');
  // 3. Nothing open and nothing unread: today’s line. A read failed row is open too; a folded run counts once.
  const quiet = { ...clone(read2), items: clone(done).map((i) => ({ ...i, unread: false })) };
  assert.equal(a.unreadLine(quiet, now), 'Nothing new since you last looked, 2 h ago');
  assert.equal(a.unreadLine({ ...quiet, items: [] }, now), 'Nothing new since you last looked, 2 h ago');
  const stuck = { ...clone(quiet), items: [...clone(quiet).items, { ...q('f-1', false), group: 'failed_or_stuck' }] };
  assert.equal(a.unreadLine(stuck, now), '1 waiting on you · nothing new since you looked');
  // 4. A server older than part B: null, so the caller keeps the window line.
  const old = clone(read2);
  old.items.forEach((i) => delete i.unread);
  old.since = old.last_seen;
  assert.equal(a.unreadLine(old, now), null);
  assert.equal(a.unreadLine(old, now, 2), null, 'desk guests do not make an old server look new');
});

test('F3: after Looks good the notice uses the button’s words and the routine’s name; a failure says nothing was saved', async () => {
  g.fetch = async (url) => (fetched.push(String(url)), { ok: true, status: 200, json: async () => ({}) });
  let r = await mountInbox({ doneDetails: { 'r-prices': fx.AWAY_DETAIL } });
  await click(r.q('[data-option="r-prices"]'));
  await click(r.q('[data-approve]'));
  await settle(20);
  assert.equal(r.q('[data-inbox-status]').textContent, 'Looks good: “Competitor prices”.');
  r.root.unmount();
  g.fetch = async (url) => (fetched.push(String(url)), { ok: false, status: 500, json: async () => ({ error: 'Disk full.' }) });
  r = await mountInbox({ doneDetails: { 'r-prices': fx.AWAY_DETAIL } });
  await click(r.q('[data-option="r-prices"]'));
  await click(r.q('[data-approve]'));
  await settle(20);
  assert.equal(r.q('[data-review-status]').textContent, 'Couldn’t save “Competitor prices”. Disk full. Nothing was saved.');
  r.root.unmount();
  g.fetch = notFound;
});

test('F4: on a phone, Ask Ben to redo… spans the row when there is no Roll back', async () => {
  const mm = window.matchMedia;
  window.matchMedia = (query) => ({ matches: /max-width/.test(query), media: query, addEventListener() {}, removeEventListener() {} });
  try {
    let r = await mountInbox({ doneDetails: { 'r-prices': fx.AWAY_DETAIL } });
    await click(r.q('[data-option="r-prices"]'));
    assert.match(r.q('[data-send-back]').className, /col-span-2/);
    r.root.unmount();
    const data = clone(fx.AWAY_INBOX);
    data.items.find((i) => i.id === 'r-prices').changed = true;
    r = await mountInbox({ doneDetails: { 'r-prices': fx.AWAY_DETAIL } }, data);
    await click(r.q('[data-option="r-prices"]'));
    assert.ok(r.q('[data-roll-back]'));
    assert.equal(/col-span-2/.test(r.q('[data-send-back]').className), false, 'with Roll back, the two share the row');
    r.root.unmount();
  } finally {
    window.matchMedia = mm;
  }
});

test('routine History: a run with a result message links to it', () => {
  assert.deepEqual(m.runResultTarget(fx.AWAY_ROUTINE, fx.AWAY_RUN), fx.AWAY_TARGET);
  assert.equal(m.runResultTarget(fx.AWAY_ROUTINE, { ...fx.AWAY_RUN, message_id: null }), null);
});

// 33h (autonomy/done-pane-polish/brief.md) minor b: an answer served as the excerpt (or summary) is markdown too.
test('33h: an excerpt-only answer with a markdown table renders a table in the same named region', async () => {
  const data = clone(fx.AWAY_INBOX);
  const tj = data.items.find((i) => i.id === 'tj-spring');
  tj.answer_excerpt = 'Done: prices checked.\n\n| Shop | 1 kg |\n|---|---|\n| Beanline | $24.00 |\n| RoastCo | $26.50 |';
  const { q, root } = await mountInbox({}, data);
  await click(q('[data-option="tj-spring"]'));
  const ans = q('[data-answer-text]');
  assert.ok(ans.querySelector('table'), 'a table, not raw pipes');
  assert.equal(ans.querySelectorAll('td').length, 4);
  assert.equal(/\|---/.test(ans.textContent), false, 'no raw markdown left');
  assert.equal(ans.getAttribute('role'), 'region');
  assert.equal(ans.getAttribute('tabindex'), '0');
  assert.equal(ans.getAttribute('aria-label'), 'Ann’s answer');
  assert.match(ans.className, /max-sm:\[&_td\]:whitespace-nowrap/);
  root.unmount();
});

test('33h: a summary-only answer renders through the same region too', async () => {
  const data = clone(fx.AWAY_INBOX);
  data.items.push({ ...clone(fx.AWAY_HANDOFF), summary: '**Drafted** the sale email' });
  const { q, root } = await mountInbox({}, data);
  await click(q('[data-option="d-spring"]'));
  const ans = q('[data-answer-text]');
  assert.equal(ans.getAttribute('role'), 'region');
  assert.ok(ans.querySelector('strong'), 'markdown, not literal asterisks');
  assert.equal(ans.textContent.includes('**'), false);
  root.unmount();
});

// 33h minor a: a team of one is a solo job: no "1 bot", and its trail is "What Ann did".
test('33h: teamSize is null for a team of 1; the trail heading names the bot', () => {
  const solo = { ...fx.AWAY_TEAM_JOB, members: [] };
  assert.equal(a.teamSize(solo), null);
  assert.equal(a.teamSize({ ...fx.AWAY_TEAM_JOB, members: [{ kwant_id: 'k-ann', kwant_name: 'Ann' }] }), null, 'only the lead');
  assert.equal(a.teamSize(fx.AWAY_TEAM_JOB), '3 bots');
  assert.equal(a.trailHeading(solo), 'What Ann did');
  assert.equal(a.trailHeading({ ...fx.AWAY_TEAM_JOB, members: undefined }), 'What Ann did', 'no members sent (33d server)');
  assert.equal(a.trailHeading(fx.AWAY_TEAM_JOB), 'What the team did');
});

test('33h: a solo team job’s Done row says its bot, not "1 bot"; its pane says "What Ann did"', async () => {
  const data = clone(fx.AWAY_INBOX);
  data.items.find((i) => i.id === 'tj-spring').members = [];
  const { q, root } = await mountInbox({}, data);
  const row = q('[data-option="tj-spring"]');
  assert.equal(/1 bot/.test(row.textContent), false, row.textContent);
  await click(row);
  assert.equal(q('[data-done-trail] h3').textContent, 'What Ann did');
  root.unmount();
});

// 33h re-check (Mira): the excerpt is plain lines with list markers stripped, so its line breaks stay.
test('33h: an excerpt-only list answer keeps its line breaks; a loaded message keeps normal markdown flow', async () => {
  const data = clone(fx.AWAY_INBOX);
  data.items.find((i) => i.id === 'tj-spring').answer_excerpt = 'Found:\nBen checked 2 shops\nCody drafted the email';
  const { q, root } = await mountInbox({}, data);
  await click(q('[data-option="tj-spring"]'));
  const ans = q('[data-answer-text]');
  assert.match(ans.className, /\[&_p\]:whitespace-pre-line/);
  assert.match(ans.querySelector('p').textContent, /Found:\nBen checked 2 shops\nCody drafted the email/);
  root.unmount();
  const m2 = await mountInbox({ doneDetails: { 'r-prices': fx.AWAY_DETAIL } });
  await click(m2.q('[data-option="r-prices"]'));
  assert.doesNotMatch(m2.q('[data-answer-text]').className, /whitespace-pre-line/, 'the loaded message flows as markdown');
  m2.root.unmount();
});
