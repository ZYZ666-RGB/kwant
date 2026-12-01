// Pocket apps (trip-split-kit): the Split costs card in chat, states C1 Just made, C2 Trip on, C3 Lock asks first,
// C4 Locked, C5 Ended and all settled, C6 Ended with payments open, C7 People (trip-split-kit/design.md §1 "Card").
// The host card shows counts, first names and the host seat's own balance; the settle-up list only once locked,
// because before that it moves with every cost. The validator mirrors validate.rs `check_split`: no player id, key,
// token or PIN at any depth, a known currency, at most 30 people and 500 costs. Holo once, only when earned:
// "All settled" when the trip ended with everyone square. Owing is plain, never red; errors stay plain.
// Nothing moves money, and the money line says so on every live card.

import React, { useCallback, useEffect, useId, useRef, useState } from 'react';
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  Copy,
  Ellipsis,
  Globe,
  HandCoins,
  Info,
  Loader2,
  Lock,
  LockOpen,
  Plus,
  Receipt,
  Scale,
  Smartphone,
  Square,
  Trash2,
  UserMinus,
  Users,
  Wifi,
  WifiOff,
  Zap,
} from 'lucide-react';
import type { PocketBlock, SantaInfo, SplitCost, SplitCurrency, SplitInfo, SplitMember, SplitPayment, SplitSettle, SplitSummary } from '../../smartResults';
import { isIndex, isObj } from '../../smartResults';
import { Sticker } from '../Sticker';
import { linkUrl, pocketApi, PocketApiError } from '../../pocketApi';
import { useFocusAfterRender } from '../../focusAfterRender';
import { BTN, Bar, GHOST, HALF, ICON, LATER_CLS, LinkField, PRIMARY, Qr, Row, STOP, THIS_COMPUTER_ONLY, THIS_COMPUTER_WIFI_LINE } from './pocketParts';
import { creatureFor, renderCreature } from '../ModernAvatar';
import { GuestCreature, HowTo, NoQuickLink, useGuestPort, validSantaJoin } from './PocketSanta';

// ---------------------------------------------------------------------------------------------------
// The block (validate.rs check_split, split.rs view and host_summary)

export const SPLIT_MAX_PEOPLE = 30;
export const SPLIT_MAX_COSTS = 500;
const MAX_PAYMENTS = 1000;
/** The most one amount may be, in minor units (split.rs MAX_MINOR), times the most costs. */
const MAX_CENTS = 100_000_000 * SPLIT_MAX_COSTS;

/** split.rs CURRENCIES: code → symbol, minor digits, symbol after the number. The card names it in words. */
export const SPLIT_CURRENCIES: Record<string, { symbol: string; minor: number; after: boolean; words: string }> = {
  EUR: { symbol: '€', minor: 2, after: false, words: 'euros' },
  USD: { symbol: '$', minor: 2, after: false, words: 'US dollars' },
  GBP: { symbol: '£', minor: 2, after: false, words: 'pounds' },
  CHF: { symbol: 'CHF ', minor: 2, after: false, words: 'Swiss francs' },
  PLN: { symbol: ' zł', minor: 2, after: true, words: 'złoty' },
  UAH: { symbol: '₴', minor: 2, after: false, words: 'hryvnias' },
  CZK: { symbol: ' Kč', minor: 2, after: true, words: 'Czech koruna' },
  SEK: { symbol: ' kr', minor: 2, after: true, words: 'Swedish kronor' },
  NOK: { symbol: ' kr', minor: 2, after: true, words: 'Norwegian kroner' },
  DKK: { symbol: ' kr', minor: 2, after: true, words: 'Danish kroner' },
  HUF: { symbol: ' Ft', minor: 0, after: true, words: 'forints' },
  JPY: { symbol: '¥', minor: 0, after: false, words: 'yen' },
  CAD: { symbol: 'CA$', minor: 2, after: false, words: 'Canadian dollars' },
  AUD: { symbol: 'A$', minor: 2, after: false, words: 'Australian dollars' },
};

/** validate.rs SPLIT_SECRET_KEYS: anything that would let the card act as a guest. Matched in any case, any depth. */
export const SPLIT_SECRET_KEYS = ['guest_id', 'player_id', 'key', 'host_key', 'guest_key', 'token', 'pin'] as const;
const SECRET = new Set<string>(SPLIT_SECRET_KEYS);
export function findSplitSecret(v: unknown, depth = 0): string | null {
  if (depth > 8) return null;
  if (Array.isArray(v)) {
    for (const x of v) {
      const k = findSplitSecret(x, depth + 1);
      if (k) return k;
    }
    return null;
  }
  if (!isObj(v)) return null;
  for (const [k, x] of Object.entries(v)) {
    if (SECRET.has(k.toLowerCase())) return k;
    const deeper = findSplitSecret(x, depth + 1);
    if (deeper) return deeper;
  }
  return null;
}

/**
 * Words a guest typed (a name, what a cost was for): shown as plain text, so a "<" can't refuse the host's card.
 * Lengths count UTF-16 units, as the server does.
 */
const plain = (v: unknown, max: number): v is string => typeof v === 'string' && v.trim() !== '' && v.length <= max && !/[\u0000-\u0008\u000b-\u001f\u007f]/.test(v);
const firstName = (v: unknown): v is string => plain(v, 40);
// A cost's `what` is capped like the server does it: 60 characters (code points), so 60 emoji (120 UTF-16 units) still pass.
const costName = (v: unknown): v is string => plain(v, 240) && [...v].length <= 60;
const isId = (v: unknown): v is string => typeof v === 'string' && /^[A-Za-z0-9_-]{1,40}$/.test(v);
const isCents = (v: unknown): v is number => isIndex(v) && v <= MAX_CENTS;
const isSigned = (v: unknown): v is number => typeof v === 'number' && Number.isInteger(v) && Math.abs(v) <= MAX_CENTS;
const optTime = (v: unknown): string | null | undefined => (v === undefined || v === null ? null : typeof v === 'string' && v.length <= 40 ? v : undefined);
const avatarOf = (v: unknown): string | null | undefined => (v === undefined || v === null || v === '' ? null : typeof v === 'string' && /^[a-z0-9_-]{1,32}$/.test(v) ? v : undefined);
const list = (v: unknown, max: number): unknown[] | undefined => (v === undefined || v === null ? [] : Array.isArray(v) && v.length <= max ? v : undefined);

function validCurrency(v: unknown): SplitCurrency | undefined {
  if (!isObj(v) || typeof v.code !== 'string') return undefined;
  const known = SPLIT_CURRENCIES[v.code];
  if (!known) return undefined;
  // The table is the truth: a symbol or digit count that disagrees with the code can't mislabel money.
  return { code: v.code, symbol: known.symbol, minor: known.minor, after: known.after };
}

function validMember(v: unknown): SplitMember | undefined {
  if (!isObj(v) || !isId(v.id) || !firstName(v.name)) return undefined;
  const avatar = avatarOf(v.avatar);
  if (avatar === undefined) return undefined;
  const nums = ['paid', 'share', 'sent', 'received'] as const;
  if (nums.some((k) => v[k] !== undefined && !isCents(v[k]))) return undefined;
  if (v.net !== undefined && !isSigned(v.net)) return undefined;
  if (v.in_costs !== undefined && !(isIndex(v.in_costs) && v.in_costs <= SPLIT_MAX_COSTS)) return undefined;
  const n = (k: (typeof nums)[number]) => (v[k] as number | undefined) ?? 0;
  return {
    id: v.id,
    name: v.name,
    avatar,
    joined: v.joined === true,
    host: v.host === true,
    paid: n('paid'),
    share: n('share'),
    sent: n('sent'),
    received: n('received'),
    net: (v.net as number | undefined) ?? 0,
    in_costs: (v.in_costs as number | undefined) ?? 0,
  };
}

