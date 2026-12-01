// Fake Split costs pocket for the guest page, answering in the shapes of Juno's split API (trip-split-kit/impl.md, which
// wins over design.md) inside pa1's v1 envelope. Codes starting with `split-` pick a scenario (server.mjs routes them
// here). The trip is Mira's Lisbon sample (settle.py): m1 Oleks (host), m2 Ana, m3 Ben, m4 Kai, m5 Zoe. The maths below
// is settle.py's, so the fake's numbers match the server's; the page itself only shows what it is given.

const iso = (d, h, m = 0) => new Date(Date.UTC(2026, 5, d, h, m)).toISOString();
const EUR = { code: 'EUR', symbol: '€', minor: 2, after: false };
const PLN = { code: 'PLN', symbol: ' zł', minor: 2, after: true };

const PEOPLE = [
  { id: 'm1', name: 'Oleks', avatar: 'brand', joined: true, host: true },
  { id: 'm2', name: 'Ana', avatar: 'visor', joined: true, host: false },
  { id: 'm3', name: 'Ben', avatar: 'beret', joined: true, host: false },
  { id: 'm4', name: 'Kai', avatar: 'antenna', joined: true, host: false },
  { id: 'm5', name: 'Zoe', avatar: 'horns', joined: true, host: false },
];
const ALL = PEOPLE.map((p) => p.id);
const LISBON = [
  ['Taxi from the airport', 3850, 'm4', ALL, iso(12, 9)],
  ['Airbnb, 3 nights', 61200, 'm1', ALL, iso(12, 13)],
  ['Groceries', 4723, 'm4', ALL, iso(12, 18)],
  ['Tram 28', 3180, 'm2', ['m2', 'm3', 'm4'], iso(13, 10)],
  ['Pastéis de nata', 1240, 'm2', ALL, iso(13, 11)],
  ['Dinner at Taberna', 14350, 'm3', ALL, iso(13, 20)],
  ['Fado tickets', 10000, 'm3', ['m1', 'm3', 'm5'], iso(14, 19)],
  ['Train to Sintra', 5400, 'm5', ['m2', 'm3', 'm4', 'm5'], iso(14, 9)],
].map(([what, cents, paid_by, split, at], i) => ({ id: `c${i + 1}`, what, cents, paid_by, split: [...split], added_by: paid_by, added_at: at, edited_by: null, edited_at: null, rev: 1, client_id: null }));

// ---------- settle.py ----------
function shares(cents, paidBy, split) {
  const list = ALL.filter((id) => split.includes(id));
  const base = Math.floor(cents / list.length);
  const rem = cents - base * list.length;
  const out = Object.fromEntries(list.map((id) => [id, base]));
  if (rem) {
    if (paidBy in out) out[paidBy] += rem;
    else for (const id of list.slice(0, rem)) out[id] += 1;
  }
  return out;
}
function balances(ids, costs, payments) {
  const b = Object.fromEntries(ids.map((id) => [id, { paid: 0, share: 0, sent: 0, received: 0 }]));
  for (const c of costs) {
    b[c.paid_by].paid += c.cents;
    for (const [id, s] of Object.entries(shares(c.cents, c.paid_by, c.split))) b[id].share += s;
  }
  for (const p of payments) {
    b[p.from].sent += p.cents;
    b[p.to].received += p.cents;
  }
  for (const id of ids) b[id].net = b[id].paid - b[id].share + b[id].sent - b[id].received;
  return b;
}
function settle(ids, b) {
  const owe = new Map(ids.filter((id) => b[id].net < 0).map((id) => [id, -b[id].net]));
  const get = new Map(ids.filter((id) => b[id].net > 0).map((id) => [id, b[id].net]));
  const out = [];
  for (const d of ids.filter((id) => owe.has(id))) {
    const c = ids.find((id) => get.get(id) === owe.get(d));
    if (c) {
      out.push([d, c, owe.get(d)]);
      get.delete(c);
      owe.delete(d);
    }
  }
  const big = (m) => [...m.keys()].reduce((a, k) => (m.get(k) > m.get(a) ? k : a));
  while (owe.size) {
    const d = big(owe);
    const c = big(get);
    const x = Math.min(owe.get(d), get.get(c));
    out.push([d, c, x]);
    owe.set(d, owe.get(d) - x);
    get.set(c, get.get(c) - x);
    if (!owe.get(d)) owe.delete(d);
    if (!get.get(c)) get.delete(c);
  }
  return out.sort((a, z) => ids.indexOf(a[0]) - ids.indexOf(z[0]) || ids.indexOf(a[1]) - ids.indexOf(z[1]));
}
const fmt = (c) => `€${(c / 100).toFixed(2).replace(/\B(?=(\d{3})+(?!\d))/g, ',')}`;

