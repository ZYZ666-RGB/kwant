// Split costs' guest page (trip-split-kit, design.md G1-G22), on Juno's split API (impl.md, which wins for data).
// Loaded as its own chunk when the pocket's kit is `split`; the other kits' screens are untouched. Plain DOM, no
// framework; text goes in as text only. Every amount shown is the server's, formatted with the trip's currency, except
// the share preview while a cost is typed (design G6/G7, worked out the way the server will, never sent).
import { Api, Env, Fail, Live } from '../api';
import { AVATARS, h, Kid } from '../dom';
import { CREATURE_NAMES } from '../art';
import { clock } from '../app';
import { PinInput, Problem } from '../santa/pin';
import { cap, costErr, Field, hostOf, hostsOf, joinErr, paymentsHead, paymentsLeft, splitWords, whoMayMark } from './copy';
import { bot, face, Mood, sIcon } from './look';
import { clientId, Outbox, Pending, Store } from './outbox';
import { Cost, currencyWords, Member, money, oneCost, parseAmount, previewShares, Screen, screenOf, SettleLine, settleFrom, splitFrom, SplitView } from './view';

/** Without a socket the page asks `state` every 5 s: balances move when anyone adds a cost. */
export const POLL_SPLIT_MS = 5_000;
const INFO_MS = 10_000;
/** G19: a cost that didn't reach the trip is tried again this often (and at once when the computer is back). */
/** The server's 409 settle_changed words (split.rs, Mira's copy fix 3), used when the reply carries none. */
const SETTLE_CHANGED = 'The list just changed: someone changed a cost or marked a payment. Here it is again.';
export const RESEND_S = 20;
const TOAST_MS = 4000;
/** G22: the read-only list shows this many costs before "Show all". */
const ENDED_LIST = 5;

export type SplitEnv = Env & {
  now: () => number;
  setInterval: (f: () => void, ms: number) => number;
  clearInterval: (id: number) => void;
  /** localStorage when the browser allows it: the kept cost, the seen notices. */
  store?: Store | null;
};

type Tab = 'costs' | 'balances' | 'settle';
type Shown = Screen | 'away' | 'removed' | 'missing' | 'loading' | 'cost' | 'form';
type JoinDraft = { pick: string; name: string; avatar: string; pin: string };
type BackDraft = { name: string; pin: string };

interface Form {
  /** The cost being changed, or null for a new one. */
  edit: string | null;
  rev: number;
  what: string;
  amount: string;
  paid_by: string;
  split: string[];
  /** A new cost's id: the same on every resend of it (G19), fresh for the next one. */
  client_id: string;
  err: { field: Field; text: string } | null;
  busy: boolean;
  /** G19: kept on this phone, waiting for the computer. */
  waiting: boolean;
  /** 409 changed: what the cost says now, in words; what the guest typed stays. */
  changed: string;
}

type Sheet = { kind: 'delete'; id: string } | { kind: 'paid'; line: SettleLine } | null;

export class SplitApp {
  view: SplitView | null = null;
  readonly api: Api<SplitView>;
  readonly outbox: Outbox;
  private live: Live<SplitView>;
  private root: HTMLElement;
  private sig = '';
  private away: { secs: number; tries: number; left: number } | null = null;
  private awayTick = 0;
  private infoTimer = 0;
  private toastTimer = 0;
  private resendTick = 0;
  private gone: 'removed' | 'missing' | null = null;
  private hadSeat = false;
  private rejoin = false;
  private taken = '';
  private jd: JoinDraft = { pick: '', name: '', avatar: '', pin: '' };
  private bd: BackDraft = { name: '', pin: '' };
  private problem: Problem | null = null;
  private busy = '';
  tab: Tab = 'costs';
  /** The cost open on its own page (G9/G11/G12), or ''. */
  private open = '';
  form: Form | null = null;
  private sheet: Sheet = null;
  /** Where focus goes back to when a sheet or page closes. */
  private back = '';
  /** G20 and settle_changed: a plain status line (role status), until the guest closes it. */
  band: { lead: string; tail: string; settle?: true } | null = null;
  private toast = '';
  private resendIn = 0;
  private showAll = false;
  private seenKey = '';
  private seen = 0;
  private sending = false;
  private sheetFresh = false;

  constructor(root: HTMLElement, private env: SplitEnv, readonly code: string) {
    this.root = root;
    this.api = new Api<SplitView>(env, code, splitFrom);
    this.outbox = new Outbox(env.store);
    this.live = new Live<SplitView>(env, this.api, {
      view: (v) => this.show(v),
      away: (secs, tries) => this.goAway(secs, tries),
      back: () => this.comeBack(),
      gone: (status, error) => void this.onGone(status, error),
    });
    this.live.pollMs = POLL_SPLIT_MS;
  }

  /** The page's public facts first, then `state` finds out whether this phone has a seat. */
  async start(boot?: unknown): Promise<void> {
    const b = boot ? this.api.take(boot) : undefined;
    if (b) this.show(b);
    else this.paint();
    if (b?.seated) return this.seated();
    const r = await this.api.state();
    if (r.ok && r.view) {
      this.show(r.view);
      if (r.view.seated) this.seated();
    } else if (!r.ok && (r.status === 0 || r.status >= 500)) this.live.start();
    else if (!r.ok && r.status === 401) {
      if (!b) {
        const i = await this.api.info();
        if (i.ok && i.view) this.show(i.view);
        else if (!i.ok && i.status > 0 && i.status < 500) return this.onGone(i.status, i.error);
      }
      this.watchInfo();
    } else if (!r.ok) await this.onGone(r.status, r.error);
  }

  stop(): void {
    this.live.stop();
    this.env.clearInterval(this.awayTick);
    this.env.clearInterval(this.resendTick);
    this.env.clearTimeout(this.infoTimer);
    this.env.clearTimeout(this.toastTimer);
  }

  /** The phone woke or came back online: ask the box again and send the kept cost. */
  wake(): void {
    if (this.gone || !this.view?.seated) return;
    this.live.now();
    void this.resend();
  }

  private seated(): void {
    this.live.start();
    void this.resend();
  }

  // ---------- incoming ----------

  show(v: SplitView): void {
    if (this.gone) return;
    const had = this.view;
    this.view = v;
    if (v.seated) {
      this.hadSeat = true;
      this.rejoin = false;
      this.taken = '';
      const who = v.me ?? 'host';
      this.outbox.open(this.code, who);
      this.readSeen(who);
      this.notices(v, !!had?.seated);
      // A cost kept from an earlier visit (G19 then a reload): the form comes back filled, and it goes again.
      const p = this.outbox.item;
      if (p && !this.form && !v.ended) this.form = this.fromPending(p, true);
    }
    if (this.open && !v.costs.some((c) => c.id === this.open)) this.closeCost();
    if (this.form?.edit && !v.costs.some((c) => c.id === this.form!.edit)) this.form = null;
    if (this.sheet?.kind === 'delete' && !v.costs.some((c) => c.id === (this.sheet as { id: string }).id)) this.sheet = null;
    if (v.ended || !v.can.add) {
      if (this.form && !this.form.edit && !v.ended && v.locked_at) this.form.err = { field: 'form', text: this.lockedWords(v) };
    }
    if (v.ended) {
      this.endLive();
      this.form = null;
      this.sheet = null;
      this.open = '';
    }
    this.paint();
  }

  /** G20: a notice the box keeps for this viewer (someone deleted a cost you were in, marked a payment you're in). */
  private notices(v: SplitView, looking: boolean): void {
    const fresh = v.notices.filter((n) => n.id > this.seen);
    if (!fresh.length) return;
    const n = fresh.reduce((a, b) => (b.id > a.id ? b : a));
    const typing = !!this.form;
    // The settle_changed band already says the list moved, and why it matters to this guest: the paid notice that
    // caused it is counted as seen, not drawn over it.
    if (!this.band?.settle) this.band = {
      lead: n.kind === 'cost_deleted' ? `${n.text}${looking ? ' while you were looking.' : '.'}` : `${n.text}.`,
      tail: [n.kind === 'cost_deleted' ? 'Your balance is updated.' : 'The list is updated for everyone.', typing ? 'Nothing you typed was lost.' : ''].filter(Boolean).join(' '),
    };
    this.seen = Math.max(...v.notices.map((x) => x.id));
    try {
      this.env.store?.setItem(this.seenKey, String(this.seen));
    } catch {
      /* not kept: shown again after a reload */
    }
  }

  private readSeen(who: string): void {
    const key = `kp-split-seen:${this.code}:${who}`;
    if (key === this.seenKey) return;
    this.seenKey = key;
    this.seen = 0;
    try {
      this.seen = Number(this.env.store?.getItem(key)) || 0;
    } catch {
      this.seen = 0;
    }
  }

  private async onGone(status: number, error?: string): Promise<void> {
    if (status === 401 || error === 'signed_out') {
      this.live.stop();
      this.away = null;
      this.env.clearInterval(this.awayTick);
      if (this.hadSeat) this.rejoin = true;
      const i = await this.api.info();
      if (i.ok && i.view) {
        this.show(i.view);
        this.watchInfo();
      } else if (!i.ok && (i.status === 0 || i.status >= 500)) this.live.start();
      else if (!i.ok && i.status !== 401) await this.onGone(i.status, i.error);
      return;
    }
    if (status === 410 || error === 'ended') return this.ended();
    if (status === 403 && error === 'not_member') {
      // The host took this person off the trip: the seat is gone, the page goes back to the list.
      this.hadSeat = false;
      return this.onGone(401, 'signed_out');
    }
    if (status === 403 || error === 'removed') this.end('removed');
    else if (status === 404 || error === 'not_found') this.end('missing');
  }

