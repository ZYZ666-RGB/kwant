// Split costs' guest view (trip-split-kit/impl.md "view" and "lobby", which win over design.md), read from one Pocket
// API v1 state: pocket and the seat from pa1, the kit's view or lobby from split.rs. Values are copied or left out,
// never worked out; anything with the wrong shape is dropped, so junk from the box can't draw a wrong screen. The two
// numbers the page makes itself are the typed amount (read the way the server reads it) and the live share preview
// while a cost is being typed (design G6/G7); both are only shown, never sent.

export interface Currency {
  code: string;
  symbol: string;
  minor: number;
  after: boolean;
}

export interface Member {
  id: string;
  name: string;
  /** "brand" for the host seat before a player is attached, a creature name, or null (not joined). */
  avatar: string | null;
  joined: boolean;
  host: boolean;
  paid: number;
  share: number;
  sent: number;
  received: number;
  net: number;
  in_costs: number;
}

export interface Cost {
  id: string;
  what: string;
  cents: number;
  paid_by: string;
  split: string[];
  shares: Record<string, number>;
  added_by: string;
  added_at: string;
  edited_by: string | null;
  edited_at: string | null;
  mine: boolean;
  can_edit: boolean;
  rev: number;
}

export interface SettleLine {
  from: string;
  to: string;
  cents: number;
  can_mark: boolean;
}

export interface Payment {
  id: string;
  from: string;
  to: string;
  cents: number;
  marked_by: string;
  at: string;
  can_undo: boolean;
}

export interface Notice {
  id: number;
  kind: 'paid' | 'cost_deleted';
  text: string;
  at: string;
}

export interface SplitView {
  title: string;
  /** Who hosts the trip (the lobby's `host`, else the host member's name). */
  host: string;
  currency: Currency;
  open_list: boolean;
  locked_at: string | null;
  ended: boolean;
  /** When the trip's names and costs go (pa1's expires_at), if the box said. */
  expires_at?: string;
  /** pa1's seat on this phone: without it the page is the lobby. */
  seated: boolean;
  needs_pin: boolean;
  me: string | null;
  is_host: boolean;
  can: { add: boolean; lock: boolean; edit_any: boolean };
  members: Member[];
  costs: Cost[];
  settle: SettleLine[];
  payments: Payment[];
  total: { cents: number; count: number } | null;
  notices: Notice[];
}

export type Screen = 'join' | 'trip' | 'ended';

type Obj = Record<string, unknown>;
const obj = (x: unknown): Obj | undefined => (x && typeof x === 'object' && !Array.isArray(x) ? (x as Obj) : undefined);
const str = (x: unknown): string | undefined => (typeof x === 'string' ? x : undefined);
const int = (x: unknown): number | undefined => (typeof x === 'number' && Number.isSafeInteger(x) ? x : undefined);
const bool = (x: unknown): boolean => x === true;
const arr = (x: unknown): unknown[] => (Array.isArray(x) ? x : []);
const when = (x: unknown): string | null => {
  const s = str(x);
  return s && !Number.isNaN(new Date(s).getTime()) ? s : null;
};

export const EUR: Currency = { code: 'EUR', symbol: '€', minor: 2, after: false };

export function currencyFrom(x: unknown): Currency {
  const c = obj(x);
  const code = str(c?.code);
  const symbol = str(c?.symbol);
  const minor = int(c?.minor);
  if (!c || !code || symbol === undefined || minor === undefined || minor < 0 || minor > 3) return EUR;
  return { code, symbol, minor, after: bool(c.after) };
}

function memberFrom(x: unknown): Member | undefined {
  const m = obj(x);
  const id = str(m?.id);
  const name = str(m?.name)?.trim();
  if (!m || !id || !name) return undefined;
  const n = (k: string) => int(m[k]) ?? 0;
  const av = str(m.avatar) ?? null;
  return { id, name, avatar: av, joined: bool(m.joined), host: bool(m.host), paid: n('paid'), share: n('share'), sent: n('sent'), received: n('received'), net: n('net'), in_costs: n('in_costs') };
}

