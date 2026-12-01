// 0.9.5 F: Inbox "Done while you were away" (release-095/inbox-away/brief.md, Mira's ux-audit-090 §1 and
// mockup 2). The queue splits into Needs you and Done while you were away; a done item's pane says what ran,
// when and why, shows the answer inline, what the bot did, and the routine's own words. Everything here is
// read from today's API (inbox items, /api/routines, a routine's runs, the result message). Fields the API
// lacks are listed in release-095/inbox-away/impl.md for Vega's part B; nothing here invents a number.

import { parseActivityMeta, plainTitle } from './activity';
import { readableStepTitle } from './toolLabel';
import type { DoneTrailStep, InboxGroup, InboxItem, InboxResponse, FoldedHandoff, ReviewItem, TeamMember } from './api/inbox';
import { inboxBadge, isReview } from './api/inbox';
import { type Routine, type RoutineRun, type Schedule, WEEKDAYS, monthDaysText } from './continuity';
import { parseMetaObject } from './questions';
import { relativeTime } from './away';
import { dateText, localClock, secondsText, timeText, wallClock } from './clock';

export const NEEDS_GROUPS: InboxGroup[] = ['waiting_on_you', 'failed_or_stuck'];
export const DONE_GROUPS: InboxGroup[] = ['to_review', 'finished'];

/** How long done items stay (part B keeps them 7 days, seen or not); the footer says so. */
export const DONE_DAYS = 7;
export const DONE_FOOTER = `Done items stay here for ${DONE_DAYS} days.`;
export const DONE_EMPTY = `Nothing finished in the last ${DONE_DAYS} days.`;

/** Part B's `unread`: true only when the server says so. */
export const isUnread = (i: Pick<InboxItem, 'unread'>): boolean => i.unread === true;

/**
 * The header's subtitle (Mira's Needs B 1). Once the list holds 7 days, "Since you last looked" no longer
 * describes it, so it counts what is new: "3 new since you last looked, 2 h ago", or "Nothing new since …".
 * Opening the Inbox marks everything seen, so open questions turn read while they still wait: with nothing
 * unread and Needs-you rows open, it names them first ("2 waiting on you · nothing new since you looked")
 * instead of saying "Nothing new" above them (inbox-new-count-line, 0.9.61). The waiting number is
 * the Needs you heading's own: its rows (`sectionItems`) plus `extraNeeds` (front desk guests, drawn there
 * as rows of their own).
 * Null when the server is older than part B (no item carries `unread` and the window starts at the last
 * visit); the caller keeps today's window line then.
 */
export function unreadLine(r: Pick<InboxResponse, 'items' | 'since' | 'last_seen'>, now: number = Date.now(), extraNeeds = 0): string | null {
  const flagged = r.items.some((i) => typeof i.unread === 'boolean');
  const since = Date.parse(r.since);
  const seen = Date.parse(r.last_seen ?? '');
  const widened = Number.isFinite(since) && Number.isFinite(seen) && since < seen - 60_000;
  if (!flagged && !widened) return null;
  // Rows, not items: a routine run folded into its review is one row, so it counts once.
  const { needs, done } = sectionItems(r);
  const n = [...needs, ...done].filter(isUnread).length;
  const ago = r.last_seen ? relativeTime(r.last_seen, now) : '';
  if (n) return ago ? `${n} new since you last looked, ${ago}` : `${n} new`;
  const waiting = needs.length + Math.max(0, extraNeeds);
  // No "<ago>" here: the full line would be cut off in the 392 px queue column (and at 390 px).
  if (waiting) return `${waiting} waiting on you · nothing new since you looked`;
  return ago ? `Nothing new since you last looked, ${ago}` : 'Nothing new';
}

export const isDoneGroup = (g: InboxGroup | undefined): boolean => !!g && DONE_GROUPS.includes(g);

/** A routine's sender id and its review task's title both start `Routine: <name>` (scheduler.rs, listener.rs). */
export const ROUTINE_PREFIX = /^Routine:\s*/;

