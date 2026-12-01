import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';
import ts from 'typescript';
import { loadBundled } from './bundle.mjs';

const load = async (path) => {
  const source = await readFile(new URL(path, import.meta.url), 'utf8');
  const { outputText } = ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.ESNext } });
  return import(`data:text/javascript;base64,${Buffer.from(outputText).toString('base64')}`);
};

const c = await loadBundled("export * from './src/continuity.ts';") // imports clock.ts, so it's bundled;

test('snippets escape everything except <mark>', () => {
  const raw = 'see <script>alert("x")</script> & <b>the</b> <mark>plan</mark> <img src=x onerror=alert(1)>';
  const html = c.sanitizeSnippet(raw);
  assert.equal(
    html,
    'see &lt;script&gt;alert(&quot;x&quot;)&lt;/script&gt; &amp; &lt;b&gt;the&lt;/b&gt; <mark>plan</mark> &lt;img src=x onerror=alert(1)&gt;',
  );
  assert.ok(!/<(?!\/?mark>)/.test(html), 'no tag other than mark survives');
});

test('markup inside a hit stays text, and attributes on mark are not trusted', () => {
  assert.equal(c.sanitizeSnippet('<mark><i>x</i></mark>'), '<mark>&lt;i&gt;x&lt;/i&gt;</mark>');
  assert.equal(c.sanitizeSnippet('<mark onclick="x">y</mark>'), '&lt;mark onclick=&quot;x&quot;&gt;y');
  assert.deepEqual(c.snippetParts('a <mark>b</mark> c <mark>d</mark>'), [
    { text: 'a ', hit: false },
    { text: 'b', hit: true },
    { text: ' c ', hit: false },
    { text: 'd', hit: true },
  ]);
  assert.deepEqual(c.snippetParts(''), []);
});

test('groups hits by channel or direct chat, keeping rank order', () => {
  const hit = (id, channel_id, channel_name, kwant_id) => ({ message_id: id, channel_id, channel_name, kwant_id, author: 'a', snippet: '', created_at: null });
  const groups = c.groupHits(
    [hit('1', 'c1', 'general', null), hit('2', null, null, 'k1'), hit('3', 'c2', 'team-core', null), hit('4', 'c1', 'general', null)],
    (id) => (id === 'k1' ? 'Ada' : undefined),
  );
  assert.deepEqual(groups.map((g) => [g.label, g.hits.map((h) => h.message_id)]), [
    ['#general', ['1', '4']],
    ['Direct chat · Ada', ['2']],
    ['@core', ['3']],
  ]);
  assert.equal(groups[1].kwant_id, 'k1');
});

test('33i: thread hits group under "<Bot> · <thread title>", never "· bot"', () => {
  const hit = (id, channel_id, channel_name, kwant_id) => ({ message_id: id, channel_id, channel_name, kwant_id, author: 'a', snippet: '', created_at: null });
  const th = (id, kwant, thread, title) => ({ ...hit(id, null, null, kwant), thread_id: thread, thread_title: title });
  const groups = c.groupHits(
    [th('ask', 'led', 't1', '2025 tax return'), hit('d1', null, null, 'led'), th('ans', 'led', 't1', '2025 tax return'), hit('g1', 'c1', 'general', null), th('x', 'gone', 't2', 'Old job'), th('y', 'led', 't3', '  ')],
    (id) => (id === 'led' ? 'Ledger' : undefined),
  );
  assert.deepEqual(groups.map((g) => [g.label, g.hits.map((h) => h.message_id)]), [
    ['Ledger · 2025 tax return', ['ask', 'ans']],
    ['Direct chat · Ledger', ['d1']],
    ['#general', ['g1']],
    ['Old job', ['x']],
    ['Ledger · Untitled conversation', ['y']],
  ]);
  assert.equal(groups[0].thread_id, 't1');
  assert.equal(groups[0].kwant_id, 'led');
  assert.equal(groups[1].thread_id, null);
  assert.ok(groups.every((g) => !/· bot$/i.test(g.label)));
  // An older server sends no thread fields: grouped as before.
  assert.deepEqual(c.groupHits([hit('2', null, null, 'k1')], () => 'Ada').map((g) => [g.key, g.label, g.thread_id]), [['k:k1', 'Direct chat · Ada', null]]);
});