  /** 410 ended (G22): the last view, closed. The delete date stays the server's. */
  private async ended(): Promise<void> {
    this.endLive();
    const s = await this.api.state();
    if (s.ok && s.view) return this.show({ ...s.view, ended: true });
    if (this.view) return this.show({ ...this.view, ended: true });
    const i = await this.api.info();
    if (i.ok && i.view) this.show({ ...i.view, ended: true });
    else this.end('missing');
  }

  private endLive(): void {
    this.live.stop();
    this.env.clearTimeout(this.infoTimer);
    this.env.clearInterval(this.awayTick);
    this.env.clearInterval(this.resendTick);
    this.away = null;
  }

  private end(why: 'removed' | 'missing'): void {
    this.endLive();
    this.gone = why;
    this.paint();
  }

  /** Before a seat there is no socket: the public facts are read again every 10 s (names joining, an end). */
  private watchInfo(): void {
    this.env.clearTimeout(this.infoTimer);
    this.infoTimer = this.env.setTimeout(async () => {
      if (this.view?.seated || this.gone) return;
      const i = await this.api.info();
      if (this.view?.seated || this.gone) return;
      if (i.ok && i.view) this.show(i.view);
      else if (!i.ok && i.status > 0 && i.status < 500) return void this.onGone(i.status, i.error);
      if (!this.view?.ended) this.watchInfo();
    }, INFO_MS);
  }

  private goAway(secs: number, tries: number): void {
    this.away = { secs, tries, left: secs };
    this.env.clearInterval(this.awayTick);
    this.awayTick = this.env.setInterval(() => {
      if (!this.away) return;
      this.away.left = Math.max(0, this.away.left - 1);
      const t = this.root.querySelector('[data-away]');
      if (t) t.textContent = this.awayLine();
    }, 1000);
    this.paint();
  }

  private comeBack(): void {
    this.away = null;
    this.env.clearInterval(this.awayTick);
    this.paint();
    void this.resend();
  }

  tryNow = (): void => {
    this.live.now();
    void this.resend();
  };

  // ---------- names ----------

  private member(id: string): Member | undefined {
    return this.view?.members.find((m) => m.id === id);
  }

  /** "You" for this viewer, the host's name for "host", else the member's name. */
  private who(id: string, capital = true): string {
    const v = this.view;
    if (v?.me && id === v.me) return capital ? 'You' : 'you';
    if (id === 'host') return v?.host || (capital ? 'The host' : 'the host');
    return this.member(id)?.name ?? '';
  }

  private host(): string {
    return hostOf(this.view?.host ?? '');
  }

  /** The host mid-sentence, named once: "Oleks (the host)", or "the host" with no host seat (split.rs host_ref). */
  private hostRef(): string {
    const n = this.view?.host;
    return n ? `${n} (the host)` : 'the host';
  }

  private isHostTag(tag: string): boolean {
    return tag === 'host' || !!this.member(tag)?.host;
  }

  /** Who may change a cost, naming the host once (split.rs not_yours). */
  private whoMayChange(addedBy: string): string {
    return this.isHostTag(addedBy) ? `Only ${this.hostRef()} can change this cost.` : `Only ${this.who(addedBy)} (who added it) or ${this.hostRef()} can change this cost.`;
  }

  private lockedWords(v: SplitView): string {
    return `${cap(hostOf(v.host))} locked the trip: no new costs or changes. Settle up below.`;
  }

  // ---------- the cost form (G6-G8, G19) ----------

  /** "+ Add a cost": a fresh form with a fresh client_id; the payer is this guest, everyone ticked. */
  openAdd = (from = 'add'): void => {
    const v = this.view;
    if (!v?.can.add) return;
    this.back = from;
    this.form = {
      edit: null, rev: 0, what: '', amount: '', paid_by: v.me ?? v.members[0]?.id ?? '', split: v.members.map((m) => m.id),
      client_id: clientId(this.env.now()), err: null, busy: false, waiting: false, changed: '',
    };
    this.paint(true);
    this.focus('#sp-what');
  };

  private openEdit(c: Cost): void {
    const cur = this.view!.currency;
    this.back = 'edit';
    this.form = {
      edit: c.id, rev: c.rev, what: c.what, amount: money(c.cents, cur).replace(cur.symbol, '').replace(/,/g, '').trim(), paid_by: c.paid_by, split: [...c.split],
      client_id: '', err: null, busy: false, waiting: false, changed: '',
    };
    this.paint(true);
    this.focus('#sp-what');
  }

  private fromPending(p: Pending, waiting: boolean): Form {
    return { edit: null, rev: 0, what: p.what, amount: p.amount, paid_by: p.paid_by, split: [...p.split], client_id: p.client_id, err: null, busy: false, waiting, changed: '' };
  }

  closeForm = (): void => {
    if (this.form?.waiting) return;
    this.form = null;
    this.paint(true);
    this.focus(this.back === 'edit' ? '[data-edit]' : '[data-add]');
  };

  /** Checks what the box would refuse anyway, in the page's words, then sends. */
  async save(): Promise<void> {
    const f = this.form;
    const v = this.view;
    if (!f || !v || f.busy || f.waiting) return;
    const what = f.what.trim();
    const amt = parseAmount(f.amount, v.currency);
    if (!what) return this.fieldErr(costErr('what_empty', v.currency));
    if ([...what].length > 60) return this.fieldErr(costErr('what_long', v.currency));
    if ('error' in amt) return this.fieldErr(costErr(amt.error, v.currency));
    if (!f.split.length) return this.fieldErr(costErr('split_empty', v.currency));
    f.err = null;
    f.changed = '';
    if (f.edit) return this.saveEdit(f, what);
    const p: Pending = { client_id: f.client_id, what, amount: f.amount.trim(), paid_by: f.paid_by, split: [...f.split] };
    f.busy = true;
    this.paint();
    await this.post(p);
  }

  /** One add_cost. 200 closes the form; no answer keeps it on this phone (G19); a refusal says why under the field. */
  private async post(p: Pending): Promise<void> {
    const r = await this.api.act('add_cost', { ...p });
    const f = this.form;
    if (f) f.busy = false;
    if (r.ok) {
      this.outbox.drop();
      this.env.clearInterval(this.resendTick);
      this.form = null;
      this.tab = 'costs';
      this.open = '';
      this.say(`Added: ${p.what}`);
      if (r.view) this.show(r.view);
      else this.live.now();
      this.paint(true);
      this.focus('[data-add]');
      return;
    }
    if (r.status === 0 || r.status >= 500) return this.wait(p);
    this.outbox.drop();
    this.env.clearInterval(this.resendTick);
    if (f) f.waiting = false;
    if (r.status === 410 || r.error === 'ended') return this.ended();
    if (r.status === 401 || r.error === 'signed_out') return this.onGone(401, 'signed_out');
    if (r.error === 'not_member') return this.onGone(403, 'not_member');
    if (r.error === 'locked') {
      if (f) f.err = { field: 'form', text: this.lockedWords(this.view!) };
      this.live.now();
      return this.paint(true);
    }
    this.fieldErr(costErr(r.error, this.view!.currency, r.message));
  }

  /** G19: kept on this phone with its client_id; tried again every 20 s and when the computer is back. */
  private wait(p: Pending): void {
    this.outbox.keep(p);
    if (!this.form) this.form = this.fromPending(p, true);
    this.form.waiting = true;
    this.resendIn = RESEND_S;
    this.env.clearInterval(this.resendTick);
    this.resendTick = this.env.setInterval(() => {
      this.resendIn = Math.max(0, this.resendIn - 1);
      const t = this.root.querySelector('[data-retry]');
      if (t) t.textContent = this.retryLine();
      if (this.resendIn === 0) void this.resend();
    }, 1000);
    this.paint(true);
  }

  /** The kept cost goes again with the same client_id, so the trip never gets it twice. */
  async resend(): Promise<void> {
    const p = this.outbox.item;
    if (this.sending || !p || !this.view?.seated || this.view.ended) return;
    this.sending = true;
    if (this.form) this.form.busy = true;
    this.resendIn = RESEND_S;
    try {
      await this.post(p);
    } finally {
      this.sending = false;
    }
  }

  private retryLine(): string {
    return this.resendIn > 0 ? `Trying again in ${this.resendIn} s.` : 'Trying again now.';
  }

  private async saveEdit(f: Form, what: string): Promise<void> {
    const v = this.view!;
    const c = v.costs.find((x) => x.id === f.edit);
    if (!c) return;
    const body: Record<string, unknown> = { id: c.id, rev: f.rev };
    const amt = parseAmount(f.amount, v.currency);
    if (what !== c.what) body.what = what;
    if (!('error' in amt) && amt.cents !== c.cents) body.amount = f.amount.trim();
    if (f.paid_by !== c.paid_by) body.paid_by = f.paid_by;
    if (f.split.join() !== c.split.join()) body.split = f.split;
    if (Object.keys(body).length === 2) {
      this.form = null;
      this.paint(true);
      return this.focus('[data-edit]');
    }
    f.busy = true;
    this.paint();
    const r = await this.api.act('edit_cost', body);
    f.busy = false;
    if (r.ok) {
      this.form = null;
      this.say(`Saved: ${what}`);
      if (r.view) this.show(r.view);
      else this.live.now();
      this.paint(true);
      return this.focus('[data-edit]');
    }
    if (r.status === 0 || r.status >= 500) return this.fieldErr({ field: 'form', text: `Couldn't reach ${hostsOf(v.host)} computer. Your changes are still here: try again in a moment.` });
    if (r.status === 410 || r.error === 'ended') return this.ended();
    if (r.status === 401 || r.error === 'signed_out') return this.onGone(401, 'signed_out');
    if (r.error === 'gone') {
      this.form = null;
      this.open = '';
      this.band = { lead: `"${c.what}" was deleted while you were changing it.`, tail: 'Your balance is updated.' };
      this.live.now();
      return this.paint(true);
    }
    if (r.error === 'changed') {
      // Someone changed it first: their version is the base now; what this guest typed stays in the form.
      const now = oneCost((r.body?.extra as Record<string, unknown> | undefined)?.cost ?? r.body?.cost, v.members);
      if (now) {
        f.rev = now.rev;
        f.changed = `${this.who(now.edited_by ?? now.added_by)} changed "${now.what}" while you were editing: it says ${money(now.cents, v.currency)}, paid by ${this.who(now.paid_by, false)}.`;
      }
      this.live.now();
      return this.paint(true);
    }
    if (r.error === 'locked') return this.fieldErr({ field: 'form', text: this.lockedWords(v) });
    if (r.error === 'not_yours') return this.fieldErr({ field: 'form', text: r.message ?? this.whoMayChange(v.costs.find((c) => c.id === f.edit)?.added_by ?? 'host') });
    this.fieldErr(costErr(r.error, v.currency, r.message));
  }

