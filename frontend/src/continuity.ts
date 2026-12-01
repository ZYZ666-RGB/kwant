// Agent continuity: pinned instructions, chat search, kwant memory, routines and notifications.

import type { DeletedSkill, Skill } from './skills';
import type { Recording } from './showOnce';
import { wallClock, weekdayClock } from './clock';

export const MAX_INSTRUCTIONS = 4000;
export const MAX_MEMORY = 500;
export const MAX_MEMORIES = 100;

export interface SearchHit {
  message_id: string;
  /** null: a direct chat with `kwant_id`. */
  channel_id: string | null;
  channel_name: string | null;
  kwant_id: string | null;
  /** 33i: set when the message is in one of a bot's threads (`kwant_id` is then the thread's bot). Older servers omit both. */
  thread_id?: string | null;
  thread_title?: string | null;
  author: string;
  /** Raw message text with `<mark>…</mark>` around hits. Not HTML-escaped. */
  snippet: string;
  created_at: string | null;
}

export interface Memory {
  id: string;
  text: string;
  source: 'user' | 'agent';
  /** Pinned notes always reach the bot's prompt, before the rest. */
  pinned?: boolean;
  pinned_by?: 'user' | 'agent' | null;
  created_at: string;
  updated_at: string;
}

/** Most pinned notes per bot (the server's MAX_PINNED_PER_KWANT). */
export const MAX_PINNED = 10;

const when = (iso: string | undefined) => {
  const t = iso ? Date.parse(iso) : NaN;
  return Number.isNaN(t) ? 0 : t;
};

/**
 * The Memory tab's order: pinned first, then last changed first (`updated_at`, ties by `created_at`), so a note
 * that was just edited comes to the top. Takes the API's oldest-first list; full ties keep the newest-made first.
 */
export const memoriesForDisplay = (list: Memory[]): Memory[] => {
  const newest = [...list].reverse();
  const byChange = (a: Memory, b: Memory) =>
    when(b.updated_at) - when(a.updated_at) || when(b.created_at) - when(a.created_at);
  return [...newest.filter((m) => m.pinned).sort(byChange), ...newest.filter((m) => !m.pinned).sort(byChange)];
};

/** The Memory tab shows "Find a note" once a bot has more notes than this. */
export const MEMORY_FIND_FROM = 8;

/** Lower case, accents dropped, spaces collapsed: "Café  MILL" and "cafe mill" compare equal. */
export const foldForFind = (s: string): string =>
  s.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase().replace(/\s+/g, ' ').trim();

/** The notes whose text contains `query` (case- and accent-insensitive). An empty query keeps them all. */
export const findMemories = (list: Memory[], query: string): Memory[] => {
  const q = foldForFind(query);
  return q ? list.filter((m) => foldForFind(m.text).includes(q)) : list;
};

export type Weekday = 'mon' | 'tue' | 'wed' | 'thu' | 'fri' | 'sat' | 'sun';
export const WEEKDAYS: Array<{ id: Weekday; label: string }> = [
  { id: 'mon', label: 'Mon' },
  { id: 'tue', label: 'Tue' },
  { id: 'wed', label: 'Wed' },
  { id: 'thu', label: 'Thu' },
  { id: 'fri', label: 'Fri' },
  { id: 'sat', label: 'Sat' },
  { id: 'sun', label: 'Sun' },
];

export type Schedule =
  | { type: 'once'; at: string }
  | { type: 'daily'; time: string; tz: string }
  | { type: 'weekly'; time: string; weekdays: Weekday[]; tz: string }
  | { type: 'interval'; every_minutes: number }
  /** Days of the month (1-31, or `'last'`); a day a month lacks runs on its last day. */
  | { type: 'monthly'; time: string; days: MonthDay[]; tz: string }
  /** Five fields: minute hour day-of-month month weekday. The server checks the rest. */
  | { type: 'cron'; expression: string; tz: string };

export type MonthDay = number | 'last';

// 26b (#766): `needs_you` is a run whose approval card nobody answered, so nothing ran; `incomplete` is a run
// with a step that failed and never worked later (its `error` is that step's reason).
export type RunStatus = 'running' | 'ok' | 'error' | 'skipped' | 'needs_you' | 'incomplete';

