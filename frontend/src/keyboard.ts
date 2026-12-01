import { useSyncExternalStore } from 'react';
import { PHONE_QUERY } from './layout';

/**
 * Whether a phone's on-screen keyboard is up: a text field has focus and the visible height is well below the
 * tallest height seen at this width. iOS shrinks only the visual viewport; Android shrinks the page too
 * (interactive-widget=resizes-content), so innerHeight alone can't be the baseline. Never true on desktop.
 */
export function keyboardUpNow(s: { phone: boolean; editing: boolean; height: number; baseline: number }): boolean {
  return s.phone && s.editing && s.baseline - s.height > 120 && s.height < s.baseline * 0.8;
}

const editable = (el: Element | null): boolean => {
  if (!el) return false;
  if (el instanceof HTMLTextAreaElement) return !el.readOnly && !el.disabled;
  if (el instanceof HTMLInputElement)
    return !el.readOnly && !el.disabled && !/^(button|checkbox|color|file|hidden|image|radio|range|reset|submit)$/i.test(el.type);
  return (el as HTMLElement).isContentEditable === true;
};

let tallest = 0;
let tallestWidth = 0;
let up = false;
const listeners = new Set<() => void>();

function measure(): boolean {
  if (typeof window === 'undefined') return false;
  const height = window.visualViewport?.height ?? window.innerHeight;
  // A new width (rotation) starts a new baseline.
  if (window.innerWidth !== tallestWidth) {
    tallestWidth = window.innerWidth;
    tallest = 0;
  }
  tallest = Math.max(tallest, window.innerHeight, height);
  return keyboardUpNow({
    phone: !!window.matchMedia?.(PHONE_QUERY).matches,
    editing: editable(document.activeElement),
    height,
    baseline: tallest,
  });
}

function update() {
  const next = measure();
  if (next === up) return;
  up = next;
  listeners.forEach((l) => l());
}

function subscribe(l: () => void): () => void {
  if (!listeners.size && typeof window !== 'undefined') {
    up = measure();
    window.addEventListener('resize', update);
    window.visualViewport?.addEventListener?.('resize', update);
    document.addEventListener('focusin', update);
    // focusout fires before the next field takes focus; wait a tick so moving between fields doesn't blink.
    document.addEventListener('focusout', deferUpdate);
  }
  listeners.add(l);
  return () => {
    listeners.delete(l);
    if (!listeners.size && typeof window !== 'undefined') {
      window.removeEventListener('resize', update);
      window.visualViewport?.removeEventListener?.('resize', update);
      document.removeEventListener('focusin', update);
      document.removeEventListener('focusout', deferUpdate);
    }
  };
}

function deferUpdate() {
  setTimeout(update, 0);
}

/** Re-renders when the phone keyboard opens or closes. */
export function useKeyboardUp(): boolean {
  return useSyncExternalStore(
    subscribe,
    () => up,
    () => false,
  );
}

/** Tests only: forget the baseline. */
export function resetKeyboardBaseline(): void {
  tallest = 0;
  tallestWidth = 0;
  up = false;
}