  private fieldErr(e: { field: Field; text: string }): void {
    if (this.form) this.form.err = e;
    this.paint(true);
    const at = { what: '#sp-what', amount: '#sp-amt', split: '[data-split] input', paid_by: '[data-payers] input:checked', form: '[data-save]' }[e.field];
    this.focus(at);
  }

  // ---------- cost page, delete, settle ----------

  private openCost(id: string): void {
    this.open = id;
    this.back = `[data-cost="${id}"]`;
    this.paint(true);
    this.focus('#sp-cost-h');
  }

  private closeCost = (): void => {
    const back = this.back;
    this.open = '';
    this.paint(true);
    this.focus(back);
  };

  private openSheet(s: Sheet, from: string): void {
    this.sheet = s;
    this.sheetFresh = true;
    this.back = from;
    this.paint(true);
    this.focus('#sp-sheet-h');
  }

  closeSheet = (): void => {
    this.sheet = null;
    this.paint(true);
    this.focus(this.back);
  };

  private async del(id: string): Promise<void> {
    const c = this.view?.costs.find((x) => x.id === id);
    if (!c || this.busy) return;
    this.busy = 'delete';
    this.paint();
    const r = await this.api.act('delete_cost', { id });
    this.busy = '';
    // 404 gone: someone deleted it first, which is what was asked.
    if (r.ok || r.error === 'gone') {
      this.sheet = null;
      this.open = '';
      this.say(`Deleted: ${c.what}`);
      if (r.ok && r.view) this.show(r.view);
      else this.live.now();
      this.paint(true);
      return this.focus('[data-add], [data-tab="costs"]');
    }
    this.sheet = null;
    if (r.status === 410 || r.error === 'ended') return this.ended();
    if (r.status === 401 || r.error === 'signed_out') return this.onGone(401, 'signed_out');
    this.band = { lead: "That cost wasn't deleted.", tail: r.status === 0 || r.status >= 500 ? `Couldn't reach ${hostsOf(this.view!.host)} computer. Try again in a moment.` : (r.message ?? '') };
    this.paint(true);
  }

  private async markPaid(line: SettleLine): Promise<void> {
    if (this.busy) return;
    this.busy = 'paid';
    this.paint();
    const r = await this.api.act('mark_paid', { from: line.from, to: line.to, cents: line.cents });
    this.busy = '';
    this.sheet = null;
    if (r.ok) {
      if (r.view) this.show(r.view);
      else this.live.now();
      this.paint(true);
      return this.focus('[data-undo], [data-tab="settle"]');
    }
    if (r.error === 'settle_changed') return this.settleChanged(r);
    if (r.status === 410 || r.error === 'ended') return this.ended();
    if (r.status === 401 || r.error === 'signed_out') return this.onGone(401, 'signed_out');
    this.band = { lead: 'Not marked paid.', tail: r.status === 0 || r.status >= 500 ? `Couldn't reach ${hostsOf(this.view!.host)} computer. Try again in a moment.` : (r.message ?? '') };
    this.paint(true);
  }

  /** 409 settle_changed (impl.md open question 4): marking one line can reshuffle the others. Not a failure: the
   * list is drawn again from the reply's `extra.settle`, and a fresh state follows. */
  private settleChanged(r: Fail): void {
    const v = this.view;
    if (!v) return;
    const extra = (r.body?.extra as Record<string, unknown> | undefined) ?? r.body;
    const list = settleFrom(extra?.settle, new Set(v.members.map((m) => m.id)));
    this.view = { ...v, settle: list };
    this.band = { lead: r.message || SETTLE_CHANGED, tail: 'Nothing was marked paid.', settle: true };
    this.live.now();
    this.paint(true);
    this.focus('[data-band]');
  }

  private async undo(id: string): Promise<void> {
    if (this.busy) return;
    this.busy = 'undo';
    this.paint();
    const r = await this.api.act('undo_paid', { payment_id: id });
    this.busy = '';
    if (r.ok || r.error === 'gone') {
      this.say('Undone: not marked paid any more');
      if (r.ok && r.view) this.show(r.view);
      else this.live.now();
      this.paint(true);
      return this.focus('[data-tab="settle"]');
    }
    if (r.status === 410 || r.error === 'ended') return this.ended();
    this.band = { lead: 'Not undone.', tail: r.status === 0 || r.status >= 500 ? `Couldn't reach ${hostsOf(this.view!.host)} computer. Try again in a moment.` : (r.message ?? '') };
    this.paint(true);
  }

  private say(text: string): void {
    this.toast = text;
    this.env.clearTimeout(this.toastTimer);
    this.toastTimer = this.env.setTimeout(() => {
      this.toast = '';
      this.root.querySelector('.toast')?.remove();
    }, TOAST_MS);
  }

  private focus(sel: string): void {
    if (!sel) return;
    this.root.querySelector<HTMLElement>(sel)?.focus();
  }

  // ---------- drawing ----------

  screenNow(): Shown {
    if (this.gone) return this.gone;
    const v = this.view;
    if (!v) return this.away ? 'away' : 'loading';
    const s = screenOf(v);
    if (this.away && s === 'join') return 'away';
    if (s === 'trip' && this.form) return 'form';
    if (s === 'trip' && this.open) return 'cost';
    return s;
  }

  /** Draws the screen when something it shows changed. Typing never redraws; focus and caret survive. */
  paint(force = false): void {
    const scr = this.screenNow();
    const f = this.form ? { ...this.form, what: 0, amount: 0 } : null;
    const sig = JSON.stringify([scr, this.view, this.problem, this.busy, this.rejoin, this.taken, this.tab, this.open, f, this.sheet, this.band, this.toast, this.away?.tries, this.showAll, this.jd.pick, this.jd.avatar]);
    if (!force && sig === this.sig) return;
    this.sig = sig;
    const active = document.activeElement as HTMLInputElement | null;
    const k = active?.getAttribute?.('data-k');
    const sel = k && typeof active?.selectionStart === 'number' ? [active.selectionStart, active.selectionEnd ?? active.selectionStart] : null;
    const y = typeof window !== 'undefined' ? window.scrollY : 0;
    const sheet = scr === 'trip' || scr === 'cost' ? this.drawSheet() : [];
    const page = h(
      'main',
      { class: `g split s-${scr}`, 'data-screen': scr },
      scr === 'form' || scr === 'cost' ? null : this.bar(scr),
      this.body(scr),
      this.dock(scr),
      scr === 'form' ? null : this.madeWith(),
      this.toast ? h('div', { class: 'toast', role: 'status' }, this.toast) : null,
      sheet,
    );
    if (sheet.length) for (const el of page.children) if (!sheet.includes(el as HTMLElement)) el.setAttribute('inert', '');
    this.sheetFresh = false;
    this.root.replaceChildren(page);
    if (k) {
      const el = this.root.querySelector<HTMLInputElement>(`[data-k="${k}"]`);
      if (el && !el.disabled) {
        el.focus({ preventScroll: true });
        if (sel && el.type === 'text') el.setSelectionRange?.(sel[0], sel[1]);
      }
    }
    if (!force && typeof window !== 'undefined' && window.scrollY !== y) window.scrollTo?.(0, y);
  }

  private body(scr: Shown): HTMLElement {
    const v = this.view;
    const host = this.host();
    switch (scr) {
      case 'loading':
        return this.message(bot(96, 'thinking'), 'Opening…', '');
      case 'removed':
        return this.message(bot(96), "You've been taken off this trip", `${cap(host)} took you off it. Ask ${host} if that's a mistake.`);
      case 'missing':
        return this.message(bot(96), 'Nothing here', "This link doesn't open a pocket app any more. Check the link with the person who sent it.");
      case 'away':
        return this.awayScreen();
      case 'join':
        return this.rejoin ? this.backForm(v!) : this.join(v!);
      case 'trip':
        return this.trip(v!);
      case 'form':
        return this.costForm(v!);
      case 'cost':
        return this.costPage(v!);
      case 'ended':
        return this.endedPage(v!);
    }
  }

  private bar(scr: Shown): HTMLElement {
    const v = this.view;
    const me = v?.me ? this.member(v.me) : undefined;
    let right: Kid = '';
    if (v && scr === 'join') right = h('span', { class: 'muted tab' }, `${v.currency.symbol.trim()} · ${v.members.length} ${v.members.length === 1 ? 'person' : 'people'}`);
    else if (v && me) right = h('span', { class: 'barme' }, face(me, 22), h('span', { class: 'muted' }, me.name));
    else if (v?.is_host) right = h('span', { class: 'hosttag' }, 'Host');
    return h('header', { class: 'bar' }, bot(28), h('b', null, v?.title ?? ''), h('span', { class: 'sp' }), right);
  }

