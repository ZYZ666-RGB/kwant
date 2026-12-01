// Pending tool approvals: one list fed by the live ApprovalRequired event and, after a reload or
// reconnect, by `GET /api/away`'s waiting items, so a card never depends on the page having been
// open when the bot asked. Pure helpers, shared by the app and the node tests.

import { approvalAction, homeView, type PendingApproval } from './components/ModernApprovalCard';
import type { AwayItem, AwayLink } from './away';

/** A card plus where it belongs: the asking bot and, when the server knows it, the conversation. */
export interface ChatApproval extends PendingApproval {
  kwant_id: string | null;
  link: AwayLink | null;
  /** 22d: a customer's call nobody allowed (a closed `refused` row), drawn as a quiet line, never a card. */
  refused?: true;
  /** 33a: allowed once in the app (not Telegram), kept in the chat as a quiet line. */
  via?: 'app';
  /** deny-row-stays: the person said no in the app (with `via` 'app'), kept as "✕ You said no"; `reason` is
   *  their Say-why words as sent, null without any. */
  denied?: { reason: string | null };
}

const str = (v: unknown) => (typeof v === 'string' && v ? v : null);

/** From the live SSE event's data. */
export function approvalFromEvent(data: { id: string; tool_name: string; details?: Record<string, unknown> }): ChatApproval {
  const details = data.details ?? {};
  return { id: data.id, tool_name: data.tool_name, details, kwant_id: str(details.kwant_id), link: null, asked_at: new Date().toISOString() };
}

/**
 * From a "While you were away" approval item. Servers that send `tool_name`/`details` give the full
 * card; older ones only a title ("Use Bash") and a flat summary, which the card shows as text.
 */
export function approvalFromAway(item: AwayItem): ChatApproval {
  const hasDetails = !!item.details && typeof item.details === 'object' && !Array.isArray(item.details);
  const tool = item.tool_name || item.title.replace(/^Use\s+/, '').replace(/\s+\(.*\)$/, '');
  const details: Record<string, unknown> = hasDetails
    ? { kwant_name: item.kwant_name, ...item.details }
    : { source: 'summary', tool, summary: item.summary, kwant_id: item.kwant_id, kwant_name: item.kwant_name };
  // A payment keeps its reason (and so loses its Always button) whichever form the server sent.
  if (str(item.payment_reason) && details.payment_reason === undefined) details.payment_reason = item.payment_reason;
  const link = item.link && (item.link.thread_id || item.link.channel_id || item.link.direct_kwant_id) ? item.link : null;
  const approval: ChatApproval = { id: item.id, tool_name: tool, details, kwant_id: item.kwant_id || str(details.kwant_id), link };
  if (item.status === 'waiting') approval.waiting = true;
  if (str(item.timestamp)) approval.asked_at = item.timestamp;
  return approval;
}

/**
 * An Inbox item's title in words. An approval reads like its card ("Open a pull request on
 * GitHub"), never the server's raw "Use create_pull_request (github)"; other items keep theirs.
 */
export function awayTitle(item: AwayItem): string {
  if (item.kind !== 'approval') return item.title;
  const action = approvalAction(approvalFromAway(item));
  return action.charAt(0).toUpperCase() + action.slice(1);
}

/**
 * The one-line ask for an approval in the Needs-you strip and the sidebar pin tip: the card's own
 * sentence ("House wants to unlock Front door"). A Home Assistant call always reads this way; any
 * other approval only when the server sent its raw "Use <tool> (<server>)" title and no question.
 * Null means the caller keeps its usual line (askLine).
 */
export function approvalLine(item: AwayItem): string | null {
  if (item.kind !== 'approval') return null;
  const approval = approvalFromAway(item);
  const home = homeView(approval) !== null;
  const raw = !(item.question ?? '').trim() && /^Use\s+\S/.test((item.title ?? '').trim());
  if (!home && !raw) return null;
  const action = approvalAction(approval);
  const bot = (item.kwant_name ?? '').trim();
  return bot ? `${bot} wants to ${action}` : action.charAt(0).toUpperCase() + action.slice(1);
}

/**
 * What to tell the person after they answered a card. A late Allow on a still-open card starts
 * the bot again (`resumed: "new_turn"`); otherwise null (nothing worth saying).
 */
export function lateAnswerText(reply: unknown, bot: string | null): string | null {
  if (!reply || typeof reply !== 'object') return null;
  const r = reply as { resumed?: unknown; reason?: unknown };
  const who = bot ?? 'The bot';
  if (r.resumed === 'new_turn') return `Allowed. ${who} is picking the work back up.`;
  if (typeof r.reason === 'string' && r.reason) return `Allowed, but ${who} couldn't continue: ${r.reason}.`;
  return null;
}

/** The server's waiting approvals, newest first, as cards. */
export const approvalsFromAway = (waiting: AwayItem[]): ChatApproval[] =>
  waiting.filter((i) => i.kind === 'approval').map(approvalFromAway);