/** A routine run's own row, or the review task a routine run made (`Routine: <name>`). */
export const isRoutineItem = (i: InboxItem): boolean => i.kind === 'routine_run' || (isReview(i) && ROUTINE_PREFIX.test(i.title));

/** The routine's name: a review task's title without its `Routine: ` prefix. */
export const routineName = (i: InboxItem): string => (isReview(i) ? i.title.replace(ROUTINE_PREFIX, '') : i.title);

/** How close a routine run's end and its review task's time must be to read as the same run. */
const SAME_RUN_MS = 15 * 60_000;

export interface Sections {
  needs: InboxItem[];
  done: InboxItem[];
  /**
   * A routine's review task and its finished run are one thing done: the run's row is folded into the review
   * (same bot, same routine name, ended within 15 minutes). Keyed by the review item's id.
   */
  runFor: Record<string, InboxItem>;
  /**
   * inbox-handoff-once (Mira's phone-day fix 4): a finished hand-off's own Done row and the review task the board
   * made for it are one thing done, so the hand-off's row is folded into the review (same bot, same title, within
   * 15 minutes, nearest first). Kept apart from `runFor` so routine rows don't change. Keyed by the review's id.
   */
  handoffFor: Record<string, InboxItem>;
}

/** The server's review line when nothing has checked the work yet (src/server/inbox.rs): the only line a hand-off replaces. */
const NO_CHECKS_LINE = 'No required checks yet.';

/**
 * The line under a review row whose run or hand-off is folded into it: the routine run's summary, or the
 * hand-off's own result, but only instead of "No required checks yet." Any other review line stays on the row
 * (a checker's own summary, "2 of 3 required checks passed."), so the line is null there.
 * Null when nothing is folded (the row draws as before).
 */
export function foldedLine(s: Pick<Sections, 'runFor' | 'handoffFor'>, i: InboxItem): string | null {
  const run = s.runFor[i.id];
  if (run) return run.summary || null;
  const h = s.handoffFor[i.id];
  if (!h || !h.summary) return null;
  if (isReview(i) && (i.summary || i.verdict?.line || '').trim() !== NO_CHECKS_LINE) return null;
  return h.summary;
}

/** Needs you (waiting, then failed or stuck) and Done (to review, then finished), in the server's order. */
export function sectionItems(r: Pick<InboxResponse, 'items'>): Sections {
  const by: Record<InboxGroup, InboxItem[]> = {
    waiting_on_you: [],
    failed_or_stuck: [],
    to_review: [],
    finished: [],
  };
  for (const i of r.items) (by[i.group] ?? by.finished).push(i);
  const runFor: Record<string, InboxItem> = {};
  const folded = new Set<string>();
  const runs = r.items.filter((i) => i.kind === 'routine_run' && isDoneGroup(i.group));
  for (const rev of r.items) {
    if (!isReview(rev) || !ROUTINE_PREFIX.test(rev.title) || !isDoneGroup(rev.group)) continue;
    const name = routineName(rev);
    const at = Date.parse(rev.timestamp);
    const run = runs
      .filter((x) => !folded.has(x.id) && x.kwant_id === rev.kwant_id && x.title === name)
      .map((x) => ({ x, d: Math.abs(Date.parse(x.timestamp) - at) }))
      .filter(({ d }) => Number.isFinite(d) && d <= SAME_RUN_MS)
      .sort((a, b) => a.d - b.d)[0]?.x;
    if (run) {
      runFor[rev.id] = run;
      folded.add(run.id);
    }
  }
  // A finished hand-off (`delegation`, done group, completed) folds into the review task with its bot and title.
  // A running, failed or stuck one is never in a done group as finished, so it keeps its own row.
  const handoffFor: Record<string, InboxItem> = {};
  const handoffs = r.items.filter((i) => i.kind === 'delegation' && isDoneGroup(i.group) && i.status === 'completed');
  for (const rev of r.items) {
    if (!isReview(rev) || ROUTINE_PREFIX.test(rev.title) || !isDoneGroup(rev.group) || runFor[rev.id]) continue;
    const at = Date.parse(rev.timestamp);
    const h = handoffs
      .filter((x) => !folded.has(x.id) && x.kwant_id === rev.kwant_id && x.title === rev.title)
      .map((x) => ({ x, d: Math.abs(Date.parse(x.timestamp) - at) }))
      .filter(({ d }) => Number.isFinite(d) && d <= SAME_RUN_MS)
      .sort((a, b) => a.d - b.d)[0]?.x;
    if (h) {
      handoffFor[rev.id] = h;
      folded.add(h.id);
    }
  }
  const keep = (i: InboxItem) => !folded.has(i.id);
  return {
    needs: [...by.waiting_on_you, ...by.failed_or_stuck],
    done: [...by.to_review, ...by.finished].filter(keep),
    runFor,
    handoffFor,
  };
}