export interface Routine {
  id: string;
  kwant_id: string;
  /** null: the kwant's direct chat. */
  channel_id: string | null;
  name: string;
  instructions: string;
  schedule: Schedule;
  enabled: boolean;
  next_run_at: string | null;
  last_run_at: string | null;
  last_status: RunStatus | null;
  /** 28f: the last run's reason, sent from 28b round 2 (absent on older servers, where the card badge reads as before). */
  last_error?: string | null;
  /** routine-answered-later: the last run's question was answered after it ended (absent on older servers). */
  last_answered_later?: boolean;
  created_at: string;
  /** The schedule in the server's words, e.g. "monthly on day 1 at 09:00 Europe/Berlin". */
  schedule_text?: string;
  /** Set when it delivers into one of its bot's threads. */
  thread_id?: string | null;
  /** The message a follow-up checks back on. */
  context_message_id?: string | null;
  /** `discovery`: added from a routine kwant suggested (Automation Discovery). */
  origin?: string | null;
  suggestion_id?: string | null;
}

export interface RoutineRun {
  id: string;
  routine_id: string;
  /** `retry`: AutoFix ran a failed run again (routine-retry-once). */
  trigger: 'schedule' | 'manual' | 'retry';
  started_at: string;
  ended_at: string | null;
  status: RunStatus;
  error: string | null;
  message_id: string | null;
  /** routine-answered-later: the run ended waiting on a question the person answered later (absent on older servers). */
  answered_later?: boolean;
}

export interface RoutineInput {
  kwant_id: string;
  channel_id: string | null;
  name: string;
  instructions: string;
  schedule: Schedule;
  enabled: boolean;
}

export type NotifyKind =
  | 'turn_finished'
  | 'approval_needed'
  | 'routine_failed'
  | 'delegation_finished'
  | 'delegation_stalled'
  | 'skill_proposed'
  | 'question_asked'
  | 'human_step'
  | 'app_update'
  | 'work_ahead'
  | 'automation_suggested'
  | 'tier_proposed'
  | 'fact_disputed'
  | 'fact_proposed'
  | 'spend_stopped'
  | 'turn_stopped';
export const NOTIFY_KINDS: Array<{ id: NotifyKind; label: string }> = [
  { id: 'turn_finished', label: 'A bot finished replying' },
  { id: 'turn_stopped', label: 'A bot stopped or is blocked' },
  { id: 'approval_needed', label: 'A bot needs your approval' },
  { id: 'routine_failed', label: 'A routine failed' },
  { id: 'delegation_finished', label: 'A delegated task finished' },
  { id: 'delegation_stalled', label: 'A delegated task is taking long' },
  { id: 'skill_proposed', label: 'A bot proposed a skill to review' },
  { id: 'question_asked', label: 'A bot has a question for you' },
  { id: 'human_step', label: 'A bot needs you in the browser or in Tools' },
  { id: 'fact_disputed', label: 'Two saved facts disagree' },
  { id: 'fact_proposed', label: 'A bot proposes a shared fact' },
];

/** Only the Mac app sends it (and only its server accepts it), so it is listed there alone. */
export const APP_UPDATE_KIND: { id: NotifyKind; label: string } = { id: 'app_update', label: 'App updates' };

/** Sent by servers with the proactive-bots settings (`work_ahead` in GET /api/settings). */
export const WORK_AHEAD_KIND: { id: NotifyKind; label: string } = { id: 'work_ahead', label: 'A bot worked ahead while you were away' };

/** Sent by servers with Automation Discovery (`automation_discovery` in GET /api/settings). Not a Needs-you item. */
export const AUTOMATION_SUGGESTED_KIND: { id: NotifyKind; label: string } = { id: 'automation_suggested', label: 'A routine was suggested' };

/** Sent by servers with Flight School (C4) when a bot asks for a higher tier. A Needs-you item. */
export const TIER_PROPOSED_KIND: { id: NotifyKind; label: string } = { id: 'tier_proposed', label: 'A bot asks for a higher tier' };

/** Sent by servers with today's spending stop (0.7.4): the first thing it holds each day. A Needs-you item. */
export const SPEND_STOPPED_KIND: { id: NotifyKind; label: string } = { id: 'spend_stopped', label: 'Today’s spending stop held new work' };

/**
 * The checkboxes under "Tell me when": App updates only in the Mac app, work ahead and suggested
 * routines only where the server has them, tier requests only with Flight School on.
 */
export const notifyKindsFor = (appUpdates: boolean, workAhead = false, discovery = false, tiers = false, spendStop = false) => [
  ...NOTIFY_KINDS,
  ...(spendStop ? [SPEND_STOPPED_KIND] : []),
  ...(tiers ? [TIER_PROPOSED_KIND] : []),
  ...(workAhead ? [WORK_AHEAD_KIND] : []),
  ...(discovery ? [AUTOMATION_SUGGESTED_KIND] : []),
  ...(appUpdates ? [APP_UPDATE_KIND] : []),
];

/**
 * What to save: never a kind the server doesn't know (it would refuse the whole list). `flightSchool`
 * is whether the server has Flight School at all: a hidden tier-request choice is kept while it's off.
 */
