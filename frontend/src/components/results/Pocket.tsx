// Pocket apps (pa4): the Pocket card in chat in its 7 states, and the results card (pa0a/design.md §1,
// §6, "Rules this design keeps", "Data the app doesn't have yet"). A `pocket` block is always a slot
// block, drawn after the Quizmaster's reply. The QR code never shows until a dry run passed (ready and
// live only). Holo is earned: "Checked" on ready, "Winners" on ended and results; everything else is a
// plain chip. Open the remote and Big screen (pa4b) mint a fresh single-use link per press and show it as a
// private QR plus Open here; the token only ever goes in the URL fragment. Buttons whose route isn't built yet
// (editing, pausing from the card, keeping results) render disabled with a short reason.

import React, { useEffect, useId, useRef, useState } from 'react';
import {
  AlertTriangle,
  ArrowLeftRight,
  CalendarClock,
  Check,
  CheckCircle2,
  Globe,
  Hourglass,
  Info,
  ListChecks,
  Loader2,
  Lock,
  Monitor,
  Pause,
  Pencil,
  Play,
  Repeat,
  Archive,
  Smartphone,
  Square,
  Trash2,
  Trophy,
  Users,
  Wifi,
  X,
  Zap,
} from 'lucide-react';
import type { PocketBlock, PocketJoinInfo, PocketJoinMode, PocketMiss, PocketResults, PocketRound, PocketState, PocketTeam, PocketTunnelState } from '../../smartResults';
import { MAX_TEXT, inRange, isHttpUrl, isIndex, isNum, isObj, isText, optText, parseCommon } from '../../smartResults';
import { Sticker } from '../Sticker';
import { QrImage } from '../DeviceSignIn';
import { BTN, Bar, Callout, GHOST, HALF, ICON, LATER_CLS, LaterButton, LinkField, NoLinkYet, ONLY_THIS_COMPUTER_LINE, PRIMARY, Qr, Row, STOP, THIS_COMPUTER_ONLY, WARN_FILL } from './pocketParts';
import { TEAM_PALETTES, isPalette, paletteCreature, renderCreature } from '../ModernAvatar';
import { linkUrl, pocketApi, PocketApiError, validPocketCode } from '../../pocketApi';
import { useMedia } from '../../useMedia';
import { useFocusAfterRender } from '../../focusAfterRender';
import type { DraftCard, PocketLinkRole, PocketRead } from '../../pocketApi';
import { EditPanel } from './PocketEdit';
import { SantaCard, findMatchLike, validSanta } from './PocketSanta';
import { WallCard, validWall } from './PocketWall';
import { GatherCard, findBallotPair, validGather } from './PocketGather';
import { DeskCard, validDesk } from './PocketDesk';
import { QueueCard, validQueue } from './PocketQueue';
import { SplitCard, validSplit } from './PocketSplit';
import type { RendererProps } from './registry';

// ---------------------------------------------------------------------------------------------------
// Validator

export const POCKET_STATES: PocketState[] = ['writing', 'checking', 'dry_run_stopped', 'ready', 'live', 'ended'];
const MAX_COUNT = 100_000;
const isCount = (v: unknown): v is number => isIndex(v) && v <= MAX_COUNT;

/** Absent or null is null; anything else must pass `ok`, or the whole block is off (undefined). */
function opt<T>(v: unknown, ok: (v: unknown) => T | undefined): T | null | undefined {
  return v === undefined || v === null ? null : ok(v);
}

const validProgress = (v: unknown) => (isObj(v) && isCount(v.done) && isCount(v.total) && v.total > 0 && v.done <= v.total ? { done: v.done, total: v.total } : undefined);

function validRound(v: unknown): PocketRound | undefined {
  if (!isObj(v) || !isText(v.label, 40) || !isCount(v.written) || !isCount(v.total) || v.written > v.total) return undefined;
  const topic = optText(v.topic, 80);
  if (topic === undefined) return undefined;
  return { label: v.label, topic, written: v.written, total: v.total };
}

function validChecks(v: unknown) {
  if (!isObj(v) || !isCount(v.matched) || !isCount(v.total) || v.matched > v.total) return undefined;
  const swapped = v.swapped ?? [];
  if (!inRange(swapped, 0, 20) || !swapped.every((s) => isText(s, 12))) return undefined;
  return { matched: v.matched, total: v.total, swapped: swapped as string[] };
}

function validDryRun(v: unknown) {
  if (!isObj(v) || !isCount(v.players) || typeof v.passed !== 'boolean') return undefined;
  const stopped_at = optText(v.stopped_at, 80);
  const what_happened = optText(v.what_happened, 400);
  const what_im_doing = optText(v.what_im_doing, 400);
  if (stopped_at === undefined || what_happened === undefined || what_im_doing === undefined) return undefined;
  return { players: v.players, passed: v.passed, stopped_at, what_happened, what_im_doing };
}

const validScore = (v: unknown) => (isObj(v) && isText(v.name, 40) && isNum(v.points) && Math.abs(v.points) <= 10_000_000 ? { name: v.name, points: v.points } : undefined);

function validLive(v: unknown) {
  if (!isObj(v) || !isCount(v.players) || !isCount(v.teams)) return undefined;
  const leader = opt(v.leader, validScore);
  const now = optText(v.now, 120);
  const palettes = v.palettes ?? [];
  if (leader === undefined || now === undefined || !inRange(palettes, 0, 12) || !palettes.every((p) => typeof p === 'string' && isPalette(p))) return undefined;
  return { players: v.players, teams: v.teams, leader, now, palettes: palettes as string[] };
}

function validJoin(v: unknown) {
  if (!isObj(v) || (v.mode !== 'wifi' && v.mode !== 'anywhere')) return undefined;
  const url = (u: unknown) => (u === undefined || u === null ? null : isHttpUrl(u) ? u : undefined);
  const wifi_url = url(v.wifi_url);
  const anywhere_url = url(v.anywhere_url);
  if (wifi_url === undefined || anywhere_url === undefined) return undefined;
  // pa11: `quick_tunnel: false` means the box won't offer a quick link for this pocket (a class quiz over 60).
  if (v.quick_tunnel !== undefined && v.quick_tunnel !== null && typeof v.quick_tunnel !== 'boolean') return undefined;
  return { mode: v.mode as PocketJoinMode, wifi_url, anywhere_url, ...(v.quick_tunnel === false ? { quick_tunnel: false } : {}) };
}

function validEnded(v: unknown) {
  if (!isObj(v) || !isText(v.at, 40)) return undefined;
  const winner = opt(v.winner, validScore);
  const stats = optText(v.stats, 200);
  const deletes_on = optText(v.deletes_on, 40);
  if (winner === undefined || stats === undefined || deletes_on === undefined) return undefined;
  return { at: v.at, winner, stats, deletes_on };
}

const validBudget = (v: unknown) => (isObj(v) && isCount(v.calls) && isNum(v.usd) && v.usd >= 0 && v.usd < 10_000 ? { calls: v.calls, usd: v.usd } : undefined);

function validTeam(v: unknown): PocketTeam | undefined {
  if (!isObj(v) || !isText(v.name, 40) || !isCount(v.players) || !isNum(v.points) || Math.abs(v.points) > 10_000_000) return undefined;
  const palette = v.palette === undefined || v.palette === null ? null : typeof v.palette === 'string' && isPalette(v.palette) ? v.palette : undefined;
  const members = v.members ?? [];
  if (palette === undefined || !inRange(members, 0, 12) || !members.every((m) => isText(m, 24))) return undefined;
  return { name: v.name, players: v.players, points: v.points, palette, members: members as string[] };
}

function validMiss(v: unknown): PocketMiss | undefined {
  if (!isObj(v) || !isText(v.label, 12) || !isText(v.question, 200) || !isNum(v.pct_right) || v.pct_right < 0 || v.pct_right > 100) return undefined;
  const answer = optText(v.answer, 80);
  if (answer === undefined) return undefined;
  return { label: v.label, question: v.question, answer, pct_right: v.pct_right };
}

function validResults(v: unknown): PocketResults | undefined {
  if (!isObj(v) || !inRange(v.teams, 1, 12) || !inRange(v.missed ?? [], 0, 3)) return undefined;
  const teams = v.teams.map(validTeam);
  const missed = ((v.missed ?? []) as unknown[]).map(validMiss);
  if (teams.some((t) => !t) || missed.some((m) => !m)) return undefined;
  const n = (x: unknown) => (x === undefined || x === null ? null : isCount(x) ? x : undefined);
  const margin = n(v.margin);
  const near = n(v.near_misses);
  const accepted = n(v.near_misses_accepted);
  if (margin === undefined || near === undefined || accepted === undefined) return undefined;
  if (near !== null && accepted !== null && accepted > near) return undefined;
  return { teams: teams as PocketTeam[], margin, missed: missed as PocketMiss[], near_misses: near, near_misses_accepted: accepted };
}

/**
 * A Pocket card (pa4, impl.md "PocketBlock"). Slot only. Unknown or missing optional fields fall back
 * as design.md says; a wrong type anywhere, or a contradiction (ready without a passed dry run, results
 * before the end), rejects the block, and the reply shows as markdown.
 */