/**
 * 30z: the one Inbox count (sidebar, Inbox page, phone tab bar). The server's badge counts a routine's finished run
 * once as unseen and again as its review item; the list folds that run into the review (`runFor`), so the count
 * folds it too: one finished routine run reads 1, not 2. inbox-handoff-once: a finished hand-off folded into its
 * review (`handoffFor`) counts once the same way.
 */
export function inboxCount(inbox: Pick<InboxResponse, 'items' | 'counts'> | null | undefined, away: { unseen: { total: number } } | null | undefined, prepushWaiting = 0): number {
  const badge = inboxBadge(inbox, away, prepushWaiting);
  if (!inbox?.items?.length) return badge;
  const s = sectionItems(inbox);
  const folded = [...Object.values(s.runFor), ...Object.values(s.handoffFor)].filter((r) => r.unread).length;
  return Math.max(0, badge - folded);
}

/** The row's first line before the bot's name: "Routine" for a routine's work, else nothing. */
export const rowKicker = (i: InboxItem): string | null => (isRoutineItem(i) ? 'Routine' : null);

// ---------- Team jobs (part B) ----------

export const isTeamJob = (i: InboxItem | null | undefined): boolean => !!i && i.kind === 'team_job';

/** The bot that led a team job: `lead`, else the item's own bot (the server sends the lead there too). */
export const teamLead = (i: InboxItem): TeamMember => i.lead ?? { kwant_id: i.kwant_id, kwant_name: i.kwant_name };

/**
 * done-rows-fold-handoffs: a team job's finished hand-offs, the valid ones only (a delegation id, a bot, a title
 * and somewhere to open). Empty for any other item.
 */
export const teamFolded = (i: InboxItem): FoldedHandoff[] => {
  if (!isTeamJob(i) || !Array.isArray(i.folded)) return [];
  const str = (v: unknown) => typeof v === 'string' && v.trim() !== '';
  return i.folded.filter(
    (f) =>
      !!f &&
      str(f.delegation_id) &&
      str(f.kwant_name) &&
      str(f.title) &&
      !!f.link &&
      typeof f.link === 'object' &&
      (str(f.link.thread_id) || str(f.link.channel_id) || str(f.link.direct_kwant_id)),
  );
};

/** The bots it handed work to, without the lead. */
export const teamMembers = (i: InboxItem): TeamMember[] => {
  const lead = teamLead(i).kwant_id;
  return (Array.isArray(i.members) ? i.members : []).filter((m) => m && m.kwant_id !== lead);
};

/** "3 bots": the members and the lead. Null when the server named no members, or only the lead (a solo job, 33h). */
export function teamSize(i: InboxItem): string | null {
  if (!Array.isArray(i.members)) return null;
  const n = teamMembers(i).length + 1;
  if (n === 1) return null;
  return `${n} bots`;
}

