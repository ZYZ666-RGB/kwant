// The cost that couldn't reach the trip (G19): kept on this phone (localStorage, per pocket and seat) with its
// client_id, and sent again with the same id when the computer is back, so the trip never gets it twice
// (split.rs: add_cost is idempotent on added_by and client_id).

export interface Store {
  getItem(k: string): string | null;
  setItem(k: string, v: string): void;
  removeItem?(k: string): void;
}

/** What the guest typed, exactly as sent (the amount stays a string: the box reads it). */
export interface Pending {
  client_id: string;
  what: string;
  amount: string;
  paid_by: string;
  split: string[];
}

/** A fresh id for one new cost (impl.md: 1-40 characters). */
export function clientId(now: number, rnd: () => number = Math.random): string {
  return `c${now.toString(36)}${Math.floor(rnd() * 36 ** 6).toString(36).padStart(6, '0')}`;
}

export class Outbox {
  item: Pending | null = null;
  private key = '';

  constructor(private store: Store | null | undefined) {}

  /** Which seat it belongs to; a cost kept from an earlier visit comes back. */
  open(code: string, me: string): void {
    const key = `kp-split-out:${code}:${me}`;
    if (key === this.key) return;
    this.key = key;
    this.item = null;
    try {
      const raw = this.store?.getItem(key);
      const o = raw ? (JSON.parse(raw) as Partial<Pending>) : null;
      if (o && typeof o.client_id === 'string' && o.client_id.length <= 40 && typeof o.what === 'string' && typeof o.amount === 'string' && typeof o.paid_by === 'string' && Array.isArray(o.split))
        this.item = { client_id: o.client_id, what: o.what, amount: o.amount, paid_by: o.paid_by, split: o.split.filter((s): s is string => typeof s === 'string') };
    } catch {
      /* unreadable: nothing kept */
    }
  }

  keep(p: Pending): void {
    this.item = p;
    this.save();
  }

  drop(): void {
    this.item = null;
    this.save();
  }

  private save(): void {
    if (!this.key) return;
    try {
      if (this.item) this.store?.setItem(this.key, JSON.stringify(this.item));
      else if (this.store?.removeItem) this.store.removeItem(this.key);
      else this.store?.setItem(this.key, 'null');
    } catch {
      /* private mode or full: it stays on the page until reload */
    }
  }
}