function validCost(v: unknown, ids: Set<string>): SplitCost | undefined {
  if (!isObj(v) || !isId(v.id) || !costName(v.what) || !isCents(v.cents) || !isId(v.paid_by) || !ids.has(v.paid_by)) return undefined;
  const at = optTime(v.added_at);
  if (at === undefined) return undefined;
  const by = v.added_by === undefined || v.added_by === null ? 'host' : v.added_by;
  if (!isId(by)) return undefined;
  return { id: v.id, what: v.what, cents: v.cents, paid_by: v.paid_by, added_by: by, added_at: at };
}

function validLine(v: unknown, ids: Set<string>): SplitSettle | undefined {
  if (!isObj(v) || !isId(v.from) || !isId(v.to) || !ids.has(v.from) || !ids.has(v.to) || v.from === v.to || !isCents(v.cents) || v.cents === 0) return undefined;
  return { from: v.from, to: v.to, cents: v.cents };
}

function validPayment(v: unknown, ids: Set<string>): SplitPayment | undefined {
  const line = validLine(v, ids);
  if (!line || !isObj(v) || !isId(v.id)) return undefined;
  const at = optTime(v.at);
  if (at === undefined) return undefined;
  return { ...line, id: v.id, at };
}

function validSummary(v: unknown, members: SplitMember[], costs: SplitCost[], total: number, payments: number, settle: number): SplitSummary | undefined {
  const people = members.length;
  const joined = members.filter((m) => m.joined || m.host).length;
  const last = costs[0] ? { what: costs[0].what, by: nameOf(members, costs[0].added_by), at: costs[0].added_at } : null;
  const host = members.find((m) => m.host);
  const square = costs.length > 0 && members.every((m) => m.net === 0);
  const fallback: SplitSummary = { people, joined, costs: costs.length, total_cents: total, payments, to_settle: settle, my_net: host ? host.net : null, last, square };
  if (v === undefined || v === null) return fallback;
  if (!isObj(v)) return undefined;
  const count = (k: string, max: number) => (v[k] === undefined ? true : isIndex(v[k]) && (v[k] as number) <= max);
  if (!count('people', SPLIT_MAX_PEOPLE) || !count('joined', SPLIT_MAX_PEOPLE) || !count('costs', SPLIT_MAX_COSTS) || !count('payments', MAX_PAYMENTS) || !count('to_settle', SPLIT_MAX_PEOPLE)) return undefined;
  if (v.total_cents !== undefined && !isCents(v.total_cents)) return undefined;
  if (v.my_net !== undefined && v.my_net !== null && !isSigned(v.my_net)) return undefined;
  let l = fallback.last;
  if (v.last !== undefined) {
    if (v.last === null) l = null;
    else if (isObj(v.last) && costName(v.last.what) && firstName(v.last.by)) {
      const at = optTime(v.last.at);
      if (at === undefined) return undefined;
      l = { what: v.last.what, by: v.last.by, at };
    } else return undefined;
  }
  const s: SplitSummary = {
    people: (v.people as number | undefined) ?? people,
    joined: (v.joined as number | undefined) ?? joined,
    costs: (v.costs as number | undefined) ?? costs.length,
    total_cents: (v.total_cents as number | undefined) ?? total,
    payments: (v.payments as number | undefined) ?? payments,
    to_settle: (v.to_settle as number | undefined) ?? settle,
    my_net: v.my_net === undefined ? fallback.my_net : (v.my_net as number | null),
    last: l,
    square: v.square === undefined ? square : v.square === true,
  };
  if (s.joined > s.people) return undefined;
  return s;
}

/**
 * The `split` part of a Pocket block (trip-split-kit impl.md "Chat card"): the host view, `summary`, and `join`
 * while live. Anything secret, an unknown currency, more than 30 people or 500 costs, or a line naming someone who
 * isn't on the trip rejects the whole block, and the reply shows as markdown.
 */
export function validSplit(v: unknown): SplitInfo | undefined {
  if (!isObj(v) || findSplitSecret(v)) return undefined;
  if (typeof v.ended !== 'boolean') return undefined;
  const currency = validCurrency(v.currency);
  if (!currency) return undefined;
  const rawMembers = list(v.members, SPLIT_MAX_PEOPLE);
  const rawCosts = list(v.costs, SPLIT_MAX_COSTS);
  const rawSettle = list(v.settle, SPLIT_MAX_PEOPLE);
  const rawPaid = list(v.payments, MAX_PAYMENTS);
  if (!rawMembers || !rawCosts || !rawSettle || !rawPaid || !Array.isArray(v.members) || !Array.isArray(v.costs)) return undefined;
  const members = rawMembers.map(validMember);
  if (members.some((m) => !m)) return undefined;
  const ms = members as SplitMember[];
  const ids = new Set(ms.map((m) => m.id));
  if (ids.size !== ms.length || ms.filter((m) => m.host).length > 1) return undefined;
  const costs = rawCosts.map((c) => validCost(c, ids));
  const settle = rawSettle.map((l) => validLine(l, ids));
  const payments = rawPaid.map((p) => validPayment(p, ids));
  if (costs.some((c) => !c) || settle.some((l) => !l) || payments.some((p) => !p)) return undefined;
  const cs = costs as SplitCost[];
  const me = v.me === undefined || v.me === null ? null : isId(v.me) && ids.has(v.me) ? v.me : undefined;
  if (me === undefined) return undefined;
  const locked_at = optTime(v.locked_at);
  if (locked_at === undefined) return undefined;
  const sum = cs.reduce((a, c) => a + c.cents, 0);
  let total = { cents: sum, count: cs.length };
  if (v.total !== undefined) {
    if (!isObj(v.total) || !isCents(v.total.cents) || !isIndex(v.total.count) || v.total.count > SPLIT_MAX_COSTS) return undefined;
    total = { cents: v.total.cents, count: v.total.count };
  }
  const summary = validSummary(v.summary, ms, cs, total.cents, payments.length, settle.length);
  if (!summary) return undefined;
  // The join rides inside the part while live, never once ended (validate.rs keeps it off the block's top).
  let join: SantaInfo['join'] = null;
  if (v.join !== undefined && v.join !== null) {
    if (v.ended) return undefined;
    const j = validSantaJoin(v.join);
    if (!j) return undefined;
    join = j;
  }
  return {
    currency,
    open_list: v.open_list === true,
    locked_at,
    ended: v.ended,
    me,
    members: ms,
    costs: cs,
    settle: settle as SplitSettle[],
    payments: payments as SplitPayment[],
    total,
    summary,
    join,
  };
}

/** A read's join, kept only when it's an address that stays (no quick tunnel), as santa's card does. */
function joinFromRead(v: unknown): SantaInfo['join'] {
  if (!isObj(v)) return null;
  const stays = v.anywhere_kind === 'https' || v.anywhere_kind === 'funnel';
  const wifi = typeof v.wifi_url === 'string' ? v.wifi_url : null;
  return (
    validSantaJoin({
      mode: stays && v.anywhere_url ? 'anywhere' : wifi ? 'wifi' : 'none',
      anywhere_url: stays ? v.anywhere_url ?? null : null,
      anywhere_kind: stays ? v.anywhere_kind : null,
      wifi_url: wifi,
      wifi_note: v.wifi_note,
    }) ?? null
  );
}

/** The dates only a read knows: when it ended and when it's deleted. */
export interface SplitDates {
  ended_at: string | null;
  expires_at: string | null;
}

/**
 * A read or a host action's answer (`{pocket, summary, host_view, join}`) as the card's SplitInfo. Undefined when it
 * carries no view the card can show; the card then keeps what it shows.
 */
export function splitFromRead(r: unknown, prev: SplitInfo): { s: SplitInfo; dates: SplitDates } | undefined {
  if (!isObj(r) || !isObj(r.host_view)) return undefined;
  const pocket = isObj(r.pocket) ? r.pocket : {};
  const ended = typeof pocket.ended_at === 'string' || pocket.state === 'ended' || r.host_view.ended === true;
  const join = ended ? null : r.join === undefined ? prev.join : joinFromRead(r.join);
  const s = validSplit({ ...r.host_view, summary: r.summary ?? r.host_view.summary, ended, join: null });
  if (!s) return undefined;
  const at = (k: string) => (typeof pocket[k] === 'string' ? (pocket[k] as string) : null);
  return { s: { ...s, join }, dates: { ended_at: at('ended_at'), expires_at: at('expires_at') } };
}