/** "Ann led Ben and Cody", "Ann led Ben, Cody and 2 more"; just "Ann" when nobody was handed work. */
export function ledLine(i: InboxItem): string {
  const lead = teamLead(i).kwant_name;
  const m = teamMembers(i).map((x) => x.kwant_name);
  if (!m.length) return lead;
  if (m.length === 1) return `${lead} led ${m[0]}`;
  if (m.length === 2) return `${lead} led ${m[0]} and ${m[1]}`;
  return `${lead} led ${m[0]}, ${m[1]} and ${m.length - 2} more`;
}

/** The row's title: a routine's own name, without the `Routine: ` its review task carries. */
export const doneTitle = (i: InboxItem): string => (isRoutineItem(i) ? routineName(i) : i.title);

// ---------- Times ----------


/** "10:51 PM" / "22:51", the device's own clock; '' for a bad stamp. */
export function hm(ts: string | null | undefined): string {
  return timeText(ts) ?? '';
}

/** "10:51:02 PM" / "22:51:02", the device's own clock; '' for a bad stamp. */
export function hms(ts: string | null | undefined): string {
  return secondsText(ts) ?? '';
}


/** "Nov 11" / "11 Nov", the device's own date; '' for a bad stamp. */
export function monthDay(ts: string | null | undefined): string {
  return dateText(ts) ?? '';
}

// ---------- Meta line ----------

/** The schedule as the meta line says it: "every Mon 09:00", "every day 08:30", "every 2 h". */
export function scheduleShort(s: Schedule | null | undefined): string {
  if (!s || typeof s !== 'object') return '';
  switch (s.type) {
    case 'once':
      return 'once';
    case 'daily':
      return `every day ${wallClock(s.time)}`;
    case 'weekly': {
      const days = s.weekdays.length === 7 ? 'day' : s.weekdays.map((d) => WEEKDAYS.find((w) => w.id === d)?.label ?? d).join(', ');
      return `every ${days} ${wallClock(s.time)}`;
    }
    case 'interval':
      return s.every_minutes % 60 === 0 ? `every ${s.every_minutes / 60} h` : `every ${s.every_minutes} min`;
    case 'monthly':
      return `monthly on ${monthDaysText(s.days)} ${wallClock(s.time)}`;
    case 'cron':
      return 'on a custom rule';
    default:
      return '';
  }
}

/**
 * "Ben · routine, every Mon 09:00 · ran 22:51 because you pressed Run now". Without the routine it says what
 * the item says ("Ben · finished 22:45"); without the run it leaves the why out rather than guess it.
 */
export function metaLine(item: InboxItem, routine: Routine | null, run: RoutineRun | null, now: number = Date.now()): string {
  const bot = isTeamJob(item) ? ledLine(item) : item.kwant_name;
  // Done items stay a week, so a time from another day says the day (18d): "finished Nov 10, 5:51 PM".
  const day = (ts: string | null | undefined) => localClock(ts ?? null, now) ?? '';
  if (!isRoutineItem(item)) {
    const at = day(item.timestamp);
    return at ? `${bot} · finished ${at}` : bot;
  }
  const sched = routine ? scheduleShort(routine.schedule) : '';
  const parts = [bot, sched ? `routine, ${sched}` : 'routine'];
  const ranAt = day(run?.started_at) || day(item.timestamp);
  if (ranAt) parts.push(`ran ${ranAt}${triggerWords(run?.trigger ?? servedTrigger(item))}`);
  return parts.join(' · ');
}

/** The run's trigger as part B sends it on `source`, when the routine's run isn't loaded. */
const servedTrigger = (item: InboxItem): string | null => (item.source?.kind === 'routine' ? item.source.trigger : null);

/** " because you pressed Run now", " on an app event", " on schedule"; '' when unknown, rather than guess. */
export function triggerWords(trigger: string | null | undefined): string {
  if (!trigger) return '';
  if (trigger === 'manual') return ' because you pressed Run now';
  if (trigger === 'event') return ' on an app event';
  return ' on schedule';
}

