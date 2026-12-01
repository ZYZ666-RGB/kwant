// The trip's pixel art: the pocket's bot as the real ModernAvatar (frame and thinking/finished badges shared with the
// Quizmaster in art.ts, the violet body from split-art.ts), the members' creatures, and the kit's pixel icons.
import { MOOD_FINISHED, MOOD_THINKING, QM_FRAME, QM_SMALL_TRANSFORM } from '../art';
import { AVATARS, creature, h, paint, svg } from '../dom';
import { SP_BODY, SP_BODY_FINISHED, SP_BODY_SMALL, SP_BODY_THINKING, SP_PALETTE, SPLIT_ICONS } from './split-art';

const NS = 'http://www.w3.org/2000/svg';

export type Mood = 'thinking' | 'finished' | undefined;

/** The bot at 22-96 px with its mood badge. Without a label it is decorative (always next to words that say the same). */
export function bot(size: 22 | 28 | 64 | 96, mood?: Mood, label?: string): HTMLElement {
  const small = size < 48;
  const s = document.createElementNS(NS, 'svg');
  s.setAttribute('viewBox', '0 0 26 26');
  s.setAttribute('class', 'px');
  s.setAttribute('aria-hidden', 'true');
  s.append(paint(QM_FRAME));
  const body = paint(small ? SP_BODY_SMALL : mood === 'thinking' ? SP_BODY_THINKING : mood === 'finished' ? SP_BODY_FINISHED : SP_BODY, 'qm-body', SP_PALETTE);
  if (small) {
    const wrap = document.createElementNS(NS, 'g');
    wrap.setAttribute('transform', QM_SMALL_TRANSFORM);
    wrap.append(body);
    s.append(wrap);
  } else s.append(body);
  const el = h('div', label ? { class: `qm qm${size}`, role: 'img', 'aria-label': label } : { class: `qm qm${size}`, 'aria-hidden': 'true' }, s);
  if (mood) el.append(svg('0 0 7 7', mood === 'thinking' ? MOOD_THINKING : MOOD_FINISHED, `mood mood-${mood} px`));
  return el;
}

export type SplitIcon = keyof typeof SPLIT_ICONS;
export const sIcon = (name: SplitIcon, cls = 'pi'): SVGSVGElement => svg(SPLIT_ICONS[name][0], SPLIT_ICONS[name][1], cls);

/**
 * A member's face at one of the page's sizes (classes f22-f64 in split.css: the pocket CSP allows no style attribute):
 * their creature once joined, the bot's own face for the host seat before a player is attached ("brand"), else a
 * dashed ring with the initial. Decorative: the name is always beside it.
 */
export type FaceSize = 22 | 28 | 36 | 44 | 56 | 64;
export function face(m: { name: string; avatar: string | null; joined: boolean }, px: FaceSize): HTMLElement {
  if (m.avatar && AVATARS.includes(m.avatar)) return h('span', { class: `cre f${px}`, 'aria-hidden': 'true' }, creature(m.avatar, ''));
  if (m.avatar === 'brand') return h('span', { class: `cre brand f${px}`, 'aria-hidden': 'true' }, bot(px >= 48 ? 64 : 22));
  return h('span', { class: `ini f${px}`, 'aria-hidden': 'true' }, [...m.name][0]?.toUpperCase() ?? '');
}