/** Adds or refreshes one card, keeping the richer details when the live event already brought them. */
export function upsertApproval(list: ChatApproval[], next: ChatApproval): ChatApproval[] {
  const i = list.findIndex((a) => a.id === next.id);
  if (i < 0) return [...list, next];
  const prev = list[i];
  const keepPrev = prev.details.source !== 'summary' && next.details.source === 'summary';
  const merged: ChatApproval = keepPrev ? { ...prev, link: next.link ?? prev.link } : { ...next, link: next.link ?? prev.link };
  // Whether the bot still waits on it comes from the newer copy (the server's, on a sync).
  if (next.waiting) merged.waiting = true;
  else delete merged.waiting;
  return list.map((a, j) => (j === i ? merged : a));
}

/**
 * The server's list replaces ours (answered or expired ones drop out), but a card that arrived
 * live after the fetch started stays until the next sync, and live details beat a summary.
 */
export function syncApprovals(list: ChatApproval[], fromServer: ChatApproval[], liveSince: Set<string> = new Set()): ChatApproval[] {
  const live = list.filter((a) => liveSince.has(a.id) && !fromServer.some((s) => s.id === a.id));
  const synced = fromServer.map((s) => {
    const prev = list.find((a) => a.id === s.id);
    return prev ? upsertApproval([prev], s)[0] : s;
  });
  return [...synced, ...live];
}

export const withoutApproval = (list: ChatApproval[], id: string): ChatApproval[] => list.filter((a) => a.id !== id);

/** The open chat: a bot's direct chat (or one of its conversations), or a channel and its members. */
export type OpenChat =
  | { kind: 'kwant'; kwantId: string; threadId?: string | null }
  | { kind: 'channel'; channelId: string; memberIds: string[] };

/**
 * The cards that belong in the open chat. With a conversation link, only there; else the asking
 * bot's direct chat or any channel it's in. A card with no bot at all shows wherever you are.
 */
export function approvalsForChat(list: ChatApproval[], chat: OpenChat | null): ChatApproval[] {
  if (!chat) return [];
  return list.filter((a) => {
    const l = a.link;
    if (l?.channel_id) return chat.kind === 'channel' && chat.channelId === l.channel_id;
    if (l?.thread_id) return chat.kind === 'kwant' && chat.threadId === l.thread_id;
    if (l?.direct_kwant_id) return chat.kind === 'kwant' && chat.kwantId === l.direct_kwant_id;
    if (!a.kwant_id) return true;
    return chat.kind === 'kwant' ? chat.kwantId === a.kwant_id : chat.memberIds.includes(a.kwant_id);
  });
}

// ---- Approvals answered in Telegram (0.7.8, telegram-api.md §3) ----

/** What closed a card, from `ApprovalWithdrawn` or a `GET /api/approvals` row. Old events are `{id}` only. */
export interface ApprovalClosed {
  answered_via?: string | null;
  outcome?: string | null;
}

/** Whether a closed card was allowed in Telegram. Only Allow once is offered there (A22). */
export const allowedInTelegram = (c: ApprovalClosed | null | undefined): boolean =>
  !!c && c.answered_via === 'telegram' && (c.outcome == null || c.outcome === 'allowed_once');

/** A row of `GET /api/approvals`. */
export interface ApprovalRecord {
  id: string;
  kwant_id?: string | null;
  tool_name?: string | null;
  status?: string | null;
  answered_via?: string | null;
  created_at?: string | null;
  details?: unknown;
  /** 22a: the chat the call happened in, in a card's shape; null when the server didn't store one. */
  link?: AwayLink | null;
}

/** 33a: whether a closed row was allowed once in the app: no `answered_via` (the server stores none for an app answer). */
const allowedInApp = (c: ApprovalClosed): boolean => c.answered_via == null && c.outcome === 'allowed_once';

/**
 * 33a: after the app's Allow once succeeds, the card stays in the chat as "✓ You allowed once".
 * Anything else (Deny, Always allow, no card) leaves the list as it is.
 */
export function keepAllowedOnce(settled: ChatApproval[], card: ChatApproval | undefined, decision: string): ChatApproval[] {
  if (!card || decision !== 'allow_once') return settled;
  return addSettled(settled, [{ ...card, waiting: undefined, via: 'app' }]);
}

/**
 * deny-row-stays: after the app's Deny succeeds, the card stays in the chat as "✕ You said no", with the
 * Say-why words (`reason`, as sent) when there were any. Anything else leaves the list as it is.
 */
export function keepDenied(settled: ChatApproval[], card: ChatApproval | undefined, decision: string, reason?: string | null): ChatApproval[] {
  if (!card || decision !== 'deny') return settled;
  const words = typeof reason === 'string' && reason.trim() ? reason.trim() : null;
  return addSettled(settled, [{ ...card, waiting: undefined, via: 'app', denied: { reason: words } }]);
}