// ---------- The result message ----------

/** The fields of a chat message this pane reads (GET /api/channels/:id/messages). */
export interface DoneMessage {
  id: string;
  text: string;
  created_at: string;
  meta?: unknown;
  sender_id?: string | null;
}

export interface TrailRow {
  at: string;
  /** Plain text: a step's title without its markdown backticks. */
  what: string;
  detail: string | null;
  failed: boolean;
  /** Declined, stopped, or still waiting when saved (part B `status: 'skipped'`). */
  skipped?: boolean;
  /** A team job's member who did it. */
  by?: string | null;
}

/**
 * Part B's served trail, when the item has one (Vega reads the same `meta.activity` steps on the server,
 * keeps the last 30 and adds `by` on team jobs), then the answer itself. Null when the server sent none,
 * so the caller falls back to the loaded message.
 */
export function trailFromServed(item: InboxItem, place: string | null): TrailRow[] | null {
  if (!Array.isArray(item.trail)) return null;
  const rows: TrailRow[] = item.trail
    .filter((s): s is DoneTrailStep => !!s && typeof s.label === 'string')
    .map((s) => ({
      at: hms(s.at),
      what: plainTitle(s.label),
      detail: s.detail ? plainTitle(s.detail) : null,
      failed: s.status === 'error',
      skipped: s.status === 'skipped',
      by: typeof s.by === 'string' && s.by ? s.by : null,
    }));
  if (!rows.length) return [];
  rows.push({
    at: hms(item.timestamp),
    what: place ? `Wrote the answer in ${place}` : 'Wrote the answer',
    detail: null,
    failed: false,
  });
  return rows;
}

/** Part B's `trail_dropped`: a non-negative whole count, else null (unknown). */
export function servedDropped(item: InboxItem): number | null {
  const n = item.trail_dropped;
  return typeof n === 'number' && Number.isFinite(n) && n >= 0 ? Math.floor(n) : null;
}

/** The trail's heading: "What the team did" for a team job that handed work on, else "What Ben did" (33h: a team of 1 is solo). */
export const trailHeading = (item: InboxItem): string =>
  isTeamJob(item) && teamMembers(item).length ? 'What the team did' : `What ${isTeamJob(item) ? teamLead(item).kwant_name : item.kwant_name} did`;

/** "Ann’s answer": a team job's answer is its lead's. */
export const answerHeading = (item: InboxItem): string => `${isTeamJob(item) ? teamLead(item).kwant_name : item.kwant_name}’s answer`;

/**
 * Why, from part B's `why` and `why_kind` (Mira's Needs B 2 and 3). The routine case keeps today's copy,
 * drawn from the routine itself. Null when there is nothing to quote.
 */
export function whyLead(item: InboxItem): string | null {
  const why = typeof item.why === 'string' ? item.why.trim() : '';
  if (!why) return null;
  switch (item.why_kind) {
    case 'task':
      return 'The task said:';
    case 'ask':
      return `You asked ${item.kwant_name}:`;
    case 'request': {
      // The finish time can be a day after the ask, so the date comes only from the ask's own time.
      const day = monthDay(item.why_at);
      return day ? `You asked on ${day}:` : 'You asked:';
    }
    default:
      return null;
  }
}

/**
 * "What <bot> did": the steps the reply saved in `meta.activity` (tools, approvals, human steps; thinking and
 * notes left out), each at the time it started, then the answer itself. Empty when the message saved none.
 */
export function trailFrom(msg: DoneMessage | null, place: string | null): TrailRow[] {
  if (!msg) return [];
  const a = parseActivityMeta(msg.meta);
  const rows: TrailRow[] = (a?.steps ?? [])
    .filter((s) => s.kind !== 'thinking' && s.kind !== 'note')
    .map((s) => ({
      at: hms(s.started_at),
      what: readableStepTitle(plainTitle(s.title), s.outcome ?? s.status),
      detail: s.detail ? plainTitle(s.detail) : null,
      failed: s.status === 'failed',
    }));
  if (!rows.length) return [];
  rows.push({
    at: hms(msg.created_at),
    what: place ? `Wrote the answer in ${place}` : 'Wrote the answer',
    detail: null,
    failed: false,
  });
  return rows;
}

