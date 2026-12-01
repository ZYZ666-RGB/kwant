// pa12 P2: the page for a `made` pocket on the three surfaces. The phone joins with a first name and reads its own
// `state`; the big screen signs in with its link's token and reads `host/state?view=screen`; the host remote signs in
// with its token and reads `host/state`, writing with `host/action`. All three draw the spec's ready-made blocks for
// their surface (blocks.ts) from the view the box filtered for them. pa12 P1: when the live version has bot-written code
// for the phone or the big screen (`view.app.custom`), that surface shows it in a sandboxed frame under kwant's strip
// instead (frame.ts); the host remote never frames.
import { Api, Env, Live, backoff } from '../api';
import { creature, h } from '../dom';
import { AppFrame, opening, phoneStrip, screenStrip, stoppedPanel, updatedLine } from './frame';
import { drawBlocks, fitRows, newUi, stepBar, Ui } from './blocks';
import { clock as clockText, madeFrom, MadeView, secondsLeft, Surface, who } from './view';

export type MadeEnv = Env & { now: () => number; setInterval: (f: () => void, ms: number) => number; clearInterval: (id: number) => void };
type Screen = 'loading' | 'join' | 'live' | 'away' | 'ended' | 'signed-out' | 'gone';

const LABEL: Record<Surface, string> = { phone: 'Pocket app', screen: 'Big screen', remote: 'Host remote' };
const TOAST_MS = 4000;

export class MadeApp {
  private api: Api<MadeView>;
  private live: Live<MadeView>;
  view: MadeView | undefined;
  private screen: Screen = 'loading';
  private ui: Ui;
  private skew = 0;
  private tick = 0;
  private away = { secs: 0, tries: 0 };
  private joinErr = '';
  private name = '';
  private busy = false;
  private main: HTMLElement;
  /** pa12 P1: the JSON each view was read from, so the frame gets the box's own state and nothing the page made up. */
  private raw = new WeakMap<MadeView, unknown>();
  private frame: AppFrame | null = null;
  /** The frame and its "Opening…" line, kept in the page across draws (moving an iframe reloads it). */
  private frameBox: HTMLElement | null = null;
  /** The version whose code stopped on this device; it stays stopped until another version goes live. */
  private stoppedAt = '';
  private toastTimer = 0;

  constructor(root: HTMLElement, private env: MadeEnv, readonly code: string, readonly surface: Surface = 'phone', private token?: string) {
    this.api = new Api<MadeView>(env, code, (json) => {
      const r = madeFrom(json);
      if (r) this.raw.set(r.view, json);
      return r;
    });
    if (surface === 'screen') {
      this.api.statePath = 'host/state?view=screen';
      this.api.wsPath = 'ws?view=screen';
    } else if (surface === 'remote') {
      this.api.statePath = 'host/state';
      this.api.wsPath = 'ws?view=host';
    }
    this.live = new Live<MadeView>(env, this.api, {
      view: (v) => this.show(v),
      away: (secs, tries) => {
        this.away = { secs, tries };
        this.go('away');
      },
      back: () => this.view && this.show(this.view),
      gone: (status, error) => this.gone(status, error),
    });
    this.ui = newUi(() => this.render());
    this.main = h('main', { class: `g made m-${surface}`, 'data-surface': surface, 'aria-label': LABEL[surface] });
    root.replaceChildren(this.main);
    if (surface === 'screen') {
      document.documentElement.classList.add('mtvpage');
      // Rows that fit depend on the screen's size, so draw again when it changes.
      let t: ReturnType<typeof setTimeout> | undefined;
      window.addEventListener('resize', () => {
        clearTimeout(t);
        t = setTimeout(() => this.render(), 150);
      });
    }
  }