export function validPocket(raw: unknown): PocketBlock | null {
  const b = parseCommon(raw, 'pocket');
  if (!b || b.source.kind !== 'slot') return null;
  if (typeof b.code !== 'string' || !/^[A-Za-z0-9_-]{3,32}$/.test(b.code)) return null;
  if (typeof b.kit !== 'string' || !/^[a-z][a-z0-9_]{0,23}$/.test(b.kit) || !isText(b.name, 80)) return null;
  if (!POCKET_STATES.includes(b.state as PocketState)) return null;
  const state = b.state as PocketState;
  if (b.paused !== undefined && b.paused !== null && typeof b.paused !== 'boolean') return null;
  const when = optText(b.when, 160);
  const progress = opt(b.progress, validProgress);
  const rounds = b.rounds ?? [];
  if (!inRange(rounds, 0, 8)) return null;
  const roundList = rounds.map(validRound);
  const checks = opt(b.checks, validChecks);
  const dry_run = opt(b.dry_run, validDryRun);
  const eta = optText(b.eta, 120);
  const opens_line = optText(b.opens_line, 200);
  const notice = optText(b.notice, 300);
  const live = opt(b.live, validLive);
  const join = opt(b.join, validJoin);
  const ended = opt(b.ended, validEnded);
  const budget = opt(b.budget, validBudget);
  const results = opt(b.results, validResults);
  // A bad draft id or yours count only drops that field (no Edit), never the whole card.
  const draft = typeof b.draft === 'string' && /^[A-Za-z0-9_-]{1,64}$/.test(b.draft) ? b.draft : null;
  const yours = isCount(b.yours) ? b.yours : null;
  if ([when, progress, checks, dry_run, eta, opens_line, notice, live, join, ended, budget, results].includes(undefined) || roundList.some((r) => !r)) return null;
  // A ready or live pocket passed its dry run; a stopped one didn't. Results only exist at the end.
  if (state === 'ready' && dry_run?.passed !== true) return null;
  if (state === 'dry_run_stopped' && dry_run?.passed === true) return null;
  if (results && state !== 'ended') return null;
  // Secret Santa (pa10a): the kit carries `santa`, nothing else does; it's live until its phase ends, and no
  // part of the block may carry a match or a question's words.
  const santa = b.santa === undefined || b.santa === null ? null : validSanta(b.santa);
  if (santa === undefined || (b.kit === 'santa') !== !!santa || (santa && findMatchLike(raw))) return null;
  if (santa && state !== (santa.phase === 'ended' ? 'ended' : 'live')) return null;
  if (santa && results) return null;
  // Santa joins live in `santa.join` (no quick tunnel); a quiz-style top-level join never rides along.
  if (santa && b.join !== undefined && b.join !== null) return null;
  // Photo wall (pa14): the kit carries `wall`, nothing else does; it's live while open and ended once closed. Photo
  // lists, guest ids and file sizes never ride in the block (validWall), and a wall has no quiz parts.
  const wall = b.wall === undefined || b.wall === null ? null : validWall(b.wall);
  if (wall === undefined || (b.kit === 'wall') !== !!wall) return null;
  if (wall && state !== (wall.state === 'open' ? 'live' : 'ended')) return null;
  if (wall && (results || santa || live || rounds.length > 0)) return null;
  // Gather (pa10b): the same rules for Sign-up, RSVP and Vote, plus no person may ever carry a ballot.
  // validGather scans `gather` for ballots itself; the rest of the block is scanned without it (the block's own
  // `name` would make every key below it person-shaped, and `gather.ballot` is the vote's options, not a vote).
  const gather = b.gather === undefined || b.gather === null ? null : validGather(b.gather, b.name as string);
  const { gather: _g, ...rest } = isObj(raw) ? (raw as Record<string, unknown>) : {};
  if (gather === undefined || (b.kit === 'gather') !== !!gather || (gather && findBallotPair(rest))) return null;
  if (gather && (santa || results)) return null;
  if (gather && state !== (gather.phase === 'closed' ? 'ended' : 'live')) return null;
  if (gather && b.join !== undefined && b.join !== null) return null;
  // Front desk (pa13): `desk` carries its own join (no quick tunnel); set-up is "writing", then "live", then "ended".
  const desk = b.desk === undefined || b.desk === null ? null : validDesk(b.desk, b.name as string);
  if (desk === undefined || (b.kit === 'desk') !== !!desk) return null;
  if (desk && (santa || gather || results)) return null;
  if (desk && !['writing', 'live', 'ended'].includes(state)) return null;
  if (desk && b.join !== undefined && b.join !== null) return null;
  // Queue ticket (pa11b): `queue` is Vega's host view plus its own join; set-up is "writing", then "live", then "ended".
  const queue = b.queue === undefined || b.queue === null ? null : validQueue(b.queue, b.name as string, state as string);
  if (queue === undefined || (b.kit === 'queue') !== !!queue) return null;
  if (queue && (santa || gather || desk || results)) return null;
  if (queue && !['writing', 'live', 'ended'].includes(state as string)) return null;
  if (queue && b.join !== undefined && b.join !== null) return null;
  // Split costs (trip-split-kit): `split` is the kit's host view plus `summary` and, while live, its own join. Live
  // until the trip ends; no other kit's part, no results and no top-level join (validate.rs check_split).
  const split = b.split === undefined || b.split === null ? null : validSplit(b.split);
  if (split === undefined || (b.kit === 'split') !== !!split) return null;
  if (split && (santa || gather || desk || queue || wall || results || live || rounds.length > 0)) return null;
  if (split && state !== (split.ended ? 'ended' : 'live')) return null;
  if (split && b.join !== undefined && b.join !== null) return null;
  return {
    id: b.id,
    type: 'pocket',
    title: b.title,
    source: b.source,
    provenance: b.provenance,
    code: b.code,
    kit: b.kit,
    name: b.name,
    when: when ?? null,
    state,
    paused: state === 'live' && b.paused === true,
    progress: progress ?? null,
    rounds: roundList as PocketRound[],
    checks: checks ?? null,
    dry_run: dry_run ?? null,
    eta: eta ?? null,
    opens_line: opens_line ?? null,
    live: live ?? null,
    join: join ?? null,
    ended: ended ?? null,
    budget: budget ?? null,
    results: results ?? null,
    draft: draft ?? null,
    yours: yours ?? null,
    santa,
    gather,
    desk,
    ...(queue ? { queue } : {}),
    ...(split ? { split } : {}),
    ...(wall ? { wall } : {}),
    ...(notice ? { notice } : {}),
  };
}

/** The QR code (and the join box) only once a dry run passed: ready and live. */
export const showsQr = (b: Pick<PocketBlock, 'state' | 'dry_run'>): boolean =>
  b.state === 'ready' ? b.dry_run?.passed === true : b.state === 'live';

/** The "Checked" holo: every answer has a source and the dry run passed. */
export const earnedChecked = (b: PocketBlock): boolean =>
  b.state === 'ready' && b.dry_run?.passed === true && !!b.checks && b.checks.total > 0 && b.checks.matched === b.checks.total && !(b.yours && b.yours > 0);

const CARD_STATE: Record<string, PocketBlock['state']> = { writing: 'writing', checking: 'checking', dry_run_stopped: 'dry_run_stopped', ready: 'ready', open: 'live', closed: 'ended' };

/** pa4c: the editor's reply `card` (pa3 Card) laid over the chat block, the way a new block would arrive. */
export function withCard(b: PocketBlock, c: DraftCard): PocketBlock {
  const state = CARD_STATE[c.state] ?? b.state;
  const ok = state === 'ready' ? true : state === 'dry_run_stopped' ? false : c.dry_run?.ok ?? b.dry_run?.passed ?? false;
  const why = c.problems[0] ?? c.dry_run?.problems?.[0] ?? c.dry_run?.summary ?? null;
  return {
    ...b,
    state,
    checks: { matched: c.checked, total: c.total, swapped: c.failed.map((f) => `Q${f.q + 1}`) },
    dry_run:
      state === 'ready' || state === 'dry_run_stopped'
        ? {
            players: b.dry_run?.players ?? 30,
            passed: ok,
            stopped_at: ok ? null : b.dry_run?.stopped_at ?? null,
            what_happened: ok ? null : why,
            what_im_doing: ok ? null : 'Nothing yet: fix the question in Edit questions, or ask Quizmaster in chat.',
          }
        : b.dry_run,
    yours: c.yours,
  };
}

// ---------------------------------------------------------------------------------------------------
// Words

const NUM = new Intl.NumberFormat('en');
const num = (n: number) => NUM.format(n);
const usd = (n: number) => `$${n < 0.01 && n > 0 ? '0.01' : n.toFixed(2)}`;
const KIT_LABEL: Record<string, string> = { quiz: 'Quiz', santa: 'Secret Santa', wall: 'Photo wall', gather: 'Sign-up', desk: 'Guest Guide', queue: 'Queue ticket', split: 'Split costs' };
export const kitLabel = (kit: string, mode?: string) => (kit === 'desk' && mode === 'booking' ? 'Booking Desk' : null) ?? KIT_LABEL[kit] ?? kit.charAt(0).toUpperCase() + kit.slice(1).replace(/_/g, ' ');

export function budgetLine(b: PocketBlock): string {
  const tail = b.kit === 'quiz' ? ' Live play uses none unless a near miss needs judging.' : '';
  if (!b.budget) return `Bot calls so far aren't counted yet.${tail}`;
  const { calls, usd: spent } = b.budget;
  return `About ${num(calls)} bot ${calls === 1 ? 'call' : 'calls'} so far, about ${usd(spent)} on your account.${tail}`;
}

/** Hover reasons for buttons whose route comes later (impl.md "Disabled until pa4b"). */
export const LATER = {
  noDraft: 'Ask Quizmaster in chat to change a question',
  keep: 'Comes with a later update',
  editRound1: 'Edit opens when round 1 is written',
} as const;

// ---------------------------------------------------------------------------------------------------
// Small parts

/** The kit's pixel "?" (quiz) or trophy (results), in the 44 px tile. currentColor only. */
const PixelGlyph: React.FC<{ kind: 'quiz' | 'trophy' }> = ({ kind }) => {
  // The kit glyph from pa0a card-1440.html `.kittile` (9×10 grid, 2-px strokes).
  const q: Array<[number, number, number, number]> = [[2, 0, 5, 1], [1, 1, 2, 1], [6, 1, 2, 1], [0, 2, 2, 1], [7, 2, 2, 1], [7, 3, 2, 1], [6, 4, 2, 1], [4, 5, 3, 1], [4, 6, 2, 1], [4, 8, 2, 1], [4, 9, 2, 1]];
  const t: Array<[number, number, number, number]> = [[2, 1, 6, 1], [1, 2, 1, 2], [8, 2, 1, 2], [2, 2, 6, 3], [3, 5, 4, 1], [4, 6, 2, 1], [3, 7, 4, 1], [2, 8, 6, 1]];
  return (
    <svg viewBox={kind === 'quiz' ? '0 0 9 10' : '0 0 10 10'} width={kind === 'quiz' ? 20 : 22} height="22" aria-hidden="true" data-glyph={kind} style={{ shapeRendering: 'crispEdges' }}>
      {(kind === 'quiz' ? q : t).map(([x, y, w, h]) => (
        <rect key={`${x}-${y}-${w}`} x={x} y={y} width={w} height={h} fill="currentColor" />
      ))}
    </svg>
  );
};

const Tile: React.FC<{ kind: 'quiz' | 'trophy' }> = ({ kind }) => (
  <span className="flex h-11 w-11 shrink-0 items-center justify-center rounded-xl border border-sky-700 bg-sky-950 text-sky-200" aria-hidden="true">
    <PixelGlyph kind={kind} />
  </span>
);

/** A team's creature: a plain guest creature in the team's palette. */
export const TeamCreature: React.FC<{ palette: string; size?: number }> = ({ palette, size = 20 }) => (
  <svg viewBox="5 2.5 16 17" width={size} height={size} aria-hidden="true" style={{ imageRendering: 'pixelated', shapeRendering: 'crispEdges' }}>
    {renderCreature(paletteCreature(palette)).filter((r) => (r as React.ReactElement).key !== 'shadow')}
  </svg>
);
const teamPalette = (t: PocketTeam, i: number) => t.palette ?? TEAM_PALETTES[i % TEAM_PALETTES.length];