  private madeWith(): HTMLElement {
    return h('footer', { class: 'madewith' }, 'made with ', h('a', { href: 'https://kwant.si', rel: 'noopener noreferrer', target: '_blank' }, 'kwant'));
  }

  private message(art: HTMLElement, title: string, lead: string, ...more: Kid[]): HTMLElement {
    return h('div', { class: 'body mid' }, h('div', { class: 'qmwrap' }, art), h('h2', null, title), lead ? h('p', { class: 'lead' }, lead) : null, ...more);
  }

  private awayLine(): string {
    const a = this.away;
    if (!a) return '';
    return `${a.tries > 1 ? `Tried ${a.tries} times. ` : ''}Trying again in ${a.left} s.`;
  }

  private awayScreen(): HTMLElement {
    const host = this.view?.host ?? '';
    const btn = h('button', { type: 'button', class: 'gbtn ghost', 'data-try': '' }, 'Try now');
    btn.addEventListener('click', this.tryNow);
    return this.message(
      bot(96, 'thinking'),
      `${cap(hostsOf(host))} computer is asleep`,
      'The trip lives on it, so the page waits until it wakes up. Nothing is lost.',
      h('p', { class: 'soft center', 'data-away': '', role: 'status' }, this.awayLine()),
      btn,
    );
  }

  private keep(text: string): HTMLElement {
    return h('div', { class: 'keep', 'data-keep': '' }, sIcon('lock'), h('span', null, text));
  }

  private keepLine(v: SplitView): string {
    return `Kept on ${hostsOf(v.host)} computer while the trip is on, then 30 days. Names and costs only.`;
  }

  private problemBox(): HTMLElement | null {
    const p = this.problem;
    if (!p) return null;
    return h('div', { class: 'notice plain', role: 'alert', 'data-problem': '' }, sIcon('warn'), h('span', null, h('b', null, p.title), p.sub ? [h('br'), h('span', { class: 'soft' }, p.sub)] : null));
  }

  private linkButton(text: string, on: () => void, data: string): HTMLElement {
    const b = h('button', { type: 'button', class: 'linkbtn', [`data-${data}`]: '' }, text);
    b.addEventListener('click', on);
    return b;
  }

  // ---------- G1-G3 join ----------

  private hero(v: SplitView): HTMLElement {
    const sub = [v.host ? `Hosted by ${v.host}` : '', `costs in ${currencyWords(v.currency)}, split equally`].filter(Boolean).join(' · ');
    return h('div', { class: 'hero' }, bot(64), h('div', null, h('h1', { id: 'title' }, v.title), h('div', { class: 'soft sub' }, cap(sub))));
  }