  async start(_boot?: unknown): Promise<void> {
    this.go('loading');
    let tries = 0;
    for (;;) {
      const r = this.token ? await this.api.call('host/signin', { token: this.token }) : await this.api.state();
      if (r.ok) {
        this.token = undefined;
        if (r.view) this.show(r.view);
        else {
          const s = await this.api.state();
          if (!s.ok) return this.gone(s.status, s.error);
          if (s.view) this.show(s.view);
        }
        this.live.start();
        return;
      }
      if (r.status === 401 && this.surface === 'phone') {
        // Not seated yet: the public `info` (the kit's lobby: title and words, no rows) names the join screen.
        const i = await this.api.info();
        if (i.ok && i.view) this.view = i.view;
        return this.go('join');
      }
      if (r.status !== 0 && r.status !== 429 && r.status < 500) return this.gone(r.status, r.error);
      this.away = { secs: backoff(tries), tries: ++tries };
      this.go('away');
      await new Promise<void>((res) => this.env.setTimeout(res, this.away.secs * 1000));
    }
  }

  wake(): void {
    if (this.screen === 'live' || this.screen === 'away') this.live.now();
  }

  fit(_w: number, _h: number): void {
    // The big screen scales with the viewport in made.css (vw units); nothing to measure.
  }

  /** The live version's code for this surface, if it has any (never on the remote). */
  private custom(v: MadeView | undefined): boolean {
    return !!v && this.surface !== 'remote' && !!v.version && v.custom.includes(this.surface);
  }

  private show(v: MadeView): void {
    const was = this.view;
    this.view = v;
    if (this.custom(v) && !v.ended) {
      // A new live version gets a new frame (a new src); any other change is only posted to the frame that's there.
      if (this.frame && this.frame.src !== this.appSrc(v)) this.dropFrame();
      if (this.stoppedAt && this.stoppedAt !== v.version) this.stoppedAt = '';
      if (was && this.custom(was) && was.version !== v.version) this.toast(updatedLine(v.by));
    } else this.dropFrame();
    if (v.now !== null) this.skew = v.now - this.env.now();
    this.screen = v.ended ? 'ended' : 'live';
    this.render();
    this.frame?.post(this.raw.get(v));
    // One tick a second only while a timer runs; it rewrites the clock's text and nothing else.
    this.env.clearInterval(this.tick);
    this.tick = v.timer?.running ? this.env.setInterval(() => this.clock(), 1000) : 0;
  }

  private clock(): void {
    const t = this.view?.timer;
    const left = secondsLeft(t ?? null, this.env.now(), this.skew);
    for (const el of this.main.querySelectorAll('[data-timer]')) el.textContent = left === null ? '--:--' : clockText(left);
  }

  private appSrc(v: MadeView): string {
    return `/p/${encodeURIComponent(this.code)}/app/${encodeURIComponent(v.version)}/${this.surface}`;
  }

  private dropFrame(): void {
    this.frame?.destroy();
    this.frame = null;
    this.frameBox?.remove();
    this.frameBox = null;
  }