/** C5: the trip ended and every payment is marked paid. The one place the card earns holo. */
export const earnedAllSettled = (s: Pick<SplitInfo, 'ended' | 'summary'>): boolean => s.ended && s.summary.square && s.summary.costs > 0;

// ---------------------------------------------------------------------------------------------------
// Words and money (settle.py fmt)

const NUM = new Intl.NumberFormat('en');
const num = (n: number) => NUM.format(n);
const usd = (n: number) => `$${n < 0.01 && n > 0 ? '0.01' : n.toFixed(2)}`;
const MINUS = '−';

/** "€1,039.43", "1 039,00 zł" style per the table: "," thousands, "." decimals, the symbol where it goes. */
export function money(cents: number, c: Pick<SplitCurrency, 'symbol' | 'minor' | 'after'>): string {
  const neg = cents < 0;
  const abs = Math.abs(cents);
  const unit = 10 ** c.minor;
  const whole = num(Math.floor(abs / unit));
  const frac = c.minor > 0 ? `.${String(abs % unit).padStart(c.minor, '0')}` : '';
  const n = `${whole}${frac}`;
  return `${neg ? MINUS : ''}${c.after ? `${n}${c.symbol}` : `${c.symbol}${n}`}`;
}

const nameOf = (ms: SplitMember[], id: string) => (id === 'host' ? (ms.find((m) => m.host)?.name ?? 'the host') : (ms.find((m) => m.id === id)?.name ?? 'someone'));
const plural = (n: number, one: string, many = `${one}s`) => `${num(n)} ${n === 1 ? one : many}`;