test('33i: a thread hit jumps to its thread route, others to the chat route', () => {
  assert.deepEqual(c.jumpRoute({ message_id: 'm 1', channel_id: null, kwant_id: 'led', thread_id: 't1' }), {
    kind: 'thread',
    kwant_id: 'led',
    thread_id: 't1',
    ctx: 't1',
    latest: '/api/threads/t1/messages',
    around: '/api/threads/t1/messages?around=m%201',
  });
  assert.deepEqual(c.jumpRoute({ message_id: 'm', channel_id: null, kwant_id: 'led', thread_id: null }), {
    kind: 'chat', ctx: 'led', latest: '/api/channels/led/messages', around: '/api/channels/led/messages?around=m',
  });
  assert.deepEqual(c.jumpRoute({ message_id: 'm', channel_id: 'c1', kwant_id: null }), {
    kind: 'chat', ctx: 'c1', latest: '/api/channels/c1/messages', around: '/api/channels/c1/messages?around=m',
  });
  assert.equal(c.jumpRoute({ message_id: 'm', channel_id: null, kwant_id: null, thread_id: null }), null);
});

const form = (over) => ({ ...c.emptyScheduleForm(new Date('2026-10-17T08:00:00Z'), 'Europe/Kyiv'), ...over });
const NOW = Date.parse('2026-10-17T08:00:00Z');

test('schedule form → JSON for each type', () => {
  const local = '2026-10-18T09:30';
  assert.deepEqual(c.scheduleFromForm(form({ type: 'once', onceAt: local }), NOW), {
    schedule: { type: 'once', at: new Date(local).toISOString() },
  });
  assert.deepEqual(c.scheduleFromForm(form({ type: 'daily', time: '07:05' }), NOW), {
    schedule: { type: 'daily', time: '07:05', tz: 'Europe/Kyiv' },
  });
  assert.deepEqual(c.scheduleFromForm(form({ type: 'weekly', time: '18:00', weekdays: ['sun', 'mon', 'wed'] }), NOW), {
    schedule: { type: 'weekly', time: '18:00', weekdays: ['mon', 'wed', 'sun'], tz: 'Europe/Kyiv' },
  });
  assert.deepEqual(c.scheduleFromForm(form({ type: 'interval', everyMinutes: '90' }), NOW), {
    schedule: { type: 'interval', every_minutes: 90 },
  });
});

test('schedule form rejects what the server rejects', () => {
  const err = (over) => c.scheduleFromForm(form(over), NOW).error;
  assert.ok(err({ type: 'once', onceAt: '2026-10-01T09:00' }));
  assert.ok(err({ type: 'once', onceAt: '' }));
  assert.ok(err({ type: 'daily', time: '24:00' }));
  assert.ok(err({ type: 'daily', time: '9:00' }));
  assert.ok(err({ type: 'daily', tz: '  ' }));
  assert.ok(err({ type: 'weekly', weekdays: [] }));
  for (const n of ['4', '10081', '7.5', '', 'abc']) assert.ok(err({ type: 'interval', everyMinutes: n }), n);
  assert.equal(err({ type: 'interval', everyMinutes: '5' }), undefined);
  assert.equal(err({ type: 'interval', everyMinutes: '10080' }), undefined);
});

test('a saved schedule round-trips through the form', () => {
  for (const s of [
    { type: 'daily', time: '06:15', tz: 'America/New_York' },
    { type: 'weekly', time: '12:00', weekdays: ['tue', 'fri'], tz: 'UTC' },
    { type: 'interval', every_minutes: 45 },
    { type: 'once', at: '2026-12-01T10:00:00.000Z' },
  ]) {
    assert.deepEqual(c.scheduleFromForm(c.formFromSchedule(s), NOW).schedule, s);
  }
});