export const notifyOnToSave = (on: NotifyKind[], appUpdates: boolean, workAhead = false, discovery = false, flightSchool = false, spendStop = false) =>
  on.filter(
    (k) =>
      (k !== SPEND_STOPPED_KIND.id || spendStop) &&
      (k !== APP_UPDATE_KIND.id || appUpdates) &&
      (k !== WORK_AHEAD_KIND.id || workAhead) &&
      (k !== AUTOMATION_SUGGESTED_KIND.id || discovery) &&
      (k !== TIER_PROPOSED_KIND.id || flightSchool),
  );

/** Kinds also shown as an in-app toast while kwnt is visible (the others only matter in the background). */
export const TOAST_KINDS: NotifyKind[] = [
  'routine_failed',
  'delegation_finished',
  'delegation_stalled',
  'skill_proposed',
  'question_asked',
  'human_step',
  'automation_suggested',
  'tier_proposed',
  'fact_disputed',
  'fact_proposed',
];

export interface NotifyEvent {
  kind: NotifyKind;
  kwant_id: string;
  kwant_name: string;
  channel_id: string | null;
  title: string;
  body: string;
  /** The space it happened in (servers with spaces). */
  space_id?: string;
  space_name?: string;
  /** One of the bot's conversations, when it happened there (0.8.1 F6; absent from older servers). */
  thread_id?: string | null;
  /** The card to show there: an approval's id (0.8.1 F6). */
  card_id?: string | null;
  /** The goal a goal notice is about (34d): a tap opens it on the Mission board. */
  goal_id?: string | null;
}

// ---------------------------------------------------------------------------
// Search snippets

export interface SnippetPart {
  text: string;
  hit: boolean;
}

/**
 * Splits a snippet into plain-text parts, marking the ones the server wrapped in `<mark>`.
 * Everything is rendered as text, so any other markup in a message stays inert; only `<mark>`
 * survives, as the `hit` flag.
 */
export function snippetParts(snippet: string): SnippetPart[] {
  const parts: SnippetPart[] = [];
  let hit = false;
  for (const piece of snippet.split(/(<\/?mark>)/)) {
    if (piece === '<mark>') hit = true;
    else if (piece === '</mark>') hit = false;
    else if (piece) {
      const last = parts[parts.length - 1];
      if (last && last.hit === hit) last.text += piece;
      else parts.push({ text: piece, hit });
    }
  }
  return parts;
}

const HTML_ESCAPES: Record<string, string> = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };

/** The same rule as an HTML string: everything escaped, then only `<mark>`/`</mark>` re-allowed. */
export function sanitizeSnippet(snippet: string): string {
  return snippetParts(snippet)
    .map((p) => {
      const text = p.text.replace(/[&<>"']/g, (c) => HTML_ESCAPES[c]);
      return p.hit ? `<mark>${text}</mark>` : text;
    })
    .join('');
}

export interface HitGroup {
  key: string;
  channel_id: string | null;
  kwant_id: string | null;
  /** 33i: the thread the group's hits are in. */
  thread_id: string | null;
  label: string;
  hits: SearchHit[];
}

/** 33i: "Ledger · 2025 tax return"; the title alone when the bot isn't known, never the word "bot". */
export function threadLabel(botName: string | undefined, title: string | null | undefined): string {
  const t = title?.trim() || 'Untitled conversation';
  return botName ? `${botName} · ${t}` : t;
}

/**
 * 33p: does a thread title match what was searched? Every query word of 2+ characters must start some word of the
 * title, ignoring case ("tax ret" matches "2025 tax return"; "taxes" doesn't match "tax return").
 */
export function titleMatches(title: string | null | undefined, query: string | null | undefined): boolean {
  const words = queryWords(query);
  if (!words.length || !title) return false;
  const titleWords = title.toLowerCase().split(/\s+/).filter(Boolean);
  return words.every((w) => titleWords.some((t) => t.startsWith(w)));
}

const queryWords = (query: string | null | undefined) => (query ?? '').toLowerCase().split(/\s+/).filter((w) => w.length >= 2);

/**
 * Groups hits by where they were said, keeping the server's ranking (best group first). 33p: with a query, thread
 * groups whose title matches it move to the front; both parts keep their order.
 */
export function groupHits(hits: SearchHit[], kwantName: (id: string) => string | undefined, query?: string): HitGroup[] {
  const groups = new Map<string, HitGroup>();
  for (const h of hits) {
    const thread = !h.channel_id && h.thread_id ? h.thread_id : null;
    const key = h.channel_id ? `c:${h.channel_id}` : thread ? `t:${thread}` : `k:${h.kwant_id ?? ''}`;
    let g = groups.get(key);
    if (!g) {
      const name = (h.kwant_id && kwantName(h.kwant_id)) || undefined;
      const label = h.channel_id
        ? channelLabel(h.channel_name ?? h.channel_id)
        : thread
          ? threadLabel(name, h.thread_title)
          : `Direct chat · ${name || 'bot'}`;
      g = { key, channel_id: h.channel_id, kwant_id: h.channel_id ? null : h.kwant_id, thread_id: thread, label, hits: [] };
      groups.set(key, g);
    }
    g.hits.push(h);
  }
  const all = Array.from(groups.values());
  if (!queryWords(query).length) return all;
  const first = all.filter((g) => g.thread_id && titleMatches(g.hits[0].thread_title, query));
  return first.length ? [...first, ...all.filter((g) => !first.includes(g))] : all;
}

/**
 * 33i: where a search hit opens. A thread hit opens that thread (its route takes `around`); a channel or
 * direct-chat hit opens that chat, as before. null when the hit names no place.
 */
export type JumpRoute =
  | { kind: 'thread'; kwant_id: string; thread_id: string; ctx: string; latest: string; around: string }
  | { kind: 'chat'; ctx: string; latest: string; around: string };

export function jumpRoute(hit: Pick<SearchHit, 'message_id' | 'channel_id' | 'kwant_id' | 'thread_id'>): JumpRoute | null {
  const enc = encodeURIComponent;
  const around = `around=${enc(hit.message_id)}`;
  if (!hit.channel_id && hit.thread_id && hit.kwant_id) {
    const base = `/api/threads/${enc(hit.thread_id)}/messages`;
    return { kind: 'thread', kwant_id: hit.kwant_id, thread_id: hit.thread_id, ctx: hit.thread_id, latest: base, around: `${base}?${around}` };
  }
  const ctx = hit.channel_id ?? hit.kwant_id;
  if (!ctx) return null;
  const base = `/api/channels/${enc(ctx)}/messages`;
  return { kind: 'chat', ctx, latest: base, around: `${base}?${around}` };
}

export const channelLabel = (name: string) => (name.startsWith('team-') ? `@${name.slice(5)}` : `#${name}`);

// ---------------------------------------------------------------------------
// Routine schedules

export interface ScheduleForm {
  type: Schedule['type'];
  /** `datetime-local` value, in the browser's time zone. */
  onceAt: string;
  time: string;
  weekdays: Weekday[];
  tz: string;
  everyMinutes: string;
  monthDays: MonthDay[];
  /** A raw five-field rule, for the "Custom" choice. */
  cron: string;
}

/**
 * Browsers (ICU) still report some zones by their old names, which newer system tz databases
 * (e.g. Ubuntu 24.04 without tzdata-legacy) no longer ship, so the server would reject them.
 */
const LEGACY_TZ: Record<string, string> = {
  'Africa/Asmera': 'Africa/Asmara',
  'America/Buenos_Aires': 'America/Argentina/Buenos_Aires',
  'America/Catamarca': 'America/Argentina/Catamarca',
  'America/Cordoba': 'America/Argentina/Cordoba',
  'America/Godthab': 'America/Nuuk',
  'America/Indianapolis': 'America/Indiana/Indianapolis',
  'America/Jujuy': 'America/Argentina/Jujuy',
  'America/Louisville': 'America/Kentucky/Louisville',
  'America/Mendoza': 'America/Argentina/Mendoza',
  'Asia/Calcutta': 'Asia/Kolkata',
  'Asia/Katmandu': 'Asia/Kathmandu',
  'Asia/Rangoon': 'Asia/Yangon',
  'Asia/Saigon': 'Asia/Ho_Chi_Minh',
  'Atlantic/Faeroe': 'Atlantic/Faroe',
  'Europe/Kiev': 'Europe/Kyiv',
  'Pacific/Enderbury': 'Pacific/Kanton',
  'Pacific/Ponape': 'Pacific/Pohnpei',
  'Pacific/Truk': 'Pacific/Chuuk',
};

/** The current IANA name for a zone the browser may report by an old one. */
export const canonicalTimeZone = (tz: string) => LEGACY_TZ[tz] ?? tz;

/** The browser's IANA time zone, or UTC when it can't tell. */
export function defaultTimeZone(): string {
  try {
    const tz = Intl.DateTimeFormat().resolvedOptions().timeZone;
    return tz ? canonicalTimeZone(tz) : 'UTC';
  } catch {
    return 'UTC';
  }
}

/** What {@link fillTimeZone} did: saved the browser's zone, kept the one already set, or skipped. */
export type FillTimeZoneResult = 'saved' | 'kept' | 'skipped';

/**
 * Saves this browser's time zone as the person's when none is set yet, so bots see their clock
 * without asking. The server also refuses to overwrite a set zone (`timezone_default`), so two
 * devices opening at once can't fight over it. Never throws: a failure just leaves it unset.
 */
export async function fillTimeZone(
  fetchFn: (url: string, init?: RequestInit) => Promise<Response>,
  tz: string = defaultTimeZone(),
): Promise<FillTimeZoneResult> {
  try {
    const res = await fetchFn('/api/settings');
    if (!res.ok) return 'skipped';
    const data = (await res.json()) as { timezone?: unknown };
    // An older server has no such field: nothing to fill
    if (typeof data.timezone !== 'string') return 'skipped';
    if (data.timezone.trim() !== '') return 'kept';
    if (!tz) return 'skipped';
    const saved = await fetchFn('/api/settings', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ timezone_default: tz }),
    });
    return saved.ok ? 'saved' : 'skipped';
  } catch {
    return 'skipped';
  }
}