const asDate = (v: string | null): Date | null => {
  if (!v) return null;
  const d = new Date(v);
  return Number.isNaN(d.getTime()) ? null : d;
};
const fmt = (d: Date, o: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat('en', o).format(d);
/** "Mon, Jun 16" */
export const dayText = (v: string | null) => {
  const d = asDate(v);
  return d ? fmt(d, { weekday: 'short', month: 'short', day: 'numeric' }) : null;
};
/** "Sun, Jun 15 at 10:02 AM" */
export const atText = (v: string | null) => {
  const d = asDate(v);
  return d ? `${fmt(d, { weekday: 'short', month: 'short', day: 'numeric' })} at ${fmt(d, { hour: 'numeric', minute: '2-digit' })}` : null;
};
/** "Sat 6:40 PM" */
export const shortAt = (v: string | null) => {
  const d = asDate(v);
  return d ? `${fmt(d, { weekday: 'short' })} ${fmt(d, { hour: 'numeric', minute: '2-digit' })}` : null;
};

/** The "when" line under the title: "5 people · euros (€) · costs split equally". */
export function splitWhen(s: SplitInfo): string {
  const words = SPLIT_CURRENCIES[s.currency.code]?.words ?? s.currency.code;
  return `${plural(s.summary.people, 'person', 'people')} · ${words} (${s.currency.symbol.trim()}) · costs split equally`;
}

/** Mira's line says "kwant only does the maths"; the app never says a bare "kwant" (wording.test), so the bot says it, as in "I post the summary". */
export const SPLIT_MONEY_LINE = 'I only do the maths. Nobody pays through me: people pay each other their usual way, then tap Mark as paid.';

export function splitBudgetLine(b: Pick<PocketBlock, 'budget'>): string {
  const tail = ' Adding costs and the maths use none.';
  if (!b.budget) return `Bot calls so far aren't counted yet.${tail}`;
  const { calls, usd: spent } = b.budget;
  return `About ${plural(calls, 'bot call')} to set this up, about ${usd(spent)}.${tail}`;
}

const totals = (s: SplitInfo) => `${plural(s.summary.costs, 'cost')} · ${money(s.summary.total_cents, s.currency)}`;
/** A settle line with the amount stressed: the eye lands on the money first. Paid lines step back. */
const Line: React.FC<{ s: SplitInfo; l: SplitSettle; paid?: boolean }> = ({ s, l, paid }) => (
  <span className={`tabular-nums ${paid ? 'text-zinc-400' : 'text-zinc-200'}`}>
    {nameOf(s.members, l.from)} pays {nameOf(s.members, l.to)}{' '}
    <strong className={`font-semibold ${paid ? 'text-zinc-300' : 'text-zinc-50'}`}>{money(l.cents, s.currency)}</strong>
  </span>
);
const deletesLine = (dates: SplitDates) => {
  const d = dayText(dates.expires_at);
  return d ? `The trip's page is deleted on ${d}. This summary stays in the chat.` : "The trip's page is deleted 30 days after the end. This summary stays in the chat.";
};

function inviteText(name: string, url: string): string {
  return `You're invited to split costs for ${name}. Open this on your phone, pick your name and a 4-digit PIN, then add what you paid: ${url}`;
}

// ---------------------------------------------------------------------------------------------------
// Small parts

/** The kit's pixel receipt (9×9, trip-split-kit gen.py). */
const RECEIPT = ['.#######.', '.#.....#.', '.#.###.#.', '.#.....#.', '.#.##.##.', '.#.....#.', '.#.###.#.', '.#.....#.', '.#.#.#.#.'];
export const ReceiptGlyph: React.FC<{ size?: number }> = ({ size = 22 }) => (
  <svg viewBox="0 0 9 9" width={size} height={size} aria-hidden="true" data-glyph="receipt" style={{ shapeRendering: 'crispEdges' }}>
    {RECEIPT.flatMap((row, y) => [...row].map((c, x) => (c === '#' ? <rect key={`${x}-${y}`} x={x} y={y} width={1} height={1} fill="currentColor" /> : null)))}
  </svg>
);

/** A person's face: the bot's brand creature for the host seat, a guest's creature once they joined, else their initial. */
const BrandFace: React.FC<{ size: number }> = ({ size }) => (
  <svg viewBox="5 2.5 16 17" width={size} height={size} aria-hidden="true" data-creature="brand" style={{ imageRendering: 'pixelated', shapeRendering: 'crispEdges' }}>
    {renderCreature(creatureFor('brand', '')).filter((r) => (r as React.ReactElement).key !== 'shadow')}
  </svg>
);

const Face: React.FC<{ m: SplitMember; size?: number }> = ({ m, size = 22 }) =>
  m.host || m.avatar === 'brand' ? (
    <BrandFace size={size} />
  ) : m.avatar ? (
    <GuestCreature avatar={m.avatar} size={size} />
  ) : (
    <span
      className="inline-flex shrink-0 items-center justify-center rounded-full border border-dashed border-zinc-500 text-[11px] font-bold text-zinc-300"
      style={{ width: size, height: size }}
      aria-hidden="true"
    >
      {[...m.name][0]?.toUpperCase()}
    </span>
  );

const CreatureStack: React.FC<{ ms: SplitMember[] }> = ({ ms }) =>
  ms.length > 0 ? (
    <span className="flex -space-x-1.5" aria-hidden="true" data-stack>
      {[...ms.filter((m) => m.host), ...ms.filter((m) => !m.host)].slice(0, 9).map((m) => (
        <span key={m.id} className="rounded-md bg-surface-raised">
          <Face m={m} />
        </span>
      ))}
    </span>
  ) : null;

type Phase = 'made' | 'on' | 'locked' | 'settled' | 'open_end';
export const splitPhase = (s: SplitInfo): Phase =>
  s.ended ? (earnedAllSettled(s) ? 'settled' : 'open_end') : s.locked_at ? 'locked' : s.summary.costs === 0 ? 'made' : 'on';

const SplitChip: React.FC<{ s: SplitInfo; dates: SplitDates }> = ({ s, dates }) => {
  if (s.ended) {
    const d = dayText(dates.ended_at);
    return <span className="kw-chip">{d ? `Ended ${d}` : 'Ended'}</span>;
  }
  if (s.locked_at)
    return (
      <span className="kw-chip">
        <Lock size={12} aria-hidden="true" />
        Locked
      </span>
    );
  return (
    <span className="kw-chip kw-chip-info">
      <Users size={12} aria-hidden="true" />
      Open
    </span>
  );
};

const AllSettled: React.FC<{ n: number }> = ({ n }) => (
  <Sticker tone="holo" size="sm" ariaLabel={`All settled: all ${n} payments marked paid`}>
    All settled
  </Sticker>
);

/** "You get back €407.95" in ok; "You owe €x" plain; "You're square". */
const MyNet: React.FC<{ s: SplitInfo }> = ({ s }) => {
  const n = s.summary.my_net;
  if (n === null) return null;
  if (n === 0) return <span data-my-net="square">You're square.</span>;
  return n > 0 ? (
    <span data-my-net="back">
      You get back <strong className="font-semibold tabular-nums text-ok">{money(n, s.currency)}</strong>
    </span>
  ) : (
    <span data-my-net="owe">
      You owe <strong className="font-semibold tabular-nums text-zinc-50">{money(-n, s.currency)}</strong>
    </span>
  );
};

// ---------------------------------------------------------------------------------------------------
// How people join (C1 full, C2 compact)

type JoinMode = 'anywhere' | 'wifi';
const SplitJoinBox: React.FC<{ block: PocketBlock; join: SantaInfo['join'] }> = ({ block, join }) => {
  const anywhere = join?.mode === 'anywhere' && !!join.anywhere_url;
  const [mode, setMode] = useState<JoinMode>(anywhere ? 'anywhere' : 'wifi');
  const radios = useRef<Array<HTMLButtonElement | null>>([]);
  const labelId = useId();
  const url = !join ? null : mode === 'anywhere' && anywhere ? join.anywhere_url : join.wifi_url;
  const onlyHere = !!join && !join.wifi_url && join.wifi_note === THIS_COMPUTER_ONLY;
  const port = useGuestPort(join?.wifi_url ?? null, onlyHere && !anywhere);
  const modes: JoinMode[] = ['anywhere', 'wifi'];
  const onKey = (e: React.KeyboardEvent) => {
    if (!['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(e.key)) return;
    e.preventDefault();
    const next = modes[(modes.indexOf(mode) + 1) % 2];
    setMode(next);
    radios.current[modes.indexOf(next)]?.focus();
  };
  const how = 'me'; // the card speaks as the bot ("I only do the maths"); no persona name
  const chat = 'the group chat';
  return (
    <div className="flex flex-col gap-4 rounded-2xl border border-sky-800/70 bg-surface-rail/40 p-3.5 sm:flex-row" data-join="full" data-join-mode={anywhere ? 'anywhere' : join?.wifi_url ? 'wifi' : 'none'}>
      {url ? (
        <div key={url} className="kw-fade-in">
          <Qr url={url} size="full" name={block.name} />
        </div>
      ) : null}
      <div className="flex min-w-0 flex-1 flex-col gap-2.5">
        <div id={labelId} className="text-[13px] font-semibold text-zinc-200 sm:text-meta">
          How people join
        </div>
        {anywhere ? (
          <>
            <div role="radiogroup" aria-labelledby={labelId} onKeyDown={onKey} className="inline-flex self-start rounded-xl border border-hairline-strong bg-surface-rail p-1">
              {modes.map((m, i) => {
                const on = m === mode;
                const Icon = m === 'wifi' ? Wifi : Globe;
                return (
                  <button
                    key={m}
                    ref={(el) => (radios.current[i] = el)}
                    type="button"
                    role="radio"
                    aria-checked={on}
                    tabIndex={on ? 0 : -1}
                    onClick={() => setMode(m)}
                    className={`flex min-h-[44px] flex-none items-center justify-center gap-1.5 whitespace-nowrap rounded-lg px-3 text-meta font-semibold kw-focus sm:min-h-[32px] ${
                      on ? 'bg-sky-600 text-white' : 'text-zinc-300 hover:text-zinc-100'
                    }`}
                  >
                    <Icon size={14} aria-hidden="true" />
                    {m === 'wifi' ? 'Same Wi-Fi' : 'From anywhere'}
                  </button>
                );
              })}
            </div>
            <p className="text-[15px] leading-[22px] text-zinc-100 sm:text-body">
              {mode === 'anywhere'
                ? `${join?.anywhere_kind === 'https' ? 'Uses your own https address.' : "Uses your Mac's Tailscale Funnel address."} It stays the same, so the link can sit in ${chat} for the whole trip. No app, no account.`
                : onlyHere
                  ? `${THIS_COMPUTER_WIFI_LINE} Send the From anywhere link instead: it works on Wi-Fi too.`
                  : `People on your Wi-Fi open the page; anyone else can't reach it. Pick From anywhere for ${chat}.`}
            </p>
            <p className="text-[13px] leading-5 text-zinc-400 sm:text-meta">Works while this Mac is on. When it sleeps, the page says so and tries again by itself; nothing is lost.</p>
            {url && <LinkField url={url} />}
          </>
        ) : (
          <>
            <p className="flex items-start gap-2 text-[15px] leading-[22px] text-zinc-200 sm:text-[13px] sm:leading-5" data-no-link={join?.wifi_url ? undefined : onlyHere ? 'this-computer-only' : ''}>
              {join?.wifi_url ? <Wifi size={15} className={`${ICON} text-sky-300`} aria-hidden="true" /> : <WifiOff size={15} className={`${ICON} text-zinc-500`} aria-hidden="true" />}
              <span>
                {join?.wifi_url ? (
                  <>
                    <strong className="font-semibold text-zinc-50">Same Wi-Fi only, for now.</strong> People on your Wi-Fi open the page; anyone else can't reach it.
                  </>
                ) : (
                  <>
                    <strong className="font-semibold text-zinc-50">Only this Mac can open the page right now.</strong> {onlyHere ? THIS_COMPUTER_WIFI_LINE : 'Phones need an address they can reach.'}
                  </>
                )}
              </span>
            </p>
            <div className="flex flex-col gap-2.5 rounded-xl border border-hairline bg-surface-rail/60 p-3" data-callout="no-stable-address">
              <p className="flex items-start gap-2 text-[15px] leading-[22px] text-zinc-200 sm:text-[13px] sm:leading-5">
                <Info size={15} className={`${ICON} text-zinc-400`} aria-hidden="true" />
                <span>No address that stays the same is set up on this Mac. To let people add costs from anywhere during the trip, turn on Tailscale Funnel: free, about 5 minutes.</span>
              </p>
              <HowTo port={port} bot={how} chat={chat} defaultOpen={onlyHere} />
              <NoQuickLink />
            </div>
            {url && <LinkField url={url} />}
          </>
        )}
      </div>
    </div>
  );
};

const SplitCompactJoin: React.FC<{ block: PocketBlock; join: SantaInfo['join'] }> = ({ block, join }) => {
  const url = join?.anywhere_url ?? join?.wifi_url ?? null;
  if (!url) return null;
  const Icon = join?.anywhere_url ? Globe : Wifi;
  return (
    <div className="flex items-center gap-3.5 rounded-2xl border border-sky-800/70 bg-surface-rail/40 p-3.5" data-join="compact">
      <Qr url={url} size="compact" name={block.name} />
      <div className="flex min-w-0 flex-1 flex-col gap-2">
        <p className="flex items-start gap-1.5 text-[13px] leading-5 text-zinc-300 sm:text-meta">
          <Icon size={14} className="mt-0.5 shrink-0 text-sky-300" aria-hidden="true" />
          Same link for the whole trip. Lost it? Scan again, then pick your name and type your PIN.
        </p>
        <LinkField url={url} />
      </div>
    </div>
  );
};

// ---------------------------------------------------------------------------------------------------
// C4: the settle-up list, once locked

const SettleList: React.FC<{ s: SplitInfo }> = ({ s }) => {
  const total = s.payments.length + s.settle.length;
  if (total === 0)
    return (
      <p className={ROWTEXT} data-settle="none">
        <CheckCircle2 size={15} className={`${ICON} text-ok`} aria-hidden="true" />
        <span>Everyone is square: nobody owes anyone.</span>
      </p>
    );
  const done = s.payments.length;
  return (
    <div className="flex flex-col gap-2.5 rounded-xl border border-hairline bg-surface-rail/40 p-3.5" data-settle-list>
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-0.5">
        <h4 className="text-[15px] font-semibold text-zinc-100 sm:text-[13px]">
          Settle up · {num(done)} of {num(total)} paid
        </h4>
        <span className="text-[13px] text-zinc-400 sm:text-meta">Everyone sees this list</span>
      </div>
      <ul className="flex flex-col divide-y divide-hairline">
        {s.payments.map((p) => (
          <li key={p.id} className="grid min-h-[44px] grid-cols-1 gap-0.5 py-2 text-[15px] leading-[22px] sm:flex sm:min-h-[40px] sm:items-center sm:justify-between sm:gap-x-3 sm:text-[13px] sm:leading-5" data-line="paid">
            <Line s={s} l={p} paid />
            <span className="inline-flex items-center gap-1 text-ok">
              <CheckCircle2 size={14} aria-hidden="true" />
              Paid{shortAt(p.at) ? ` · ${shortAt(p.at)}` : ''}
            </span>
          </li>
        ))}
        {s.settle.map((l) => (
          <li key={`${l.from}-${l.to}`} className="grid min-h-[44px] grid-cols-1 gap-0.5 py-2 text-[15px] leading-[22px] sm:flex sm:min-h-[40px] sm:items-center sm:justify-between sm:gap-x-3 sm:text-[13px] sm:leading-5" data-line="open">
            <Line s={s} l={l} />
            <span className="text-zinc-400">Not marked yet</span>
          </li>
        ))}
      </ul>
      <Bar value={done / total} label={`${num(done)} of ${num(total)} payments marked paid`} />
      <p className="text-[13px] leading-5 text-zinc-400 sm:text-meta">When every payment is marked paid, the trip ends by itself and I post the summary here.</p>
    </div>
  );
};
const ROWTEXT = 'flex items-start gap-2 text-[15px] leading-[22px] text-zinc-200 sm:text-[13px] sm:leading-5';

/** See all costs (ended): the list the live card never shows. */
const CostList: React.FC<{ s: SplitInfo; id: string }> = ({ s, id }) => (
  <div id={id} className="kw-fade-in flex flex-col gap-2 rounded-xl border border-hairline bg-surface-rail/40 p-3.5" data-costs>
    <h4 className="text-[15px] font-semibold text-zinc-100 sm:text-[13px]">
      All {plural(s.costs.length, 'cost')} · {money(s.total.cents, s.currency)}
    </h4>
    {s.costs.length === 0 ? (
      <p className="text-[13px] text-zinc-400 sm:text-meta">Nobody added a cost.</p>
    ) : (
      <ul className="flex flex-col gap-1">
        {s.costs.map((c) => (
          <li key={c.id} className="flex items-baseline justify-between gap-3 text-[15px] leading-[22px] text-zinc-200 sm:text-[13px] sm:leading-5">
            <span className="min-w-0">
              {c.what} <span className="text-zinc-400">· paid by {nameOf(s.members, c.paid_by)}</span>
            </span>
            <span className="shrink-0 tabular-nums text-zinc-100">{money(c.cents, s.currency)}</span>
          </li>
        ))}
      </ul>
    )}
  </div>
);

// ---------------------------------------------------------------------------------------------------
// C7: People (inside the card)

const personLine = (m: SplitMember) => (m.host ? 'you · host' : m.joined ? `joined · ${plural(m.in_costs, 'cost')}` : m.in_costs > 0 ? `not joined · ${plural(m.in_costs, 'cost')}` : 'not joined');

const PeoplePanel: React.FC<{ block: PocketBlock; s: SplitInfo; onRead: (r: unknown) => boolean; onBusy: (start: boolean) => void }> = ({ block, s, onRead, onBusy }) => {
  const [menu, setMenu] = useState<string | null>(null);
  const [refused, setRefused] = useState<{ name: string; text: string } | null>(null);
  const [name, setName] = useState('');
  const [addErr, setAddErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const okBtn = useRef<HTMLButtonElement | null>(null);
  const field = useRef<HTMLInputElement | null>(null);
  const fieldId = useId();
  const errId = useId();
  useEffect(() => {
    if (refused) okBtn.current?.focus();
  }, [refused]);
  const run = async (body: () => Promise<unknown>) => {
    setBusy(true);
    onBusy(true);
    try {
      onRead(await body());
      return null;
    } catch (e) {
      return e instanceof PocketApiError ? e.message : "Couldn't reach your box. Try again.";
    } finally {
      setBusy(false);
      onBusy(false);
    }
  };
  const remove = async (m: SplitMember) => {
    setMenu(null);
    const err = await run(() => pocketApi.hostAction(block.code, 'remove_person', { id: m.id }));
    if (err) setRefused({ name: m.name, text: err });
  };
  const add = async (e: React.FormEvent) => {
    e.preventDefault();
    const n = name.trim();
    if (!n) {
      setAddErr('Type a first name first.');
      return;
    }
    const err = await run(() => pocketApi.hostAction(block.code, 'add_person', { name: n }));
    setAddErr(err);
    if (!err) setName('');
    field.current?.focus();
  };
  const full = s.members.length >= SPLIT_MAX_PEOPLE;
  return (
    <div className="kw-fade-in flex flex-col gap-3 rounded-xl border border-hairline bg-surface-rail/40 p-3.5" data-people>
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-0.5">
        <h4 className="text-[15px] font-semibold text-zinc-100 sm:text-[13px]">People · {num(s.members.length)}</h4>
        <span className="text-[13px] text-zinc-400 sm:text-meta">Only you can add or remove names</span>
      </div>
      <ul className="flex flex-col">
        {s.members.map((m) => (
          <li key={m.id} className="relative flex min-h-[44px] items-center gap-2.5 border-b border-hairline last:border-b-0 sm:min-h-[40px]" data-person={m.id}>
            <Face m={m} size={24} />
            <span className="min-w-0 flex-1">
              <span className="text-[15px] font-semibold text-zinc-100 sm:text-[13px]">{m.name}</span>
              <span className="ml-2 text-[13px] text-zinc-400 sm:text-meta">{personLine(m)}</span>
            </span>
            {!m.host && !s.ended && (
              <>
                <button
                  type="button"
                  className="inline-flex h-11 w-11 items-center justify-center rounded-lg text-zinc-300 hover:bg-white/[0.05] hover:text-zinc-100 kw-focus sm:h-8 sm:w-8"
                  aria-label={`More for ${m.name}`}
                  aria-haspopup="menu"
                  aria-expanded={menu === m.id}
                  onClick={() => setMenu(menu === m.id ? null : m.id)}
                  disabled={busy}
                  data-action="person-menu"
                >
                  <Ellipsis size={16} aria-hidden="true" />
                </button>
                {menu === m.id && (
                  <div role="menu" className="absolute right-0 top-full z-10 mt-1 min-w-[180px] rounded-xl border border-hairline-strong bg-surface-raised p-1 shadow-card" onKeyDown={(e) => e.key === 'Escape' && setMenu(null)}>
                    <button
                      role="menuitem"
                      type="button"
                      autoFocus
                      onClick={() => void remove(m)}
                      className="flex w-full items-center gap-2 rounded-lg px-2.5 py-2 text-left text-[15px] text-zinc-200 hover:bg-white/[0.05] kw-focus sm:text-[13px]"
                      data-action="remove"
                    >
                      <UserMinus size={14} aria-hidden="true" />
                      Remove {m.name}
                    </button>
                  </div>
                )}
              </>
            )}
          </li>
        ))}
      </ul>
      {refused && (
        <div role="alertdialog" aria-label={`${refused.name} can't be removed`} className="kw-fade-in flex flex-col gap-2.5 rounded-xl border border-hairline-strong bg-surface-rail/70 p-3.5" data-refused onKeyDown={(e) => e.key === 'Escape' && setRefused(null)}>
          <p className="text-[15px] leading-[22px] text-zinc-100 sm:text-body">
            <strong className="font-semibold">{refused.name} can't be removed.</strong> {refused.text}
          </p>
          <button ref={okBtn} type="button" className={`${GHOST} self-start`} onClick={() => setRefused(null)} data-action="refused-ok">
            OK
          </button>
        </div>
      )}
      {!s.ended && (
        <form onSubmit={add} className="flex flex-col gap-1.5" data-add>
          <label htmlFor={fieldId} className="text-[13px] text-zinc-300 sm:text-meta">
            Add a name
          </label>
          <div className="flex gap-2">
            <input
              ref={field}
              id={fieldId}
              value={name}
              maxLength={40}
              disabled={full || busy}
              onChange={(e) => {
                setName(e.target.value);
                setAddErr(null);
              }}
              placeholder={full ? `The trip has ${SPLIT_MAX_PEOPLE} people, the most it takes` : 'First name'}
              aria-invalid={!!addErr}
              aria-describedby={addErr ? errId : undefined}
              autoComplete="off"
              className="min-h-[44px] min-w-0 flex-1 rounded-xl border border-hairline-strong bg-surface-main px-3 text-[15px] text-zinc-100 placeholder:text-zinc-500 kw-focus sm:min-h-[36px] sm:text-[13px]"
            />
            <button type="submit" disabled={full || busy} className={`${GHOST} disabled:opacity-60`} data-action="add-person">
              {busy ? <Loader2 size={14} className="motion-safe:animate-spin" aria-hidden="true" /> : <Plus size={14} aria-hidden="true" />}
              Add
            </button>
          </div>
          {addErr && (
            <p id={errId} role="alert" className="flex items-start gap-1.5 text-[13px] text-bad sm:text-meta" data-add-error>
              <AlertTriangle size={13} className="mt-0.5 shrink-0" aria-hidden="true" />
              {addErr}
            </p>
          )}
        </form>
      )}
    </div>
  );
};

// ---------------------------------------------------------------------------------------------------
// Confirms (C3) and actions

type ConfirmKind = 'lock' | 'end' | 'delete';
const CONFIRM: Record<ConfirmKind, { q: (n: string) => string; text: string; yes: string; no: string; danger: boolean }> = {
  lock: {
    q: (n) => `Lock ${n}?`,
    text: 'Nobody can add, change or delete costs, you included. The settle-up list stops moving, and people can still mark payments as paid. You can unlock it.',
    yes: 'Lock the trip',
    no: 'Cancel',
    danger: false,
  },
  end: {
    q: (n) => `End ${n}?`,
    text: 'The link closes now: nobody can add costs or mark payments paid. Names and costs are deleted 30 days after the end.',
    yes: 'End it',
    no: 'Keep going',
    danger: true,
  },
  delete: {
    q: () => 'Delete it all now?',
    text: "Names, costs and payments are deleted from this Mac now, not on the deletion date. This can't be undone.",
    yes: 'Delete it all',
    no: 'Keep until then',
    danger: true,
  },
};

const SplitConfirm: React.FC<{ name: string; kind: ConfirmKind; busy: boolean; onYes: () => void; onNo: () => void }> = ({ name, kind, busy, onYes, onNo }) => {
  const yes = useRef<HTMLButtonElement | null>(null);
  useEffect(() => yes.current?.focus(), []);
  const c = CONFIRM[kind];
  return (
    <div
      role="alertdialog"
      aria-label={c.q(name)}
      onKeyDown={(e) => e.key === 'Escape' && !busy && onNo()}
      className={`kw-fade-in flex flex-col gap-3 rounded-xl border p-3.5 ${c.danger ? 'border-rose-300/35 bg-rose-300/[0.06]' : 'border-sky-700 bg-sky-500/[0.06]'}`}
      data-confirm={kind}
    >
      <p className="text-[15px] leading-[22px] text-zinc-100 sm:text-body">
        <strong className="font-semibold">{c.q(name)}</strong> {c.text}
      </p>
      <div className="grid grid-cols-1 gap-2 sm:flex sm:flex-wrap">
        <button
          ref={yes}
          type="button"
          onClick={onYes}
          disabled={busy}
          className={c.danger ? `inline-flex items-center justify-center gap-1.5 rounded-xl bg-rose-600 px-3.5 font-semibold text-white hover:bg-rose-700 disabled:opacity-60 kw-focus ${BTN}` : `${PRIMARY} disabled:opacity-60`}
          data-action={`${kind}-yes`}
        >
          {busy && <Loader2 size={14} className="motion-safe:animate-spin" aria-hidden="true" />}
          {c.yes}
        </button>
        <button type="button" onClick={onNo} disabled={busy} className={GHOST}>
          {c.no}
        </button>
      </div>
    </div>
  );
};

type Act = ConfirmKind | 'unlock';
const DONE_TEXT: Record<Act, string> = {
  lock: 'Locked. Nobody can add or change costs now; the settle-up list is below.',
  unlock: 'Unlocked. People can add and change costs again.',
  end: 'Ended. The link is closed.',
  delete: 'Deleted. Nothing of it is left on this Mac.',
};

const SplitActions: React.FC<{
  block: PocketBlock;
  s: SplitInfo;
  people: boolean;
  costs: boolean;
  costsId: string;
  busy: boolean;
  onPeople: () => void;
  onCosts: () => void;
  onConfirm: (k: ConfirmKind) => void;
  onUnlock: () => void;
  onOpen: () => void;
}> = ({ block, s, people, costs, costsId, busy, onPeople, onCosts, onConfirm, onUnlock, onOpen }) => {
  const url = s.join?.anywhere_url ?? s.join?.wifi_url ?? null;
  const me = s.members.find((m) => m.id === s.me) ?? null;
  const [copied, setCopied] = useState<'yes' | 'failed' | null>(null);
  useEffect(() => {
    if (!copied) return;
    const t = setTimeout(() => setCopied(null), 2000);
    return () => clearTimeout(t);
  }, [copied]);
  const grid = 'grid grid-cols-2 gap-2 sm:flex sm:flex-wrap sm:items-center';
  const full = 'col-span-2 sm:col-span-1';
  const noLink = 'The link shows here once your box has one';
  const phase = splitPhase(s);
  const copy = async () => {
    if (!url) return;
    try {
      await navigator.clipboard.writeText(inviteText(block.name, url));
      setCopied('yes');
    } catch {
      setCopied('failed');
    }
  };
  const copyBtn = (primary: boolean) =>
    url ? (
      <button type="button" onClick={copy} className={primary ? `${PRIMARY} ${full}` : `kw-btn-ghost ${HALF}`} data-action="copy-invite">
        {copied === 'yes' ? <Check size={14} aria-hidden="true" /> : <Copy size={14} aria-hidden="true" />}
        <span aria-live="polite">{copied === 'yes' ? 'Invite copied' : copied === 'failed' ? "Couldn't copy" : 'Copy invite'}</span>
      </button>
    ) : (
      <button type="button" aria-disabled="true" title={noLink} aria-description={noLink} onClick={(e) => e.preventDefault()} className={`${primary ? `${PRIMARY} ${full}` : `kw-btn-ghost ${HALF}`} ${LATER_CLS}`}>
        <Copy size={14} aria-hidden="true" />
        Copy invite
      </button>
    );
  const pageLabel = !me ? 'Open the trip page' : phase === 'made' ? `Join as ${me.name}` : 'Open my page';
  const pageBtn = (primary: boolean) =>
    url ? (
      <button type="button" onClick={onOpen} disabled={busy} className={primary ? `${PRIMARY} ${full}` : `kw-btn-ghost ${HALF}`} data-action="my-page">
        <Smartphone size={14} aria-hidden="true" />
        {pageLabel}
      </button>
    ) : (
      <button type="button" aria-disabled="true" title={noLink} aria-description={noLink} onClick={(e) => e.preventDefault()} className={`${primary ? `${PRIMARY} ${full}` : `kw-btn-ghost ${HALF}`} ${LATER_CLS}`}>
        <Smartphone size={14} aria-hidden="true" />
        {pageLabel}
      </button>
    );
  const peopleBtn = (
    <button type="button" onClick={onPeople} aria-expanded={people} className={`kw-btn-ghost ${HALF}`} data-action="people">
      <Users size={14} aria-hidden="true" />
      People
    </button>
  );
  const endBtn = (label: string) => (
    <button type="button" onClick={() => onConfirm('end')} className={`${STOP} col-span-1 justify-self-stretch`} data-action="end">
      <Square size={14} aria-hidden="true" />
      {label}
    </button>
  );
  switch (phase) {
    case 'made':
    case 'on':
      return (
        <div className={grid}>
          {phase === 'made' ? copyBtn(true) : pageBtn(true)}
          {phase === 'made' ? pageBtn(false) : copyBtn(false)}
          {peopleBtn}
          <button type="button" onClick={() => onConfirm('lock')} className={`kw-btn-ghost ${HALF} col-span-1 sm:ml-auto`} data-action="lock">
            <Lock size={14} aria-hidden="true" />
            Lock trip
          </button>
          {endBtn('End')}
          {phase === 'on' && !url ? (
            <p className="col-span-2 flex items-start gap-2 text-meta text-zinc-400 sm:basis-full" data-no-link>
              <Wifi size={14} className={ICON} aria-hidden="true" />
              {noLink}.
            </p>
          ) : null}
        </div>
      );
    case 'locked':
      return (
        <div className={grid}>
          {pageBtn(true)}
          <button type="button" onClick={onUnlock} disabled={busy} className={`kw-btn-ghost ${HALF}`} data-action="unlock">
            {busy ? <Loader2 size={14} className="motion-safe:animate-spin" aria-hidden="true" /> : <LockOpen size={14} aria-hidden="true" />}
            Unlock
          </button>
          {peopleBtn}
          {endBtn('End now')}
        </div>
      );
    case 'settled':
    case 'open_end':
      return (
        <div className={grid}>
          <button type="button" onClick={onCosts} aria-expanded={costs} aria-controls={costsId} className={`kw-btn-ghost ${HALF}`} data-action="all-costs">
            <Receipt size={14} aria-hidden="true" />
            {costs ? 'Hide the costs' : 'See all costs'}
          </button>
          <button
            type="button"
            onClick={() => onConfirm('delete')}
            className={`inline-flex items-center justify-center gap-1.5 rounded-xl px-3 font-medium text-zinc-300 hover:bg-white/[0.04] hover:text-zinc-100 kw-focus ${BTN} col-span-1 sm:ml-auto`}
            data-action="delete"
          >
            <Trash2 size={14} aria-hidden="true" />
            Delete it all now
          </button>
        </div>
      );
  }
};

// ---------------------------------------------------------------------------------------------------
// The rows

const SplitRows: React.FC<{ s: SplitInfo; dates: SplitDates }> = ({ s, dates }) => {
  const sum = s.summary;
  const phase = splitPhase(s);
  const joined = s.members.filter((m) => m.joined || m.host);
  // Everyone who joined, host seat included, so the faces match the joined count.
  const stack = s.members.filter((m) => m.joined && (m.host || (m.avatar && m.avatar !== 'brand')));
  if (phase === 'settled' || phase === 'open_end') {
    const all = sum.payments + sum.to_settle;
    return (
      <ul className="flex flex-col gap-2.5" data-rows>
        {phase === 'settled' ? (
          <li className={`${ROWTEXT} flex-wrap`}>
            <CheckCircle2 size={15} className={`${ICON} text-ok`} aria-hidden="true" />
            <span className="min-w-0 flex-1">
              Everyone is square: {sum.payments === 0 ? 'nobody owed anyone' : `all ${plural(sum.payments, 'payment')} marked paid`} · {totals(s)}
            </span>
            <span className="shrink-0">
              <AllSettled n={sum.payments} />
            </span>
          </li>
        ) : (
          <>
            <Row icon={<Square size={15} aria-hidden="true" />}>
              {totals(s)}
              {all > 0 ? ` · ${num(sum.payments)} of ${plural(all, 'payment')} marked paid` : ''}
            </Row>
            {s.settle.length > 0 && (
              <Row icon={<Scale size={15} aria-hidden="true" />}>
                <span className="tabular-nums">
                  Not marked paid:{' '}
                  {s.settle.map((l, i) => (
                    <React.Fragment key={`${l.from}-${l.to}`}>
                      {i > 0 ? ' · ' : ''}
                      <Line s={s} l={l} />
                    </React.Fragment>
                  ))}
                </span>
              </Row>
            )}
          </>
        )}
        <Row icon={<Lock size={15} aria-hidden="true" />} muted>
          {deletesLine(dates)}
        </Row>
      </ul>
    );
  }
  const moneyRow = (
    <Row icon={<HandCoins size={15} aria-hidden="true" />} muted>
      {SPLIT_MONEY_LINE}
    </Row>
  );
  if (phase === 'locked')
    return (
      <>
        <ul className="flex flex-col gap-2.5" data-rows>
          <Row icon={<Lock size={15} aria-hidden="true" />}>
            {atText(s.locked_at) ? `Locked ${atText(s.locked_at)}` : 'Locked'} · <strong className="font-semibold text-zinc-50">{totals(s)}</strong>. No new costs.
          </Row>
          {moneyRow}
        </ul>
        <SettleList s={s} />
      </>
    );
  const last = sum.last ? `last: ${sum.last.what}, added by ${sum.last.by}${shortAt(sum.last.at) ? `, ${shortAt(sum.last.at)}` : ''}` : null;
  return (
    <ul className="flex flex-col gap-2.5" data-rows>
      <Row icon={<Users size={15} aria-hidden="true" />} aside={stack.length > 0 ? <CreatureStack ms={stack} /> : undefined}>
        <strong className="font-semibold text-zinc-50">{num(sum.joined)} of {num(sum.people)}</strong> joined
        {joined.length < s.members.length ? ` · ${s.members.map((m) => m.name).join(', ')}` : ''}
      </Row>
      {phase === 'made' ? (
        <Row icon={<Receipt size={15} aria-hidden="true" />}>No costs yet. Anyone on the list can add one, even before everyone has joined.</Row>
      ) : (
        <>
          <Row icon={<Receipt size={15} aria-hidden="true" />}>
            <span className="tabular-nums">
              <strong className="font-semibold text-zinc-50">
                {plural(sum.costs, 'cost')} · {money(sum.total_cents, s.currency)}
              </strong>{' '}
              in all{last ? ` · ${last}` : ''}
            </span>
          </Row>
          <Row icon={<Scale size={15} aria-hidden="true" />}>
            {sum.to_settle === 0 ? 'Everyone is square right now.' : <>To settle up now: <strong className="font-semibold text-zinc-50">{plural(sum.to_settle, 'payment')}</strong>.</>}{' '}
            {sum.to_settle === 0 ? null : <MyNet s={s} />}
          </Row>
        </>
      )}
      {moneyRow}
    </ul>
  );
};

// ---------------------------------------------------------------------------------------------------
// The card

// quiet: only screen readers hear it, because the card itself already says so (End).
type Done = { kind: 'ok' | 'error'; text: string; closes: boolean; quiet?: boolean } | null;

export const SPLIT_POLL_MS = 30_000;
export const SPLIT_GONE_TEXT = 'This trip is gone: it was deleted or its keep time ended. Nothing of it is left on this Mac.';

export const SplitCard: React.FC<{ block: PocketBlock }> = ({ block }) => {
  const [s, setS] = useState<SplitInfo>(block.split!);
  const sRef = useRef(s);
  sRef.current = s;
  const [dates, setDates] = useState<SplitDates>({ ended_at: null, expires_at: null });
  const [gone, setGone] = useState(false);
  const [people, setPeople] = useState(false);
  const [costs, setCosts] = useState(false);
  const [confirm, setConfirm] = useState<ConfirmKind | null>(null);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<Done>(null);
  const opener = useRef<HTMLDivElement | null>(null);
  const focusAfter = useFocusAfterRender();
  const costsId = useId();
  const code = block.code;

  const apply = useCallback((r: unknown) => {
    const next = splitFromRead(r, sRef.current);
    if (!next) return false;
    sRef.current = next.s;
    setS(next.s);
    setDates((d) => ({ ended_at: next.dates.ended_at ?? d.ended_at, expires_at: next.dates.expires_at ?? d.expires_at }));
    return true;
  }, []);

  const actSeq = useRef(0);
  const reading = useRef(false);
  const goneRef = useRef(false);
  const refresh = useCallback(async () => {
    if (reading.current || goneRef.current) return;
    reading.current = true;
    const seq = actSeq.current;
    try {
      const r = await pocketApi.read(code);
      if (seq === actSeq.current) apply(r);
    } catch (e) {
      if (e instanceof PocketApiError && e.status === 404 && e.code === 'not_found') {
        goneRef.current = true;
        setGone(true);
      }
    } finally {
      reading.current = false;
    }
  }, [code, apply]);

  useEffect(() => {
    const visible = () => typeof document === 'undefined' || document.visibilityState === 'visible';
    if (visible()) void refresh();
    const t = window.setInterval(() => visible() && void refresh(), SPLIT_POLL_MS);
    const onShow = () => visible() && void refresh();
    document.addEventListener('visibilitychange', onShow);
    return () => {
      window.clearInterval(t);
      document.removeEventListener('visibilitychange', onShow);
    };
  }, [refresh]);

  const onBusy = useCallback((start: boolean) => {
    actSeq.current += 1;
    if (!start) setDone(null);
  }, []);

  const act = async (kind: Act) => {
    actSeq.current += 1;
    setBusy(true);
    let shown = false;
    try {
      if (kind === 'lock' || kind === 'unlock') shown = apply(await pocketApi.hostAction(code, kind));
      else if (kind === 'delete') {
        await pocketApi.remove(code);
        goneRef.current = true;
        shown = true;
      } else await pocketApi.end(code);
      setDone({ kind: 'ok', text: DONE_TEXT[kind], closes: kind === 'delete', quiet: kind === 'end' });
      setConfirm(null);
      if (kind === 'end') setPeople(false);
    } catch (e) {
      setDone({ kind: 'error', text: `Couldn't do that: ${e instanceof PocketApiError ? e.message : 'something went wrong.'} Try again.`, closes: false });
    } finally {
      actSeq.current += 1;
      setBusy(false);
      if (!shown) void refresh();
    }
  };

  // Open my page: the host's one-time sign-in link. The tab opens before the wait so a pop-up blocker lets it.
  const openPage = async () => {
    const tab = window.open('', '_blank');
    if (tab) tab.opener = null;
    try {
      const base = s.join?.anywhere_url ?? s.join?.wifi_url;
      if (!base) throw new PocketApiError("Your box hasn't said its address yet. Try again in a moment.", 0, 'no_address');
      const minted = await pocketApi.mintLink(code, 'host');
      const page = linkUrl(base, 'host', minted.token);
      if (tab) tab.location.href = page;
      else setDone({ kind: 'error', text: 'Your browser blocked the new tab. Allow pop-ups for this page, then try again.', closes: false });
    } catch (e) {
      tab?.close();
      setDone({ kind: 'error', text: `Couldn't open your page: ${e instanceof PocketApiError ? e.message : 'something went wrong.'}`, closes: false });
    }
  };

  const close = () => {
    const k = confirm;
    setConfirm(null);
    focusAfter(() => opener.current?.querySelector<HTMLButtonElement>(`[data-action="${k}"]`));
  };
  const closed = gone || (done?.kind === 'ok' && done.closes);
  const shown: SplitInfo = gone ? { ...s, ended: true } : s;
  const phase = splitPhase(shown);
  const live = !shown.ended && !closed;
  const showsPeople = people && live;
  const join = !live || showsPeople || confirm ? null : phase === 'made' ? <SplitJoinBox block={block} join={s.join} /> : phase === 'on' ? <SplitCompactJoin block={block} join={s.join} /> : null;
  return (
    <section
      className="pocket-card relative flex max-w-[680px] flex-col gap-4 overflow-hidden rounded-2xl border border-sky-800 bg-surface-raised p-4 shadow-card sm:p-[18px]"
      data-pocket={shown.ended ? 'ended' : block.state}
      data-split={phase}
      data-gone={gone || undefined}
      aria-label={`${block.name}, pocket app`}
    >
      <div className="pointer-events-none absolute inset-x-0 top-0 h-28 bg-gradient-to-b from-sky-500/[0.07] to-transparent" aria-hidden="true" />
      <header className="relative flex items-start gap-3">
        <span className="flex h-11 w-11 shrink-0 items-center justify-center rounded-xl border border-sky-700 bg-sky-950 text-sky-200" aria-hidden="true">
          <ReceiptGlyph />
        </span>
        <div className="min-w-0 flex-1">
          <div className="text-2xs font-semibold text-sky-300">Pocket app · Split costs</div>
          <h3 className="text-[20px] font-bold leading-[26px] text-zinc-50 sm:text-[19px]">{block.name}</h3>
          <p className="text-[15px] text-zinc-300 sm:text-[13px]">{block.when ?? splitWhen(shown)}</p>
          <span className="mt-1.5 block sm:hidden">
            <SplitChip s={shown} dates={dates} />
          </span>
        </div>
        <span className="hidden shrink-0 sm:block">
          <SplitChip s={shown} dates={dates} />
        </span>
      </header>
      <div className="relative flex flex-col gap-4">
        {!gone && <SplitRows s={shown} dates={dates} />}
        {join}
        {showsPeople && <PeoplePanel block={block} s={s} onRead={apply} onBusy={onBusy} />}
        {costs && shown.ended && !closed && <CostList s={shown} id={costsId} />}
        {gone ? (
          <p role="status" className="flex items-start gap-2 text-[15px] text-zinc-300 sm:text-[13px]" data-done="gone">
            <Info size={15} className={ICON} aria-hidden="true" />
            {SPLIT_GONE_TEXT}
          </p>
        ) : null}
        {done && !gone ? (
          <p role="status" className={done.quiet ? 'sr-only' : `flex items-start gap-2 text-[15px] sm:text-[13px] ${done.kind === 'ok' ? 'text-ok' : 'text-bad'}`} data-done={done.kind}>
            {done.kind === 'ok' ? <Check size={15} className={ICON} aria-hidden="true" /> : <AlertTriangle size={15} className={ICON} aria-hidden="true" />}
            {done.text}
          </p>
        ) : null}
        {confirm ? (
          <SplitConfirm name={block.name} kind={confirm} busy={busy} onYes={() => act(confirm)} onNo={close} />
        ) : closed ? null : (
          <div ref={opener}>
            <SplitActions
              block={block}
              s={shown}
              people={showsPeople}
              costs={costs}
              costsId={costsId}
              busy={busy}
              onPeople={() => setPeople(!people)}
              onCosts={() => setCosts(!costs)}
              onConfirm={setConfirm}
              onUnlock={() => void act('unlock')}
              onOpen={() => void openPage()}
            />
          </div>
        )}
      </div>
      <footer className="relative -mx-4 -mb-4 flex items-start gap-2 border-t border-hairline px-4 py-3 text-meta text-zinc-400 sm:-mx-[18px] sm:-mb-[18px] sm:px-[18px]" data-budget>
        <Zap size={13} className="mt-0.5 shrink-0" aria-hidden="true" />
        <span>{splitBudgetLine(block)}</span>
      </footer>
    </section>
  );
};