/** "Fri 7:30 PM" in the person's own time zone (the same day/time shape as the Gather card). */
/** "Fri 7:30 PM" within six days; further out the date too, "Fri, Dec 4, 7:30 PM", so it can't name the wrong Friday (same rule as failover.ts clockTime). */
export const opensLabel = (at: number, now = Date.now()) =>
  at - now < 6 * 86_400_000
    ? new Date(at).toLocaleString('en-US', { weekday: 'short', hour: 'numeric', minute: '2-digit' }).replace(',', '')
    : new Date(at).toLocaleString('en-US', { weekday: 'short', month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });

/** `opens`: the doors' time while they're still shut (Mira's ux-pass-0952 minor b): a calm chip, not Live. */
const StateChip: React.FC<{ block: PocketBlock; opens?: number | null }> = ({ block, opens = null }) => {
  const spin = <Loader2 size={12} className="motion-safe:animate-spin" aria-hidden="true" />;
  switch (block.state) {
    case 'writing':
      return <span className="kw-chip kw-chip-info">{spin}Writing</span>;
    case 'checking':
      return <span className="kw-chip kw-chip-info">{spin}Checking</span>;
    case 'dry_run_stopped':
      return (
        <span className="kw-chip kw-chip-warn">
          <AlertTriangle size={12} aria-hidden="true" />
          Dry run stopped
        </span>
      );
    case 'ready':
      return (
        <span className="kw-chip kw-chip-ok">
          <Check size={12} aria-hidden="true" />
          Ready
        </span>
      );
    case 'live':
      if (opens !== null)
        return (
          <span className="kw-chip" data-chip="opens">
            <CalendarClock size={12} aria-hidden="true" />
            Opens {opensLabel(opens)}
          </span>
        );
      return (
        <span className="flex flex-wrap justify-start gap-1.5 sm:justify-end">
          {block.paused && (
            <span className="kw-chip">
              <Pause size={12} aria-hidden="true" />
              Paused
            </span>
          )}
          {/* pa0a pocket.css `.chip.live`: the state the host glances for. White on sky-600 is 5.1:1. */}
          <span className="kw-chip border-sky-400 bg-sky-600 font-semibold text-white" data-chip="live">
            <span className={`kw-status-dot bg-white ${block.paused ? '' : 'kw-pulse'}`} aria-hidden="true" />
            Live
          </span>
        </span>
      );
    case 'ended':
      return <span className="kw-chip">{block.ended?.at ? `Ended ${block.ended.at}` : 'Ended'}</span>;
  }
};


export { WARN_FILL };

// ---------------------------------------------------------------------------------------------------
// Join box

const JOIN_TEXT: Record<PocketJoinMode, { label: string; body: string; limit: string }> = {
  wifi: {
    label: 'Same Wi-Fi',
    body: "Friends on your Wi-Fi scan the code and play in their phone's browser. No app, no account.",
    limit: "Phones on mobile data can't reach your Wi-Fi. At a pub, pick From anywhere.",
  },
  anywhere: {
    label: 'From anywhere',
    body: "Anyone with the code joins in their phone's browser, on Wi-Fi or mobile data. No app, no account.",
    limit: 'Uses a free Cloudflare quick link: a new address each time and no uptime promise. Fine for a quiz night of up to 60 players.',
  },
};
/** pa11: the box's own words for a 409 `needs_stable_address` (src/pocket/tunnel.rs `refusal`), shown where the quick link goes. */
export const NEEDS_STABLE =
  'A quick link takes up to 60 players, so this one needs an address that stays the same: your own https, Tailscale Funnel or Same Wi-Fi.';
const noQuick = (join: PocketBlock['join'], mode: PocketJoinMode) => mode === 'anywhere' && join?.quick_tunnel === false;
const StableOnly: React.FC = () => (
  <p className="flex items-start gap-2 text-[13px] leading-5 text-zinc-300 sm:text-meta" data-needs-stable>
    <Info size={14} className="mt-0.5 shrink-0 text-sky-300" aria-hidden="true" />
    <span>{NEEDS_STABLE}</span>
  </p>
);
/** The Photo wall's join copy (pa14 card-design-check 1). Quiz keeps JOIN_TEXT. */
const WALL_JOIN_TEXT: Record<PocketJoinMode, { label: string; body: string; limit: string }> = {
  wifi: {
    label: 'Same Wi-Fi',
    body: "Guests on your Wi-Fi scan the code and add photos in their phone's browser. No app, no account.",
    limit: "Phones on mobile data can't reach your Wi-Fi. At a venue, pick From anywhere.",
  },
  anywhere: {
    label: 'From anywhere',
    body: "Guests on Wi-Fi or mobile data scan the code and add photos in their phone's browser. No app, no account.",
    limit: 'Uses a free Cloudflare quick link: a new address each time and no uptime promise. Fine for a party of up to 60 guests.',
  },
};
const joinCopy = (block: PocketBlock) =>
  block.wall
    ? { heading: 'How guests add photos', text: WALL_JOIN_TEXT, hint: 'Print the QR for the tables, or put it on the TV: the slideshow shows it in a corner.' }
    : { heading: 'How friends join', text: JOIN_TEXT, hint: null };
const urlFor = (join: NonNullable<PocketBlock['join']>, mode: PocketJoinMode) => (mode === 'wifi' ? join.wifi_url : join.anywhere_url);

// ---------------------------------------------------------------------------------------------------
// The live read (ux-pass-0952 fix #3): the chat block's join is null on purpose (smart_results/pocket.rs)
// and its state is whatever it was when posted, so the quiz card reads the box itself.

/** While the card says ready or live: one read on mount, then every 15 s; every 3 s while a quick link starts. */
export const POLL_MS = 15_000;
export const TUNNEL_POLL_MS = 3_000;
const TUNNEL_STATES: PocketTunnelState[] = ['off', 'starting', 'on', 'failed'];

/** The read's `join` (src/pocket/address.rs `join`), or null when it's junk. "none" and a 127.0.0.1 box open on From anywhere. */
export function readJoin(v: unknown): PocketJoinInfo | null {
  if (!isObj(v) || (v.mode !== 'wifi' && v.mode !== 'anywhere' && v.mode !== 'none')) return null;
  const url = (u: unknown) => (u === undefined || u === null ? null : isHttpUrl(u) ? u : undefined);
  const wifi_url = url(v.wifi_url);
  const anywhere_url = url(v.anywhere_url);
  if (wifi_url === undefined || anywhere_url === undefined) return null;
  const wifi_note = isText(v.wifi_note, 40) ? v.wifi_note : null;
  const t = v.tunnel;
  const tunnel = isObj(t) && TUNNEL_STATES.includes(t.state as PocketTunnelState) ? { state: t.state as PocketTunnelState, note: isText(t.note, MAX_TEXT) ? t.note : null } : undefined;
  const mode: PocketJoinMode = anywhere_url || (!wifi_url && wifi_note === THIS_COMPUTER_ONLY) ? 'anywhere' : 'wifi';
  return { mode, wifi_url, anywhere_url, ...(v.quick_tunnel === false ? { quick_tunnel: false } : {}), wifi_note, ...(tunnel ? { tunnel } : {}) };
}

/** What the box says about this pocket now. `gone`: deleted (404 not_found). */
export interface BoxRead {
  code: string;
  state: 'open' | 'ended' | 'gone';
  endedAt: string | null;
  /** The pocket's `opens_at` in ms, or null when it has none (or it isn't a date). */
  opensAt?: number | null;
  join: PocketJoinInfo | null;
}
export const fromRead = (code: string, r: PocketRead): BoxRead => {
  const p = isObj(r) && isObj(r.pocket) ? r.pocket : null;
  return {
    code,
    state: p?.state === 'ended' ? 'ended' : 'open',
    endedAt: typeof p?.ended_at === 'string' ? p.ended_at : null,
    opensAt: typeof p?.opens_at === 'string' && Number.isFinite(Date.parse(p.opens_at)) ? Date.parse(p.opens_at) : null,
    join: isObj(r) ? readJoin(r.join) : null,
  };
};
const clock = (iso: string | null) => {
  const d = iso ? new Date(iso) : null;
  return d && Number.isFinite(d.getTime()) ? d.toLocaleTimeString('en-US', { hour: 'numeric', minute: '2-digit' }) : '';
};

/** The card as the box sees it: ended or gone turns a ready or live card Ended; the read's join wins over the block's. */
export function withRead(b: PocketBlock, r: BoxRead | null): PocketBlock {
  if (!r || r.code !== b.code || (b.state !== 'ready' && b.state !== 'live')) return b;
  if (r.state !== 'open') {
    return { ...b, state: 'ended', paused: false, ended: b.ended ?? { at: clock(r.endedAt), winner: null, stats: null, deletes_on: null } };
  }
  return r.join ? { ...b, join: r.join } : b;
}

/** A box bound to 127.0.0.1 with no from-anywhere address: a quick link is the only way phones get in. */
/** Live but the doors aren't open yet: `opens_at` (from the read) still ahead of `now`. Otherwise null: Live as before. */
export const opensAhead = (b: PocketBlock, r: BoxRead | null, now: number): number | null =>
  b.state === 'live' && r && r.code === b.code && r.state === 'open' && typeof r.opensAt === 'number' && r.opensAt > now ? r.opensAt : null;

export const needsPhoneLink = (join: PocketBlock['join']) => !!join && join.wifi_note === THIS_COMPUTER_ONLY && !join.anywhere_url && join.quick_tunnel !== false;

export interface PhoneLinkCtl {
  busy: boolean;
  error: string | null;
  make: () => void;
}

/** One primary button that starts a quick link, the box's tunnel state while it starts, and its own words if it fails. */
const PhoneLink: React.FC<{ join: PocketJoinInfo; ctl: PhoneLinkCtl }> = ({ join, ctl }) => {
  const state = join.tunnel?.state ?? 'off';
  if (ctl.busy || state === 'starting') {
    return (
      <p role="status" className="flex items-start gap-2 text-[15px] leading-[22px] text-zinc-200 sm:text-[13px] sm:leading-5" data-phone-link="starting">
        <Loader2 size={15} className={`${ICON} text-sky-300 motion-safe:animate-spin`} aria-hidden="true" />
        <span>Making a link for phones. This takes up to a minute; the QR code and link show here when it's ready.</span>
      </p>
    );
  }
  const failed = ctl.error ?? (state === 'failed' ? join.tunnel?.note ?? "The link for phones didn't start." : null);
  return (
    <div className="flex flex-col gap-2.5" data-phone-link={failed ? 'failed' : 'off'}>
      {failed && (
        <p role="status" className="flex items-start gap-2 text-[15px] leading-[22px] text-zinc-200 sm:text-[13px] sm:leading-5">
          <AlertTriangle size={15} className={`${ICON} text-warn`} aria-hidden="true" />
          <span className="min-w-0">{failed}</span>
        </p>
      )}
      <button type="button" onClick={ctl.make} className={`${PRIMARY} w-full sm:w-auto sm:self-start`} data-action="phone-link">
        <Smartphone size={14} aria-hidden="true" />
        {failed ? 'Try again' : 'Make a link for phones'}
      </button>
    </div>
  );
};