  /** The frame's place: the frame (made once per version), or the stopped panel once its code broke a rule. */
  private place(v: MadeView): HTMLElement {
    if (this.stoppedAt === v.version) return stoppedPanel(v.by);
    if (this.frame && this.frameBox) return this.frameBox;
    const surface = this.surface === 'screen' ? 'screen' : 'phone';
    const wait = opening(v.by);
    const frame = new AppFrame(this.appSrc(v), surface, `${v.title}, made by ${v.by ? `${v.by}'s` : "the host's"} bot`, {
      act: async (name, body) => {
        const err = await this.send(name, body);
        if (err) this.toast(err);
        return err;
      },
      stopped: () => {
        // The frame is already gone; the bar and the strip stay, the panel takes its place.
        this.stoppedAt = v.version;
        this.frame = null;
        this.frameBox?.remove();
        this.frameBox = null;
        this.render();
      },
      opened: () => wait.remove(),
    });
    this.frame = frame;
    this.frameBox = h('div', { class: 'mframe' }, wait, frame.el);
    return this.frameBox;
  }

  private toast(text: string): void {
    document.querySelector('.toast.mtoast')?.remove();
    const t = h('div', { class: 'toast mtoast', role: 'status' }, h('span', null, text));
    document.body.append(t);
    this.env.clearTimeout(this.toastTimer);
    this.toastTimer = this.env.setTimeout(() => {
      t.classList.add('out');
      this.env.setTimeout(() => t.remove(), 200);
    }, TOAST_MS);
  }

  private gone(status: number, error?: string): void {
    this.live.stop();
    this.env.clearInterval(this.tick);
    if (status === 401 && this.surface === 'phone') return this.go('join');
    this.go(status === 410 || error === 'ended' ? 'ended' : status === 401 || status === 403 ? 'signed-out' : 'gone');
  }

  private go(s: Screen): void {
    this.screen = s;
    this.render();
  }

  private async join(e: Event): Promise<void> {
    e.preventDefault();
    const name = this.name.trim();
    if (!name) {
      this.joinErr = 'Type a first name to join.';
      return this.render();
    }
    this.busy = true;
    this.joinErr = '';
    this.render();
    const r = await this.api.join({ name, avatar: 'antenna' });
    this.busy = false;
    if (!r.ok) {
      this.joinErr = r.message ?? (r.status === 0 ? "Couldn't reach the box. Try again." : "Couldn't join. Try again.");
      return this.render();
    }
    const s = r.view ? r : await this.api.state();
    if (s.ok && s.view) this.show(s.view);
    this.live.start();
  }

  private send = async (name: string, body: Record<string, unknown>): Promise<string | null> => {
    const r = this.surface === 'remote' ? await this.api.call('host/action', { name, body }) : await this.api.act(name, body);
    if (r.ok) {
      if (r.view) this.show(r.view);
      return null;
    }
    if (r.status === 0) return "Couldn't reach the box. Try again.";
    return r.message ?? 'That didn’t go through. Try again.';
  };

  private bar(): HTMLElement {
    const v = this.view;
    if (this.screen === 'live' && v && this.custom(v)) {
      // A made app with its own code: the TV's bar names who made it where it says "Big screen" today; the phone's
      // shows the guest's own name (the strip is the row under it).
      const right = this.surface === 'screen' ? screenStrip(v.by, v.from) : h('span', { class: 'muted' }, who(v, v.me)?.name ?? '');
      return h('header', { class: 'bar' }, creature('antenna', 'mface'), h('b', null, v.title), h('span', { class: 'sp' }), right);
    }
    return h('header', { class: 'bar' }, creature('antenna', 'mface'), h('b', null, v?.title ?? LABEL[this.surface]), h('span', { class: 'sp' }), this.surface === 'phone' || !v?.title ? null : h('span', { class: 'muted' }, LABEL[this.surface]));
  }

  private calm(title: string, lead: string, extra?: HTMLElement | null, soft?: string): HTMLElement {
    return h('div', { class: 'body mid' }, creature('antenna', 'mface xl'), h('h2', null, title), h('p', { class: 'lead' }, lead), soft ? h('p', { class: 'lead msoft' }, soft) : null, extra ?? null);
  }

  /** Bar, strip (phone) and the frame's place. The frame's box is never detached while it lives: that would reload it. */
  private renderCustom(v: MadeView): void {
    this.main.classList.add('mcustom');
    this.main.dataset.screen = this.stoppedAt === v.version ? 'stopped' : 'live';
    const top = [this.bar(), this.surface === 'phone' ? phoneStrip(v.by, v.from) : null].filter((x): x is HTMLElement => !!x);
    const place = this.place(v);
    if (place.parentNode === this.main) {
      for (const c of [...this.main.children]) if (c !== place) c.remove();
      for (const t of top) this.main.insertBefore(t, place);
    } else this.main.replaceChildren(...top, place);
    document.title = v.title;
  }

  render(): void {
    // Keep focus on the same control across a redraw (a push can land while someone types).
    const was = document.activeElement as HTMLInputElement | null;
    const focus = was?.id;
    // The caret too: without it, typing on through a push lands at the start of the box ("lemarchMidd").
    let caret: [number, number] | null = null;
    try {
      if (was && typeof was.selectionStart === 'number' && typeof was.selectionEnd === 'number') caret = [was.selectionStart, was.selectionEnd];
    } catch {
      caret = null;
    }
    const v = this.view;
    if (this.screen === 'live' && v && this.custom(v)) return this.renderCustom(v);
    this.dropFrame();
    this.main.classList.remove('mcustom');
    let body: HTMLElement;
    if (this.screen === 'loading') body = this.calm('Opening…', 'One moment.');
    else if (this.screen === 'join')
      body = h('div', { class: 'body' },
        h('h1', null, v?.words.join ?? 'Join in'),
        h('form', { class: 'mform', novalidate: true, onsubmit: (e: Event) => void this.join(e) },
          h('div', null, h('label', { class: 'lbl', for: 'mname' }, 'Your first name'),
            h('input', { id: 'mname', class: 'input', maxlength: 20, autocomplete: 'given-name', value: this.name, 'aria-invalid': this.joinErr ? 'true' : null, 'aria-describedby': 'mname-err', oninput: (e: Event) => (this.name = (e.target as HTMLInputElement).value) })),
          h('button', { type: 'submit', class: 'gbtn', disabled: this.busy, 'aria-busy': this.busy ? 'true' : null }, 'Join')),
        h('p', { class: 'err', id: 'mname-err', role: 'alert' }, this.joinErr));
    else if (this.screen === 'away') body = this.calm('Lost the connection', `Trying again in ${this.away.secs} s.`, h('button', { type: 'button', class: 'gbtn ghost', onclick: () => this.wake() }, 'Try now'));
    else if (this.screen === 'ended') body = this.calm('This has ended', v?.words.done ?? 'Thanks for taking part!');
    // The spent-link copy is the team's: every TV says the same words (#1388), every remote the shared remote's.
    else if (this.screen === 'signed-out')
      body =
        this.surface === 'phone' ? this.calm('Signed out', 'Open the link again to come back.')
        : this.surface === 'screen' ? this.calm('This big-screen link was already used', 'Each link opens one screen. To add another, press Big screen on its card in kwant.', null, "Links also stop working 10 minutes after they're made.")
        : this.calm('This link was already used or is too old', 'Open a new one from the card: press Open the remote again. Each link works once, for 10 minutes.');
    else if (this.screen === 'gone') body = this.calm('Nothing here', 'Check the link with whoever sent it.');
    else {
      const ctx = { v: v!, surface: this.surface, send: this.send, ui: this.ui, now: this.env.now(), skew: this.skew };
      const blocks = drawBlocks(ctx);
      if (!blocks.length) body = h('div', { class: 'body mblocks' }, this.surface === 'remote' ? stepBar(ctx) : null, h('p', { class: 'muted center' }, 'Nothing to show here yet.'));
      else if (this.surface === 'screen') {
        // On the big screen the say lines run full width above the cards, so the cards' grid can use every column.
        const says = blocks.filter((b) => b.dataset.block === 'say');
        body = h('div', { class: 'body mtv' }, ...says, h('div', { class: 'mblocks' }, ...blocks.filter((b) => b.dataset.block !== 'say')));
      } else body = h('div', { class: 'body mblocks' }, this.surface === 'remote' ? stepBar(ctx) : null, ...blocks);
    }
    this.main.dataset.screen = this.screen;
    this.main.replaceChildren(this.bar(), body);
    document.title = v?.title ?? LABEL[this.surface];
    if (this.surface === 'screen' && this.screen === 'live') fitRows(this.main);
    if (focus) {
      const el = document.getElementById(focus) as HTMLInputElement | null;
      el?.focus();
      if (el && caret && typeof el.setSelectionRange === 'function') {
        try {
          el.setSelectionRange(caret[0], caret[1]);
        } catch {
          /* not a text box */
        }
      }
    }
  }
}