/** The longest city the server accepts. */
export const MAX_LOCATION_CHARS = 100;

const pad = (n: number) => String(n).padStart(2, '0');

/** A `datetime-local` value for a Date, in local time. */
export function toLocalInput(d: Date): string {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** Date.getDay() (0 = Sunday) as a `Weekday`. */
const DAY_OF: Weekday[] = ['sun', 'mon', 'tue', 'wed', 'thu', 'fri', 'sat'];
/** Monday to Friday, the set the Weekdays chip sets and "Weekdays at …" names. */
export const WORK_WEEK: Weekday[] = ['mon', 'tue', 'wed', 'thu', 'fri'];
/** True when `days` is exactly the set `want`, in any order and ignoring repeats. */
export const sameDays = (days: Weekday[], want: Weekday[]) => {
  const set = new Set(days);
  return set.size === want.length && want.every((d) => set.has(d));
};

export function emptyScheduleForm(now = new Date(), tz = defaultTimeZone()): ScheduleForm {
  const soon = new Date(now.getTime() + 60 * 60 * 1000);
  soon.setMinutes(0, 0, 0);
  return {
    type: 'daily',
    onceAt: toLocalInput(soon),
    time: '09:00',
    // Routines setup E: Weekly starts on today only; the Weekdays chip sets Mon–Fri in one click.
    weekdays: [DAY_OF[now.getDay()]],
    tz,
    everyMinutes: '60',
    monthDays: [1],
    cron: '0 9 * * 1-5',
  };
}

export function formFromSchedule(s: Schedule, now = new Date()): ScheduleForm {
  const base = emptyScheduleForm(now, 'tz' in s ? s.tz : defaultTimeZone());
  switch (s.type) {
    case 'once': {
      const at = new Date(s.at);
      return { ...base, type: 'once', onceAt: Number.isNaN(at.getTime()) ? base.onceAt : toLocalInput(at) };
    }
    case 'daily':
      return { ...base, type: 'daily', time: s.time };
    case 'weekly':
      return { ...base, type: 'weekly', time: s.time, weekdays: s.weekdays };
    case 'interval':
      return { ...base, type: 'interval', everyMinutes: String(s.every_minutes) };
    case 'monthly':
      return { ...base, type: 'monthly', time: s.time, monthDays: s.days.length ? sortMonthDays(s.days) : base.monthDays };
    case 'cron':
      return { ...base, type: 'cron', cron: s.expression };
    default:
      return base;
  }
}

/** 1, 2, … 31, then "last". */
export const sortMonthDays = (days: MonthDay[]): MonthDay[] =>
  Array.from(new Set(days)).sort((a, b) => (a === 'last' ? 32 : a) - (b === 'last' ? 32 : b));

/** The JSON the API takes, or a message for the first thing to fix. Mirrors the server's checks. */
export function scheduleFromForm(f: ScheduleForm, now = Date.now()): { schedule: Schedule } | { error: string } {
  switch (f.type) {
    case 'once': {
      const at = new Date(f.onceAt);
      if (!f.onceAt || Number.isNaN(at.getTime())) return { error: 'Pick a date and time.' };
      if (at.getTime() <= now) return { error: 'Pick a time in the future.' };
      return { schedule: { type: 'once', at: at.toISOString() } };
    }
    case 'daily':
    case 'weekly':
    case 'monthly': {
      if (!/^([01]\d|2[0-3]):[0-5]\d$/.test(f.time)) return { error: 'Use a time like 09:00.' };
      const tz = canonicalTimeZone(f.tz.trim());
      if (!tz) return { error: 'Pick a time zone.' };
      if (f.type === 'daily') return { schedule: { type: 'daily', time: f.time, tz } };
      if (f.type === 'monthly') {
        const days = sortMonthDays(f.monthDays.filter((d) => d === 'last' || (Number.isInteger(d) && d >= 1 && d <= 31)));
        if (days.length === 0) return { error: 'Pick at least one day of the month.' };
        return { schedule: { type: 'monthly', time: f.time, days, tz } };
      }
      if (f.weekdays.length === 0) return { error: 'Pick at least one day.' };
      const days = WEEKDAYS.map((d) => d.id).filter((d) => f.weekdays.includes(d));
      return { schedule: { type: 'weekly', time: f.time, weekdays: days, tz } };
    }
    case 'interval': {
      const n = Number(f.everyMinutes);
      if (!Number.isInteger(n) || n < 5 || n > 10080) return { error: 'Repeat every 5 to 10080 minutes.' };
      return { schedule: { type: 'interval', every_minutes: n } };
    }
    case 'cron': {
      const expression = f.cron.trim().replace(/\s+/g, ' ');
      if (!expression) return { error: 'Type a rule, like 0 9 * * MON#2.' };
      if (expression.startsWith('@')) return { error: 'Shortcuts like @daily aren’t supported. Write the five parts instead.' };
      if (expression.split(' ').length !== 5) return { error: 'A rule has five parts: minute, hour, day of month, month and weekday.' };
      const tz = canonicalTimeZone(f.tz.trim());
      if (!tz) return { error: 'Pick a time zone.' };
      return { schedule: { type: 'cron', expression, tz } };
    }
  }
}

const ordinal = (n: number) => {
  const t = n % 100;
  if (t >= 11 && t <= 13) return `${n}th`;
  return `${n}${['th', 'st', 'nd', 'rd'][n % 10] ?? 'th'}`;
};

/** "the 1st, 15th and last day". */
export function monthDaysText(days: MonthDay[]): string {
  const words = sortMonthDays(days).map((d) => (d === 'last' ? 'last day' : ordinal(d)));
  if (words.length === 0) return 'no day';
  const list = words.length > 1 ? `${words.slice(0, -1).join(', ')} and ${words[words.length - 1]}` : words[0];
  return `the ${list}`;
}

const DAY_NAMES: Record<Weekday, string> = {
  mon: 'Monday', tue: 'Tuesday', wed: 'Wednesday', thu: 'Thursday', fri: 'Friday', sat: 'Saturday', sun: 'Sunday',
};

/** "Every Monday", "Weekdays", "Weekends", "Every day" or "Mon, Wed and Fri" (always Monday first). */
export function weekdaysText(days: Weekday[]): string {
  const sorted = WEEKDAYS.map((d) => d.id).filter((d) => days.includes(d));
  if (sorted.length === 7) return 'Every day';
  if (sameDays(sorted, WORK_WEEK)) return 'Weekdays';
  if (sameDays(sorted, ['sat', 'sun'])) return 'Weekends';
  if (sorted.length === 1) return `Every ${DAY_NAMES[sorted[0]]}`;
  const labels = sorted.map((d) => WEEKDAYS.find((w) => w.id === d)?.label ?? d);
  if (labels.length === 0) return 'No day';
  return `${labels.slice(0, -1).join(', ')} and ${labels[labels.length - 1]}`;
}

/**
 * Routines setup D: a saved time zone as people say it. "Europe/Kyiv" is "Kyiv time",
 * "Etc/GMT-3" is "UTC+3" (Etc signs are inverted), UTC stays "UTC", anything else comes back unchanged.
 */
export function zoneLabel(tz: string): string {
  const z = (tz ?? '').trim();
  if (z === 'UTC' || z === 'Etc/UTC' || z === 'Etc/GMT' || z === 'Etc/UCT' || z === 'Etc/Universal' || z === 'Etc/Zulu' || z === 'GMT') return 'UTC';
  const etc = /^Etc\/GMT([+-])(\d{1,2})$/.exec(z);
  if (etc) return etc[2] === '0' ? 'UTC' : `UTC${etc[1] === '-' ? '+' : '\u2212'}${etc[2]}`;
  const parts = z.split('/');
  if (parts.length >= 2 && parts.every((p) => /^[A-Za-z][A-Za-z0-9_+-]*$/.test(p)) && !z.startsWith('Etc/')) {
    return `${parts[parts.length - 1].replace(/_/g, ' ')} time`;
  }
  return tz;
}

/** "GMT+2" for a zone right now, from Intl; null when Intl can't say (an unknown zone). */
export function zoneOffset(tz: string, now = new Date()): string | null {
  try {
    const part = new Intl.DateTimeFormat('en', { timeZone: tz, timeZoneName: 'shortOffset' }).formatToParts(now).find((p) => p.type === 'timeZoneName');
    return part ? part.value.replace(/^GMT\+0$/, 'GMT') : null;
  } catch {
    return null;
  }
}

/** Routines setup F: the first non-empty line of a routine's instructions, trimmed, and whether more follows. */
export function firstLine(text: string): { line: string; more: boolean } {
  const lines = (text ?? '').split(/\r?\n/);
  const i = lines.findIndex((l) => l.trim() !== '');
  if (i < 0) return { line: '', more: false };
  return { line: lines[i].trim(), more: lines.slice(i + 1).some((l) => l.trim() !== '') };
}

export function describeSchedule(s: Schedule): string {
  switch (s.type) {
    case 'once':
      return `Once, ${formatWhen(s.at)}`;
    case 'daily':
      return `Every day at ${wallClock(s.time)}, ${zoneLabel(s.tz)}`;
    case 'weekly':
      return `${weekdaysText(s.weekdays)} at ${wallClock(s.time)}, ${zoneLabel(s.tz)}`;
    case 'interval':
      return s.every_minutes % 60 === 0
        ? `Every ${s.every_minutes / 60} h`
        : `Every ${s.every_minutes} min`;
    case 'monthly':
      return `Every month on ${monthDaysText(s.days)} at ${wallClock(s.time)}, ${zoneLabel(s.tz)}`;
    case 'cron':
      return `Custom rule ${s.expression}, ${zoneLabel(s.tz)}`;
    default:
      return 'Unknown schedule';
  }
}

/** "Mon, Nov 16, 8:30 AM" on the device's own clock, or "—". */
export function formatWhen(iso: string | null, locale?: string): string {
  return weekdayClock(iso, { locale }) ?? '—';
}

/** Time zones for the picker: the browser's list when it has one, with the current value kept. */
export function timeZoneOptions(current: string): string[] {
  let list: string[] = [];
  try {
    const intl = Intl as unknown as { supportedValuesOf?: (k: string) => string[] };
    list = intl.supportedValuesOf?.('timeZone') ?? [];
  } catch {
    list = [];
  }
  const all = new Set(['UTC'].concat(list.map(canonicalTimeZone)));
  if (current) all.add(current);
  return Array.from(all);
}

// ---------------------------------------------------------------------------
// Notifications

export const BROWSER_NOTIFY_KEY = 'kwnt.notify.browser';
export const MASK = '••••••••';

/** Only https webhooks; the saved mask (unchanged) and "" (remove) are fine too. */
export function webhookUrlError(url: string): string | null {
  const v = url.trim();
  if (!v || v === MASK) return null;
  let u: URL;
  try {
    u = new URL(v);
  } catch {
    return 'Enter a full URL, like https://ntfy.sh/your-topic.';
  }
  if (u.protocol !== 'https:') return 'Use an https:// URL.';
  if (u.username || u.password) return 'Leave the user name and password out of the URL.';
  return null;
}

/**
 * OS notifications only when the person turned them on here, granted permission, and isn't
 * looking at kwnt. The server already drops kinds unticked in `notify_on`.
 */
export function shouldShowOsNotification(opts: {
  enabled: boolean;
  permission: NotificationPermission | 'unsupported';
  hidden: boolean;
  kind: string;
}): boolean {
  const known = NOTIFY_KINDS.some((k) => k.id === opts.kind) || opts.kind === WORK_AHEAD_KIND.id || opts.kind === AUTOMATION_SUGGESTED_KIND.id || opts.kind === SPEND_STOPPED_KIND.id;
  return opts.enabled && opts.permission === 'granted' && opts.hidden && known;
}

/** Whether this browser has OS notifications switched on for kwnt (stored per browser). */
export function browserNotifyEnabled(storage: Pick<Storage, 'getItem'> | undefined = globalThis.localStorage): boolean {
  try {
    return storage?.getItem(BROWSER_NOTIFY_KEY) === 'on';
  } catch {
    return false;
  }
}

export function notificationPermission(): NotificationPermission | 'unsupported' {
  return typeof Notification === 'undefined' ? 'unsupported' : Notification.permission;
}

// ---------------------------------------------------------------------------
// Live updates: App's single EventSource re-broadcasts these for whoever is open.

export type ContinuityEvent =
  | { type: 'memory_changed'; data: { kwant_id: string } }
  /** 26b: `waiting` is true while the run's turn waits on an approval card (`approval_id`); missing reads false. */
  | { type: 'routine_run'; data: { routine_id: string; run_id: string; status: RunStatus; waiting?: boolean; approval_id?: string } }
  | { type: 'skill_updated'; data: Skill | DeletedSkill }
  /** Show it once: `skill_recording_updated` (api.md §5), a recording's state changed. It never carries steps. */
  | { type: 'recording_updated'; data: Recording }
  /** Show it once: SSE `show_once_trial_ended` (api.md §10), a "Try it once" run finished. */
  | { type: 'trial_ended'; data: { skill_id: string; recording_id: string | null; bot: string; outcome: string } }
  /** kwant suggested a routine (re-broadcast from its notification), so an open Routines list reloads. */
  | { type: 'automation_suggested'; data: NotifyEvent }
  /** A routine was made, changed, paused or deleted (here or by a bot), so routine cards read it again. */
  | { type: 'routines_changed'; data: { routine_id: string | null } };

const bus = typeof EventTarget !== 'undefined' ? new EventTarget() : null;

export function emitContinuity(e: ContinuityEvent) {
  bus?.dispatchEvent(new CustomEvent(e.type, { detail: e.data }));
}

export function onContinuity<T extends ContinuityEvent['type']>(
  type: T,
  fn: (data: Extract<ContinuityEvent, { type: T }>['data']) => void,
): () => void {
  const listener = (ev: Event) => fn((ev as CustomEvent).detail);
  bus?.addEventListener(type, listener);
  return () => bus?.removeEventListener(type, listener);
}

// ---------------------------------------------------------------------------
// API

async function request<T>(method: string, url: string, body?: unknown, keepalive = false): Promise<T> {
  const res = await fetch(url, {
    method,
    // keepalive lets a delete sent while the page closes still reach the server
    ...(keepalive ? { keepalive: true } : {}),
    headers: body === undefined ? undefined : { 'Content-Type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (!res.ok) {
    let message = res.status === 404 ? 'It no longer exists.' : `Request failed (HTTP ${res.status}).`;
    try {
      const data = await res.json();
      if (data && typeof data.error === 'string' && data.error) message = data.error;
    } catch {
      // no JSON body
    }
    throw new Error(message);
  }
  if (res.status === 204) return undefined as T;
  return res.json();
}

const enc = encodeURIComponent;

/** Tells routine cards a routine changed once the request succeeded. */
async function changed<T>(routine_id: string | null, p: Promise<T>): Promise<T> {
  const out = await p;
  emitContinuity({ type: 'routines_changed', data: { routine_id } });
  return out;
}

export const continuityApi = {
  setTeamInstructions: (id: string, instructions: string) =>
    request<{ instructions: string | null }>('PATCH', `/api/teams/${enc(id)}`, { instructions }),
  setChannelInstructions: (id: string, instructions: string) =>
    request<{ instructions: string | null }>('PATCH', `/api/channels/${enc(id)}`, { instructions }),

  search: (q: string, opts: { channel_id?: string; kwant_id?: string; limit?: number } = {}) => {
    const p = new URLSearchParams({ q, limit: String(opts.limit ?? 30) });
    if (opts.channel_id) p.set('channel_id', opts.channel_id);
    if (opts.kwant_id) p.set('kwant_id', opts.kwant_id);
    return request<SearchHit[]>('GET', `/api/search?${p}`);
  },

  memories: (kwantId: string) => request<Memory[]>('GET', `/api/kwants/${enc(kwantId)}/memories`),
  addMemory: (kwantId: string, text: string) => request<Memory>('POST', `/api/kwants/${enc(kwantId)}/memories`, { text }),
  updateMemory: (kwantId: string, id: string, text: string) =>
    request<Memory>('PATCH', `/api/kwants/${enc(kwantId)}/memories/${enc(id)}`, { text }),
  pinMemory: (kwantId: string, id: string, pinned: boolean) =>
    request<Memory>('PATCH', `/api/kwants/${enc(kwantId)}/memories/${enc(id)}`, { pinned }),
  removeMemory: (kwantId: string, id: string, keepalive = false) =>
    request<void>('DELETE', `/api/kwants/${enc(kwantId)}/memories/${enc(id)}`, undefined, keepalive),

  routines: () => request<Routine[]>('GET', '/api/routines'),
  createRoutine: (body: RoutineInput) => changed(null, request<Routine>('POST', '/api/routines', body)),
  updateRoutine: (id: string, body: Partial<RoutineInput>) => changed(id, request<Routine>('PATCH', `/api/routines/${enc(id)}`, body)),
  removeRoutine: (id: string, keepalive = false) =>
    changed(id, request<void>('DELETE', `/api/routines/${enc(id)}`, undefined, keepalive)),
  runRoutine: (id: string) => request<RoutineRun>('POST', `/api/routines/${enc(id)}/run`),
  routineRuns: (id: string, limit = 20) => request<RoutineRun[]>('GET', `/api/routines/${enc(id)}/runs?limit=${limit}`),
};