/** Where the link goes when there's none: the phone-link button on a 127.0.0.1 box, the box's line, or "not yet". */
const NoUrl: React.FC<{ join: PocketBlock['join']; mode: PocketJoinMode; phoneLink?: PhoneLinkCtl }> = ({ join, mode, phoneLink }) =>
  noQuick(join, mode) ? null : mode === 'anywhere' && phoneLink && join && needsPhoneLink(join) ? <PhoneLink join={join} ctl={phoneLink} /> : <NoLinkYet mode={mode} note={join?.wifi_note} />;


const JoinBox: React.FC<{ block: PocketBlock; mode: PocketJoinMode; setMode: (m: PocketJoinMode) => void; phoneLink?: PhoneLinkCtl }> = ({ block, mode, setMode, phoneLink }) => {
  const join = block.join;
  const url = join ? urlFor(join, mode) : null;
  const onlyHere = mode === 'wifi' && !url && join?.wifi_note === THIS_COMPUTER_ONLY;
  const radios = useRef<Array<HTMLButtonElement | null>>([]);
  const labelId = useId();
  const modes: PocketJoinMode[] = ['wifi', 'anywhere'];
  const copy = joinCopy(block);
  const onKey = (e: React.KeyboardEvent) => {
    if (!['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(e.key)) return;
    e.preventDefault();
    const next = modes[(modes.indexOf(mode) + 1) % 2];
    setMode(next);
    radios.current[modes.indexOf(next)]?.focus();
  };
  return (
    <div className="flex flex-col gap-4 rounded-2xl border border-sky-800/70 bg-surface-rail/40 p-3.5 sm:flex-row" data-join="full">
      {url ? (
        <div key={url} className="kw-fade-in">
          <Qr url={url} size="full" name={block.name} />
        </div>
      ) : null}
      <div className="flex min-w-0 flex-1 flex-col gap-2.5">
        <div id={labelId} className="text-[13px] font-semibold text-zinc-200 sm:text-meta">
          {copy.heading}
        </div>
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
                {copy.text[m].label}
              </button>
            );
          })}
        </div>
        {onlyHere ? (
          // A 127.0.0.1 box on the Wi-Fi tab: one plain line instead of a Wi-Fi promise it can't keep (Mira D1).
          <p className="text-[15px] leading-[22px] text-zinc-100 sm:text-body" data-no-link="this-computer-only">
            {ONLY_THIS_COMPUTER_LINE}
          </p>
        ) : (
          <>
            <p className="text-[15px] leading-[22px] text-zinc-100 sm:text-body">{copy.text[mode].body}</p>
            {noQuick(join, mode) ? <StableOnly /> : <p className="text-[13px] leading-5 text-zinc-400 sm:text-meta">{copy.text[mode].limit}</p>}
            {copy.hint && (
              <p className="text-[13px] leading-5 text-zinc-400 sm:text-meta" data-join-hint>
                {copy.hint}
              </p>
            )}
            {url ? <LinkField url={url} /> : <NoUrl join={join} mode={mode} phoneLink={phoneLink} />}
          </>
        )}
      </div>
    </div>
  );
};

/** Live: a smaller code for late arrivals, the mode in words, the link. */
const CompactJoin: React.FC<{ block: PocketBlock; phoneLink?: PhoneLinkCtl }> = ({ block, phoneLink }) => {
  const join = block.join;
  const mode = join?.mode ?? 'wifi';
  const url = join ? urlFor(join, mode) ?? urlFor(join, mode === 'wifi' ? 'anywhere' : 'wifi') : null;
  const shownMode: PocketJoinMode = join && url === join.anywhere_url && url !== join.wifi_url ? 'anywhere' : mode;
  const Icon = shownMode === 'wifi' ? Wifi : Globe;
  return (
    <div className="flex items-center gap-3.5 rounded-2xl border border-sky-800/70 bg-surface-rail/40 p-3.5" data-join="compact">
      {url && <Qr url={url} size="compact" name={block.name} />}
      <div className="flex min-w-0 flex-1 flex-col gap-2">
        <p className="flex items-center gap-1.5 text-[13px] text-zinc-300 sm:text-meta">
          <Icon size={14} className="shrink-0 text-sky-300" aria-hidden="true" />
          {JOIN_TEXT[shownMode].label}
          {url ? ' · late arrivals can still scan in' : ''}
        </p>
        {url ? <LinkField url={url} /> : noQuick(join, shownMode) ? <StableOnly /> : <NoUrl join={join} mode={shownMode} phoneLink={phoneLink} />}
      </div>
    </div>
  );
};

// ---------------------------------------------------------------------------------------------------
// Ask before acting: Stop and End quiz

type Confirm = { kind: 'stop' | 'end' } | null;
type Done = { kind: 'ok'; text: string } | { kind: 'error'; text: string } | null;

const ConfirmBox: React.FC<{ block: PocketBlock; kind: 'stop' | 'end'; busy: boolean; onYes: () => void; onNo: () => void }> = ({ block, kind, busy, onYes, onNo }) => {
  const yes = useRef<HTMLButtonElement | null>(null);
  useEffect(() => yes.current?.focus(), []);
  const leader = block.live?.leader;
  const text =
    kind === 'end'
      ? `Scores so far become the final results${leader ? `: ${leader.name} win with ${num(leader.points)}` : ''}. Everyone sees the winners, the link closes, and the results go to your chat.`
      : `${block.name} stops here: nothing more gets written or checked, and nobody can join. You can ask Quizmaster for a new one any time.`;
  return (
    <div
      role="alertdialog"
      aria-label={kind === 'end' ? 'End the quiz?' : `Stop ${block.name}?`}
      onKeyDown={(e) => e.key === 'Escape' && !busy && onNo()}
      className="kw-fade-in flex flex-col gap-3 rounded-xl border border-rose-300/35 bg-rose-300/[0.06] p-3.5"
      data-confirm={kind}
    >
      <p className="text-[15px] leading-[22px] text-zinc-100 sm:text-body">
        <strong className="font-semibold">{kind === 'end' ? 'End the quiz now?' : `Stop ${block.name}?`}</strong> {text}
      </p>
      <div className="grid grid-cols-1 gap-2 sm:flex sm:flex-wrap">
        <button
          ref={yes}
          type="button"
          onClick={onYes}
          disabled={busy}
          className={`inline-flex items-center justify-center gap-1.5 rounded-xl bg-rose-600 px-3.5 font-semibold text-white hover:bg-rose-700 disabled:opacity-60 kw-focus ${BTN}`}
        >
          {busy ? <Loader2 size={14} className="motion-safe:animate-spin" aria-hidden="true" /> : <Square size={14} aria-hidden="true" />}
          {kind === 'end' ? 'End and show winners' : 'Stop the quiz'}
        </button>
        <button type="button" onClick={onNo} disabled={busy} className={GHOST}>
          {kind === 'end' ? 'Keep playing' : 'Keep going'}
        </button>
      </div>
    </div>
  );
};

// ---------------------------------------------------------------------------------------------------
// The card's body per state

const roundStatus = (r: PocketRound, i: number, rounds: PocketRound[]) => {
  if (r.written >= r.total) return { icon: <Check size={13} className="text-ok" aria-hidden="true" />, text: `${r.written} of ${r.total} written` };
  if (r.written > 0) return { icon: <Loader2 size={13} className="motion-safe:animate-spin text-sky-300" aria-hidden="true" />, text: `${r.written} of ${r.total} written` };
  const firstOpen = rounds.findIndex((x) => x.written < x.total);
  return { icon: null, text: i === firstOpen || (firstOpen >= 0 && rounds[firstOpen].written > 0 && i === firstOpen + 1) ? 'Next' : 'Waiting' };
};

const Progress: React.FC<{ block: PocketBlock; verb: string }> = ({ block, verb }) => {
  const p = block.progress;
  if (!p) return null;
  return (
    <div className="flex flex-col gap-2">
      <p className="flex items-center gap-2 text-[15px] text-zinc-200 sm:text-[13px]">
        <Loader2 size={14} className="motion-safe:animate-spin text-sky-300" aria-hidden="true" />
        <span className="min-w-0">
          {verb} · <strong className="whitespace-nowrap font-semibold text-zinc-50">{num(p.done)} of {num(p.total)}</strong>
        </span>
      </p>
      <Bar value={p.done / p.total} label={`${verb}: ${p.done} of ${p.total}`} />
    </div>
  );
};

const CheckRow: React.FC<{ block: PocketBlock; aside?: React.ReactNode }> = ({ block, aside }) =>
  block.checks ? (
    <Row icon={<CheckCircle2 size={15} className="text-ok" />} aside={aside}>
      {block.state === 'checking' ? `${num(block.checks.matched)} answers match a source` : `${num(block.checks.matched)}/${num(block.checks.total)} answers checked against a source`}
      {block.yours ? ` · ${num(block.yours)} yours, not checked` : ''}
    </Row>
  ) : null;