const copy = (x) => JSON.parse(JSON.stringify(x));

/** Scenarios, in the order the Chrome walk shoots them. `me` is the viewer's member id ('host' for no seat). */
export const splitScenarios = {
  join: { seated: false, people: PEOPLE.map((p) => (p.id === 'm2' || p.id === 'm5' ? { ...p, avatar: null, joined: false } : p)), joinAs: 'm2' },
  open: { seated: false, open_list: true, people: PEOPLE.slice(0, 3), costs: [], joinAs: 'new' },
  taken: { seated: false, people: PEOPLE.map((p) => (p.id === 'm5' ? { ...p, avatar: null, joined: false } : p)), joinError: { status: 409, error: 'name_taken', message: 'Ana has already joined, on another phone. If that was you, open your page with your PIN. If it wasn’t, tell Oleks.' } },
  empty: { seated: true, costs: [] },
  costs: { seated: true },
  host: { seated: true, me: 'm1' },
  locked: { seated: true, locked_at: iso(15, 18) },
  offline: { seated: true, addFails: 2 },
  changed: { seated: true, deleted: 'c3', notice: { kind: 'cost_deleted', text: 'Ben deleted "Groceries"' } },
  settleChanged: { seated: true, settleChanged: true, me: 'm4' },
  settled: { seated: true, payAll: true },
  zloty: { seated: true, currency: PLN },
  away: { down: true },
  // Asleep after the page knew the kit (info answered from a cache, say): the split page's own G21, not the shared one.
  awayLate: { down: true, infoUp: true, seated: true },
  ended: { seated: true, payAll: true, ended: true },
  endedOpen: { seated: true, ended: true, paid: 1 },
};

