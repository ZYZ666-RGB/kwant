import React, { useEffect, useLayoutEffect, useState } from 'react';
import { ArrowRightLeft, X } from 'lucide-react';
import { PHONE_QUERY } from '../layout';

export interface Toast {
  id: number;
  title: string;
  detail?: string;
  /** One button, e.g. "Open" a chat the toast is about. */
  action?: { label: string; onClick: () => void };
}

const TOAST_MS = 7000;

const ToastItem: React.FC<{ toast: Toast; onDismiss: (id: number) => void }> = ({ toast, onDismiss }) => {
  useEffect(() => {
    const t = setTimeout(() => onDismiss(toast.id), TOAST_MS);
    return () => clearTimeout(t);
  }, [toast.id, onDismiss]);
  return (
    <div className="kw-toast pointer-events-auto flex items-start gap-2.5 w-full bg-zinc-900/95 border border-zinc-700 rounded-xl px-3 py-2.5 shadow-xl text-xs">
      <ArrowRightLeft size={14} className="mt-0.5 shrink-0 text-amber-300" aria-hidden="true" />
      <div className="flex-1 min-w-0">
        <p className="font-medium text-zinc-100">{toast.title}</p>
        {toast.detail && <p className="mt-0.5 text-zinc-400">{toast.detail}</p>}
        {toast.action && (
          <button
            type="button"
            onClick={() => {
              toast.action?.onClick();
              onDismiss(toast.id);
            }}
            className="mt-1.5 px-2 py-0.5 rounded-md text-[11px] font-medium text-sky-300 bg-sky-500/10 border border-sky-500/30 hover:bg-sky-500/20 transition-colors"
          >
            {toast.action.label}
          </button>
        )}
      </div>
      <button
        type="button"
        onClick={() => onDismiss(toast.id)}
        aria-label="Dismiss"
        className="p-0.5 rounded text-zinc-500 hover:text-zinc-200 hover:bg-zinc-800 transition-colors"
      >
        <X size={13} />
      </button>
    </div>
  );
};

/** Phone layout only (below 768 px, where the chat box spans the screen): the bottom offset that keeps toasts 8 px above the chat box, or null when
 *  there's no chat box on screen or the screen is wide (then the stack keeps `bottom-4`). */
export function phoneToastBottom(): string | null {
  if (typeof window === 'undefined' || typeof document === 'undefined') return null;
  if (!(window.matchMedia?.(PHONE_QUERY).matches ?? window.innerWidth < 768)) return null;
  const r = document.querySelector('[data-composer-form]')?.getBoundingClientRect();
  if (!r || !r.height) return null;
  const h = window.visualViewport?.height ?? window.innerHeight;
  return `${Math.max(16, Math.round(h - r.top + 8))}px`;
}

/** Short notices in the corner; screen readers hear them without moving focus. News from other
 *  spaces sits at the top, so it never covers the open space's own notices or the composer.
 *  On a phone the bottom stack sits above the chat box, which it would otherwise cover. */
export const Toasts: React.FC<{ toasts: Toast[]; onDismiss: (id: number) => void; position?: 'bottom' | 'top' }> = ({
  toasts,
  onDismiss,
  position = 'bottom',
}) => {
  const [bottom, setBottom] = useState<string | null>(null);
  const showing = position === 'bottom' && toasts.length > 0;
  useLayoutEffect(() => {
    if (!showing) return undefined;
    const place = () => setBottom(phoneToastBottom());
    place();
    window.addEventListener('resize', place);
    window.visualViewport?.addEventListener?.('resize', place);
    const form = document.querySelector('[data-composer-form]');
    const ro = form && typeof ResizeObserver !== 'undefined' ? new ResizeObserver(place) : null;
    if (form) ro?.observe(form);
    return () => {
      window.removeEventListener('resize', place);
      window.visualViewport?.removeEventListener?.('resize', place);
      ro?.disconnect();
    };
  }, [showing]);
  return (
    <div
      role="status"
      aria-live="polite"
      data-toasts={position}
      style={showing && bottom ? { bottom } : undefined}
      className={`pointer-events-none fixed ${position === 'top' ? 'top-4' : 'bottom-4'} right-4 left-4 sm:left-auto z-[60] flex flex-col items-end gap-2 sm:w-80`}
    >
      {toasts.map((t) => (
        <ToastItem key={t.id} toast={t} onDismiss={onDismiss} />
      ))}
    </div>
  );
};