const Body: React.FC<{ block: PocketBlock; mode: PocketJoinMode; setMode: (m: PocketJoinMode) => void; closed?: boolean; phoneLink?: PhoneLinkCtl; gone?: boolean }> = ({ block, mode, setMode, closed, phoneLink, gone }) => {
  // After a successful Stop or End the link is closed on the box: no QR or Copy link, even before a new block arrives.
  const qr = showsQr(block) && !closed;
  const dr = block.dry_run;
  switch (block.state) {
    case 'writing':
      return (
        <>
          <Progress block={block} verb="Writing questions" />
          {block.rounds.length > 0 && (
            <ul className="grid grid-cols-1 gap-x-6 gap-y-2.5 sm:grid-cols-2" aria-label="Rounds">
              {block.rounds.map((r, i) => {
                const s = roundStatus(r, i, block.rounds);
                return (
                  <li key={`${r.label}-${i}`} className="text-[15px] leading-[22px] sm:text-[13px] sm:leading-5">
                    <div className="text-zinc-200">
                      <strong className="font-semibold text-zinc-50">{r.label}</strong>
                      {r.topic ? ` · ${r.topic}` : ''}
                    </div>
                    <div className="flex items-center gap-1.5 text-zinc-400">
                      {s.icon}
                      {s.text}
                    </div>
                  </li>
                );
              })}
            </ul>
          )}
          <Callout>
            <strong className="font-semibold text-zinc-100">The QR code comes after the checks.</strong> Every answer is checked against a source, then{' '}
            {dr?.players ?? 30} pretend players run the whole quiz.{block.eta ? ` ${block.eta}` : ''}
          </Callout>
        </>
      );
    case 'checking':
      return (
        <>
          <Progress block={block} verb="Checking answers against sources" />
          <ul className="flex flex-col gap-2">
            <CheckRow block={block} />
            {block.checks && block.checks.swapped.length > 0 && (
              <Row icon={<ArrowLeftRight size={15} />} tone="warn">
                {block.checks.swapped.length} swapped: no source agreed on the answer ({block.checks.swapped.join(', ')}). Their replacements are being checked.
              </Row>
            )}
            <Row icon={<ListChecks size={15} />} muted>
              Dry run with {dr?.players ?? 30} pretend players: after the checks
            </Row>
          </ul>
          <Callout>
            <strong className="font-semibold text-zinc-100">The QR code comes after the checks.</strong>
            {block.eta ? ` ${block.eta}` : ''}
          </Callout>
        </>
      );
    case 'dry_run_stopped':
      return (
        <>
          <ul className="flex flex-col gap-2">
            <CheckRow block={block} />
            <Row icon={<AlertTriangle size={15} />} tone="warn">
              {dr?.stopped_at ? `Dry run stopped at ${dr.stopped_at}` : 'Dry run stopped before the end'}
            </Row>
          </ul>
          <Callout tone="warn">
            <p>
              <strong className="font-semibold text-zinc-50">What happened:</strong> {dr?.what_happened ?? "a pretend player couldn't finish the quiz."}
            </p>
            <p>
              <strong className="font-semibold text-zinc-50">What I'm doing:</strong>{' '}
              {dr?.what_im_doing ?? "looking into it. I'll say here when the dry run runs again."}
            </p>
          </Callout>
          <Callout>No QR code until a dry run passes, so nobody joins a quiz that breaks.</Callout>
        </>
      );
    case 'ready':
      return (
        <>
          <ul className="flex flex-col gap-2">
            <CheckRow
              block={block}
              aside={
                earnedChecked(block) ? (
                  <Sticker tone="holo" size="sm" ariaLabel="Checked: every answer has a source and the dry run passed">
                    Checked
                  </Sticker>
                ) : undefined
              }
            />
            {dr && (
              <Row icon={<ListChecks size={15} />}>
                Dry run passed: {dr.players} pretend players, every question showed, timers ended, scores added up
              </Row>
            )}
            {block.opens_line && <Row icon={<CalendarClock size={15} />}>{block.opens_line}</Row>}
          </ul>
          {qr && <JoinBox block={block} mode={mode} setMode={setMode} phoneLink={phoneLink} />}
        </>
      );
    case 'live': {
      const l = block.live;
      return (
        <>
          <ul className="flex flex-col gap-2">
            {l && (
              <Row
                icon={<Users size={15} />}
                aside={
                  l.palettes.length > 0 ? (
                    <span className="flex -space-x-0.5" aria-hidden="true">
                      {l.palettes.slice(0, 8).map((p, i) => (
                        <TeamCreature key={`${p}-${i}`} palette={p} size={18} />
                      ))}
                    </span>
                  ) : undefined
                }
              >
                <strong className="font-semibold text-zinc-50">{num(l.players)} players</strong> in {num(l.teams)} {l.teams === 1 ? 'team' : 'teams'}
              </Row>
            )}
            {l?.leader && (
              <Row icon={<Trophy size={15} />}>
                Leading: {l.leader.name}, {num(l.leader.points)}
              </Row>
            )}
            {block.paused && (
              <Row icon={<Pause size={15} />}>The timer is paused. Phones and the big screen say "Back in a moment".</Row>
            )}
            <Row icon={<Hourglass size={15} />}>This box stays awake until the quiz ends.</Row>
          </ul>
          {qr && <CompactJoin block={block} phoneLink={phoneLink} />}
        </>
      );
    }
    case 'ended': {
      const e = block.ended;
      return (
        <ul className="flex flex-col gap-2">
          {e?.winner && (
            <Row
              icon={<Trophy size={15} />}
              aside={
                <Sticker tone="holo" size="sm" icon={<Trophy size={10} aria-hidden="true" />} ariaLabel={`Winners: ${e.winner.name}`}>
                  Winners
                </Sticker>
              }
            >
              Winners: <strong className="font-semibold text-zinc-50">{e.winner.name}</strong>, {num(e.winner.points)} points
            </Row>
          )}
          {e?.stats && <Row icon={<Users size={15} />}>{e.stats}</Row>}
          <Row icon={<Lock size={15} />}>{gone ? GONE_LINE : deletionLine(block)}</Row>
        </ul>
      );
    }
  }
};

/** The box answered 404 for this pocket: it was deleted (ux-pass-0952 #3). */
export const GONE_LINE = 'Deleted. The link is closed, and the names and answers are gone.';
const deletionLine = (b: PocketBlock) =>
  `The link is closed. Names and answers are deleted ${b.ended?.deletes_on ? `on ${b.ended.deletes_on}` : b.kit === 'quiz' ? '7 days after the quiz' : 'when the keep time ends'}.`;

// ---------------------------------------------------------------------------------------------------
// Remote and big screen links (pa4b)

type Link =
  | { role: PocketLinkRole; phase: 'busy' }
  | { role: PocketLinkRole; phase: 'ready'; url: string }
  | { role: PocketLinkRole; phase: 'old' }
  | { role: PocketLinkRole; phase: 'error'; text: string };

const LINK_TEXT: Record<PocketLinkRole, { title: string; where: string; wherePhone: string; qr: string }> = {
  host: {
    title: 'Your remote',
    where: 'Only you see this · scan with your phone',
    // A phone can't scan its own screen, so on a phone Open here leads (Mira round 1, fix 4).
    wherePhone: 'Only you see this · press Open here, or scan from another phone',
    qr: 'QR code that opens your remote',
  },
  screen: {
    title: 'Big screen',
    where: 'Only you see this · press Open here on the computer plugged into the TV, or scan it with the tablet or laptop that’s on the TV.',
    wherePhone: 'Only you see this · press Open here on the computer plugged into the TV, or scan it with the tablet or laptop that’s on the TV.',
    qr: 'QR code that opens the big screen',
  },
};
/** The card's phone breakpoint: under Tailwind's sm. */
const PHONE = '(max-width: 639px)';
const LINK_MINUTES = 10;

const LinkPanel: React.FC<{ id: string; link: Link; name: string; onOpenHere: () => void; onAgain: () => void; onClose: () => void }> = ({ id, link, name, onOpenHere, onAgain, onClose }) => {
  const t = LINK_TEXT[link.role];
  const phone = useMedia(PHONE);
  return (
    <div id={id} role="region" aria-label={`${t.title} for ${name}`} className="flex flex-col gap-3.5 rounded-2xl border border-sky-800/70 bg-surface-rail/40 p-3.5 sm:flex-row" data-link-panel={link.role} data-link={link.phase}>
      {link.phase === 'ready' ? (
        <div className="mx-auto w-[200px] shrink-0 rounded-[10px] bg-white p-2 sm:mx-0 sm:w-[168px]" data-qr>
          <QrImage text={link.url} label={t.qr} />
        </div>
      ) : (
        <div className="mx-auto grid h-[200px] w-[200px] shrink-0 place-items-center rounded-[10px] border border-dashed border-hairline-strong text-zinc-400 sm:mx-0 sm:h-[168px] sm:w-[168px]" aria-hidden="true">
          {link.phase === 'busy' ? <Loader2 size={22} className="animate-spin motion-reduce:animate-none" /> : link.phase === 'old' ? <Hourglass size={22} /> : <AlertTriangle size={22} className="text-bad" />}
        </div>
      )}
      <div className="flex min-w-0 flex-1 flex-col gap-2">
        <div className="flex items-start gap-2">
          <Lock size={15} className={`${ICON} text-sky-300`} aria-hidden="true" />
          <div className="min-w-0 flex-1">
            <div className="text-[15px] font-semibold text-zinc-50 sm:text-[14px]">{t.title}</div>
            <p className="text-[13px] leading-5 text-zinc-300 sm:text-meta" data-where>{phone ? t.wherePhone : t.where}</p>
          </div>
          <button type="button" onClick={onClose} className="-mr-1 -mt-1 grid h-11 w-11 shrink-0 place-items-center rounded-lg text-zinc-400 hover:bg-white/[0.05] hover:text-zinc-100 kw-focus sm:h-9 sm:w-9" aria-label={`Close ${t.title.toLowerCase()}`} data-link-close>
            <X size={16} aria-hidden="true" />
          </button>
        </div>
        <p role="status" className={`text-[13px] leading-5 sm:text-meta ${link.phase === 'error' ? 'text-bad' : 'text-zinc-400'}`}>
          {link.phase === 'busy'
            ? 'Making a fresh link…'
            : link.phase === 'ready'
              ? `Works once, for ${LINK_MINUTES} minutes. Each press makes a new one.`
              : link.phase === 'old'
                ? `This code is more than ${LINK_MINUTES} minutes old now. Make a new one.`
                : link.text}
        </p>
        <div className="mt-auto grid grid-cols-2 gap-2 sm:flex sm:flex-wrap">
          <button type="button" onClick={onOpenHere} disabled={link.phase === 'busy'} className={`${phone ? `${PRIMARY} col-span-2` : GHOST} disabled:opacity-50`} data-action="open-here">
            {link.role === 'host' ? <Smartphone size={14} aria-hidden="true" /> : <Monitor size={14} aria-hidden="true" />}
            Open here
          </button>
          <button type="button" onClick={onAgain} disabled={link.phase === 'busy'} className={`${GHOST} ${phone ? 'col-span-2' : ''} disabled:opacity-50`} data-action="new-link">
            <Repeat size={14} aria-hidden="true" />
            New code
          </button>
        </div>
      </div>
    </div>
  );
};

// ---------------------------------------------------------------------------------------------------
// Actions

