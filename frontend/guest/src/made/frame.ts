// pa12 P1: the sandboxed frame for a bot-written pocket screen, kwant's strip above it and the page's half of the
// postMessage bridge (autonomy/pocket-apps/pa12/security-review.md section 4, P1/brief.md). Only MadeApp uses it, on the
// phone and the big screen, and only when the live version has code for that surface; the host remote never frames.
//
// The frame is built with createElement/setAttribute (no markup strings). Its attributes are fixed here and nowhere
// else: sandbox="allow-scripts" (never allow-same-origin, -forms, -popups, -modals or any -top-navigation), allow="",
// referrerpolicy="no-referrer". The strip is kwant's own element outside and above the frame, so code in the frame
// can't cover it.
//
// Bridge rules, page side:
// - To the frame: only `{type:"state", api, version, viewer, pocket, me, view}`, the JSON this viewer already got,
//   posted with targetOrigin "*" (an opaque origin can't be named) after the frame's first load, on `ready`, and on
//   every new view. Safe together with the page's `frame-src 'self'` and the tear-down on a second load.
// - From the frame: only messages whose source is this frame's window and whose origin is "null"; at most 4 KB of
//   JSON and 10 a second (the rest are dropped). `act` (phone only) goes through the page's own action call;
//   `violation` and a second `load` (the frame navigated) remove the frame for good.
import { h } from '../dom';
import { CREATURES, QM_FRAME, Rects } from '../art';
import { svg } from '../dom';

export type FrameSurface = 'phone' | 'screen';
export const MAX_MESSAGE = 4096;
export const MAX_PER_SECOND = 10;
/** Exactly these, and nothing else (P1/brief.md). */
export const FRAME_ATTRS: Readonly<Record<string, string>> = { sandbox: 'allow-scripts', allow: '', referrerpolicy: 'no-referrer' };

export interface FrameHooks {
  /** A guest's action from the phone's frame; resolves to a refusal sentence, or null when the box took it. */
  act: (name: string, body: Record<string, unknown>) => Promise<string | null>;
  /** The frame broke a rule (a CSP violation it reported, or it navigated); `what` is for the host's card. */
  stopped: (what: string) => void;
  /** The frame finished loading (the "Opening…" line goes). */
  opened: () => void;
}

/** The keys of a pocket/1 state the frame may see; everything else in the JSON stays on the page. */
const STATE_KEYS = ['api', 'version', 'viewer', 'pocket', 'me', 'view'] as const;
export function stateFor(json: unknown): Record<string, unknown> | null {
  if (!json || typeof json !== 'object' || Array.isArray(json)) return null;
  const s = json as Record<string, unknown>;
  const out: Record<string, unknown> = { type: 'state' };
  for (const k of STATE_KEYS) if (k in s) out[k] = s[k];
  return out;
}

/**
 * The JSON length of a message, or Infinity for anything that isn't small plain JSON. The walk comes before any
 * JSON.stringify and is bounded (nodes, depth, array length, string bytes), so a frame can't make the page do
 * unbounded work with a cheap-to-send value (a sparse `new Array(2**27)` is cheap to clone and costs seconds to
 * stringify; an ArrayBuffer/Map/Date stringifies to "{}" and slips under a length cap).
 */
export function messageSize(d: unknown): number {
  let nodes = 0;
  let bytes = 0;
  const walk = (v: unknown, depth: number): boolean => {
    if (++nodes > 1000 || depth > 8) return false;
    if (v === null || typeof v === 'boolean') return true;
    if (typeof v === 'number') return Number.isFinite(v);
    if (typeof v === 'string') return (bytes += v.length) <= MAX_MESSAGE;
    if (typeof v !== 'object') return false;
    if (Array.isArray(v)) {
      if (v.length > 1000) return false;
      for (let i = 0; i < v.length; i++) if (!(i in v) || !walk(v[i], depth + 1)) return false;
      return true;
    }
    const proto = Object.getPrototypeOf(v);
    if (proto !== Object.prototype && proto !== null) return false;
    for (const k of Object.keys(v)) {
      bytes += k.length;
      if (bytes > MAX_MESSAGE || !walk((v as Record<string, unknown>)[k], depth + 1)) return false;
    }
    return true;
  };
  if (!walk(d, 0)) return Infinity;
  try {
    const j = JSON.stringify(d);
    return typeof j === 'string' ? j.length : Infinity;
  } catch {
    return Infinity;
  }
}

export class AppFrame {
  readonly el: HTMLIFrameElement;
  private loads = 0;
  private last: Record<string, unknown> | null = null;
  private stamps: number[] = [];
  private dead = false;

  constructor(
    readonly src: string,
    readonly surface: FrameSurface,
    title: string,
    private hooks: FrameHooks,
    private now: () => number = () => Date.now(),
  ) {
    const f = document.createElement('iframe');
    for (const [k, v] of Object.entries(FRAME_ATTRS)) f.setAttribute(k, v);
    f.setAttribute('title', title);
    f.className = 'mapp';
    f.addEventListener('load', this.onLoad);
    window.addEventListener('message', this.onMessage);
    // src last, so the attributes above are in place before anything loads.
    f.setAttribute('src', src);
    this.el = f;
  }

  /** Hand the frame this viewer's newest state (kept, and posted once the frame has loaded). */
  post(json: unknown): void {
    const s = stateFor(json);
    if (!s) return;
    this.last = s;
    this.send();
  }