function costFrom(x: unknown, ids: Set<string>): Cost | undefined {
  const c = obj(x);
  const id = str(c?.id);
  const what = str(c?.what)?.trim();
  const cents = int(c?.cents);
  const paid_by = str(c?.paid_by);
  if (!c || !id || !what || cents === undefined || cents <= 0 || !paid_by || !ids.has(paid_by)) return undefined;
  const split = arr(c.split).filter((s): s is string => typeof s === 'string' && ids.has(s));
  if (!split.length) return undefined;
  const shares: Record<string, number> = {};
  const sh = obj(c.shares);
  for (const s of split) {
    const v = int(sh?.[s]);
    if (v !== undefined) shares[s] = v;
  }
  return {
    id, what, cents, paid_by, split, shares,
    added_by: str(c.added_by) ?? '',
    added_at: when(c.added_at) ?? '',
    edited_by: str(c.edited_by) ?? null,
    edited_at: when(c.edited_at),
    mine: bool(c.mine),
    can_edit: bool(c.can_edit),
    rev: int(c.rev) ?? 1,
  };
}

/** One cost from a 409 `changed` reply's `extra.cost`, read like the view's. */
export function oneCost(x: unknown, members: Member[]): Cost | undefined {
  return costFrom(x, new Set(members.map((m) => m.id)));
}

/** `extra.settle` from a 409 `settle_changed` (or the view's own list), read like the view's. */
export function settleFrom(x: unknown, ids: Set<string>): SettleLine[] {
  const out: SettleLine[] = [];
  for (const s of arr(x)) {
    const o = obj(s);
    const from = str(o?.from);
    const to = str(o?.to);
    const cents = int(o?.cents);
    if (o && from && to && ids.has(from) && ids.has(to) && cents !== undefined && cents > 0) out.push({ from, to, cents, can_mark: bool(o.can_mark) });
  }
  return out;
}

/** Reads one v1 state into the page's view: the full trip for a seat, the lobby before one. */
export function splitFrom(json: unknown): { view: SplitView; version?: number } | undefined {
  const j = obj(json);
  const v = obj(j?.view);
  if (!j || !v) return undefined;
  const pocket = obj(j.pocket);
  const seat = obj(j.me);
  const members = arr(v.members).map(memberFrom).filter((m): m is Member => !!m);
  const ids = new Set(members.map((m) => m.id));
  const meId = str(v.me);
  // A kit view without pa1's seat is no seat: the cookie player is (a host's own page has a seat too).
  const seated = !!seat && (meId === undefined || ids.has(meId) || v.me === null) && Array.isArray(v.costs);
  const hostName = str(v.host)?.trim() || members.find((m) => m.host)?.name || '';
  const ended = bool(v.ended) || str(pocket?.state) === 'ended';
  const total = obj(v.total);
  const tc = int(total?.cents);
  const tn = int(total?.count);
  const can = obj(v.can);
  const view: SplitView = {
    title: str(pocket?.title)?.trim() || '',
    host: hostName,
    currency: currencyFrom(v.currency),
    open_list: bool(v.open_list),
    locked_at: when(v.locked_at),
    ended,
    expires_at: when(pocket?.expires_at) ?? undefined,
    seated,
    needs_pin: pocket?.needs_pin !== false,
    me: seated && meId && ids.has(meId) ? meId : null,
    is_host: seated && bool(v.is_host),
    can: { add: seated && !ended && bool(can?.add), lock: seated && !ended && bool(can?.lock), edit_any: seated && !ended && bool(can?.edit_any) },
    members,
    costs: seated ? arr(v.costs).map((c) => costFrom(c, ids)).filter((c): c is Cost => !!c) : [],
    settle: seated ? settleFrom(v.settle, ids) : [],
    payments: seated
      ? arr(v.payments)
          .map((x) => {
            const p = obj(x);
            const id = str(p?.id);
            const from = str(p?.from);
            const to = str(p?.to);
            const cents = int(p?.cents);
            if (!p || !id || !from || !to || !ids.has(from) || !ids.has(to) || cents === undefined) return undefined;
            return { id, from, to, cents, marked_by: str(p.marked_by) ?? '', at: when(p.at) ?? '', can_undo: !ended && bool(p.can_undo) };
          })
          .filter((p): p is Payment => !!p)
      : [],
    total: seated && tc !== undefined && tn !== undefined ? { cents: tc, count: tn } : null,
    notices: seated
      ? arr(v.notices)
          .map((x) => {
            const n = obj(x);
            const id = int(n?.id);
            const kind = str(n?.kind);
            const text = str(n?.text)?.trim();
            if (!n || id === undefined || (kind !== 'paid' && kind !== 'cost_deleted') || !text) return undefined;
            return { id, kind, text, at: when(n.at) ?? '' } as Notice;
          })
          .filter((n): n is Notice => !!n)
      : [],
  };
  return { view, version: int(j.version) };
}

