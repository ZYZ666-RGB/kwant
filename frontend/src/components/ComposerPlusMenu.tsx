import React, { useEffect, useRef, useState } from 'react';
import { Boxes, Paperclip, Plus } from 'lucide-react';
import { NewTag } from './NewTag';
import { markNewSeen } from '../whatsNew';

// kg1 (design.md B.1, b01-plus): the composer's paperclip becomes "+". Attach files stays first and does what the
// paperclip did; New pocket app opens the gallery sheet. Arrow keys move, Esc closes and returns focus to "+".

export const ComposerPlusMenu: React.FC<{
  phone: boolean;
  /** The class the composer's own tool buttons use (44 px on phone). */
  toolClass: string;
  attachDisabled: boolean;
  attachTitle: string;
  onAttach: () => void;
  onNewPocketApp: () => void;
  /** "Quiz, Secret Santa, Split costs…" under New pocket app. */
  teaser: string;
}> = ({ phone, toolClass, attachDisabled, attachTitle, onAttach, onNewPocketApp, teaser }) => {
  const [open, setOpen] = useState(false);
  // The menu opens upward with its right edge on "+"'s right edge, and moves right only if that would put its
  // left edge closer than 8 px to the window (Mira's design check, b1).
  const [shift, setShift] = useState(0);
  const btn = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const items = () => Array.from(menu.current?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not([disabled])') ?? []);
  const close = (refocus = true) => {
    setOpen(false);
    if (refocus) btn.current?.focus();
  };
  useEffect(() => {
    if (!open) return;
    const r = btn.current?.getBoundingClientRect();
    const w = menu.current?.offsetWidth ?? 0;
    if (r && w) setShift(Math.max(0, 8 - (r.right - w)));
    items()[0]?.focus();
    const away = (e: PointerEvent) => {
      const t = e.target as Node;
      if (!menu.current?.contains(t) && !btn.current?.contains(t)) setOpen(false);
    };
    document.addEventListener('pointerdown', away, true);
    return () => document.removeEventListener('pointerdown', away, true);
  }, [open]);
  const onKey = (e: React.KeyboardEvent) => {
    const list = items();
    const i = list.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      const n = list.length;
      list[(i + (e.key === 'ArrowDown' ? 1 : n - 1) + n) % n]?.focus();
    } else if (e.key === 'Home' || e.key === 'End') {
      e.preventDefault();
      list[e.key === 'Home' ? 0 : list.length - 1]?.focus();
    } else if (e.key === 'Tab') {
      setOpen(false);
    }
  };
  const row = 'flex w-full items-center gap-3 rounded-xl px-3 text-left text-zinc-100 hover:bg-surface-overlay focus-visible:bg-surface-overlay focus-visible:outline-none disabled:cursor-not-allowed disabled:opacity-50';
  return (
    <span className="relative flex-shrink-0">
      <button
        ref={btn}
        type="button"
        aria-label="Add"
        aria-haspopup="menu"
        aria-expanded={open}
        title="Attach files or make a pocket app"
        onClick={() => setOpen((o) => !o)}
        onKeyDown={(e) => {
          if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
            e.preventDefault();
            setOpen(true);
          }
        }}
        data-composer-plus
        className={`${toolClass} rounded-xl flex items-center justify-center flex-shrink-0 transition-colors focus-visible:outline focus-visible:outline-2 ${open ? 'bg-white/[0.08] text-zinc-50' : ''}`}
      >
        <Plus size={phone ? 20 : 18} aria-hidden="true" className={`transition-transform motion-reduce:transition-none ${open ? 'rotate-45' : ''}`} />
      </button>
      {open && (
        <div
          ref={menu}
          role="menu"
          aria-label="Add"
          onKeyDown={onKey}
          style={shift ? { right: -shift } : undefined}
          className="absolute bottom-[calc(100%+8px)] right-0 z-50 w-[min(300px,calc(100vw-24px))] rounded-2xl border border-hairline-strong bg-surface-raised p-1.5 shadow-raised animate-[t-rise_140ms_ease-out] motion-reduce:animate-none"
        >
          <button
            type="button"
            role="menuitem"
            disabled={attachDisabled}
            title={attachTitle}
            onClick={() => {
              close(false);
              onAttach();
            }}
            className={`${row} ${phone ? 'min-h-[52px] text-[16px]' : 'min-h-10 text-[14px]'}`}
          >
            <Paperclip size={18} className="shrink-0 text-zinc-300" aria-hidden="true" />
            Attach files
          </button>
          <button
            type="button"
            role="menuitem"
            onClick={() => {
              markNewSeen('new-pocket-app');
              close(false);
              onNewPocketApp();
            }}
            className={`${row} py-2 ${phone ? 'min-h-[60px]' : 'min-h-12'}`}
          >
            <Boxes size={18} className="shrink-0 text-zinc-300" aria-hidden="true" />
            <span className="min-w-0 flex-1">
              <span className={`flex items-center gap-2 font-semibold ${phone ? 'text-[16px]' : 'text-[14px]'}`}>
                New pocket app <NewTag id="new-pocket-app" />
              </span>
              <span className={`block truncate text-zinc-400 ${phone ? 'text-[13px]' : 'text-[12px]'}`}>{teaser}</span>
            </span>
          </button>
        </div>
      )}
    </span>
  );
};