/** How long after it was asked an allowed-once approval is still drawn after a reload. */
export const SETTLED_KEEP_MS = 24 * 60 * 60 * 1000;

/**
 * The rows to draw again after a reload: allowed once in Telegram or (33a) in the app, asked in
 * the last day. The card comes from the row's own (masked) details, so it reads like the live one.
 * An app row keeps the chat it was asked in (its `link`); a Telegram row stays in every chat with
 * its bot, as before.
 */
export function settledFromRecords(rows: unknown, now = Date.now()): ChatApproval[] {
  if (!Array.isArray(rows)) return [];
  const out: ChatApproval[] = [];
  for (const r of rows as ApprovalRecord[]) {
    if (!r || typeof r.id !== 'string') continue;
    const closed = { answered_via: r.answered_via, outcome: r.status };
    const app = allowedInApp(closed);
    if (!app && !allowedInTelegram(closed)) continue;
    const at = str(r.created_at) ? Date.parse(r.created_at as string) : NaN;
    if (!Number.isFinite(at) || now - at > SETTLED_KEEP_MS) continue;
    const details = r.details && typeof r.details === 'object' && !Array.isArray(r.details) ? (r.details as Record<string, unknown>) : {};
    const kwantId = str(r.kwant_id) ?? str(details.kwant_id);
    if (!kwantId) continue; // no chat to put it in
    const base = { id: r.id, tool_name: str(r.tool_name) ?? 'tool', details, kwant_id: kwantId, asked_at: r.created_at as string };
    out.push(app ? { ...base, link: recordLink(r.link), via: 'app' } : { ...base, link: null });
  }
  return out.reverse(); // the server sends newest first; the chat reads oldest first
}

/** A row's chat when it names exactly one; anything else (missing, empty, malformed) is no chat. */
function recordLink(v: unknown): AwayLink | null {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return null;
  const l = v as Record<string, unknown>;
  const link: AwayLink = { thread_id: str(l.thread_id), channel_id: str(l.channel_id), direct_kwant_id: str(l.direct_kwant_id) };
  return [link.thread_id, link.channel_id, link.direct_kwant_id].filter(Boolean).length === 1 ? link : null;
}

/**
 * 22d: `GET /api/approvals?status=refused` rows from the last day: a customer's call that didn't run
 * because nobody allowed it. Each is drawn only in the chat it happened in, so a row without a chat
 * (stored before 22a) is drawn nowhere, never in "every chat with this bot".
 */
export function refusedFromRecords(rows: unknown, now = Date.now()): ChatApproval[] {
  if (!Array.isArray(rows)) return [];
  const out: ChatApproval[] = [];
  for (const r of rows as ApprovalRecord[]) {
    if (!r || typeof r.id !== 'string' || r.status !== 'refused') continue;
    const link = recordLink(r.link);
    if (!link) continue;
    const at = str(r.created_at) ? Date.parse(r.created_at as string) : NaN;
    if (!Number.isFinite(at) || now - at > SETTLED_KEEP_MS) continue;
    const details = r.details && typeof r.details === 'object' && !Array.isArray(r.details) ? (r.details as Record<string, unknown>) : {};
    out.push({ id: r.id, tool_name: str(r.tool_name) ?? 'tool', details, kwant_id: str(r.kwant_id) ?? str(details.kwant_id), link, asked_at: r.created_at as string, refused: true });
  }
  return out.reverse();
}

/** Settled lines oldest first by when they were asked; a line with no time keeps its place after the timed ones. */
export function settledByTime(list: ChatApproval[]): ChatApproval[] {
  const t = (a: ChatApproval) => {
    const v = a.asked_at ? Date.parse(a.asked_at) : NaN;
    return Number.isFinite(v) ? v : Infinity;
  };
  return list.map((a, i) => [a, i] as const).sort((x, y) => t(x[0]) - t(y[0]) || x[1] - y[1]).map(([a]) => a);
}

/** Adds settled cards once each, keeping the order they came in. */
export function addSettled(list: ChatApproval[], more: ChatApproval[]): ChatApproval[] {
  const seen = new Set(list.map((a) => a.id));
  const add = more.filter((a) => !seen.has(a.id) && (seen.add(a.id), true));
  return add.length ? [...list, ...add] : list;
}

/**
 * `ApprovalWithdrawn {id, answered_via?, outcome?}`: the card always closes; when it was allowed
 * in Telegram it is kept as a settled line. Old `{id}`-only events only close it.
 */
export function withdrawApproval(pending: ChatApproval[], settled: ChatApproval[], data: unknown): { pending: ChatApproval[]; settled: ChatApproval[] } {
  const d = (data && typeof data === 'object' ? data : {}) as { id?: unknown } & ApprovalClosed;
  if (typeof d.id !== 'string') return { pending, settled };
  const card = pending.find((a) => a.id === d.id);
  return {
    pending: card ? withoutApproval(pending, d.id) : pending,
    settled: card && allowedInTelegram(d) ? addSettled(settled, [card]) : settled,
  };
}