test('time zone defaults to the browser and falls back to UTC', () => {
  assert.equal(c.defaultTimeZone(), Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC');
  assert.equal(c.emptyScheduleForm().tz, c.defaultTimeZone());
  const original = Intl.DateTimeFormat;
  try {
    Intl.DateTimeFormat = () => ({ resolvedOptions: () => ({ timeZone: undefined }) });
    assert.equal(c.defaultTimeZone(), 'UTC');
    Intl.DateTimeFormat = () => {
      throw new Error('no Intl');
    };
    assert.equal(c.defaultTimeZone(), 'UTC');
  } finally {
    Intl.DateTimeFormat = original;
  }
  assert.ok(c.timeZoneOptions('Mars/Base').includes('Mars/Base'));
  try {
    Intl.DateTimeFormat = () => ({ resolvedOptions: () => ({ timeZone: 'Asia/Calcutta' }) });
    assert.equal(c.defaultTimeZone(), 'Asia/Kolkata');
  } finally {
    Intl.DateTimeFormat = original;
  }
  assert.ok(!c.timeZoneOptions('UTC').includes('Europe/Kiev'));
  assert.deepEqual(c.scheduleFromForm(form({ type: 'daily', tz: 'Europe/Kiev' }), NOW).schedule.tz, 'Europe/Kyiv');
  assert.ok(c.timeZoneOptions('').includes('UTC'));
});

test('OS notifications only when on, granted, hidden and a known kind', () => {
  const ok = { enabled: true, permission: 'granted', hidden: true, kind: 'turn_finished' };
  assert.equal(c.shouldShowOsNotification(ok), true);
  assert.equal(c.shouldShowOsNotification({ ...ok, kind: 'routine_failed' }), true);
  assert.equal(c.shouldShowOsNotification({ ...ok, enabled: false }), false);
  assert.equal(c.shouldShowOsNotification({ ...ok, permission: 'default' }), false);
  assert.equal(c.shouldShowOsNotification({ ...ok, permission: 'denied' }), false);
  assert.equal(c.shouldShowOsNotification({ ...ok, permission: 'unsupported' }), false);
  assert.equal(c.shouldShowOsNotification({ ...ok, hidden: false }), false);
  assert.equal(c.shouldShowOsNotification({ ...ok, kind: 'something_else' }), false);
});

test('browser toggle is read per browser and defaults off', () => {
  const store = (v) => ({ getItem: (k) => (k === c.BROWSER_NOTIFY_KEY ? v : null) });
  assert.equal(c.browserNotifyEnabled(store('on')), true);
  assert.equal(c.browserNotifyEnabled(store('off')), false);
  assert.equal(c.browserNotifyEnabled(store(null)), false);
  assert.equal(c.browserNotifyEnabled(undefined), false);
  assert.equal(c.browserNotifyEnabled({ getItem: () => { throw new Error('blocked'); } }), false);
});

test('webhook URL: https only, no credentials; mask and empty pass', () => {
  assert.equal(c.webhookUrlError(''), null);
  assert.equal(c.webhookUrlError(c.MASK), null);
  assert.equal(c.webhookUrlError('https://ntfy.sh/topic'), null);
  assert.ok(c.webhookUrlError('http://ntfy.sh/topic'));
  assert.ok(c.webhookUrlError('ftp://x'));
  assert.ok(c.webhookUrlError('ntfy.sh/topic'));
  assert.ok(c.webhookUrlError('https://user:pw@ntfy.sh/topic'));
});

test('continuity bus delivers to subscribers until they unsubscribe', () => {
  const seen = [];
  const off = c.onContinuity('memory_changed', (d) => seen.push(d.kwant_id));
  c.emitContinuity({ type: 'memory_changed', data: { kwant_id: 'k1' } });
  c.emitContinuity({ type: 'routine_run', data: { routine_id: 'r', run_id: 'x', status: 'ok' } });
  off();
  c.emitContinuity({ type: 'memory_changed', data: { kwant_id: 'k2' } });
  assert.deepEqual(seen, ['k1']);
});

test('monthly schedules: days sort with "last" at the end, and need at least one day', () => {
  assert.deepEqual(c.scheduleFromForm(form({ type: 'monthly', time: '09:00', monthDays: ['last', 15, 1, 15] }), NOW), {
    schedule: { type: 'monthly', time: '09:00', days: [1, 15, 'last'], tz: 'Europe/Kyiv' },
  });
  assert.ok(c.scheduleFromForm(form({ type: 'monthly', monthDays: [] }), NOW).error);
  assert.ok(c.scheduleFromForm(form({ type: 'monthly', monthDays: [0, 32] }), NOW).error);
  assert.ok(c.scheduleFromForm(form({ type: 'monthly', time: '9:00' }), NOW).error);
});

test('cron schedules: five parts and a time zone; shortcuts are refused', () => {
  assert.deepEqual(c.scheduleFromForm(form({ type: 'cron', cron: '  0 9   * * MON#2 ' }), NOW), {
    schedule: { type: 'cron', expression: '0 9 * * MON#2', tz: 'Europe/Kyiv' },
  });
  const err = (cron, over = {}) => c.scheduleFromForm(form({ type: 'cron', cron, ...over }), NOW).error;
  assert.match(err('@daily'), /aren’t supported/);
  assert.match(err('0 9 * *'), /five parts/);
  assert.ok(err(''));
  assert.ok(err('0 9 L * *', { tz: ' ' }));
  assert.equal(err('0 9 L * *'), undefined);
});

test('monthly and cron schedules round-trip through the form', () => {
  for (const s of [
    { type: 'monthly', time: '07:30', days: [1, 'last'], tz: 'Europe/Kyiv' },
    { type: 'monthly', time: '23:59', days: ['last'], tz: 'UTC' },
    { type: 'cron', expression: '0 9 1 * *', tz: 'Asia/Kolkata' },
  ]) {
    const f = c.formFromSchedule(s);
    assert.equal(f.type, s.type);
    assert.deepEqual(c.scheduleFromForm(f, NOW).schedule, s);
  }
  // An unknown type opens as a plain daily form instead of crashing the editor.
  assert.equal(c.formFromSchedule({ type: 'lunar', tz: 'UTC' }).type, 'daily');
});

test('monthly and cron schedules in plain words', () => {
  assert.equal(c.monthDaysText([15, 'last', 1]), 'the 1st, 15th and last day');
  assert.equal(c.monthDaysText([2, 3, 11, 12, 13, 21, 22, 23]), 'the 2nd, 3rd, 11th, 12th, 13th, 21st, 22nd and 23rd');
  assert.equal(c.monthDaysText(['last']), 'the last day');
  assert.equal(c.describeSchedule({ type: 'monthly', time: '09:00', days: [1], tz: 'UTC' }), 'Every month on the 1st at 9:00\u00a0AM, UTC');
  assert.equal(c.describeSchedule({ type: 'cron', expression: '0 9 * * MON#2', tz: 'UTC' }), 'Custom rule 0 9 * * MON#2, UTC');
  assert.equal(c.describeSchedule({ type: 'lunar' }), 'Unknown schedule');
});

test('memory tab lists pinned notes first, then last changed first', () => {
  const m = (id, pinned) => ({ id, text: id, source: 'agent', pinned, created_at: '', updated_at: '' });
  const order = c.memoriesForDisplay([m('a', false), m('b', true), m('c', false), m('d', true)]).map((x) => x.id);
  assert.deepEqual(order, ['d', 'b', 'c', 'a'], 'no dates: the newest made first, as before');
  // memory-panel-find: an edit brings an old note to the top of its group; ties go by when it was made.
  const at = (id, created, updated, pinned = false) => ({ id, text: id, source: 'user', pinned, created_at: `2026-11-${created}T09:00:00Z`, updated_at: `2026-11-${updated}T09:00:00Z` });
  const dated = [at('flour', '01', '28'), at('oven', '02', '02'), at('pin-old', '03', '03', true), at('hours', '05', '05'), at('pin-new', '06', '06', true), at('tie', '04', '05')];
  assert.deepEqual(c.memoriesForDisplay(dated).map((x) => x.id), ['pin-new', 'pin-old', 'flour', 'hours', 'tie', 'oven']);
  assert.deepEqual(c.memoriesForDisplay([m('x', undefined)]).map((x) => x.id), ['x'], 'older servers send no pinned field');
  assert.equal(c.MAX_PINNED, 10);
});

test('findMemories: case-, accent- and space-insensitive; empty keeps all, in order', () => {
  const m = (id, text) => ({ id, text, source: 'user', created_at: '', updated_at: '' });
  const list = [m('a', 'Flour supplier: Mill & Co'), m('b', 'Café opens at 7'), m('c', 'Sam   prefers oat milk')];
  assert.deepEqual(c.findMemories(list, 'MILL').map((x) => x.id), ['a']);
  assert.deepEqual(c.findMemories(list, 'cafe').map((x) => x.id), ['b']);
  assert.deepEqual(c.findMemories(list, 'prefers  OAT').map((x) => x.id), ['c']);
  assert.deepEqual(c.findMemories(list, 'mil').map((x) => x.id), ['a', 'c']);
  assert.deepEqual(c.findMemories(list, '   ').map((x) => x.id), ['a', 'b', 'c']);
  assert.deepEqual(c.findMemories(list, 'zebra'), []);
  assert.equal(c.MEMORY_FIND_FROM, 8);
});

// Routines setup D, E, F (0.9.9)

test('zoneLabel: a saved time zone as a city', () => {
  assert.equal(c.zoneLabel('Europe/Kyiv'), 'Kyiv time');
  assert.equal(c.zoneLabel('America/New_York'), 'New York time');
  assert.equal(c.zoneLabel('America/Argentina/Buenos_Aires'), 'Buenos Aires time');
  for (const z of ['UTC', 'Etc/UTC', 'Etc/GMT']) assert.equal(c.zoneLabel(z), 'UTC', z);
  assert.equal(c.zoneLabel('Etc/GMT-3'), 'UTC+3', 'Etc signs are inverted');
  assert.equal(c.zoneLabel('Etc/GMT+5'), 'UTC\u22125');
  for (const odd of ['', 'Kyiv', 'EST5EDT', 'not a zone/ x', '<b>/x']) assert.equal(c.zoneLabel(odd), odd, odd);
});

test('zoneOffset: Intl shortOffset, or null for a zone Intl does not know', () => {
  assert.equal(c.zoneOffset('UTC'), 'GMT');
  assert.equal(c.zoneOffset('Europe/Kyiv', new Date('2026-11-13T12:00:00Z')), 'GMT+2');
  assert.equal(c.zoneOffset('Europe/Kyiv', new Date('2026-07-01T12:00:00Z')), 'GMT+3');
  assert.equal(c.zoneOffset('Mars/Olympus'), null);
});

test('Weekly starts on today only (a pinned Friday gives Fri)', () => {
  assert.deepEqual(c.emptyScheduleForm(new Date(2026, 10, 13, 12), 'UTC').weekdays, ['fri']);
  assert.deepEqual(c.emptyScheduleForm(new Date(2026, 10, 15, 12), 'UTC').weekdays, ['sun']);
  // A saved Mon–Fri routine keeps its days.
  const saved = { type: 'weekly', time: '08:30', weekdays: ['mon', 'tue', 'wed', 'thu', 'fri'], tz: 'Europe/Kyiv' };
  assert.deepEqual(c.formFromSchedule(saved, new Date(2026, 10, 13, 12)).weekdays, saved.weekdays);
  assert.deepEqual(c.scheduleFromForm(c.formFromSchedule(saved), NOW).schedule, saved);
});

test('sameDays: the Weekdays chip is on only for exactly Mon–Fri', () => {
  assert.equal(c.sameDays(['fri', 'mon', 'tue', 'wed', 'thu'], c.WORK_WEEK), true);
  assert.equal(c.sameDays(['mon', 'tue', 'wed', 'thu'], c.WORK_WEEK), false);
  assert.equal(c.sameDays(['mon', 'tue', 'wed', 'thu', 'fri', 'sat'], c.WORK_WEEK), false);
});

test('describeSchedule writes the zone as a city and names common day sets', () => {
  const w = (weekdays) => c.describeSchedule({ type: 'weekly', time: '09:00', weekdays, tz: 'Europe/Kyiv' });
  assert.equal(c.describeSchedule({ type: 'daily', time: '09:00', tz: 'Europe/Kyiv' }), 'Every day at 9:00\u00a0AM, Kyiv time');
  assert.equal(w(['mon']), 'Every Monday at 9:00\u00a0AM, Kyiv time');
  assert.equal(w(['fri', 'mon', 'wed']), 'Mon, Wed and Fri at 9:00\u00a0AM, Kyiv time');
  assert.equal(w(['mon', 'tue', 'wed', 'thu', 'fri']), 'Weekdays at 9:00\u00a0AM, Kyiv time');
  assert.equal(w(['sat', 'sun']), 'Weekends at 9:00\u00a0AM, Kyiv time');
  assert.equal(w(['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun']), 'Every day at 9:00\u00a0AM, Kyiv time');
  assert.equal(w(['tue', 'thu']), 'Tue and Thu at 9:00\u00a0AM, Kyiv time');
  assert.equal(c.describeSchedule({ type: 'monthly', time: '07:00', days: [1], tz: 'Europe/Kyiv' }), 'Every month on the 1st at 7:00\u00a0AM, Kyiv time');
  assert.equal(c.describeSchedule({ type: 'cron', expression: '0 9 * * MON#2', tz: 'Europe/Kyiv' }), 'Custom rule 0 9 * * MON#2, Kyiv time');
  assert.equal(c.describeSchedule({ type: 'interval', every_minutes: 120 }), 'Every 2 h');
});

test('firstLine: the first non-empty line, and whether more follows', () => {
  assert.deepEqual(c.firstLine('Check prices.'), { line: 'Check prices.', more: false });
  assert.deepEqual(c.firstLine('\n  \n  Check prices.  \r\nThen post.\n'), { line: 'Check prices.', more: true });
  assert.deepEqual(c.firstLine('Only one\n\n   \n'), { line: 'Only one', more: false });
  assert.deepEqual(c.firstLine(''), { line: '', more: false });
});

// 33p (brief: autonomy/search-thread-title-first/brief.md): a thread whose title matches the search comes first.
const h33 = (id, kwant_id, extra = {}) => ({ message_id: id, channel_id: null, channel_name: null, kwant_id, author: 'a', snippet: '', created_at: null, ...extra });
const t33 = (id, kwant, thread, title) => h33(id, kwant, { thread_id: thread, thread_title: title });
const names33 = (id) => ({ led: 'Ledger', ada: 'Ada' })[id];
const order33 = (gs) => gs.map((g) => [g.label, g.hits.map((h) => h.message_id)]);

test('33p: "tax" moves the thread "2025 tax return" ahead of direct chats; the rest keep their order', () => {
  const hits = [
    h33('d1', 'led'), h33('d2', 'ada'), h33('d3', 'led'), h33('d4', 'ada'), h33('d5', 'led'), h33('d6', 'led'), h33('d7', 'ada'),
    t33('ask', 'led', 't1', '2025 tax return'), t33('ans', 'led', 't1', '2025 tax return'),
  ];
  assert.deepEqual(order33(c.groupHits(hits, names33, 'tax')), [
    ['Ledger · 2025 tax return', ['ask', 'ans']],
    ['Direct chat · Ledger', ['d1', 'd3', 'd5', 'd6']],
    ['Direct chat · Ada', ['d2', 'd4', 'd7']],
  ]);
  assert.deepEqual(order33(c.groupHits(hits, names33, '  Tax  RET ')).map((g) => g[0])[0], 'Ledger · 2025 tax return');
});

test('33p: matching threads keep their relative order; a non-matching thread stays put; channels never jump', () => {
  const hits = [
    h33('g1', null, { channel_id: 'c1', channel_name: 'general' }),
    t33('o1', 'led', 'tOld', 'Old job'),
    h33('d1', 'ada'),
    t33('a1', 'led', 'tA', 'Tax notes 2024'),
    h33('r1', null, { channel_id: 'c2', channel_name: 'team-core' }),
    t33('b1', 'ada', 'tB', '2025 tax return'),
    t33('a2', 'led', 'tA', 'Tax notes 2024'),
  ];
  assert.deepEqual(order33(c.groupHits(hits, names33, 'tax')), [
    ['Ledger · Tax notes 2024', ['a1', 'a2']],
    ['Ada · 2025 tax return', ['b1']],
    ['#general', ['g1']],
    ['Ledger · Old job', ['o1']],
    ['Direct chat · Ada', ['d1']],
    ['@core', ['r1']],
  ]);
});

test('33p: no query, an empty query or only 1-char words leave the order exactly as before', () => {
  const hits = [h33('d1', 'ada'), t33('ask', 'led', 't1', '2025 tax return'), h33('g1', null, { channel_id: 'c1', channel_name: 'general' })];
  const before = c.groupHits(hits, names33);
  for (const q of [undefined, '', '   ', 'a', 't x']) assert.deepEqual(c.groupHits(hits, names33, q), before, `query ${JSON.stringify(q)}`);
  assert.deepEqual(order33(before).map((g) => g[0]), ['Direct chat · Ada', 'Ledger · 2025 tax return', '#general']);
});

test('33p: prefix rule, not substring: "taxes" does not promote "tax return"', () => {
  const hits = [h33('d1', 'ada'), t33('ask', 'led', 't1', 'tax return'), t33('s1', 'led', 't2', 'Syntax help')];
  assert.deepEqual(order33(c.groupHits(hits, names33, 'taxes')).map((g) => g[0]), ['Direct chat · Ada', 'Ledger · tax return', 'Ledger · Syntax help']);
  // "ax" is in "tax" and "Syntax" but starts no word of either title.
  assert.deepEqual(order33(c.groupHits(hits, names33, 'ax')).map((g) => g[0]), ['Direct chat · Ada', 'Ledger · tax return', 'Ledger · Syntax help']);
  assert.ok(c.titleMatches('2025 tax return', 'tax ret'));
  assert.ok(!c.titleMatches('2025 tax return', 'tax refund'));
  assert.ok(!c.titleMatches(null, 'tax'));
});