  private send(): void {
    if (this.dead || this.loads < 1 || !this.last) return;
    this.el.contentWindow?.postMessage(this.last, '*');
  }

  private onLoad = (): void => {
    if (this.dead) return;
    // The document can't be replaced from inside (sandbox: no top navigation, CSP: no frame-src), so a second load
    // means it navigated itself somewhere: drop it before the page posts anything to whatever is there now.
    if (++this.loads > 1) return this.stop('navigate');
    this.hooks.opened();
    this.send();
  };

  private onMessage = (e: MessageEvent): void => {
    if (this.dead || e.source !== this.el.contentWindow || e.origin !== 'null') return;
    const d = e.data as Record<string, unknown> | null;
    if (!d || typeof d !== 'object' || Array.isArray(d) || messageSize(d) > MAX_MESSAGE) return;
    // A violation is never rate-limited: dropping it would only keep a misbehaving frame alive.
    if (d.type === 'violation') return this.stop(typeof d.what === 'string' ? d.what.slice(0, 60) : 'violation');
    const t = this.now();
    this.stamps = this.stamps.filter((s) => t - s < 1000);
    if (this.stamps.length >= MAX_PER_SECOND) return;
    this.stamps.push(t);
    if (d.type === 'ready') return this.send();
    if (d.type === 'act' && this.surface === 'phone' && typeof d.name === 'string' && d.name.length <= 32) {
      const body = d.body && typeof d.body === 'object' && !Array.isArray(d.body) ? (d.body as Record<string, unknown>) : {};
      void this.hooks.act(d.name, body);
    }
  };

  private stop(what: string): void {
    if (this.dead) return;
    this.destroy();
    this.hooks.stopped(what);
  }

  /** Remove the frame and stop listening; nothing is posted to it again. */
  destroy(): void {
    this.dead = true;
    window.removeEventListener('message', this.onMessage);
    this.el.removeEventListener('load', this.onLoad);
    this.el.remove();
  }

  get alive(): boolean {
    return !this.dead;
  }
}

// Mira's pixel icons for the strip and the stopped panel (M1/design/phone-390.html, stopped-390.html), drawn in
// currentColor so the colour is a token in made.css.
const SHIELD: Rects = [[1,0,7,1,-1],[1,1,7,1,-1],[1,2,2,1,-1],[6,2,2,1,-1],[1,3,2,1,-1],[6,3,2,1,-1],[1,4,2,1,-1],[6,4,2,1,-1],[2,5,2,1,-1],[5,5,2,1,-1],[2,6,2,1,-1],[5,6,2,1,-1],[3,7,3,1,-1],[4,8,1,1,-1]];
const PAUSE: Rects = [[0,0,2,6,-1],[4,0,2,6,-1]];

/** The host's bot: kwant's framed pixel avatar (the Quizmaster's frame around the antenna creature). */
export const stripBot = (cls = 'mstripbot'): SVGSVGElement => svg('0 0 26 26', [...QM_FRAME, ...CREATURES[0]], `px ${cls}`);

const host = (by: string | null) => (by ? `${by}'s` : "the host's");

/** The phone's strip: a 32 px row under the bar. role=note, not dismissable, no motion (style-guide.md section 5). */
export function phoneStrip(by: string | null, from: 'bot' | 'file'): HTMLElement {
  const who =
    from === 'file'
      ? h('span', null, 'From an app file ', by ? h('b', { class: 'mhost' }, by) : 'the host', ' added.')
      : h('span', null, 'Made by ', by ? h('b', { class: 'mhost' }, by) : 'the host', "'s bot.");
  return h('div', { class: 'mstrip', role: 'note', 'data-strip': '' },
    h('span', { class: 'mwho' }, stripBot(), who),
    h('span', { class: 'mnever' }, svg('0 0 9 9', SHIELD, 'pi mshield'), 'Never type a password here.'));
}

/** The big screen's strip: the right side of the TV bar, no password line (nobody types on a TV). */
export function screenStrip(by: string | null, from: 'bot' | 'file'): HTMLElement {
  return h('span', { class: 'mstrip tv', role: 'note', 'data-strip': '' }, stripBot(),
    from === 'file'
      ? h('span', null, 'From an app file ', by ? h('b', { class: 'mhost' }, by) : 'the host', ' added')
      : h('span', null, 'Made by ', by ? h('b', { class: 'mhost' }, by) : 'the host', "'s bot"));
}

/** In the frame's place while it loads. */
export const opening = (by: string | null): HTMLElement =>
  h('div', { class: 'mopening', role: 'status' }, h('span', { class: 'mspin', 'aria-hidden': 'true' }), `Opening ${host(by)} app…`);

/** In the frame's place once it broke a rule: calm, plain, no retry (style-guide.md section 5, "Stopped"). */
export const stoppedPanel = (_by: string | null): HTMLElement =>
  h('div', { class: 'mstopped', role: 'alert', 'data-stopped': '' },
    h('span', { class: 'mstopicon' }, svg('0 0 6 6', PAUSE, 'pi')),
    h('h2', null, "This app stopped: it tried something it isn't allowed to."),
    h('p', { class: 'lead' }, 'kwant closed it. Nothing else on this page changed.'));

export const updatedLine = (by: string | null): string => `${by ? `${by}'s` : "The host's"} bot updated this app.`;