export function screenOf(v: SplitView): Screen {
  if (v.ended) return 'ended';
  return v.seated ? 'trip' : 'join';
}

// ---------- money ----------

/** settle.py's `fmt`: thousands `,`, decimal `.`, U+2212 for a minus; the symbol carries its own space. */
export function money(cents: number, cur: Currency, sign: '' | '+' = ''): string {
  const c = Math.abs(cents);
  const scale = 10 ** cur.minor;
  const whole = Math.floor(c / scale).toString().replace(/\B(?=(\d{3})+(?!\d))/g, ',');
  const n = cur.minor > 0 ? `${whole}.${String(c % scale).padStart(cur.minor, '0')}` : whole;
  const pre = cents < 0 ? '−' : sign === '+' && cents > 0 ? '+' : '';
  return pre + (cur.after ? n + cur.symbol : cur.symbol + n);
}

/** The words for a currency in labels ("euros"). Unknown codes stay as their code. */
const WORDS: Record<string, string> = {
  EUR: 'euros', USD: 'dollars', GBP: 'pounds', CHF: 'francs', PLN: 'złoty', UAH: 'hryvnias', CZK: 'koruna', SEK: 'kronor',
  NOK: 'kroner', DKK: 'kroner', HUF: 'forints', JPY: 'yen', CAD: 'Canadian dollars', AUD: 'Australian dollars',
};
export const currencyWords = (cur: Currency): string => WORDS[cur.code] ?? cur.code;

/** The most one cost can be (split.rs MAX_MINOR). */
export const MAX_MINOR = 100_000_000;

export type AmountErr = 'amount_empty' | 'amount_bad' | 'amount_zero' | 'amount_too_big';

/** split.rs `parse_amount`, so the preview and the page's own error match what the box will say. */
export function parseAmount(raw: string, cur: Currency): { cents: number } | { error: AmountErr } {
  const s = raw.replace(/\s|[€$£¥₴]|CHF|zł|Kč|kr|Ft|CA|A(?=\$)/gu, '');
  if (!s) return { error: 'amount_empty' };
  if (s.includes('.') && s.includes(',')) return { error: 'amount_bad' };
  let cents: number;
  if (cur.minor === 0) {
    if (!/^\d{1,9}$/.test(s)) return { error: 'amount_bad' };
    cents = Number(s);
  } else {
    const m = s.match(/^(\d{1,7})(?:[.,](\d{1,2}))?$/);
    if (!m) return { error: 'amount_bad' };
    cents = Number(m[1]) * 10 ** cur.minor + (m[2] ? Number(m[2].padEnd(cur.minor, '0')) : 0);
  }
  if (cents === 0) return { error: 'amount_zero' };
  if (cents > MAX_MINOR) return { error: 'amount_too_big' };
  return { cents };
}

/** settle.py's `shares`, only for the preview while typing: the box works out the real ones. */
export function previewShares(cents: number, paidBy: string, split: string[], order: string[]): Record<string, number> {
  const list = order.filter((id) => split.includes(id));
  const out: Record<string, number> = {};
  if (!list.length || cents <= 0) return out;
  const base = Math.floor(cents / list.length);
  const rem = cents - base * list.length;
  for (const id of list) out[id] = base;
  if (rem) {
    if (paidBy in out) out[paidBy] += rem;
    else for (const id of list.slice(0, rem)) out[id] += 1;
  }
  return out;
}