export class SplitBox {
  constructor(name, { code = name } = {}) {
    const key = name.replace(/^split-/, '').replace(/--\d+$/, '');
    this.s = splitScenarios[key];
    this.code = code;
    this.version = 1;
    this.n = 100;
    this.notices = [];
    this.seen = new Map();
    if (!this.s) return;
    this.people = copy(this.s.people ?? PEOPLE);
    this.costs = copy(this.s.costs ?? LISBON).filter((c) => c.id !== this.s.deleted).reverse();
    this.payments = [];
    this.locked_at = this.s.locked_at ?? null;
    this.me = this.s.seated ? (this.s.me ?? 'm2') : null;
    this.addFails = this.s.addFails ?? 0;
    if (this.s.notice) this.notices.push({ id: 3, at: iso(15, 10), ...this.s.notice });
    const ids = this.people.map((p) => p.id);
    const pay = this.s.payAll ? Infinity : (this.s.paid ?? 0);
    for (const [from, to, cents] of settle(ids, balances(ids, this.costs, [])).slice(0, pay)) this.payments.push({ id: `p${this.payments.length + 1}`, from, to, cents, marked_by: from, at: iso(15, 9 + this.payments.length, 20) });
  }
  ids() {
    return this.people.map((p) => p.id);
  }
  view() {
    const ids = this.ids();
    const b = balances(ids, this.costs, this.payments);
    const me = this.me;
    const isHost = me === 'm1';
    const ended = !!this.s.ended;
    const open = !ended && !this.locked_at;
    return {
      currency: this.s.currency ?? EUR,
      open_list: !!this.s.open_list,
      locked_at: this.locked_at,
      ended,
      me,
      is_host: isHost,
      can: { add: open, lock: isHost && !ended, edit_any: isHost && open },
      members: this.people.map((p) => ({ ...p, ...b[p.id], in_costs: this.costs.filter((c) => c.split.includes(p.id) || c.paid_by === p.id).length })),
      costs: this.costs.map((c) => ({ ...c, shares: shares(c.cents, c.paid_by, c.split), mine: c.added_by === me, can_edit: open && (c.added_by === me || isHost), client_id: undefined })),
      settle: settle(ids, b).map(([from, to, cents]) => ({ from, to, cents, can_mark: !ended && (from === me || to === me || isHost) })),
      payments: this.payments.map((p) => ({ ...p, can_undo: !ended && (p.marked_by === me || isHost) })),
      total: { cents: this.costs.reduce((a, c) => a + c.cents, 0), count: this.costs.length },
      notices: this.notices.slice(-10),
    };
  }
  lobby() {
    return { currency: this.s.currency ?? EUR, open_list: !!this.s.open_list, host: 'Oleks', members: this.people.map(({ id, name, joined, avatar, host }) => ({ id, name, joined, avatar, host })), locked_at: this.locked_at, ended: !!this.s.ended };
  }
  env(seated = true) {
    const mine = seated && this.me;
    const m = mine ? this.people.find((p) => p.id === this.me) : null;
    return {
      api: 'pocket/1',
      version: this.version,
      viewer: mine ? (this.me === 'm1' ? 'host' : 'guest') : 'anyone',
      pocket: {
        code: this.code, kit: 'split', title: 'Lisbon trip', state: this.s.ended ? 'ended' : 'open', opens_at: null, closes_at: null,
        ended_at: this.s.ended ? iso(16, 12) : null, expires_at: this.s.ended ? new Date(Date.UTC(2026, 6, 16, 12)).toISOString() : null,
        players: null, max_players: null, needs_pin: true, retention: { kind: 'after_end', days: 30 },
      },
      ...(mine ? { me: { id: `pl-${m.id}`, name: m.name, avatar: m.avatar, team: null, notices: [] } } : {}),
      view: mine ? this.view() : this.lobby(),
    };
  }
  /** A push from server.mjs: a function edits the box (someone else adds a cost, deletes one). */
  set(fn) {
    if (typeof fn === 'function') fn(this);
    this.version++;
  }
  handle(path, body = {}, { seated = true } = {}) {
    const [what, query] = path.split('?');
    const err = (status, error, extra = {}) => ({ status, body: { error, message: extra.message ?? 'Fake split box.', ...(extra.extra ? { extra: extra.extra } : {}) } });
    if (!this.s) return err(404, 'not_found');
    if (this.s.down && !(this.s.infoUp && what.startsWith('info'))) return err(503, 'host_offline');
    const mine = seated && this.me;
    if (what === 'state') {
      if (!mine) return err(401, 'signed_out');
      const since = Number(new URLSearchParams(query).get('since'));
      if (since && since === this.version) return { status: 204, body: null };
      return { status: 200, body: this.env() };
    }
    if (what === 'info') return { status: 200, body: this.env(false) };
    if (this.s.ended) return err(410, 'ended');
    if (what === 'join') {
      if (this.s.joinError) return err(this.s.joinError.status, this.s.joinError.error, this.s.joinError);
      if (!/^\d{4}$/.test(body.pin ?? '')) return err(400, 'pin_required', { message: 'Pick a 4-digit PIN.' });
      const name = String(body.name ?? '').trim();
      if (name === 'Oleks') return err(403, 'host_seat', { message: "That's Oleks's place. Oleks opens it from kwant." });
      let p = this.people.find((x) => x.name.toLowerCase() === name.toLowerCase());
      if (p?.joined) return err(409, 'name_taken', { message: `${p.name} has already joined, on another phone. If that was you, open your page with your PIN. If it wasn’t, tell Oleks.` });
      if (!p && !this.s.open_list) return err(403, 'not_on_list', { message: "That name isn't on the trip. Ask Oleks to add you." });
      if (!p) {
        p = { id: `m${this.people.length + 1}`, name, avatar: null, joined: false, host: false };
        this.people.push(p);
      }
      Object.assign(p, { joined: true, avatar: body.avatar ?? 'visor' });
      this.me = p.id;
      this.version++;
      return { status: 201, body: this.env() };
    }
    if (what === 'rejoin') {
      const p = this.people.find((x) => x.name.toLowerCase() === String(body.name ?? '').trim().toLowerCase() && x.joined && !x.host);
      if (!p) return err(404, 'no_such_player');
      if (!/^\d{4}$/.test(body.pin ?? '')) return err(401, 'wrong_pin', { message: "That name and PIN don't match.", tries_left: 4 });
      this.me = p.id;
      this.version++;
      return { status: 200, body: this.env() };
    }
    if (what !== 'action') return err(404, 'not_found');
    if (!mine) return err(401, 'signed_out');
    const b = body.body ?? {};
    const open = !this.locked_at;
    const now = new Date().toISOString();
    switch (body.name) {
      case 'add_cost': {
        if (!open) return err(409, 'locked', { message: 'Oleks locked the trip.' });
        if (this.addFails > 0) {
          this.addFails--;
          return err(503, 'host_offline');
        }
        // Idempotent on client_id: a resend gets the same trip back, never a second cost.
        if (b.client_id && this.costs.some((c) => c.client_id === b.client_id)) return { status: 200, body: this.env() };
        const what = String(b.what ?? '').trim();
        if (!what) return err(400, 'what_empty');
        const cents = Math.round(Number(String(b.amount ?? '').replace(',', '.')) * 100);
        if (!cents) return err(400, 'amount_bad');
        const split = ALL.filter((id) => (b.split ?? []).includes(id));
        if (!split.length) return err(400, 'split_empty');
        this.costs.unshift({ id: `c${++this.n}`, what, cents, paid_by: b.paid_by, split, added_by: this.me, added_at: now, edited_by: null, edited_at: null, rev: 1, client_id: b.client_id ?? null });
        break;
      }
      case 'edit_cost': {
        const c = this.costs.find((x) => x.id === b.id);
        if (!c) return err(404, 'gone');
        if (b.rev !== c.rev) return err(409, 'changed', { extra: { cost: { ...c, shares: shares(c.cents, c.paid_by, c.split), mine: c.added_by === this.me, can_edit: true } } });
        if (b.what) c.what = b.what;
        if (b.amount) c.cents = Math.round(Number(String(b.amount).replace(',', '.')) * 100);
        if (b.paid_by) c.paid_by = b.paid_by;
        if (b.split) c.split = ALL.filter((id) => b.split.includes(id));
        Object.assign(c, { rev: c.rev + 1, edited_by: this.me, edited_at: now });
        break;
      }
      case 'delete_cost': {
        const i = this.costs.findIndex((x) => x.id === b.id);
        if (i < 0) return err(404, 'gone');
        if (!open) return err(409, 'locked');
        this.costs.splice(i, 1);
        break;
      }
      case 'mark_paid': {
        const ids = this.ids();
        const lines = settle(ids, balances(ids, this.costs, this.payments));
        if (this.s.settleChanged && !this.changedOnce) {
          // Someone marked another line first, and the greedy pass re-paired the rest (impl.md open question 4).
          this.changedOnce = true;
          const [f, t, x] = lines[0];
          this.payments.push({ id: `p${++this.n}`, from: f, to: t, cents: x, marked_by: f, at: now });
          // split.rs words: the payee hears "<who> marked paid: <amount> to you"; nobody else outside the line hears anything.
          if (t === this.me) this.notices.push({ id: ++this.n, kind: 'paid', text: `${this.people.find((p) => p.id === f).name} marked paid: ${fmt(x)} to you`, at: now });
          this.version++;
          const fresh = settle(ids, balances(ids, this.costs, this.payments)).map(([from, to, cents]) => ({ from, to, cents, can_mark: from === this.me || to === this.me }));
          return err(409, 'settle_changed', { message: 'The list just changed: someone changed a cost or marked a payment. Here it is again.', extra: { settle: fresh } });
        }
        if (!lines.some(([f, t, x]) => f === b.from && t === b.to && x === b.cents)) return err(409, 'settle_changed', { extra: { settle: lines.map(([from, to, cents]) => ({ from, to, cents, can_mark: true })) } });
        this.payments.push({ id: `p${++this.n}`, from: b.from, to: b.to, cents: b.cents, marked_by: this.me, at: now });
        break;
      }
      case 'undo_paid': {
        const i = this.payments.findIndex((p) => p.id === b.payment_id);
        if (i < 0) return err(404, 'gone');
        this.payments.splice(i, 1);
        break;
      }
      default:
        return err(400, 'bad_action', { message: 'Unknown action.' });
    }
    this.version++;
    return { status: 200, body: this.env() };
  }
}

/** Split scenario names in the order the Chrome walk shoots them. */
export const splitOrder = Object.keys(splitScenarios);