const Actions: React.FC<{
  block: PocketBlock;
  url: string | null;
  ask: (t: string) => void;
  onStop: () => void;
  onEnd: () => void;
  /** Mint a fresh link for the remote or the big screen and show its panel (pa4b). */
  onLink: (role: PocketLinkRole) => void;
  /** The role whose panel is open, for aria-expanded. */
  shown: PocketLinkRole | null;
  panelId: string;
  /** pa4c: open Edit questions (or, live and ended, the read-only list). Null: no draft id on this card. */
  onEdit: (() => void) | null;
  editing: boolean;
  editId: string;
  /** The server said pocket apps are off: no Edit or See questions at all. */
  editOff?: boolean;
  /** Deleted on the box: nothing left to keep. */
  gone?: boolean;
}> = ({ block, url, ask, onStop, onEnd, onLink, shown, panelId, onEdit, editing, editId, editOff, gone }) => {
  const bigScreen = (
    <button type="button" onClick={() => onLink('screen')} aria-expanded={shown === 'screen'} aria-controls={panelId} className={`kw-btn-ghost ${HALF}`} data-action="screen">
      <Monitor size={14} aria-hidden="true" />
      Big screen
    </button>
  );
  const stop = (
    <button type="button" onClick={onStop} className={`${STOP} col-span-2 justify-self-center sm:ml-auto`} data-action="stop">
      <Square size={14} aria-hidden="true" />
      Stop
    </button>
  );
  // Writing: the server says still_writing until round 1 is in, and the draft isn't stable before it's all written.
  const editWhy = block.state === 'writing' ? LATER.editRound1 : !onEdit ? LATER.noDraft : null;
  const edit = editOff ? null : editWhy ? (
    <LaterButton icon={<Pencil size={14} aria-hidden="true" />} why={editWhy}>
      Edit questions
    </LaterButton>
  ) : (
    <EditButton onClick={onEdit!} expanded={editing} controls={editId}>
      Edit questions
    </EditButton>
  );
  const see = onEdit && !editOff ? (
    <EditButton onClick={onEdit} expanded={editing} controls={editId} className={`${GHOST} col-span-2 sm:col-span-1`} icon={<ListChecks size={14} aria-hidden="true" />} action="see">
      See questions
    </EditButton>
  ) : null;
  const grid = 'grid grid-cols-2 gap-2 sm:flex sm:flex-wrap sm:items-center';
  const full = 'col-span-2 sm:col-span-1';
  switch (block.state) {
    case 'writing':
    case 'checking':
      return (
        <div className={grid}>
          {edit && <span className={full}>{React.cloneElement(edit, { className: 'w-full sm:w-auto' })}</span>}
          {stop}
        </div>
      );
    case 'dry_run_stopped':
      return (
        <div className={grid}>
          <button type="button" className={`${GHOST} ${full}`} onClick={() => ask(`Show me the dry run report for ${block.name}`)} data-action="report">
            <ListChecks size={14} aria-hidden="true" />
            See the dry run report
          </button>
          {edit && <span className={full}>{React.cloneElement(edit, { className: 'w-full sm:w-auto' })}</span>}
          {stop}
        </div>
      );
    case 'ready':
      return (
        <div className={grid}>
          {url ? (
            <a href={url} target="_blank" rel="noopener noreferrer" className={`${PRIMARY} ${full}`} data-action="try">
              <Play size={14} aria-hidden="true" />
              Try it as a player
            </a>
          ) : (
            <button type="button" aria-disabled="true" title="The link shows here once your box has one" className={`${PRIMARY} ${full} ${LATER_CLS}`} onClick={(e) => e.preventDefault()}>
              <Play size={14} aria-hidden="true" />
              Try it as a player
            </button>
          )}
          {bigScreen}
          {edit && React.cloneElement(edit, { half: true })}
          {stop}
        </div>
      );
    case 'live':
      return (
        <div className={grid}>
          <button type="button" onClick={() => onLink('host')} aria-expanded={shown === 'host'} aria-controls={panelId} className={`${needsPhoneLink(block.join) ? GHOST : PRIMARY} ${full}`} data-action="remote">
            <Smartphone size={14} aria-hidden="true" />
            Open the remote
          </button>
          {/* No dead Pause here: the remote pauses (Mira round 1, fix 1). */}
          {React.cloneElement(bigScreen, { className: `${GHOST} ${full}` })}
          {see}
          <button type="button" onClick={onEnd} className={`${STOP} col-span-2 justify-self-center sm:ml-auto`} data-action="end">
            <Square size={14} aria-hidden="true" />
            End quiz
          </button>
        </div>
      );
    case 'ended':
      return (
        <div className={grid}>
          <button type="button" className={`${PRIMARY} ${full}`} onClick={() => ask(`Show me the results of ${block.name}`)} data-action="results">
            <Trophy size={14} aria-hidden="true" />
            See results
          </button>
          <button type="button" className={`${GHOST} ${full}`} onClick={() => ask(`Run ${block.name} again next Friday with new questions`)} data-action="again">
            <Repeat size={14} aria-hidden="true" />
            Run it again next Friday
          </button>
          {see}
          {!gone && (
            <LaterButton icon={<Archive size={14} aria-hidden="true" />} why={LATER.keep} className="col-span-2 border-transparent bg-transparent text-sky-300 sm:ml-auto">
              Keep the results
            </LaterButton>
          )}
        </div>
      );
  }
};

/** A real Edit questions / See questions button: same size and look as the LaterButton it replaces. */
const EditButton: React.FC<{ onClick: () => void; expanded: boolean; controls: string; className?: string; half?: boolean; icon?: React.ReactNode; action?: string; children: React.ReactNode }> = ({
  onClick,
  expanded,
  controls,
  className = '',
  half,
  icon,
  action = 'edit',
  children,
}) => (
  <button type="button" onClick={onClick} aria-expanded={expanded} aria-controls={controls} className={`${half ? `kw-btn-ghost ${HALF}` : GHOST} ${className}`} data-action={action}>
    {icon ?? <Pencil size={14} aria-hidden="true" />}
    {children}
  </button>
);

// ---------------------------------------------------------------------------------------------------
// Results card (design.md §6)

// Minor h: the same Delete now as Santa, Wall and Desk (Santa's confirm wording, Wall's safe-answer focus).
export const RESULTS_DELETE = {
  q: 'Delete it all now?',
  text: (b: PocketBlock) =>
    `Players' names and answers are deleted from this Mac now, not ${b.ended?.deletes_on ? `on ${b.ended.deletes_on}` : 'on the deletion date'}. This card stays in your chat as it is. This can't be undone.`,
  yes: 'Delete it all',
  no: 'Keep until then',
  done: "Deleted. Players' names and answers are gone from this Mac.",
};

const ResultsDeleteConfirm: React.FC<{ block: PocketBlock; busy: boolean; onYes: () => void; onNo: () => void }> = ({ block, busy, onYes, onNo }) => {
  // Focus the safe answer, so Enter or Space right after opening never deletes anything.
  const no = useRef<HTMLButtonElement | null>(null);
  useEffect(() => no.current?.focus(), []);
  return (
    <div
      role="alertdialog"
      aria-label={RESULTS_DELETE.q}
      onKeyDown={(e) => e.key === 'Escape' && !busy && onNo()}
      className="kw-fade-in relative flex flex-col gap-3 rounded-xl border border-rose-300/35 bg-rose-300/[0.06] p-3.5"
      data-confirm="delete"
    >
      <p className="text-[15px] leading-[22px] text-zinc-100 sm:text-body">
        <strong className="font-semibold">{RESULTS_DELETE.q}</strong> {RESULTS_DELETE.text(block)}
      </p>
      <div className="grid grid-cols-1 gap-2 sm:flex sm:flex-wrap">
        <button type="button" onClick={onYes} disabled={busy} className={`inline-flex items-center justify-center gap-1.5 rounded-xl bg-rose-600 px-3.5 font-semibold text-white hover:bg-rose-700 disabled:opacity-60 kw-focus ${BTN}`} data-action="delete-yes">
          {busy && <Loader2 size={14} className="motion-safe:animate-spin" aria-hidden="true" />}
          {RESULTS_DELETE.yes}
        </button>
        <button ref={no} type="button" onClick={onNo} disabled={busy} className={GHOST} data-action="delete-no">
          {RESULTS_DELETE.no}
        </button>
      </div>
    </div>
  );
};