/** Steps the saved activity left out (it keeps the last ones), so the trail can say so. */
export const trailDropped = (msg: DoneMessage | null): number => parseActivityMeta(msg?.meta)?.dropped ?? 0;

/** A message's own text, or null when there is none to show. */
export const answerText = (msg: DoneMessage | null): string | null => (msg && typeof msg.text === 'string' && msg.text.trim() ? msg.text : null);

/** `meta.changed` on a result message, when a server sends it (Vega B); else unknown. */
export function changedFromMeta(msg: DoneMessage | null): boolean | null {
  const v = parseMetaObject(msg?.meta)?.changed;
  return typeof v === 'boolean' ? v : null;
}

// ---------- Chips and actions ----------

/**
 * Whether the work changed anything: the item's `changed` when the server sends it (Vega B), else the
 * message's `meta.changed`. For a review, `rollback_ok` true means there is something to roll back.
 * Null means unknown, and then no "Read only" chip is drawn.
 */
export function changedState(item: InboxItem, msg: DoneMessage | null): boolean | null {
  const own = (item as { changed?: unknown }).changed;
  if (typeof own === 'boolean') return own;
  const m = changedFromMeta(msg);
  if (m !== null) return m;
  if (isReview(item) && item.rollback_ok) return true;
  return null;
}

/** Roll back shows only when something changed and the server says it can be rolled back. */
export const rollbackShown = (item: ReviewItem, changed: boolean | null): boolean => !!item.rollback_ok && changed !== false;

/** "No checks set": a review with no checks and no criteria. Unknown for other items (no chip). */
export function noChecksSet(item: InboxItem): boolean {
  if (!isReview(item)) return false;
  return item.evidence.checks.length === 0 && item.criteria.length === 0 && item.verdict.result === 'none';
}

/** The send-back button and its panel's title. */
export const redoLabel = (bot: string): string => `Ask ${bot} to redo…`;
export const redoTitle = (bot: string): string => `Ask ${bot} to redo`;
/** F7: a finished item with no review task; the button opens the chat, so it says so and has no ellipsis. */
export const redoInChatLabel = (bot: string): string => `Ask ${bot} to redo in chat`;
export const LOOKS_GOOD = 'Looks good';

// ---------- Finding the routine and its run ----------

/** The routine an item came from: same bot and name. Null when it was renamed or deleted. */
export function findRoutine(routines: Routine[], item: InboxItem): Routine | null {
  if (!isRoutineItem(item)) return null;
  const name = routineName(item);
  return routines.find((r) => r.kwant_id === item.kwant_id && r.name === name) ?? null;
}

/** The run: by id for a routine-run row, else the finished run that ended closest to the item's time. */
export function findRun(runs: RoutineRun[], runId: string | null, at: string): RoutineRun | null {
  if (runId) {
    const own = runs.find((r) => r.id === runId);
    if (own) return own;
  }
  const t = Date.parse(at);
  if (Number.isNaN(t)) return null;
  return (
    runs
      .filter((r) => r.status === 'ok' || r.status === 'error' || r.status === 'needs_you' || r.status === 'incomplete')
      .map((r) => ({
        r,
        d: Math.abs(Date.parse(r.ended_at ?? r.started_at) - t),
      }))
      .filter(({ d }) => Number.isFinite(d) && d <= SAME_RUN_MS)
      .sort((a, b) => a.d - b.d)[0]?.r ?? null
  );
}

/** Where the answer was written, for the trail's last line: the routine's channel, else the direct chat. */
export const placeLabel = (channelName: string | null | undefined): string | null => (channelName ? channelName : null);