  private join(v: SplitView): HTMLElement {
    const d = this.jd;
    const host = this.host();
    if (this.taken) return this.takenScreen(v);
    const used = new Set(v.members.map((m) => m.avatar).filter(Boolean));
    if (!d.avatar) d.avatar = AVATARS.find((a) => !used.has(a)) ?? AVATARS[0];
    const name = v.open_list ? d.name.trim() : (v.members.find((m) => m.id === d.pick)?.name ?? '');
    const busy = this.busy === 'join';
    const btn = h('button', { class: 'gbtn', type: 'submit', 'data-join': '', 'aria-busy': busy ? 'true' : null }, busy ? 'Opening…' : name ? `Join as ${name}` : 'Join the trip') as HTMLButtonElement;
    const ready = () => {
      const n = v.open_list ? d.name.trim() : d.pick;
      btn.disabled = busy || !n || (v.needs_pin && d.pin.length !== 4);
      if (v.open_list) btn.textContent = busy ? 'Opening…' : d.name.trim() ? `Join as ${d.name.trim()}` : 'Join the trip';
    };
    const joined = v.members.filter((m) => m.joined).length;
    let who: Kid;
    if (v.open_list) {
      const input = h('input', { id: 'sp-name', 'data-k': 'sp-name', class: 'input', type: 'text', maxlength: 20, autocomplete: 'given-name', autocapitalize: 'words', spellcheck: 'false', 'aria-describedby': 'sp-name-why', 'aria-invalid': this.problem?.field === 'name' ? 'true' : null }) as HTMLInputElement;
      input.value = d.name;
      input.addEventListener('input', () => {
        d.name = input.value;
        ready();
      });
      const inNow = v.members.filter((m) => m.joined);
      who = [
        inNow.length ? h('div', { class: 'already' }, h('div', { class: 'lbl' }, 'Already in'), h('ul', { class: 'faces' }, inNow.map((m) => h('li', null, face(m, 28), h('span', null, m.name))))) : null,
        h('div', null, h('label', { class: 'lbl', for: 'sp-name' }, 'Your first name'), input, h('p', { class: 'hint', id: 'sp-name-why' }, `${cap(host)} let people add their own name. Use the name the group knows you by.`)),
      ];
    } else {
      const tiles = v.members.map((m) => {
        const on = d.pick === m.id;
        const taken = m.joined;
        const t = h(
          'button',
          {
            type: 'button', role: 'radio', class: `nm-pick${on ? ' on' : ''}${taken ? ' taken' : ''}`, 'aria-checked': on ? 'true' : 'false',
            'aria-disabled': taken ? 'true' : null, tabindex: on || (!d.pick && m === v.members.find((x) => !x.joined)) ? 0 : -1, 'data-k': `sp-nm-${m.id}`, 'data-name': m.id,
          },
          face(m, 36),
          // Name over "joined": side by side, a 2-column tile at 390 px cut "Oleks" to "Olek…".
          h('span', { class: 'nt' }, h('span', { class: 'nm' }, m.name, m.host ? h('small', null, 'host') : null), taken ? h('small', { class: 'joined' }, 'joined') : null),
          on ? h('span', { class: 'tick', 'aria-hidden': 'true' }, sIcon('check')) : null,
        );
        t.addEventListener('click', () => {
          if (taken) return this.goRejoin(m.name);
          d.pick = m.id;
          this.problem = null;
          this.paint();
        });
        return t;
      });
      const group = h('div', { class: 'names', role: 'radiogroup', 'aria-labelledby': 'sp-who' }, tiles);
      group.addEventListener('keydown', (e) => this.arrows(e, group, '[role="radio"]:not([aria-disabled="true"])', (el) => el.click()));
      who = [
        h('div', { class: 'lbl' }, h('span', { id: 'sp-who' }, 'Who are you?'), h('small', null, `${joined} of ${v.members.length} joined`)),
        group,
        h('p', { class: 'hint' }, `Not on the list? Ask ${host} to add you.`),
      ];
    }
    const looks = AVATARS.map((a, i) => {
      const on = d.avatar === a;
      const b = h('button', { type: 'button', role: 'radio', class: `creature${on ? ' on' : ''}`, 'aria-checked': on ? 'true' : 'false', 'aria-label': CREATURE_NAMES[i], tabindex: on ? 0 : -1, 'data-k': `sp-av-${a}`, 'data-avatar': a }, face({ name: '', avatar: a, joined: true }, 44), on ? h('span', { class: 'tick', 'aria-hidden': 'true' }, sIcon('check')) : null);
      b.addEventListener('click', () => {
        d.avatar = a;
        this.paint();
      });
      return b;
    });
    const crow = h('div', { class: 'crow', role: 'radiogroup', 'aria-labelledby': 'sp-look' }, looks);
    crow.addEventListener('keydown', (e) => this.arrows(e, crow, '[role="radio"]', (el) => el.click()));
    const pin = v.needs_pin
      ? new PinInput('sp-pin', 'Pick a 4-digit PIN', (p) => {
          d.pin = p;
          ready();
        }, d.pin, this.problem?.field === 'pin', 'sp-pin-why')
      : null;
    ready();
    const form = h(
      'form',
      { class: 'body', novalidate: true, 'aria-labelledby': 'title' },
      this.keep(this.keepLine(v)),
      this.hero(v),
      who,
      h('div', null, h('div', { class: 'lbl', id: 'sp-look' }, 'Pick your look'), crow),
      pin ? h('div', null, h('label', { class: 'lbl', for: 'sp-pin' }, 'Pick a 4-digit PIN'), pin.el, h('p', { class: 'hint', id: 'sp-pin-why' }, `So only you can add costs as ${name || 'you'}, and change them. You'll need it on another phone.`)) : null,
      this.problemBox(),
      btn,
      h('p', { class: 'center' }, this.linkButton("I've joined before", () => this.goRejoin(''), 'to-rejoin')),
    );
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      void this.submitJoin();
    });
    return form;
  }

  /** Arrow keys move along a radiogroup (roving tabindex); Space and Enter pick. */
  private arrows(e: KeyboardEvent, group: HTMLElement, sel: string, pick: (el: HTMLElement) => void): void {
    const keys = ['ArrowRight', 'ArrowDown', 'ArrowLeft', 'ArrowUp'];
    if (!keys.includes(e.key)) return;
    const list = [...group.querySelectorAll<HTMLElement>(sel)];
    const i = list.indexOf(document.activeElement as HTMLElement);
    if (!list.length) return;
    e.preventDefault();
    const next = list[(i + (e.key === 'ArrowRight' || e.key === 'ArrowDown' ? 1 : -1) + list.length) % list.length];
    pick(next);
    this.root.querySelector<HTMLElement>(`[data-k="${next.getAttribute('data-k')}"]`)?.focus();
  }

  /** G3 name_taken: someone already joined as this name, here or on another phone. */
  private takenScreen(v: SplitView): HTMLElement {
    const n = this.taken;
    const host = this.host();
    const me = h('button', { type: 'button', class: 'gbtn', 'data-taken-me': '' }, `I'm ${n}: open my page`);
    me.addEventListener('click', () => this.goRejoin(n));
    const other = h('button', { type: 'button', class: 'gbtn ghost', 'data-taken-other': '' }, 'Pick another name');
    other.addEventListener('click', () => {
      this.taken = '';
      this.jd.pick = '';
      this.jd.name = '';
      this.problem = null;
      this.paint();
      this.focus(v.open_list ? '#sp-name' : '.names [tabindex="0"]');
    });
    return h(
      'div',
      { class: 'body' },
      this.keep(this.keepLine(v)),
      this.hero(v),
      h('div', { class: 'notice plain', role: 'alert', 'data-taken': '' }, sIcon('warn'), h('span', null, h('b', null, `${n} has already joined, on another phone.`), ` If that was you, open your page with your PIN. If it wasn't, tell ${host}.`)),
      me,
      other,
    );
  }

  private goRejoin(name: string): void {
    this.rejoin = true;
    this.taken = '';
    this.problem = null;
    this.bd = { name, pin: '' };
    this.paint();
    this.focus(name ? '#sp-bpin' : '#sp-bname');
  }

  async submitJoin(): Promise<void> {
    const d = this.jd;
    const v = this.view;
    if (!v || this.busy) return;
    const name = v.open_list ? d.name.trim() : (v.members.find((m) => m.id === d.pick)?.name ?? '');
    if (!name) return this.fail({ title: v.open_list ? 'Type your first name.' : 'Tap your name on the list.', field: 'name' });
    if (v.needs_pin && d.pin.length !== 4) return this.fail({ title: 'Pick a 4-digit PIN.', field: 'pin' });
    this.busy = 'join';
    this.problem = null;
    this.paint();
    const r = await this.api.join(v.needs_pin ? { name, avatar: d.avatar, pin: d.pin } : { name, avatar: d.avatar });
    this.busy = '';
    if (r.ok) {
      this.env.clearTimeout(this.infoTimer);
      this.jd = { pick: '', name: '', avatar: '', pin: '' };
      this.tab = 'costs';
      if (r.view) this.show(r.view);
      this.seated();
      return;
    }
    if (r.status === 410 || r.error === 'ended') return this.ended();
    if (r.status === 404) return void this.onGone(404, 'not_found');
    if (r.error === 'name_taken') {
      this.taken = name;
      this.paint(true);
      return this.focus('[data-taken-me]');
    }
    if (r.error === 'pin_required') d.pin = '';
    this.fail(joinErr(r, v.host));
  }

  private fail(p: Problem): void {
    this.problem = p;
    this.paint(true);
    const focus = p.field === 'name' ? '#sp-name, #sp-bname, .names [tabindex="0"]' : p.field === 'pin' ? '#sp-pin, #sp-bpin' : null;
    if (focus) this.focus(focus);
  }

  private backForm(v: SplitView): HTMLElement {
    const d = this.bd;
    const host = this.host();
    const busy = this.busy === 'rejoin';
    const btn = h('button', { class: 'gbtn', type: 'submit', 'data-rejoin': '', 'aria-busy': busy ? 'true' : null }, busy ? 'Opening…' : 'Open my page') as HTMLButtonElement;
    const ready = () => (btn.disabled = busy || !d.name.trim() || (v.needs_pin && d.pin.length !== 4));
    const name = h('input', { id: 'sp-bname', 'data-k': 'sp-bname', class: 'input', type: 'text', maxlength: 20, autocomplete: 'given-name', autocapitalize: 'words', spellcheck: 'false', 'aria-invalid': this.problem?.field === 'name' ? 'true' : null }) as HTMLInputElement;
    name.value = d.name;
    name.addEventListener('input', () => {
      d.name = name.value;
      ready();
    });
    const pin = v.needs_pin
      ? new PinInput('sp-bpin', 'Your PIN', (p) => {
          d.pin = p;
          ready();
        }, d.pin, this.problem?.field === 'pin')
      : null;
    ready();
    const form = h(
      'form',
      { class: 'body', novalidate: true, 'aria-labelledby': 'sp-back-h' },
      this.keep(this.keepLine(v)),
      this.hero(v),
      h('div', null, h('h2', { id: 'sp-back-h' }, 'Welcome back'), h('p', { class: 'soft' }, v.needs_pin ? 'Your first name and PIN open your page, on any phone.' : 'Your first name opens your page, on any phone.')),
      h('div', null, h('label', { class: 'lbl', for: 'sp-bname' }, 'Your first name'), name),
      pin ? h('div', null, h('label', { class: 'lbl', for: 'sp-bpin' }, 'Your PIN'), pin.el, h('p', { class: 'hint' }, `Forgot it? Ask ${host} to free your name.`)) : null,
      this.problemBox(),
      btn,
      h('p', { class: 'center' }, this.linkButton('New here? Pick your name', () => {
        this.rejoin = false;
        this.problem = null;
        this.paint();
      }, 'to-join')),
    );
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      void this.submitRejoin();
    });
    return form;
  }

  async submitRejoin(): Promise<void> {
    const d = this.bd;
    const v = this.view;
    if (!v || this.busy) return;
    const name = d.name.trim();
    if (!name) return this.fail({ title: 'Type your first name.', field: 'name' });
    this.busy = 'rejoin';
    this.problem = null;
    this.paint();
    const r = await this.api.call('rejoin', v.needs_pin ? { name, pin: d.pin } : { name });
    this.busy = '';
    if (r.ok) {
      this.env.clearTimeout(this.infoTimer);
      this.bd = { name: '', pin: '' };
      if (r.view) this.show(r.view);
      return this.seated();
    }
    if (r.status === 410) return this.ended();
    if (r.error === 'wrong_pin' || r.error === 'locked' || r.error === 'hard_locked') d.pin = '';
    if (r.error === 'no_such_player' || r.status === 404) return this.fail({ title: 'Nobody joined with that name yet.', sub: 'Check the spelling, or pick your name on the list.', field: 'name' });
    this.fail(joinErr(r, v.host));
  }

  // ---------- G4-G18 the trip ----------

  private trip(v: SplitView): HTMLElement {
    const tabs: [Tab, string][] = [['costs', 'Costs'], ['balances', 'Balances'], ['settle', 'Settle up']];
    const list = h(
      'div',
      { class: 'tabs', role: 'tablist', 'aria-label': 'Trip' },
      tabs.map(([t, label]) => {
        const on = this.tab === t;
        const b = h('button', { type: 'button', role: 'tab', id: `sp-tab-${t}`, 'aria-selected': on ? 'true' : 'false', 'aria-controls': 'sp-panel', tabindex: on ? 0 : -1, class: on ? 'on' : '', 'data-tab': t, 'data-k': `sp-tab-${t}` }, label);
        b.addEventListener('click', () => this.setTab(t));
        return b;
      }),
    );
    list.addEventListener('keydown', (e) => this.arrows(e, list, '[role="tab"]', (el) => el.click()));
    const panel = this.tab === 'costs' ? this.costsPanel(v) : this.tab === 'balances' ? this.balancesPanel(v) : this.settlePanel(v);
    return h(
      'div',
      { class: 'body' },
      v.locked_at ? this.lockedBand(v) : null,
      this.bandBox(),
      this.meSum(v),
      list,
      h('section', { id: 'sp-panel', role: 'tabpanel', 'aria-labelledby': `sp-tab-${this.tab}`, class: 'panel-s' }, panel),
    );
  }

  setTab(t: Tab): void {
    this.tab = t;
    this.paint();
  }

  private lockedBand(v: SplitView): HTMLElement {
    const d = v.locked_at ? new Date(v.locked_at).toLocaleDateString(undefined, { weekday: 'short', month: 'short', day: 'numeric' }) : '';
    return h('div', { class: 'locked-band', 'data-locked': '' }, sIcon('lock'), h('span', null, h('b', null, `${cap(this.host())} locked the trip`), `${d ? ` on ${d}` : ''}. No new costs or changes. Settle up below.`));
  }

  private bandBox(): HTMLElement | null {
    const b = this.band;
    if (!b) return null;
    const ok = h('button', { type: 'button', class: 'mbtn quiet', 'data-band-ok': '' }, 'OK');
    ok.addEventListener('click', () => {
      this.band = null;
      this.paint();
      this.focus('[data-tab].on');
    });
    return h('div', { class: 'notice plain band', role: 'status', tabindex: -1, 'data-band': '', 'data-k': 'band' }, h('span', null, h('b', null, b.lead), b.tail ? ` ${b.tail}` : ''), ok);
  }

  /** "You owe" / "You get back" / "You're square", the server's net. */
  private meSum(v: SplitView): HTMLElement | null {
    const me = v.me ? this.member(v.me) : undefined;
    const cur = v.currency;
    if (!me) return v.is_host ? h('div', { class: 'notice plain' }, h('span', null, "You're the host: you can change any cost. Everyone sees that you did.")) : null;
    const label = me.net < 0 ? 'You owe' : me.net > 0 ? 'You get back' : "You're square";
    const sub = [`You paid ${money(me.paid, cur)}`, `your share ${money(me.share, cur)}`, me.sent ? `sent ${money(me.sent, cur)}` : '', me.received ? `got ${money(me.received, cur)}` : ''].filter(Boolean).join(' · ');
    return h(
      'div',
      { class: 'me-sum', 'data-me-sum': '' },
      h('div', null, h('div', { class: 'k' }, label), h('div', { class: `v${me.net > 0 ? ' get' : ''}`, 'data-net': '' }, money(Math.abs(me.net), cur)), h('div', { class: 's' }, sub)),
      face(me, 56),
    );
  }

  private dayHead(iso: string): string {
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return '';
    return d.toLocaleDateString(undefined, { weekday: 'short', month: 'short', day: 'numeric' });
  }

  private costRow(c: Cost, v: SplitView, read = false): HTMLElement {
    const cur = v.currency;
    const payer = this.member(c.paid_by);
    const mine = v.me ? c.shares[v.me] : undefined;
    const inner: Kid[] = [
      payer ? face(payer, 36) : null,
      h('span', { class: 'w' }, h('b', null, c.what), h('span', { class: 'by' }, `${this.who(c.paid_by)} paid · ${splitWords(c.split, v.members, v.me)}`)),
      h('span', { class: 'amt' }, h('b', null, money(c.cents, cur)), v.me ? (mine !== undefined ? h('small', { class: 'mine' }, `you ${money(mine, cur)}`) : h('small', null, 'not you')) : null),
    ];
    if (read) return h('li', { class: 'cost ro' }, inner);
    const b = h('button', { type: 'button', class: 'cost', 'data-cost': c.id, 'data-k': `sp-cost-${c.id}` }, inner);
    b.addEventListener('click', () => this.openCost(c.id));
    return h('li', null, b);
  }

  /** Costs grouped by the phone's own day, newest first (the server's order). */
  private costList(v: SplitView, costs: Cost[], read = false): Kid[] {
    const out: Kid[] = [];
    let day = '';
    let ul: HTMLElement | null = null;
    for (const c of costs) {
      const d = this.dayHead(c.added_at);
      if (!ul || d !== day) {
        day = d;
        out.push(h('h3', { class: 'day' }, d));
        ul = h('ul', { class: 'costs' });
        out.push(ul);
      }
      ul.append(this.costRow(c, v, read));
    }
    return out;
  }

  private moneyNote(): HTMLElement {
    return h('p', { class: 'nomoney' }, sIcon('coins'), h('span', null, h('b', null, 'kwant only does the maths.'), ' Nobody pays through kwant: people pay each other their usual way, then mark it paid here.'));
  }

  private costsPanel(v: SplitView): Kid {
    if (!v.costs.length)
      return h(
        'div',
        { class: 'empty', 'data-empty': '' },
        h('div', { class: 'empty-art' }, sIcon('receipt')),
        h('h2', null, 'No costs yet'),
        h('p', { class: 'soft' }, v.locked_at ? 'The trip is locked, so no costs can be added.' : "Paid for something for the group? Add it here. Everyone's balance updates at once."),
        this.moneyNote(),
      );
    return [this.costList(v, v.costs), v.total ? h('p', { class: 'soft total' }, `${v.total.count} ${v.total.count === 1 ? 'cost' : 'costs'} · ${money(v.total.cents, v.currency)} in all`) : null];
  }

  private balancesPanel(v: SplitView): Kid {
    const cur = v.currency;
    const max = Math.max(1, ...v.members.map((m) => Math.abs(m.net)));
    const rows = v.members.map((m) => {
      const val = m.net > 0 ? `${money(m.net, cur, '+')} gets back` : m.net < 0 ? `${money(-m.net, cur)} owes` : 'square';
      const bar = h('i', { class: m.net > 0 ? 'get' : 'owe' });
      // The bar's length is the net against the largest one (CSSOM, as the pocket CSP allows no style attribute).
      bar.style.setProperty('--w', String(Math.abs(m.net) / max));
      const sub = [`paid ${money(m.paid, cur)}`, `share ${money(m.share, cur)}`, m.sent ? `sent ${money(m.sent, cur)}` : '', m.received ? `got ${money(m.received, cur)}` : ''].filter(Boolean).join(' · ');
      return h(
        'li',
        { class: `bal${m.id === v.me ? ' me' : ''}`, 'data-bal': m.id },
        face(m, 36),
        h('div', { class: 'mid' }, h('div', { class: 'top' }, h('span', { class: 'nm' }, m.id === v.me ? 'You' : m.name), h('span', { class: `v${m.net > 0 ? ' get' : ''}` }, val)), h('div', { class: 'bar2', 'aria-hidden': 'true' }, m.net ? bar : null), h('div', { class: 'sub' }, sub)),
      );
    });
    return [h('ul', { class: 'bals' }, rows), h('p', { class: 'soft small' }, `Gets back: paid more than their share. Owes: paid less. It always adds up to ${money(0, cur)}.`)];
  }

  private payLine(l: SettleLine, v: SplitView): HTMLElement {
    const cur = v.currency;
    const from = this.member(l.from);
    const to = this.member(l.to);
    const iAm = v.me === l.from ? 'from' : v.me === l.to ? 'to' : '';
    const fromW = this.who(l.from);
    const toW = this.who(l.to, false);
    const txt = h('p', { class: 'txt' }, `${fromW} ${iAm === 'from' ? 'pay' : 'pays'} ${toW} `, h('b', null, money(l.cents, cur)));
    let act: Kid;
    if (l.can_mark && !v.ended) {
      const label = iAm === 'from' ? `I paid ${to?.name ?? ''}` : iAm === 'to' ? `Got it from ${from?.name ?? ''}` : 'Mark paid';
      const b = h('button', { type: 'button', class: `mbtn${iAm ? ' primary' : ' quiet'}`, 'data-mark': `${l.from}-${l.to}`, 'data-k': `sp-mark-${l.from}-${l.to}` }, sIcon('check'), label);
      b.addEventListener('click', () => this.openSheet({ kind: 'paid', line: l }, `[data-mark="${l.from}-${l.to}"]`));
      act = b;
    } else {
      const hostIn = !!(from?.host || to?.host);
      act = h('p', { class: 'st' }, whoMayMark(from?.name ?? '', to?.name ?? '', v.host, hostIn));
    }
    return h('li', { class: `pay${iAm ? ' me' : ''}`, 'data-pay': `${l.from}-${l.to}` }, h('div', { class: 'who' }, from ? face(from, 28) : null, h('span', { class: 'ar', 'aria-hidden': 'true' }, sIcon('arrow')), to ? face(to, 28) : null, h('span', { class: 'amt' }, money(l.cents, cur))), txt, act);
  }

  private settlePanel(v: SplitView): Kid {
    const cur = v.currency;
    const out: Kid[] = [];
    if (!v.settle.length) {
      const square = v.members.every((m) => m.net === 0);
      out.push(
        h(
          'div',
          { class: 'square', 'data-square': '' },
          h('div', { class: 'faces-row', 'aria-hidden': 'true' }, v.members.filter((m) => m.joined).map((m) => face(m, 36))),
          h('h2', null, square ? 'Everyone is square' : 'Nothing to settle'),
          // The one holo on this panel: earned once every line was marked paid and everyone is square.
          square && v.payments.length ? this.holo() : null,
          h('p', { class: 'soft' }, !v.costs.length ? 'Nothing to settle yet: no costs so far.' : v.payments.length ? `All ${v.payments.length} ${v.payments.length === 1 ? 'payment is' : 'payments are'} marked paid.${v.ended ? ` The trip has ended; ${this.host()} got the summary in kwant.` : v.locked_at ? '' : ` When ${this.host()} locks the trip, it ends and ${this.host()} gets the summary in kwant.`}` : 'Everyone paid their share already.'),
        ),
      );
    } else {
      // The viewer's own lines first; the rest in the server's order.
      const mine = v.settle.filter((l) => v.me && (l.from === v.me || l.to === v.me));
      const rest = v.settle.filter((l) => !mine.includes(l));
      out.push(h('h2', { class: 'phd' }, v.payments.length ? paymentsLeft(v.settle.length) : paymentsHead(v.settle.length)));
      out.push(h('ul', { class: 'pays' }, [...mine, ...rest].map((l) => this.payLine(l, v))));
    }
    if (v.payments.length) {
      out.push(h('h3', { class: 'day' }, 'Marked paid'));
      out.push(
        h(
          'ul',
          { class: 'pays' },
          v.payments.map((p) => {
            const undo = p.can_undo && !v.ended ? h('button', { type: 'button', class: 'linkbtn', 'data-undo': p.id }, 'Undo') : null;
            undo?.addEventListener('click', () => void this.undo(p.id));
            const by = p.marked_by === v.me ? 'you' : this.who(p.marked_by, false);
            return h(
              'li',
              { class: 'pay done', 'data-paid': p.id },
              h('p', { class: 'txt' }, `${this.who(p.from)} paid ${this.who(p.to, false)} `, h('b', null, money(p.cents, cur))),
              h('p', { class: 'st ok' }, `Marked paid by ${by}${p.at ? ` · ${this.whenWords(p.at)}` : ''}`, undo ? [' · ', undo] : null),
            );
          }),
        ),
      );
    }
    out.push(this.payNote(v));
    if (v.ended && v.expires_at) out.push(this.deleteLine(v));
    return out;
  }

  /** The `.nomoney` note: kwant never moves money. */
  private payNote(v: SplitView): HTMLElement {
    const mine = v.settle.find((l) => l.from === v.me);
    const to = mine ? this.member(mine.to)?.name : '';
    return h('p', { class: 'nomoney' }, sIcon('coins'), h('span', null, h('b', null, 'kwant never moves money.'), to ? ` Pay ${to} your usual way (cash, bank transfer, a payment app), then tap "I paid ${to}". The list updates for everyone.` : ' People pay each other their usual way (cash, bank transfer, a payment app), then mark it paid here. The list updates for everyone.'));
  }

  private holo(): HTMLElement {
    return h('div', { class: 'stk' }, h('span', { class: 'kw-sticker kw-sticker-holo', 'data-sticker': 'holo' }, sIcon('check'), h('span', null, 'All settled')));
  }

  private whenWords(iso: string): string {
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return '';
    return `${d.toLocaleDateString(undefined, { weekday: 'short', month: 'short', day: 'numeric' })} at ${clock(iso)}`;
  }

  private deleteLine(v: SplitView): HTMLElement {
    const d = v.expires_at ? new Date(v.expires_at).toLocaleDateString(undefined, { weekday: 'short', month: 'short', day: 'numeric', year: 'numeric' }) : '';
    return h('p', { class: 'keep', 'data-delete-on': '' }, sIcon('lock'), h('span', null, d ? `Names and costs are deleted on ${d}.` : 'Names and costs are deleted 30 days after the trip ends.'));
  }

  private dock(scr: Shown): HTMLElement | null {
    const v = this.view;
    if (scr !== 'trip' || !v) return null;
    let b: HTMLElement | null = null;
    if (this.tab === 'costs' && v.can.add) {
      b = h('button', { type: 'button', class: 'gbtn', 'data-add': '' }, sIcon('plus'), 'Add a cost');
      b.addEventListener('click', () => this.openAdd());
    } else if (this.tab === 'costs' && v.locked_at && v.settle.length) {
      b = h('button', { type: 'button', class: 'gbtn', 'data-to-settle': '' }, 'Settle up');
      b.addEventListener('click', () => this.setTab('settle'));
    } else if (this.tab === 'balances' && v.settle.length) {
      b = h('button', { type: 'button', class: 'gbtn ghost', 'data-to-settle': '' }, 'See who pays whom');
      b.addEventListener('click', () => this.setTab('settle'));
    }
    return b ? h('div', { class: 'dock' }, b) : null;
  }

  // ---------- G6-G8, G19 the form ----------

  private costForm(v: SplitView): HTMLElement {
    const f = this.form!;
    const cur = v.currency;
    const off = f.waiting || f.busy;
    const close = h('button', { type: 'button', class: 'ib', 'aria-label': f.edit ? 'Close without saving' : 'Close, nothing is added', 'data-close': '', disabled: f.waiting }, sIcon('x', 'pi x7'));
    close.addEventListener('click', this.closeForm);
    const err = (field: Field) => (f.err?.field === field ? h('p', { class: 'field-err', role: 'alert', id: `sp-err-${field}` }, sIcon('warn'), h('span', null, f.err.text)) : null);
    const bad = (field: Field) => (f.err?.field === field ? 'true' : null);

    const what = h('input', { id: 'sp-what', 'data-k': 'sp-what', class: 'input', type: 'text', maxlength: 60, autocomplete: 'off', autocapitalize: 'sentences', enterkeyhint: 'next', disabled: f.waiting, 'aria-invalid': bad('what'), 'aria-describedby': f.err?.field === 'what' ? 'sp-err-what' : null }) as HTMLInputElement;
    what.value = f.what;
    what.addEventListener('input', () => (f.what = what.value));

    const amt = h('input', { id: 'sp-amt', 'data-k': 'sp-amt', type: 'text', inputmode: 'decimal', autocomplete: 'off', enterkeyhint: 'done', disabled: f.waiting, 'aria-invalid': bad('amount'), 'aria-describedby': f.err?.field === 'amount' ? 'sp-err-amount' : 'sp-eq' }) as HTMLInputElement;
    amt.value = f.amount;
    amt.addEventListener('input', () => {
      f.amount = amt.value;
      this.preview(v);
    });
    const sym = h('span', { class: 'cur', 'aria-hidden': 'true' }, cur.symbol.trim());
    const money_ = h('div', { class: `money${f.err?.field === 'amount' ? ' warn' : ''}` }, cur.after ? null : sym, amt, cur.after ? sym : null);

    const payers = v.members.map((m) => {
      const on = f.paid_by === m.id;
      const input = h('input', { type: 'radio', name: 'sp-paid', class: 'vh', value: m.id, checked: on, disabled: off, 'data-k': `sp-paid-${m.id}` }) as HTMLInputElement;
      input.addEventListener('change', () => {
        f.paid_by = m.id;
        this.paint();
      });
      return h('label', { class: `payer${on ? ' on' : ''}` }, input, face(m, 28), h('span', null, m.id === v.me ? 'You' : m.name));
    });

    const all = f.split.length === v.members.length;
    const toggle = h('button', { type: 'button', class: 'lnk', 'data-tick-all': '', disabled: off }, all ? 'Untick all' : 'Tick everyone');
    toggle.addEventListener('click', () => {
      f.split = all ? [] : v.members.map((m) => m.id);
      this.paint();
    });
    const rows = v.members.map((m) => {
      const on = f.split.includes(m.id);
      const input = h('input', { type: 'checkbox', class: 'vh', checked: on, disabled: off, 'data-k': `sp-in-${m.id}` }) as HTMLInputElement;
      input.addEventListener('change', () => {
        f.split = v.members.map((x) => x.id).filter((id) => (id === m.id ? input.checked : f.split.includes(id)));
        if (f.err?.field === 'split' && f.split.length) f.err = null;
        this.paint();
      });
      return h('label', { class: `sr${on ? '' : ' off'}` }, input, h('span', { class: `box${on ? ' on' : ''}`, 'aria-hidden': 'true' }, on ? sIcon('check') : null), face(m, 28), h('span', { class: 'nm' }, m.id === v.me ? 'You' : m.name), h('span', { class: 'amt', 'data-share': m.id }, on ? '' : 'not in'));
    });

    const save = h('button', { type: 'submit', class: 'gbtn', 'data-save': '', disabled: off, 'aria-busy': f.busy ? 'true' : null }, f.waiting ? "Saving when it's back…" : f.busy ? 'Saving…' : f.edit ? 'Save changes' : 'Add cost');
    const form = h(
      'form',
      { class: 'body addf', novalidate: true, 'aria-labelledby': 'sp-form-h' },
      h('div', { class: 'phd ib-row' }, close, h('h1', { id: 'sp-form-h' }, f.edit ? 'Change this cost' : 'Add a cost')),
      this.bandBox(),
      f.changed ? h('div', { class: 'notice plain', role: 'status', 'data-changed': '' }, h('span', null, h('b', null, f.changed), ' What you typed is still here: save to use it.')) : null,
      h('div', null, h('label', { class: 'lbl', for: 'sp-what' }, 'What was it?'), what, err('what')),
      h('div', null, h('label', { class: 'lbl', for: 'sp-amt' }, 'Amount', h('small', null, currencyWords(cur))), money_, err('amount')),
      h('fieldset', { class: 'fs', 'data-payers': '' }, h('legend', { class: 'lbl' }, 'Who paid?'), h('div', { class: 'payers' }, payers)),
      h('fieldset', { class: 'fs', 'data-split': '', 'aria-describedby': f.err?.field === 'split' ? 'sp-err-split' : null }, h('legend', { class: 'lbl' }, h('span', null, 'Split between'), toggle), h('div', { class: 'splitl' }, rows), err('split')),
      h('p', { class: 'eq', id: 'sp-eq', 'aria-live': 'polite', 'data-eq': '' }),
      f.waiting ? this.notSaved(v) : null,
      err('form'),
      save,
    );
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      void this.save();
    });
    form.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && !f.waiting) {
        e.preventDefault();
        this.closeForm();
      }
    });
    // The preview fills in after the form is in the page.
    queueMicrotask(() => this.preview(v));
    return form;
  }

  /** G19 "Not saved yet": the bot (thinking), the cost kept on this phone, the next try. */
  private notSaved(v: SplitView): HTMLElement {
    return h(
      'div',
      { class: 'notice plain wait', 'data-not-saved': '' },
      bot(28, 'thinking'),
      h('span', null, h('b', null, 'Not saved yet.'), ` ${cap(hostsOf(v.host))} computer is asleep, so the trip can't take new costs right now. Your cost is kept on this phone; I'll save it when the computer is back. `, h('span', { 'data-retry': '', role: 'status' }, this.retryLine())),
    );
  }

  /** G6/G7: each ticked person's share and the "÷" line, while typing. Shown only; the box works out the real ones. */
  private preview(v: SplitView): void {
    const f = this.form;
    if (!f) return;
    const cur = v.currency;
    const a = parseAmount(f.amount, cur);
    const cents = 'error' in a ? 0 : a.cents;
    const shares = previewShares(cents, f.paid_by, f.split, v.members.map((m) => m.id));
    for (const el of this.root.querySelectorAll<HTMLElement>('[data-share]')) {
      const id = el.getAttribute('data-share')!;
      el.textContent = f.split.includes(id) ? (cents ? money(shares[id] ?? 0, cur) : '') : 'not in';
    }
    const eq = this.root.querySelector('[data-eq]');
    if (!eq) return;
    const n = f.split.length;
    if (!cents || !n) return eq.replaceChildren();
    const base = Math.min(...Object.values(shares));
    const extra = f.split.filter((id) => shares[id] !== base);
    const line: Kid[] = [`${money(cents, cur)} ÷ ${n} = `, h('b', null, money(base, cur)), ' each'];
    if (extra.length === 1 && extra[0] === f.paid_by) {
      const who = extra[0] === v.me ? 'Your' : `${this.member(extra[0])?.name ?? ''}'s`;
      line.push(` · ${who} share is ${money(shares[extra[0]], cur)}: the leftover ${cur.minor ? 'cent goes' : 'unit goes'} to whoever paid`);
    } else if (extra.length) {
      const names = extra.map((id) => (id === v.me ? 'you' : (this.member(id)?.name ?? ''))).join(', ');
      line.push(` · ${names} ${extra.length === 1 && extra[0] !== v.me ? 'gets' : 'get'} ${money(1, cur)} more: the leftover goes one each to the first people ticked`);
    }
    eq.replaceChildren(...line.map((k) => (typeof k === 'string' ? document.createTextNode(k) : (k as Node))));
  }

  // ---------- G9-G12 one cost ----------

  private costPage(v: SplitView): HTMLElement {
    const c = v.costs.find((x) => x.id === this.open)!;
    const cur = v.currency;
    const close = h('button', { type: 'button', class: 'ib', 'aria-label': 'Back to costs', 'data-close': '' }, sIcon('arrow', 'pi back'));
    close.addEventListener('click', this.closeCost);
    const added = c.added_by === v.me ? 'you' : this.who(c.added_by, false);
    const rows = c.split.map((id) => {
      const m = this.member(id);
      return h('li', { class: 'row' }, m ? face(m, 28) : null, h('span', { class: 'nm' }, `${id === v.me ? 'You' : (m?.name ?? '')}${id === c.paid_by ? ' · paid' : ''}`), h('span', { class: 'amt' }, c.shares[id] !== undefined ? money(c.shares[id], cur) : ''));
    });
    let actions: Kid = null;
    let note = '';
    if (c.can_edit && !v.locked_at) {
      const edit = h('button', { type: 'button', class: 'mbtn', 'data-edit': '' }, 'Edit');
      edit.addEventListener('click', () => this.openEdit(c));
      const del = h('button', { type: 'button', class: 'mbtn bad', 'data-delete': '' }, 'Delete');
      del.addEventListener('click', () => this.openSheet({ kind: 'delete', id: c.id }, '[data-delete]'));
      actions = h('div', { class: 'acts' }, edit, del);
      note = v.is_host
        ? `You're the host: you can change any cost.${c.mine || c.added_by === v.me ? '' : ` ${this.who(c.added_by)} sees that you did.`}`
        : `Only you and ${this.hostRef()} can change it.`;
    } else if (v.locked_at) note = `${cap(this.host())} locked the trip: no changes.`;
    else note = `${this.whoMayChange(c.added_by)} Something wrong? Tell ${this.isHostTag(c.added_by) ? this.host() : 'them'}.`;
    return h(
      'div',
      { class: 'body costpage' },
      h('div', { class: 'phd ib-row' }, close, h('h1', { id: 'sp-cost-h', tabindex: -1 }, c.what), v.is_host ? h('span', { class: 'chip host-tag', 'data-host-tag': '' }, 'Host') : null),
      this.bandBox(),
      h('div', { class: 'bigamt' }, money(c.cents, cur)),
      h('p', { class: 'soft' }, `${this.who(c.paid_by)} paid · added by ${added}${c.added_at ? `, ${this.whenWords(c.added_at)}` : ''}`),
      c.edited_at ? h('p', { class: 'soft small' }, `Changed by ${c.edited_by === v.me ? 'you' : this.who(c.edited_by ?? '', false)}, ${this.whenWords(c.edited_at)}`) : null,
      h('h3', { class: 'day' }, `Split between ${c.split.length === 1 ? '1 person' : `${c.split.length} people`}`),
      h('ul', { class: 'dl' }, rows),
      actions,
      c.can_edit || v.locked_at ? h('p', { class: 'soft small', 'data-who-can': '' }, note) : h('div', { class: 'notice plain', 'data-who-can': '' }, sIcon('info'), h('span', null, note)),
    );
  }

  // ---------- G10, G15 sheets ----------

  private drawSheet(): HTMLElement[] {
    const s = this.sheet;
    const v = this.view;
    if (!s || !v) return [];
    const cur = v.currency;
    const scrim = h('div', { class: `scrim${this.sheetFresh ? ' new' : ''}`, 'aria-hidden': 'true' });
    scrim.addEventListener('click', this.closeSheet);
    let title = '';
    let lead: Kid = '';
    let yes: HTMLElement;
    const busy = !!this.busy;
    if (s.kind === 'delete') {
      const c = v.costs.find((x) => x.id === s.id);
      if (!c) return [];
      const others = c.split.filter((id) => id !== v.me).map((id) => this.member(id)?.name ?? '');
      title = `Delete "${c.what}"?`;
      lead = `${money(c.cents, cur)} comes off. ${others.length ? `${listWords(others)}'s ${others.length === 1 ? 'balance changes' : 'balances change'} too, and they see that you deleted it.` : ''}`;
      yes = h('button', { type: 'button', class: 'mbtn bad wide', 'data-yes': '', disabled: busy }, busy ? 'Deleting…' : 'Delete it');
      yes.addEventListener('click', () => void this.del(c.id));
    } else {
      const l = s.line;
      const from = this.member(l.from)?.name ?? '';
      const to = this.member(l.to)?.name ?? '';
      const amt = money(l.cents, cur);
      const iAm = v.me === l.from ? 'from' : v.me === l.to ? 'to' : '';
      title = iAm === 'from' ? `Did you pay ${to} ${amt}?` : iAm === 'to' ? `Did ${from} pay you ${amt}?` : `Did ${from} pay ${to} ${amt}?`;
      const me = v.me ? this.member(v.me)?.name : this.host();
      lead =
        iAm === 'from'
          ? `kwant can't see your bank, so it takes your word. ${to} sees "${me} marked paid" and can tell you if it hasn't arrived.`
          : `kwant can't see anyone's bank, so it takes your word. ${iAm === 'to' ? from : `${from} and ${to}`} ${iAm === 'to' ? 'sees' : 'see'} that you marked it paid.`;
      yes = h('button', { type: 'button', class: 'mbtn primary wide', 'data-yes': '', disabled: busy }, busy ? 'Marking…' : iAm === 'from' ? `Yes, I paid ${amt}` : iAm === 'to' ? `Yes, I got ${amt}` : 'Yes, mark it paid');
      yes.addEventListener('click', () => void this.markPaid(l));
    }
    const no = h('button', { type: 'button', class: 'mbtn quiet wide', 'data-no': '' }, s.kind === 'delete' ? 'Keep it' : 'Not yet');
    no.addEventListener('click', this.closeSheet);
    const sheet = h(
      'div',
      { class: `sheet${this.sheetFresh ? ' new' : ''}`, role: 'dialog', 'aria-modal': 'true', 'aria-labelledby': 'sp-sheet-h', 'aria-describedby': 'sp-sheet-p', 'data-sheet': s.kind },
      h('span', { class: 'grab', 'aria-hidden': 'true' }),
      h('h2', { id: 'sp-sheet-h', tabindex: -1 }, title),
      h('p', { id: 'sp-sheet-p', class: 'soft' }, lead),
      yes,
      no,
    );
    sheet.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        this.closeSheet();
        return;
      }
      if (e.key !== 'Tab') return;
      const list = [...sheet.querySelectorAll<HTMLElement>('button:not([disabled])')];
      if (!list.length) return;
      const at = document.activeElement;
      if (e.shiftKey && (at === list[0] || at === sheet.querySelector('#sp-sheet-h'))) {
        e.preventDefault();
        list[list.length - 1].focus();
      } else if (!e.shiftKey && at === list[list.length - 1]) {
        e.preventDefault();
        list[0].focus();
      }
    });
    return [scrim, sheet];
  }

  // ---------- G22 ended ----------

  private endedPage(v: SplitView): HTMLElement {
    const cur = v.currency;
    const square = v.members.length > 0 && v.members.every((m) => m.net === 0);
    const head: Kid[] = [];
    if (v.total) {
      head.push(h('p', { class: 'lead', 'data-ended-line': '' }, `${v.total.count} ${v.total.count === 1 ? 'cost' : 'costs'} · ${money(v.total.cents, cur)} · ${square ? 'everyone is square.' : 'not everyone is square.'}`));
      if (square) head.push(this.holo());
      else if (v.settle.length) head.push(h('p', { class: 'soft', 'data-open-lines': '' }, `Not marked paid yet: ${v.settle.map((l) => `${this.who(l.from)} ${l.from === v.me ? 'pay' : 'pays'} ${this.who(l.to, false)} ${money(l.cents, cur)}`).join('; ')}.`));
    }
    const costs = this.showAll ? v.costs : v.costs.slice(0, ENDED_LIST);
    let more: HTMLElement | null = null;
    if (v.costs.length > ENDED_LIST && !this.showAll) {
      more = h('button', { type: 'button', class: 'mbtn quiet wide', 'data-show-all': '' }, `Show all ${v.costs.length}`);
      more.addEventListener('click', () => {
        this.showAll = true;
        this.paint();
      });
    }
    return h(
      'div',
      { class: 'body ended' },
      h('div', { class: 'endhead' }, h('div', { class: 'qmwrap' }, bot(96, 'finished')), h('h2', null, v.title ? `The ${v.title.replace(/^the\s+/i, '')} has ended` : 'The trip has ended'), head),
      v.seated ? this.meSum(v) : null,
      v.seated && v.costs.length ? [h('h3', { class: 'day' }, 'All costs'), this.costList(v, costs, true), more] : null,
      v.seated && v.payments.length ? this.settlePanelEnded(v) : null,
      this.deleteLine(v),
    );
  }

  private settlePanelEnded(v: SplitView): Kid {
    const cur = v.currency;
    return [
      h('h3', { class: 'day' }, 'Marked paid'),
      h('ul', { class: 'pays' }, v.payments.map((p) => h('li', { class: 'pay done' }, h('p', { class: 'txt' }, `${this.who(p.from)} paid ${this.who(p.to, false)} `, h('b', null, money(p.cents, cur)))))),
    ];
  }
}

/** "Ben", "Ben and Kai", "Ben, Kai and Zoe". */
function listWords(names: string[]): string {
  if (names.length < 2) return names[0] ?? '';
  return `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`;
}

export type { Mood };