const ResultsCard: React.FC<{ block: PocketBlock; results: PocketResults; ask: (t: string) => void }> = ({ block, results, ask }) => {
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<Done>(null);
  const opener = useRef<HTMLDivElement | null>(null);
  const focusAfter = useFocusAfterRender();
  const remove = async () => {
    setBusy(true);
    try {
      await pocketApi.remove(block.code);
      setDone({ kind: 'ok', text: RESULTS_DELETE.done });
      setConfirm(false);
    } catch (e) {
      // Already gone (expired, or deleted from another window): the same end state.
      if (e instanceof PocketApiError && e.status === 404 && e.code === 'not_found') {
        setDone({ kind: 'ok', text: RESULTS_DELETE.done });
        setConfirm(false);
      } else setDone({ kind: 'error', text: `Couldn't delete it: ${e instanceof PocketApiError ? e.message : 'something went wrong.'} Try again.` });
    } finally {
      setBusy(false);
    }
  };
  const closeConfirm = () => {
    setConfirm(false);
    focusAfter(() => opener.current?.querySelector<HTMLButtonElement>('[data-action="delete"]'));
  };
  const deleted = done?.kind === 'ok';
  const [win, ...rest] = results.teams;
  const winPalette = teamPalette(win, 0);
  const startAt = Math.max(0, TEAM_PALETTES.indexOf(winPalette as (typeof TEAM_PALETTES)[number]));
  const faces = Math.max(1, Math.min(4, win.members.length || win.players || 1));
  return (
    <section className="pocket-card relative flex max-w-[680px] flex-col gap-4 overflow-hidden rounded-2xl border border-sky-800 bg-surface-raised p-4 shadow-card sm:p-[18px]" data-pocket="results" aria-label={`${block.name} results`}>
      <div className="pointer-events-none absolute inset-x-0 top-0 h-28 bg-gradient-to-b from-sky-500/[0.07] to-transparent" aria-hidden="true" />
      <header className="relative flex items-start gap-3">
        <Tile kind="trophy" />
        <div className="min-w-0 flex-1">
          <div className="text-2xs font-semibold text-sky-300">Pocket app · {kitLabel(block.kit, block.desk?.mode)} results</div>
          <h3 className="text-[20px] font-bold leading-[26px] text-zinc-50 sm:text-[19px]">{block.name}</h3>
          {block.when && <p className="text-[13px] text-zinc-300">{block.when}</p>}
        </div>
      </header>
      <div className="relative flex flex-wrap items-center gap-3 rounded-2xl border border-sky-700 bg-sky-500/[0.08] px-3.5 py-3" data-winner>
        <span className="flex shrink-0 -space-x-0.5 [&>svg]:h-[22px] [&>svg]:w-[22px] sm:[&>svg]:h-[30px] sm:[&>svg]:w-[30px]" aria-hidden="true">
          {Array.from({ length: faces }, (_, i) => (
            <TeamCreature key={i} palette={TEAM_PALETTES[(startAt + i) % TEAM_PALETTES.length]} size={30} />
          ))}
        </span>
        <div className="min-w-[10rem] flex-1">
          <p className="text-[17px] font-bold text-zinc-50">{win.name} win</p>
          <p className="text-[13px] text-zinc-400 sm:text-meta">
            {win.members.length > 0 ? `${win.members.join(', ')} · ` : ''}
            {num(win.points)} points{results.margin !== null ? ` · ${num(results.margin)} ahead` : ''}
          </p>
        </div>
        {/* Phone: the sticker takes its own line, so the team name keeps the width. */}
        <span className="basis-full sm:basis-auto">
          <Sticker tone="holo" icon={<Trophy size={12} aria-hidden="true" />} ariaLabel={`Winners: ${win.name}`}>
            Winners
          </Sticker>
        </span>
      </div>
      <div className="relative grid grid-cols-1 gap-5 sm:grid-cols-[minmax(0,1.15fr)_minmax(0,1fr)]">
        <div className="min-w-0">
          <h4 className="mb-1.5 text-[13px] font-semibold text-zinc-200 sm:text-meta">Scores</h4>
          <table className="w-full text-[15px] sm:text-[13px]">
            <thead>
              <tr className="border-b border-hairline text-left text-meta text-zinc-400">
                <th className="w-7 py-1.5 font-medium">
                  <span className="sr-only">Place</span>
                </th>
                <th className="py-1.5 font-medium">Team</th>
                <th className="py-1.5 text-right font-medium">Players</th>
                <th className="py-1.5 pl-3 text-right font-medium">Points</th>
              </tr>
            </thead>
            <tbody>
              {[win, ...rest].map((t, i) => (
                <tr key={`${t.name}-${i}`} className={`border-b border-hairline ${i === 0 ? 'bg-sky-500/[0.10] font-semibold text-zinc-50' : 'text-zinc-200'}`}>
                  <td className="py-2 pl-2 tabular-nums">{i + 1}</td>
                  <td className="py-2">
                    <span className="flex items-center gap-2">
                      {/* The team's colour: its creature's body colour, from the avatar palettes. */}
                      <span className="inline-block h-3.5 w-1.5 shrink-0 rounded-sm" style={{ backgroundColor: paletteCreature(teamPalette(t, i)).body }} aria-hidden="true" />
                      <span className="min-w-0 truncate">{t.name}</span>
                    </span>
                  </td>
                  <td className="py-2 text-right tabular-nums">{t.players}</td>
                  <td className="py-2 pl-3 text-right tabular-nums">{num(t.points)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <div className="flex min-w-0 flex-col gap-3">
          {results.missed.length > 0 && (
            <div>
              <h4 className="mb-1.5 text-[13px] font-semibold text-zinc-200 sm:text-meta">Missed most</h4>
              <ul className="flex flex-col gap-3">
                {results.missed.map((m) => (
                  <li key={m.label} className="flex flex-col gap-1.5">
                    <div className="flex items-start gap-3 text-[13px] text-zinc-200 sm:text-meta">
                      <span className="min-w-0 flex-1">
                        {m.label} · {m.question}
                        {m.answer ? ` (${m.answer})` : ''}
                      </span>
                      <span className="shrink-0 text-zinc-400 tabular-nums">{Math.round(m.pct_right)}% right</span>
                    </div>
                    <Bar value={m.pct_right / 100} label={`${m.label}: ${Math.round(m.pct_right)}% right`} tone="warn" />
                  </li>
                ))}
              </ul>
            </div>
          )}
          <ul className="flex flex-col gap-1.5">
            {results.near_misses !== null && (
              <Row icon={<CheckCircle2 size={15} />}>
                {results.near_misses} near {results.near_misses === 1 ? 'miss' : 'misses'} settled
                {results.near_misses_accepted !== null ? `, you accepted ${results.near_misses_accepted}` : ''}
              </Row>
            )}
            <Row icon={<Zap size={15} />}>
              {block.budget ? `${num(block.budget.calls)} bot ${block.budget.calls === 1 ? 'call' : 'calls'} in all, about ${usd(block.budget.usd)}` : "Bot calls weren't counted for this one"}
            </Row>
          </ul>
        </div>
      </div>
      {done ? (
        <p role="status" className={`relative flex items-start gap-2 text-[15px] sm:text-[13px] ${done.kind === 'ok' ? 'text-ok' : 'text-bad'}`} data-done={done.kind}>
          {done.kind === 'ok' ? <Check size={15} className={ICON} aria-hidden="true" /> : <AlertTriangle size={15} className={ICON} aria-hidden="true" />}
          {done.text}
        </p>
      ) : null}
      {confirm ? (
        <ResultsDeleteConfirm block={block} busy={busy} onYes={() => void remove()} onNo={closeConfirm} />
      ) : deleted ? null : (
        <div ref={opener} className="relative grid grid-cols-2 gap-2 sm:flex sm:flex-wrap sm:items-center">
          <button type="button" className={`${PRIMARY} col-span-2 sm:col-span-1`} onClick={() => ask(`Run ${block.name} again next Friday with new questions`)} data-action="again">
            <Repeat size={14} aria-hidden="true" />
            Run it again next Friday
          </button>
          <button type="button" className={`${GHOST} col-span-2 sm:col-span-1`} onClick={() => ask(`Reuse ${block.name} with new questions`)} data-action="reuse">
            <Pencil size={14} aria-hidden="true" />
            Reuse with new questions
          </button>
          <LaterButton icon={<Archive size={14} aria-hidden="true" />} why={LATER.keep} className="col-span-2 border-transparent bg-transparent text-sky-300 sm:ml-auto">
            Keep the results
          </LaterButton>
          <button
            type="button"
            onClick={() => setConfirm(true)}
            className={`inline-flex items-center justify-center gap-1.5 rounded-xl px-3 font-medium text-zinc-300 hover:bg-white/[0.04] hover:text-zinc-100 kw-focus ${BTN} col-span-2 sm:ml-auto`}
            data-action="delete"
          >
            <Trash2 size={14} aria-hidden="true" />
            Delete now
          </button>
        </div>
      )}
      <footer className="relative -mx-4 -mb-4 flex items-start gap-2 border-t border-hairline px-4 py-3 text-meta text-zinc-400 sm:-mx-[18px] sm:-mb-[18px] sm:px-[18px]">
        <Lock size={13} className="mt-0.5 shrink-0" aria-hidden="true" />
        <span>{deleted ? 'Only this card is left, in your chat.' : `${deletionLine(block)} Keeping the results saves names and scores only.`}</span>
      </footer>
    </section>
  );
};

// ---------------------------------------------------------------------------------------------------
// The card

/** The Pocket renderer: Secret Santa has its own card; every other kit uses the quiz-shaped one. */
export const Pocket: React.FC<RendererProps<PocketBlock>> = (props) =>
  props.block.santa ? (
    <SantaCard block={props.block} ask={props.ask} />
  ) : props.block.gather ? (
    <GatherCard block={props.block} ask={props.ask} />
  ) : props.block.wall ? (
    <WallCard block={props.block} ask={props.ask} join={<WallJoin block={props.block} />} />
  ) : props.block.desk ? (
    <DeskCard block={props.block} ask={props.ask} />
  ) : props.block.queue ? (
    <QueueCard block={props.block} ask={props.ask} />
  ) : props.block.split ? (
    <SplitCard block={props.block} />
  ) : (
    <QuizPocket {...props} />
  );

/** The Wall's Ready state uses the quiz's join box (QR, Same Wi-Fi / From anywhere, Copy link) with the wall's own copy. */
const WallJoin: React.FC<{ block: PocketBlock }> = ({ block }) => {
  const [mode, setMode] = useState<PocketJoinMode>(block.join?.mode === 'anywhere' && block.join.anywhere_url ? 'anywhere' : 'wifi');
  return <JoinBox block={block} mode={mode} setMode={setMode} />;
};

const sameBlock = (a: PocketBlock, b: PocketBlock) => a === b || JSON.stringify(a) === JSON.stringify(b);

const QuizPocket: React.FC<RendererProps<PocketBlock>> = ({ block: chatBlock, ask }) => {
  // pa4c: after an edit the reply's card stands in until the chat's own next block arrives.
  const [over, setOver] = useState<{ from: PocketBlock; card: DraftCard } | null>(null);
  // Same block re-rendered (a fresh object with the same content) keeps the card; a changed block replaces it.
  const base = over && sameBlock(over.from, chatBlock) ? withCard(chatBlock, over.card) : chatBlock;
  // ux-pass-0952 #3: what the box says now (join, ended, deleted), read on mount and every 15 s while ready or live.
  const [box, setBox] = useState<BoxRead | null>(null);
  const read = box && box.code === chatBlock.code ? box : null;
  const boxOver = read?.state === 'ended' || read?.state === 'gone';
  const watch = (chatBlock.state === 'ready' || chatBlock.state === 'live') && !boxOver && validPocketCode(chatBlock.code);
  const fast = read?.join?.tunnel?.state === 'starting';
  // Read at once only the first time for a code; a restart (a quick link starting or started) waits its interval.
  const readFor = useRef<string | null>(null);
  useEffect(() => {
    if (!watch) return;
    const code = chatBlock.code;
    let stop = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let answered = false;
    const tick = async () => {
      try {
        const r = await pocketApi.read(code);
        if (stop) return;
        answered = true;
        const next = fromRead(code, r);
        setBox(next);
        if (next.state !== 'open') return;
      } catch (e) {
        if (stop) return;
        // 404 not_found: deleted. Pocket apps turned off (404 pocket_apps_off) or a missed read keeps the card as it is.
        if (e instanceof PocketApiError && e.status === 404 && (e.code === 'not_found' || e.code === null)) {
          setBox((b) => ({ code, state: 'gone', endedAt: b?.code === code ? b.endedAt : null, join: null }));
          return;
        }
      }
      timer = setTimeout(tick, fast ? TUNNEL_POLL_MS : POLL_MS);
    };
    if (readFor.current === code) timer = setTimeout(tick, fast ? TUNNEL_POLL_MS : POLL_MS);
    else {
      readFor.current = code;
      void tick();
    }
    return () => {
      stop = true;
      clearTimeout(timer);
      // Stopped before the first answer (React's dev double effect): the next run reads at once.
      if (!answered && !read) readFor.current = null;
    };
  }, [chatBlock.code, watch, fast]);
  const block = withRead(base, read);
  const gone = read?.state === 'gone' && block !== base;
  // Minor b: "Opens Fri 7:30 PM" until opens_at, then Live by itself (a timer to that moment; every read re-checks too).
  const [, setNowTick] = useState(0);
  const opens = opensAhead(block, read, Date.now());
  useEffect(() => {
    if (opens === null) return;
    const t = setTimeout(() => setNowTick((n) => n + 1), Math.min(2_147_000_000, Math.max(0, opens - Date.now()) + 50));
    return () => clearTimeout(t);
  }, [opens]);
  const [phoneLinkState, setPhoneLinkState] = useState<{ busy: boolean; error: string | null }>({ busy: false, error: null });
  const phoneLink: PhoneLinkCtl = {
    ...phoneLinkState,
    make: async () => {
      const code = chatBlock.code;
      setPhoneLinkState({ busy: true, error: null });
      try {
        const r = await pocketApi.tunnel(code, true);
        setBox(fromRead(code, r));
        setPhoneLinkState({ busy: false, error: null });
      } catch (e) {
        setPhoneLinkState({ busy: false, error: `Couldn't make a link for phones: ${e instanceof PocketApiError ? e.message : 'something went wrong.'}` });
      }
    },
  };
  const [editing, setEditing] = useState(false);
  const [editOff, setEditOff] = useState<string | null>(null);
  const editId = useId();
  const focusAfter = useFocusAfterRender();
  const phone = useMedia(PHONE);
  const [mode, setModeRaw] = useState<PocketJoinMode>(block.join?.mode ?? 'wifi');
  // The box's own mode wins until the person picks one (a 127.0.0.1 box opens on From anywhere).
  const picked = useRef(false);
  const setMode = (m: PocketJoinMode) => {
    picked.current = true;
    setModeRaw(m);
  };
  const readMode = read?.join?.mode;
  useEffect(() => {
    if (readMode && !picked.current) setModeRaw(readMode);
  }, [readMode]);
  const [confirm, setConfirm] = useState<Confirm>(null);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<Done>(null);
  const opener = useRef<HTMLDivElement | null>(null);
  const [link, setLink] = useState<Link | null>(null);
  const linkTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const linkSeq = useRef(0);
  const panelId = useId();
  useEffect(() => () => clearTimeout(linkTimer.current), []);

  if (block.state === 'ended' && block.results) return <ResultsCard block={block} results={block.results} ask={ask} />;

  const canEdit = !!block.draft && !editOff;
  const closeEdit = () => {
    setEditing(false);
    focusAfter(() => opener.current?.querySelector<HTMLButtonElement>('[data-action="edit"],[data-action="see"]'));
  };
  const editPanel =
    editing && block.draft && !editOff ? (
      <EditPanel
        draftId={block.draft}
        name={block.name}
        phone={phone}
        readOnly={block.state === 'live' || block.state === 'ended'}
        onCard={(card) => setOver({ from: chatBlock, card })}
        onOff={(text) => {
          setEditOff(text);
          setEditing(false);
        }}
        onClose={closeEdit}
      />
    ) : null;

  const url = block.join && showsQr(block) ? urlFor(block.join, mode) : null;
  const act = async (kind: 'stop' | 'end') => {
    setBusy(true);
    try {
      await pocketApi.end(block.code);
      // The chip turns Ended with the line, not at the next read (Mira D3).
      if (kind === 'end') setBox({ code: block.code, state: 'ended', endedAt: new Date().toISOString(), join: null });
      setDone({ kind: 'ok', text: kind === 'end' ? 'Ended. Quizmaster is posting the winners in this chat.' : `Stopped. Nobody can join ${block.name} now.` });
      setConfirm(null);
    } catch (e) {
      setDone({ kind: 'error', text: `Couldn't ${kind === 'end' ? 'end the quiz' : 'stop it'}: ${e instanceof PocketApiError ? e.message : 'something went wrong.'} Try again.` });
    } finally {
      setBusy(false);
    }
  };
  /** A fresh single-use link's page: the box's current join address (its card copy if that read fails) + the token. */
  const mint = async (role: PocketLinkRole): Promise<{ url: string; expires: number }> => {
    let join = block.join;
    try {
      join = readJoin((await pocketApi.read(block.code)).join) ?? join;
    } catch {
      // keep the card's copy
    }
    const base = join ? urlFor(join, mode) ?? urlFor(join, mode === 'wifi' ? 'anywhere' : 'wifi') : null;
    if (!base && needsPhoneLink(join)) throw new PocketApiError('Make a link for phones first. The remote and the big screen use it too.', 0, 'no_address');
    if (!base) throw new PocketApiError("Your box hasn't said its address yet. Try again in a moment.", 0, 'no_address');
    const minted = await pocketApi.mintLink(block.code, role);
    const at = Date.parse(minted.expires_at);
    return { url: linkUrl(base, role, minted.token), expires: Number.isFinite(at) ? at : Date.now() + LINK_MINUTES * 60_000 };
  };
  const linkError = (role: PocketLinkRole, e: unknown) =>
    `Couldn't make a ${role === 'host' ? 'remote' : 'big screen'} link: ${e instanceof PocketApiError ? e.message : 'something went wrong.'}`;
  const showLink = async (role: PocketLinkRole) => {
    const seq = ++linkSeq.current;
    clearTimeout(linkTimer.current);
    setLink({ role, phase: 'busy' });
    try {
      const { url: page, expires } = await mint(role);
      if (seq !== linkSeq.current) return;
      setLink({ role, phase: 'ready', url: page });
      linkTimer.current = setTimeout(() => setLink((l) => (l && l.role === role && l.phase === 'ready' ? { role, phase: 'old' } : l)), Math.max(0, expires - Date.now()));
    } catch (e) {
      if (seq === linkSeq.current) setLink({ role, phase: 'error', text: linkError(role, e) });
    }
  };
  /** Open here: its own fresh link (the QR's stays good), in a tab opened before the await so no popup blocker stops it. */
  const openHere = async (role: PocketLinkRole) => {
    const tab = window.open('', '_blank');
    if (tab) tab.opener = null;
    // A panel closed or reopened meanwhile bumps linkSeq: then a late failure doesn't reopen it (Rigel N2).
    const seq = linkSeq.current;
    try {
      const { url: page } = await mint(role);
      if (tab) tab.location.href = page;
      else if (seq === linkSeq.current) setLink({ role, phase: 'error', text: 'Your browser blocked the new tab. Scan the code instead, or allow pop-ups for this page.' });
    } catch (e) {
      tab?.close();
      if (seq === linkSeq.current) setLink({ role, phase: 'error', text: linkError(role, e) });
    }
  };
  const closeLink = () => {
    const role = link?.role;
    linkSeq.current++;
    clearTimeout(linkTimer.current);
    setLink(null);
    opener.current?.querySelector<HTMLButtonElement>(`[data-action="${role === 'host' ? 'remote' : 'screen'}"]`)?.focus();
  };
  const close = () => {
    setConfirm(null);
    opener.current?.querySelector<HTMLButtonElement>(`[data-action="${confirm?.kind}"]`)?.focus();
  };

  const card = (
    <section
      className="pocket-card relative flex max-w-[680px] flex-col gap-4 overflow-hidden rounded-2xl border border-sky-800 bg-surface-raised p-4 shadow-card sm:p-[18px]"
      data-pocket={block.state}
      data-paused={block.paused || undefined}
      aria-label={`${block.name}, pocket app`}
    >
      <div className="pointer-events-none absolute inset-x-0 top-0 h-28 bg-gradient-to-b from-sky-500/[0.07] to-transparent" aria-hidden="true" />
      <header className="relative flex items-start gap-3">
        <Tile kind="quiz" />
        <div className="min-w-0 flex-1">
          <div className="text-2xs font-semibold text-sky-300">Pocket app · {kitLabel(block.kit, block.desk?.mode)}</div>
          <h3 className="text-[20px] font-bold leading-[26px] text-zinc-50 sm:text-[19px]">{block.name}</h3>
          {/* Phone: the state chip sits under the name, so a long name keeps the width. */}
          <span className="mt-1.5 block sm:hidden">
            <StateChip block={block} opens={opens} />
          </span>
          {(block.state === 'live' ? block.live?.now ?? block.when : block.when) && (
            <p className="text-[13px] text-zinc-300">{block.state === 'live' ? block.live?.now ?? block.when : block.when}</p>
          )}
        </div>
        <span className="hidden shrink-0 sm:block">
          <StateChip block={block} opens={opens} />
        </span>
      </header>
      <div className="relative flex flex-col gap-4">
        {block.notice && block.state !== 'ended' ? (
          <p className="flex items-start gap-2 rounded-xl border border-sky-800/70 bg-sky-500/[0.06] px-3 py-2.5 text-[15px] leading-[22px] text-zinc-100 sm:text-[13px] sm:leading-5" data-notice>
            <Lock size={15} className={`${ICON} text-sky-300`} aria-hidden="true" />
            <span className="min-w-0">{block.notice}</span>
          </p>
        ) : null}
        <Body block={block} mode={mode} setMode={setMode} closed={done?.kind === 'ok'} phoneLink={phoneLink} gone={gone} />
        {done ? (
          <p role="status" className={`flex items-start gap-2 text-[15px] sm:text-[13px] ${done.kind === 'ok' ? 'text-ok' : 'text-bad'}`} data-done={done.kind}>
            {done.kind === 'ok' ? <Check size={15} className={ICON} aria-hidden="true" /> : <AlertTriangle size={15} className={ICON} aria-hidden="true" />}
            {done.text}
          </p>
        ) : null}
        {confirm && !(boxOver && block !== base) ? (
          <ConfirmBox block={block} kind={confirm.kind} busy={busy} onYes={() => act(confirm.kind)} onNo={close} />
        ) : done?.kind === 'ok' ? null : (
          <div ref={opener}>
            <Actions block={block} url={url} ask={ask} onStop={() => setConfirm({ kind: 'stop' })} onEnd={() => setConfirm({ kind: 'end' })} onLink={showLink} shown={link?.role ?? null} panelId={panelId} onEdit={canEdit ? () => setEditing((v) => !v) : null} editing={editing} editId={editId} editOff={!!editOff} gone={gone} />
          </div>
        )}
        {link && !confirm && done?.kind !== 'ok' && (block.state === 'live' || block.state === 'ready') ? (
          <LinkPanel id={panelId} link={link} name={block.name} onOpenHere={() => void openHere(link.role)} onAgain={() => void showLink(link.role)} onClose={closeLink} />
        ) : null}
        {editOff && (
          <p role="status" className="flex items-start gap-2 text-[15px] text-zinc-300 sm:text-[13px]" data-edit-off>
            <AlertTriangle size={15} className={`${ICON} text-warn`} aria-hidden="true" />
            {editOff}
          </p>
        )}
      </div>
      <footer className="relative -mx-4 -mb-4 flex items-start gap-2 border-t border-hairline px-4 py-3 text-meta text-zinc-400 sm:-mx-[18px] sm:-mb-[18px] sm:px-[18px]" data-budget>
        <Zap size={13} className="mt-0.5 shrink-0" aria-hidden="true" />
        <span>{budgetLine(block)}</span>
      </footer>
    </section>
  );
  if (!editPanel) return card;
  // Desktop: the panel sits under the card, wider (design §7). Phone: it's a full-screen layer.
  return (
    <div className="flex flex-col gap-3" data-pocket-wrap>
      {card}
      <div id={editId}>{editPanel}</div>
    </div>
  );
};
