import React, { useEffect, useId, useRef, useState, useSyncExternalStore } from 'react';
import { Boxes, Check, ChevronLeft, ChevronRight, Loader2, MessageSquare, Plus, Power, QrCode, WandSparkles, X } from 'lucide-react';
import { ModernAvatar } from './ModernAvatar';
import { useEscapeLayer } from '../escape';
import { askAbout } from './results/SmartResult';
import { pocketApi, type PocketCard } from '../pocketApi';
import { pocketEnded } from '../deskThread';
import { pocketSaveError } from '../pocketSetting';
import {
  MAKING,
  NOT_SENT,
  OFF_LINE,
  OFF_TITLE,
  SLOW_MS,
  SPLIT_CURRENCIES,
  STILL_WORKING,
  EMPTY_PAGE,
  alreadySet,
  answersReady,
  defaultAnswers,
  describeMessage,
  galleryKit,
  galleryKits,
  inSeason,
  kitAvailability,
  localDateTimeValue,
  makeError,
  money,
  nextWeekday,
  onTitleFor,
  pocketMessage,
  shortWhen,
  tonight8,
  dec24,
  withKitOn,
  type Answers,
  type DeskAnswers,
  type GalleryKit,
  type OtherAnswers,
  type QueueAnswers,
  type QuizAnswers,
  type SantaAnswers,
  type SignupAnswers,
  type SplitAnswers,
  type WallAnswers,
} from '../pocketGallery';

// kg1 pocket-gallery (design.md B.1-B.4, B.7). The gallery (step 1), at most 3 questions (step 2) and Make it,
// which sends one prefilled message to the chat's bot through the composer's own send path. The share sheet
// (step 3) is kg1b; until then the bot's pocket card in the chat carries the QR.

// ---------------------------------------------------------------------------------------------------------------
// `pocket_apps`, `pocket_kits` and `pocket_make` from GET /api/settings, shared by the sheet and the page.

export interface PocketSettings {
  loaded: boolean;
  failed: boolean;
  stored: string;
  kits: string[];
  make: boolean;
}

let settings: PocketSettings = { loaded: false, failed: false, stored: 'off', kits: [], make: false };
const subs = new Set<() => void>();
const emit = (next: PocketSettings) => {
  settings = next;
  subs.forEach((l) => l());
};
const subscribe = (l: () => void) => {
  subs.add(l);
  return () => void subs.delete(l);
};

export async function loadPocketSettings(): Promise<void> {
  try {
    const res = await fetch('/api/settings');
    if (!res.ok) throw new Error(String(res.status));
    const d = (await res.json()) as { pocket_apps?: unknown; pocket_kits?: unknown; pocket_make?: unknown };
    emit({
      loaded: true,
      failed: false,
      stored: typeof d.pocket_apps === 'string' ? d.pocket_apps : 'off',
      kits: Array.isArray(d.pocket_kits) ? d.pocket_kits.filter((k): k is string => typeof k === 'string') : [],
      make: d.pocket_make === 'on' || d.pocket_make === true,
    });
  } catch {
    emit({ ...settings, loaded: true, failed: true });
  }
}

/** POST /api/settings with only `pocket_apps`, as the Settings switch saves it (SettingsModal PocketAppsSetting). */
export async function savePocketApps(next: string): Promise<boolean> {
  try {
    const res = await fetch('/api/settings', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ pocket_apps: next }) });
    if (!res.ok) return false;
    emit({ ...settings, stored: next });
    return true;
  } catch {
    return false;
  }
}

export const usePocketSettings = (): PocketSettings => useSyncExternalStore(subscribe, () => settings, () => settings);

/** Test hook: start from a known state. */
export const resetPocketSettings = (next?: Partial<PocketSettings>) => emit({ loaded: false, failed: false, stored: 'off', kits: [], make: false, ...next });

// ---------------------------------------------------------------------------------------------------------------
// Small parts

const reduceMotion = () => typeof window !== 'undefined' && !!window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

export const KitCreature: React.FC<{ kit: GalleryKit; size: number }> = ({ kit, size }) => (
  <span className="shrink-0 rounded-xl bg-surface-main ring-1 ring-inset ring-hairline-strong grid place-items-center" style={{ width: size + 8, height: size + 8 }} aria-hidden="true">
    <ModernAvatar role={kit.creature} name={kit.name} size={size} modelBadge={false} face="plain" />
  </span>
);

/** 3 dashes (24×3, active sky-400) and "n of 3". */
const Steps: React.FC<{ at: 1 | 2 }> = ({ at }) => (
  <span className="flex shrink-0 items-center gap-1.5 text-[12px] text-zinc-400" aria-label={`Step ${at} of 3`} data-steps={at}>
    {[1, 2, 3].map((n) => (
      <span key={n} aria-hidden="true" className={`h-[3px] w-6 rounded-full ${n <= at ? 'bg-sky-400' : 'bg-zinc-700'}`} />
    ))}
    <span aria-hidden="true" className="ml-1 whitespace-nowrap">
      {at} of 3
    </span>
  </span>
);

const btnBase =
  'inline-flex items-center justify-center gap-1.5 rounded-xl font-semibold transition-colors active:translate-y-px motion-reduce:active:translate-y-0 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-300 disabled:cursor-not-allowed disabled:opacity-50';
const btnPrimary = `${btnBase} bg-sky-600 text-white hover:bg-sky-700 disabled:hover:bg-sky-600`;
const btnQuiet = `${btnBase} border border-sky-700/70 bg-surface-raised text-zinc-100 hover:bg-surface-overlay`;

const Pill: React.FC<{ on: boolean; onClick: () => void; children: React.ReactNode; label?: string }> = ({ on, onClick, children, label }) => (
  <button
    type="button"
    role="radio"
    aria-checked={on}
    aria-label={label}
    onClick={onClick}
    className={`inline-flex min-h-11 items-center gap-1.5 rounded-full border px-4 text-[15px] transition-colors sm:min-h-9 sm:px-3.5 sm:text-[14px] focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-300 ${
      on ? 'border-sky-400 bg-sky-500/25 font-semibold text-zinc-50' : 'border-hairline-strong text-zinc-200 hover:border-sky-700 hover:bg-surface-raised'
    }`}
  >
    {on && <Check size={15} aria-hidden="true" />}
    {children}
  </button>
);

const Question: React.FC<{ n: number; title: string; optional?: boolean; aside?: string; children: React.ReactNode; hint?: string; group?: boolean }> = ({ n, title, optional, aside, children, hint, group }) => {
  const id = useId();
  return (
    <div className="space-y-2" data-question={n}>
      <div className="flex items-baseline justify-between gap-2">
        <span id={id} className="text-[16px] font-semibold text-zinc-50 sm:text-[14px]">
          {n}. {title}
        </span>
        {(optional || aside) && <span className="text-[13px] text-zinc-400 sm:text-[12px]">{aside ?? 'optional'}</span>}
      </div>
      {group ? (
        <div role="radiogroup" aria-labelledby={id} className="flex flex-wrap gap-2">
          {children}
        </div>
      ) : (
        <div>{children}</div>
      )}
      {hint && <p className="text-[13px] text-zinc-400 sm:text-[12px]">{hint}</p>}
    </div>
  );
};

const fieldCls =
  'w-full rounded-xl border border-hairline-strong bg-surface-main px-4 py-3 text-[16px] text-zinc-50 placeholder:text-zinc-500 focus:border-sky-400 focus:outline-none sm:py-2 sm:text-[14px]';

const TextQ: React.FC<{ label: string; value: string; onChange: (v: string) => void; placeholder?: string; max: number; area?: boolean; autoFocus?: boolean }> = ({
  label,
  value,
  onChange,
  placeholder,
  max,
  area,
  autoFocus,
}) =>
  area ? (
    <textarea aria-label={label} value={value} maxLength={max} rows={4} placeholder={placeholder} onChange={(e) => onChange(e.target.value)} className={`${fieldCls} resize-y`} autoFocus={autoFocus} />
  ) : (
    <input aria-label={label} value={value} maxLength={max} placeholder={placeholder} onChange={(e) => onChange(e.target.value)} className={fieldCls} autoFocus={autoFocus} />
  );

// ---------------------------------------------------------------------------------------------------------------
// The off bar (B.4 last part, b06): the person's own tap, right here, with no trip to Settings.

export const OffBar: React.FC<{ s: PocketSettings; justOn: { prev: string; kit: string | null } | null; onTurnedOn: (j: { prev: string; kit: string | null } | null) => void }> = ({
  s,
  justOn,
  onTurnedOn,
}) => {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const off = s.loaded && !s.failed && kitAvailability(s.stored, '') === 'all-off';
  if (!off && !justOn) return null;
  const turnOn = async () => {
    setBusy(true);
    setError(null);
    const prev = s.stored;
    const ok = await savePocketApps('on');
    setBusy(false);
    if (ok) onTurnedOn({ prev, kit: null });
    else setError(pocketSaveError(false));
  };
  const undo = async () => {
    if (!justOn) return;
    setBusy(true);
    setError(null);
    const ok = await savePocketApps(justOn.prev);
    setBusy(false);
    if (ok) onTurnedOn(null);
    else setError(pocketSaveError(true));
  };
  if (justOn && !off)
    return (
      <div role="status" data-off-bar="on" className="flex min-h-[60px] items-center gap-3 rounded-2xl border border-[color-mix(in_srgb,var(--kw-ok)_40%,transparent)] bg-[color-mix(in_srgb,var(--kw-ok)_8%,transparent)] px-4 py-3">
        <Check size={18} className="shrink-0 text-ok" aria-hidden="true" />
        <p className="min-w-0 flex-1 text-[15px] text-zinc-100 sm:text-[14px]">{onTitleFor(justOn.kit ? galleryKit(justOn.kit).name : null)}</p>
        <button type="button" onClick={() => void undo()} disabled={busy} className={`${btnQuiet} min-h-11 px-4 text-[15px] sm:min-h-9 sm:text-[13px]`}>
          Undo
        </button>
        {error && (
          <p role="alert" className="basis-full text-[13px] text-bad">
            {error}
          </p>
        )}
      </div>
    );
  return (
    <div data-off-bar="off" className="flex flex-wrap items-center gap-3 rounded-2xl border border-amber-300/40 bg-amber-300/[0.06] px-4 py-3">
      <Power size={20} className="shrink-0 text-zinc-200" aria-hidden="true" />
      <div className="min-w-0 flex-1">
        <p className="text-[16px] font-semibold text-zinc-50 sm:text-[14px]">{OFF_TITLE}</p>
        <p className="text-[14px] text-zinc-300 sm:text-[13px]">{OFF_LINE}</p>
      </div>
      <button type="button" onClick={() => void turnOn()} disabled={busy} className={`${btnPrimary} min-h-11 px-5 text-[16px] sm:min-h-9 sm:text-[14px]`}>
        {busy && <Loader2 size={15} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />}
        Turn on
      </button>
      {error && (
        <p role="alert" className="basis-full text-[13px] text-bad">
          {error}
        </p>
      )}
    </div>
  );
};

// ---------------------------------------------------------------------------------------------------------------
// Step 1: the gallery (B.2, b02). Phone: rows; desktop: a 2-column grid (4 on the wide page).

export const Gallery: React.FC<{
  s: PocketSettings;
  layout: 'list' | 'grid' | 'page';
  onUse: (kit: string) => void;
  onDescribe: () => void;
  onTurnedOn: (j: { prev: string; kit: string | null } | null) => void;
  now?: Date;
}> = ({ s, layout, onUse, onDescribe, onTurnedOn, now = new Date() }) => {
  const kits = galleryKits(s.kits);
  const [busyKit, setBusyKit] = useState<string | null>(null);
  const [kitError, setKitError] = useState<string | null>(null);
  const turnOnKit = async (kit: string) => {
    setBusyKit(kit);
    setKitError(null);
    const prev = s.stored;
    const ok = await savePocketApps(withKitOn(prev, kit));
    setBusyKit(null);
    if (ok) onTurnedOn({ prev, kit });
    else setKitError(pocketSaveError(true));
  };
  const grid = layout !== 'list';
  return (
    <div className="space-y-3">
      <button
        type="button"
        onClick={onDescribe}
        data-describe
        className="group flex w-full items-center gap-3 rounded-2xl border border-dashed border-sky-400/60 bg-sky-500/[0.08] px-4 py-3 text-left transition-colors hover:bg-sky-500/[0.14] focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-300"
      >
        <span className="grid h-11 w-11 shrink-0 place-items-center rounded-xl bg-sky-500/25 text-sky-200" aria-hidden="true">
          <WandSparkles size={20} />
        </span>
        <span className="min-w-0 flex-1">
          <span className="block text-[16px] font-bold text-zinc-50 sm:text-[14px]">{s.make ? 'Make your own…' : 'Describe your own…'}</span>
          <span className="block text-[14px] leading-5 text-zinc-300 sm:text-[12.5px]">Say what you need; your bot picks the closest kit and asks the rest.</span>
        </span>
        <ChevronRight size={18} className="shrink-0 text-zinc-300" aria-hidden="true" />
      </button>
      {s.loaded && kits.length === 0 && <p className="px-1 text-[14px] text-zinc-400">This kwant has no pocket kits yet. Describe what you need and your bot will help.</p>}
      {!s.loaded && (
        <div className={grid ? 'grid grid-cols-2 gap-3' : 'space-y-2'} aria-hidden="true">
          {[0, 1, 2, 3].map((i) => (
            <div key={i} className="h-[76px] rounded-2xl border border-hairline bg-surface-raised" />
          ))}
        </div>
      )}
      <ul className={grid ? `grid gap-3 ${layout === 'page' ? 'grid-cols-2 xl:grid-cols-4' : 'grid-cols-2'}` : 'space-y-2'} aria-label="Pocket apps you can make" data-gallery={layout}>
        {kits.map((k) => {
          const avail = kitAvailability(s.stored, k.id);
          const allOff = !s.loaded || s.failed ? false : avail === 'all-off';
          const kitOff = avail === 'kit-off';
          const season = inSeason(k, now);
          const nameId = `kit-${k.id}-name`;
          const action = allOff ? (
            <button type="button" disabled aria-describedby={nameId} className={`${btnQuiet} min-h-11 px-4 text-[16px] ${grid ? 'w-full sm:min-h-9 sm:text-[13px]' : ''}`}>
              Off
            </button>
          ) : kitOff ? (
            <button type="button" onClick={() => void turnOnKit(k.id)} disabled={busyKit !== null} aria-describedby={nameId} className={`${btnQuiet} min-h-11 px-4 text-[15px] ${grid ? 'w-full sm:min-h-9 sm:text-[13px]' : ''}`}>
              {busyKit === k.id && <Loader2 size={14} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />}
              Turn on
            </button>
          ) : (
            <button type="button" onClick={() => onUse(k.id)} aria-describedby={nameId} className={`${btnQuiet} min-h-11 px-4 text-[16px] hover:border-sky-400 ${grid ? 'w-full sm:min-h-9 sm:text-[13px]' : ''}`} data-use={k.id}>
              {grid ? 'Use this' : 'Use'}
            </button>
          );
          return (
            <li
              key={k.id}
              data-kit={k.id}
              className={`rounded-2xl border border-hairline-strong bg-surface-raised ${grid ? 'flex flex-col gap-2 p-3.5' : 'flex min-h-[60px] items-center gap-3 px-3 py-2.5'} ${allOff ? 'opacity-60' : ''}`}
            >
              {grid ? (
                <>
                  <div className="flex items-start justify-between gap-2">
                    <KitCreature kit={k} size={32} />
                    {season && <span className="rounded-full border border-sky-700 px-2 py-0.5 text-[11px] font-semibold text-sky-200">{k.season!.label}</span>}
                    {kitOff && <span className="rounded-full border border-hairline-strong px-2 py-0.5 text-[11px] text-zinc-300">Turned off</span>}
                  </div>
                  <div className="min-w-0 flex-1">
                    <p id={nameId} className="text-[15px] font-bold text-zinc-50 sm:text-[14px]">
                      {k.name}
                    </p>
                    <p className="text-[13px] leading-5 text-zinc-400 sm:text-[12.5px]">{k.line}</p>
                  </div>
                  {action}
                </>
              ) : (
                <>
                  <KitCreature kit={k} size={36} />
                  <div className="min-w-0 flex-1">
                    <p className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
                      <span id={nameId} className="text-[15px] font-bold text-zinc-50">
                        {k.name}
                      </span>
                      {season && <span className="rounded-full border border-sky-700 px-2 py-px text-[11px] font-semibold text-sky-200">{k.season!.label}</span>}
                      {kitOff && <span className="rounded-full border border-hairline-strong px-2 py-px text-[11px] text-zinc-300">Turned off</span>}
                    </p>
                    <p className="text-[12.5px] leading-[18px] text-zinc-400">{k.line}</p>
                  </div>
                  {action}
                </>
              )}
            </li>
          );
        })}
      </ul>
      {kitError && (
        <p role="alert" className="text-[13px] text-bad">
          {kitError}
        </p>
      )}
    </div>
  );
};

// ---------------------------------------------------------------------------------------------------------------
// Step 2: the questions (B.3, b03-b05). Each fills a real create-tool field; see pocketGallery.ts.

const NamesQ: React.FC<{ people: string[]; onChange: (p: string[]) => void }> = ({ people, onChange }) => {
  const [draft, setDraft] = useState('');
  const add = () => {
    const n = draft.trim().slice(0, 40);
    if (!n || people.length >= 29 || people.some((p) => p.toLowerCase() === n.toLowerCase())) return;
    onChange([...people, n]);
    setDraft('');
  };
  return (
    <div className="flex flex-wrap items-center gap-2 rounded-xl border border-hairline-strong bg-surface-main p-2">
      <span className="inline-flex min-h-10 items-center gap-1.5 rounded-lg border border-hairline-strong bg-surface-raised px-2.5 text-[15px] text-zinc-100 sm:min-h-8 sm:text-[13px]">
        <ModernAvatar role="traveler" name="You" size={20} modelBadge={false} face="plain" />
        You
      </span>
      {people.map((p, i) => (
        <span key={p} className="inline-flex min-h-10 items-center rounded-lg border border-hairline-strong bg-surface-raised pl-2.5 text-[15px] text-zinc-100 sm:min-h-8 sm:text-[13px]">
          {p}
          <button
            type="button"
            aria-label={`Remove ${p}`}
            onClick={() => onChange(people.filter((_, j) => j !== i))}
            className="grid h-10 w-8 place-items-center rounded-lg text-zinc-400 hover:text-zinc-100 sm:h-8 sm:w-6 kw-focus"
          >
            <X size={14} aria-hidden="true" />
          </button>
        </span>
      ))}
      <span className="inline-flex min-w-[9rem] flex-1 items-center gap-1 text-zinc-300">
        <Plus size={14} aria-hidden="true" />
        <input
          aria-label="Add a name"
          value={draft}
          maxLength={40}
          placeholder="Add a name"
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' || e.key === ',') {
              e.preventDefault();
              add();
            }
          }}
          onBlur={add}
          className="min-h-10 w-full bg-transparent text-[15px] text-zinc-50 placeholder:text-zinc-400 focus:outline-none sm:min-h-8 sm:text-[13px]"
        />
      </span>
    </div>
  );
};

const PickInput: React.FC<{ kind: 'date' | 'datetime-local'; label: string; value: string; onChange: (v: string) => void }> = ({ kind, label, value, onChange }) => (
  <input type={kind} aria-label={label} value={value} onChange={(e) => onChange(e.target.value)} className={`${fieldCls} mt-2 [color-scheme:dark]`} />
);

export const Questions: React.FC<{ x: Answers; set: (x: Answers) => void; now: Date; lang?: string }> = ({ x, set, now, lang }) => {
  const up = <T,>(patch: Partial<T>) => set({ ...x, a: { ...(x.a as T), ...patch } } as unknown as Answers);
  switch (x.kit) {
    case 'quiz': {
      const a = x.a as QuizAnswers;
      const fri = nextWeekday(now, 5, 18);
      const tn = tonight8(now);
      return (
        <>
          <Question n={1} title="When?" group>
            <Pill on={a.when === 'now'} onClick={() => up<QuizAnswers>({ when: 'now' })}>Now</Pill>
            <Pill on={a.when === 'tonight'} onClick={() => up<QuizAnswers>({ when: 'tonight' })}>{tn.getDate() === now.getDate() ? 'Tonight 8 PM' : 'Tomorrow 8 PM'}</Pill>
            <Pill on={a.when === 'friday'} onClick={() => up<QuizAnswers>({ when: 'friday' })}>{shortWhen(fri)}</Pill>
            <Pill on={a.when === 'pick'} onClick={() => up<QuizAnswers>({ when: 'pick' })}>Pick…</Pill>
          </Question>
          {a.when === 'pick' && <PickInput kind="datetime-local" label="Quiz day and time" value={a.pick} onChange={(v) => up<QuizAnswers>({ pick: v })} />}
          <Question n={2} title="About what?" optional hint="Your bot writes the questions. You see them before anyone plays.">
            <TextQ label="About what?" value={a.about} max={200} placeholder="Mixed: our team, films, geography" onChange={(v) => up<QuizAnswers>({ about: v })} />
          </Question>
          <Question n={3} title="How many rounds?" group>
            {([1, 3, 5] as const).map((r) => (
              <Pill key={r} on={a.rounds === r} onClick={() => up<QuizAnswers>({ rounds: r })} label={`${r} ${r === 1 ? 'round' : 'rounds'}`}>
                {r}
              </Pill>
            ))}
          </Question>
        </>
      );
    }
    case 'santa': {
      const a = x.a as SantaAnswers;
      const fri = nextWeekday(now, 5, 0);
      const d24 = dec24(now);
      return (
        <>
          <Question n={1} title="Call it">
            <TextQ label="Call it" value={a.title} max={80} onChange={(v) => up<SantaAnswers>({ title: v })} />
          </Question>
          <Question n={2} title="Gift day" group>
            <Pill on={a.day === 'friday'} onClick={() => up<SantaAnswers>({ day: 'friday' })}>{`Fri, ${fri.toLocaleString('en', { month: 'short' })} ${fri.getDate()}`}</Pill>
            {d24.getTime() !== fri.getTime() && (
              <Pill on={a.day === 'dec24'} onClick={() => up<SantaAnswers>({ day: 'dec24' })}>
                Dec 24
              </Pill>
            )}
            <Pill on={a.day === 'pick'} onClick={() => up<SantaAnswers>({ day: 'pick' })}>Pick…</Pill>
          </Question>
          {a.day === 'pick' && <PickInput kind="date" label="Gift day" value={a.pick} onChange={(v) => up<SantaAnswers>({ pick: v })} />}
          <Question n={3} title="Budget" optional group>
            <Pill on={a.budget === 0} onClick={() => up<SantaAnswers>({ budget: 0 })}>No limit</Pill>
            {([20, 30, 50] as const).map((b) => (
              <Pill key={b} on={a.budget === b} onClick={() => up<SantaAnswers>({ budget: b })}>
                {money(b, a.currency, lang)}
              </Pill>
            ))}
          </Question>
        </>
      );
    }
    case 'split': {
      const a = x.a as SplitAnswers;
      const top = ['EUR', 'USD', 'GBP'];
      const shown = top.includes(a.currency) ? top : [a.currency, ...top.slice(0, 2)];
      return (
        <>
          <Question n={1} title="Trip name">
            <TextQ label="Trip name" value={a.title} max={80} placeholder="Lisbon trip" onChange={(v) => up<SplitAnswers>({ title: v })} />
          </Question>
          <Question n={2} title="Who’s in?" aside={`${a.people.length + 1} ${a.people.length ? 'people' : 'person'}`} hint="Others can add themselves from the link.">
            <NamesQ people={a.people} onChange={(p) => up<SplitAnswers>({ people: p })} />
          </Question>
          <Question n={3} title="Currency" group>
            {shown.map((c) => (
              <Pill key={c} on={a.currency === c} onClick={() => up<SplitAnswers>({ currency: c })}>
                {c}
              </Pill>
            ))}
            <label className="inline-flex min-h-11 items-center rounded-full border border-hairline-strong px-3 text-[15px] text-zinc-200 focus-within:outline focus-within:outline-2 focus-within:outline-sky-300 sm:min-h-9 sm:text-[14px]">
              <span className="sr-only">More currencies</span>
              <select
                value={shown.includes(a.currency) ? '' : a.currency}
                onChange={(e) => e.target.value && up<SplitAnswers>({ currency: e.target.value })}
                className="bg-transparent text-zinc-200 focus:outline-none [color-scheme:dark]"
              >
                <option value="">More…</option>
                {SPLIT_CURRENCIES.filter((c) => !shown.includes(c)).map((c) => (
                  <option key={c} value={c}>
                    {c}
                  </option>
                ))}
              </select>
            </label>
          </Question>
        </>
      );
    }
    case 'gather': {
      const a = x.a as SignupAnswers;
      return (
        <>
          <Question n={1} title="What for?">
            <TextQ label="What for?" value={a.title} max={80} placeholder="Friday drinks" onChange={(v) => up<SignupAnswers>({ title: v })} />
          </Question>
          <Question n={2} title="When?" optional hint="Your bot asks whether it’s an RSVP, time slots or a vote.">
            <TextQ label="When?" value={a.when} max={60} placeholder="Fri, Dec 4, 6 PM" onChange={(v) => up<SignupAnswers>({ when: v })} />
          </Question>
        </>
      );
    }
    case 'wall': {
      const a = x.a as WallAnswers;
      const sat = nextWeekday(now, 6, 20);
      return (
        <>
          <Question n={1} title="Call it">
            <TextQ label="Call it" value={a.title} max={80} placeholder="Mia’s 30th" onChange={(v) => up<WallAnswers>({ title: v })} />
          </Question>
          <Question n={2} title="When’s the party?" group>
            <Pill on={a.when === 'tonight'} onClick={() => up<WallAnswers>({ when: 'tonight' })}>Tonight</Pill>
            <Pill on={a.when === 'saturday'} onClick={() => up<WallAnswers>({ when: 'saturday' })}>{shortWhen(sat)}</Pill>
            <Pill on={a.when === 'pick'} onClick={() => up<WallAnswers>({ when: 'pick' })}>Pick…</Pill>
          </Question>
          {a.when === 'pick' && <PickInput kind="datetime-local" label="Party day and time" value={a.pick || localDateTimeValue(tonight8(now))} onChange={(v) => up<WallAnswers>({ pick: v })} />}
        </>
      );
    }
    case 'desk': {
      const a = x.a as DeskAnswers;
      return (
        <>
          <Question n={1} title="The place’s name">
            <TextQ label="The place’s name" value={a.place} max={60} placeholder="Casa Azul" onChange={(v) => up<DeskAnswers>({ place: v })} />
          </Question>
          <Question n={2} title="What should it know?" optional hint="Check-in, Wi-Fi, parking, house rules. Your bot answers only from this.">
            <TextQ area label="What should it know?" value={a.guide} max={1500} placeholder="Check-in from 3 PM. Parking in the yard." onChange={(v) => up<DeskAnswers>({ guide: v })} />
          </Question>
        </>
      );
    }
    case 'queue': {
      const a = x.a as QueueAnswers;
      return (
        <>
          <Question n={1} title="Call it">
            <TextQ label="Call it" value={a.title} max={40} placeholder="Bakery counter" onChange={(v) => up<QueueAnswers>({ title: v })} />
          </Question>
          <Question n={2} title="Closes by itself at" optional group>
            <Pill on={a.until === 'none'} onClick={() => up<QueueAnswers>({ until: 'none' })}>When I close it</Pill>
            <Pill on={a.until === '12:00'} onClick={() => up<QueueAnswers>({ until: '12:00' })}>12:00</Pill>
            <Pill on={a.until === '18:00'} onClick={() => up<QueueAnswers>({ until: '18:00' })}>18:00</Pill>
          </Question>
          <Question n={3} title="Ask for a first name?" group>
            <Pill on={!a.askName} onClick={() => up<QueueAnswers>({ askName: false })}>No, just a number</Pill>
            <Pill on={a.askName} onClick={() => up<QueueAnswers>({ askName: true })}>Yes</Pill>
          </Question>
        </>
      );
    }
    default: {
      const a = x.a as OtherAnswers;
      return (
        <Question n={1} title="What’s it for?" optional>
          <TextQ label="What’s it for?" value={a.what} max={500} onChange={(v) => up<OtherAnswers>({ what: v })} />
        </Question>
      );
    }
  }
};

// ---------------------------------------------------------------------------------------------------------------
// The sheet: gallery → questions (or Describe your own…) → Make it.

export type SendResult = boolean | string | void;

export interface PocketGallerySheetProps {
  /** Who answers in this chat ("Assistant", "#general"): the dock's "Sends to <bot>". */
  botName: string;
  /** The chat's channel name, for the Santa and Split name defaults. */
  channel?: string | null;
  phone: boolean;
  /** Start on a kit's questions (the Pocket apps page's Use). */
  startKit?: string | null;
  /** Start on "Describe your own…" (the page's dashed card). */
  startDescribe?: boolean;
  /** The composer's own send path. false or a string is a failed send. */
  send: (text: string) => Promise<SendResult> | SendResult;
  onClose: () => void;
  /** After a send went through: the sheet closes, focus goes to the composer. */
  onSent?: () => void;
  now?: Date;
}

type Step = { at: 'gallery' } | { at: 'describe'; text: string } | { at: 'kit'; x: Answers };

export const PocketGallerySheet: React.FC<PocketGallerySheetProps> = ({ botName, channel, phone, startKit, startDescribe, send, onClose, onSent, now: fixedNow }) => {
  const s = usePocketSettings();
  const [now] = useState(() => fixedNow ?? new Date());
  const lang = typeof navigator !== 'undefined' ? navigator.language : undefined;
  const [step, setStep] = useState<Step>(() => (startKit ? { at: 'kit', x: defaultAnswers(startKit, { now, channel, lang }) } : startDescribe ? { at: 'describe', text: '' } : { at: 'gallery' }));
  // Answers per kit stay while the sheet is open, so Back and Use again keep them (and an error keeps them).
  const kept = useRef(new Map<string, Answers>());
  const [justOn, setJustOn] = useState<{ prev: string; kit: string | null } | null>(null);
  const [phase, setPhase] = useState<{ s: 'edit' } | { s: 'sending'; slow: boolean } | { s: 'error'; reason: string }>({ s: 'edit' });
  const root = useRef<HTMLDivElement>(null);
  const titleId = useId();
  const sending = phase.s === 'sending';
  // The menu item that opened the sheet unmounts, so focus falls back to the composer's "+".
  useEscapeLayer(root, true, () => !sending && onClose(), {
    modal: true,
    fallback: () => document.querySelector<HTMLElement>('[data-composer-plus]'),
  });

  useEffect(() => {
    void loadPocketSettings();
  }, []);
  // Each step starts at its top, with focus on the sheet so the screen reader reads the new step.
  const firstStep = useRef(true);
  useEffect(() => {
    root.current?.scrollTo?.({ top: 0 });
    // The button that changed the step (Use, Back) unmounts; keep focus inside the sheet.
    if (firstStep.current) firstStep.current = false;
    else root.current?.focus({ preventScroll: true });
  }, [step.at]);

  const useKit = (kit: string) => {
    setPhase({ s: 'edit' });
    setStep({ at: 'kit', x: kept.current.get(kit) ?? defaultAnswers(kit, { now, channel, lang }) });
  };
  const back = () => {
    if (step.at === 'kit') kept.current.set(step.x.kit, step.x);
    setPhase({ s: 'edit' });
    setStep({ at: 'gallery' });
  };

  const text = step.at === 'kit' ? pocketMessage(step.x, { now, lang }) : step.at === 'describe' ? describeMessage(step.text) : '';
  const ready = step.at === 'kit' ? answersReady(step.x, now) : step.at === 'describe' ? step.text.trim().length > 0 : false;
  const kitOn = step.at === 'kit' ? kitAvailability(s.stored, step.x.kit) === 'on' || !s.loaded || s.failed : true;

  const make = async () => {
    if (!ready || sending || !kitOn) return;
    setPhase({ s: 'sending', slow: false });
    const t = window.setTimeout(() => setPhase((p) => (p.s === 'sending' ? { s: 'sending', slow: true } : p)), SLOW_MS);
    let r: SendResult;
    try {
      r = await send(text);
    } catch (e) {
      r = e instanceof Error && e.message ? e.message : false;
    }
    window.clearTimeout(t);
    if (r === false || typeof r === 'string') {
      setPhase({ s: 'error', reason: typeof r === 'string' && r ? r : NOT_SENT });
      return;
    }
    onSent?.();
    onClose();
  };
  const askInChat = () => {
    askAbout(text);
    onClose();
  };

  const kit = step.at === 'kit' ? galleryKit(step.x.kit) : null;
  const header =
    step.at === 'gallery' ? (
      <div className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <h2 id={titleId} className="text-[20px] font-bold leading-7 text-zinc-50 sm:text-[17px]">
            New pocket app
          </h2>
          <div className="mt-0.5 flex flex-wrap items-center gap-x-3 gap-y-1">
            <p className="text-[14px] text-zinc-300 sm:text-[13px]">Pick one. Guests join with a QR code, no account.</p>
            <Steps at={1} />
          </div>
        </div>
        <button type="button" aria-label="Close" onClick={onClose} disabled={sending} className="-mr-1 grid h-11 w-11 shrink-0 place-items-center rounded-xl text-zinc-300 hover:bg-surface-overlay hover:text-zinc-50 kw-focus">
          <X size={20} aria-hidden="true" />
        </button>
      </div>
    ) : (
      <div className="flex items-center gap-2">
        <button type="button" aria-label="Back to the gallery" onClick={back} disabled={sending} className="-ml-2 grid h-11 w-11 shrink-0 place-items-center rounded-xl text-zinc-300 hover:bg-surface-overlay hover:text-zinc-50 kw-focus disabled:opacity-40">
          <ChevronLeft size={22} aria-hidden="true" />
        </button>
        {kit ? (
          <KitCreature kit={kit} size={40} />
        ) : (
          <span className="grid h-12 w-12 shrink-0 place-items-center rounded-xl bg-sky-500/25 text-sky-200" aria-hidden="true">
            <WandSparkles size={22} />
          </span>
        )}
        <div className="min-w-0 flex-1">
          <h2 id={titleId} className="text-[19px] font-bold leading-7 text-zinc-50 sm:text-[17px]">
            {kit ? kit.name : s.make ? 'Make your own' : 'Describe your own'}
          </h2>
          <p className="text-[14px] leading-5 text-zinc-300 sm:text-[12.5px]">{kit ? kit.line : 'Say what you need; your bot picks the closest kit and asks the rest.'}</p>
          {phone && (
            <div className="mt-1.5">
              <Steps at={2} />
            </div>
          )}
        </div>
        {!phone && <Steps at={2} />}
        {!phone && (
          <button type="button" aria-label="Close" onClick={onClose} disabled={sending} className="-mr-1 grid h-10 w-10 shrink-0 place-items-center rounded-xl text-zinc-300 hover:bg-surface-overlay hover:text-zinc-50 kw-focus">
            <X size={18} aria-hidden="true" />
          </button>
        )}
      </div>
    );

  const body =
    step.at === 'gallery' ? (
      <div className="space-y-3">
        <OffBar s={s} justOn={justOn} onTurnedOn={setJustOn} />
        {s.failed && <p className="text-[13px] text-zinc-400">Couldn’t read which pocket apps are on. Showing what this kwant can make.</p>}
        <Gallery s={s} layout={phone ? 'list' : 'grid'} onUse={useKit} onDescribe={() => setStep({ at: 'describe', text: '' })} onTurnedOn={setJustOn} now={now} />
      </div>
    ) : step.at === 'describe' ? (
      <Question n={1} title="What do you need?">
        <TextQ area autoFocus label="What do you need?" value={step.text} max={1000} placeholder="A pub quiz for 12 people on Friday, or a list of who brings what." onChange={(v) => setStep({ at: 'describe', text: v })} />
      </Question>
    ) : (
      <div className="space-y-5">
        <Questions x={step.x} set={(x) => setStep({ at: 'kit', x })} now={now} lang={lang} />
        <div className="rounded-2xl border border-hairline-strong bg-surface-raised px-4 py-3" data-already-set>
          <p className="mb-1 text-[13px] text-zinc-400">Already set (change later by chat)</p>
          <dl className="space-y-1">
            {alreadySet(step.x.kit).map(([k, v]) => (
              <div key={k} className="flex flex-wrap justify-between gap-x-3 text-[15px] sm:text-[13px]">
                <dt className="text-zinc-400">{k}</dt>
                <dd className="text-right font-semibold text-zinc-100">{v}</dd>
              </div>
            ))}
          </dl>
        </div>
        {!kitOn && <p className="text-[13px] text-amber-200">This pocket app is turned off. Go back and turn it on first.</p>}
      </div>
    );

  const dock =
    step.at === 'gallery' ? null : (
      <div className="border-t border-hairline bg-surface-side px-4 pb-[max(12px,env(safe-area-inset-bottom))] pt-3 sm:rounded-b-2xl sm:px-5" data-dock>
        <p className="mb-2 flex items-start gap-2 text-[14px] leading-5 text-zinc-300 sm:text-[12.5px]" data-sends>
          <MessageSquare size={16} className="mt-0.5 shrink-0 text-zinc-400" aria-hidden="true" />
          <span className="min-w-0">
            Sends to {botName}: “{text}”
          </span>
        </p>
        {phase.s === 'error' ? (
          <div role="alert" className="space-y-2" data-make-error>
            <p className="flex items-start gap-2">
              <span className="inline-flex shrink-0 items-center rounded-full border border-rose-300/40 bg-rose-300/10 px-2.5 py-0.5 text-[12px] font-semibold text-bad">Not made</span>
              <span className="min-w-0 flex-1 text-[14px] leading-5 text-zinc-200 sm:text-[13px]">{makeError(phase.reason)}</span>
            </p>
            <div className="flex gap-2">
              <button type="button" onClick={() => void make()} className={`${btnPrimary} min-h-[52px] flex-1 text-[17px] sm:min-h-11 sm:text-[15px]`}>
                Try again
              </button>
              <button type="button" onClick={askInChat} className={`${btnQuiet} min-h-[52px] px-4 text-[16px] sm:min-h-11 sm:text-[14px]`}>
                Ask in chat
              </button>
            </div>
          </div>
        ) : (
          <button type="button" onClick={() => void make()} disabled={!ready || sending || !kitOn} aria-disabled={!ready || !kitOn} className={`${btnPrimary} min-h-[52px] w-full text-[17px] sm:min-h-11 sm:text-[15px]`} data-make>
            {sending ? <Loader2 size={18} className="animate-spin motion-reduce:animate-none" aria-hidden="true" /> : <QrCode size={18} aria-hidden="true" />}
            {sending ? MAKING : step.at === 'describe' ? 'Send to my bot' : 'Make it and show the QR'}
          </button>
        )}
        <p role="status" className="mt-1.5 min-h-[1em] text-center text-[13px] text-zinc-400 empty:hidden">
          {sending && phase.slow ? STILL_WORKING : ''}
        </p>
      </div>
    );

  return (
    <div className={`fixed inset-0 z-[70] ${phone ? '' : 'grid place-items-center p-6'} bg-[rgb(6_3_20/.62)]`} onClick={() => !sending && onClose()} data-pocket-sheet-scrim>
      <div
        ref={root}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        tabIndex={-1}
        data-pocket-sheet={step.at}
        data-phase={phase.s}
        onClick={(e) => e.stopPropagation()}
        className={`[--kw-avatar-cut:var(--kw-surface-side)] flex flex-col bg-surface-side outline-none ${reduceMotion() ? '' : phone ? 'animate-[t-sheet_200ms_ease-out]' : 'animate-[t-rise_180ms_ease-out]'} motion-reduce:animate-none ${
          phone
            ? 'absolute inset-x-0 bottom-0 max-h-[94%] rounded-t-2xl border-t border-hairline-strong'
            : `${step.at === 'gallery' ? 'w-[680px]' : 'w-[520px]'} max-h-[calc(100vh-48px)] max-w-[calc(100vw-32px)] rounded-2xl border border-hairline-strong shadow-raised`
        }`}
      >
        {phone && <span aria-hidden="true" className="mx-auto mt-2 h-1 w-10 shrink-0 rounded-full bg-zinc-600" />}
        <div className="shrink-0 px-4 pb-3 pt-3 sm:px-5 sm:pt-5">{header}</div>
        <div className="min-h-0 flex-1 overflow-y-auto px-4 pb-4 sm:px-5 sm:pb-5">{body}</div>
        {dock}
      </div>
    </div>
  );
};

// ---------------------------------------------------------------------------------------------------------------
// The Pocket apps page (B.1, b01-1440): running apps on top, the gallery below.

const runningLine = (p: PocketCard): string => {
  const who = `${p.players} joined`;
  return `${galleryKit(p.kit).name} · ${who}`;
};

export const PocketAppsPage: React.FC<{
  phone: boolean;
  onUse: (kit: string | null) => void;
  /** Open the bot's chat that holds this pocket app's card. */
  onOpenPocket: (p: PocketCard) => void;
  /** Bumped after a pocket app was made, to re-read the list. */
  refreshKey?: number;
  /** Phone: back to the list. */
  onBack?: () => void;
}> = ({ phone, onUse, onOpenPocket, refreshKey = 0, onBack }) => {
  const s = usePocketSettings();
  const [running, setRunning] = useState<PocketCard[] | null>(null);
  const [listFailed, setListFailed] = useState(false);
  const [justOn, setJustOn] = useState<{ prev: string; kit: string | null } | null>(null);
  useEffect(() => {
    void loadPocketSettings();
  }, []);
  useEffect(() => {
    let live = true;
    setListFailed(false);
    pocketApi.list().then(
      (l) => live && setRunning((l.pockets ?? []).filter((p) => !pocketEnded(p))),
      () => {
        if (!live) return;
        setRunning([]);
        setListFailed(true);
      },
    );
    return () => {
      live = false;
    };
  }, [refreshKey, s.stored]);
  return (
    <main className="flex h-full min-h-0 min-w-0 flex-1 flex-col bg-surface-main" aria-labelledby="pocket-apps-title" data-pocket-page>
      <header className="flex shrink-0 items-center gap-3 border-b border-hairline px-4 py-3 sm:px-6">
        {phone && onBack ? (
          <button type="button" aria-label="Back" onClick={onBack} className="-ml-2 grid h-11 w-11 shrink-0 place-items-center rounded-xl text-zinc-300 hover:bg-surface-overlay hover:text-zinc-50 kw-focus">
            <ChevronLeft size={22} aria-hidden="true" />
          </button>
        ) : (
          <Boxes size={20} className="shrink-0 text-zinc-300" aria-hidden="true" />
        )}
        <div className="min-w-0 flex-1">
          <h1 id="pocket-apps-title" className="text-[17px] font-bold text-zinc-50 sm:text-[15px]">
            Pocket apps
          </h1>
          <p className="text-[13px] leading-[18px] text-zinc-400 sm:truncate sm:text-[12px]">Little apps guests open from a QR code, no account</p>
        </div>
        <button type="button" onClick={() => onUse(null)} className={`${btnPrimary} min-h-11 shrink-0 px-3.5 text-[14px] sm:min-h-9 sm:text-[13px]`}>
          <Plus size={16} aria-hidden="true" />
          {phone ? 'New' : 'New pocket app'}
        </button>
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto px-4 py-5 sm:px-8">
        <div className="mx-auto max-w-5xl space-y-6">
          <section aria-labelledby="pocket-running" className="space-y-2.5">
            <h2 id="pocket-running" className="text-[12px] font-semibold uppercase tracking-wider text-zinc-400">
              Running now
            </h2>
            {running === null ? (
              <div className="h-[72px] rounded-2xl border border-hairline bg-surface-raised" aria-hidden="true" />
            ) : running.length === 0 ? (
              <div className="flex items-center gap-3 rounded-2xl border border-dashed border-hairline-strong px-4 py-4" data-pocket-empty>
                <span className="flex shrink-0 -space-x-1.5" aria-hidden="true">
                  {(['quizmaster', 'santa', 'tally'] as const).map((c) => (
                    <ModernAvatar key={c} role={c} name={c} size={28} modelBadge={false} face="plain" />
                  ))}
                </span>
                <p className="text-[15px] text-zinc-200 sm:text-[14px]">{listFailed ? 'Couldn’t load your pocket apps. They’re still running.' : EMPTY_PAGE}</p>
              </div>
            ) : (
              <ul className="grid gap-3 sm:grid-cols-2" data-running>
                {running.map((p) => {
                  const k = galleryKit(p.kit);
                  return (
                    <li key={p.code} className="flex min-h-[72px] items-center gap-3 rounded-2xl border border-hairline-strong bg-surface-raised px-3.5 py-3">
                      <KitCreature kit={k} size={32} />
                      <div className="min-w-0 flex-1">
                        <p className="truncate text-[15px] font-bold text-zinc-50 sm:text-[14px]">{p.title}</p>
                        <p className="truncate text-[13px] text-zinc-400 sm:text-[12px]">{runningLine(p)}</p>
                      </div>
                      <button
                        type="button"
                        onClick={() => onOpenPocket(p)}
                        disabled={!p.owner_kwant_id}
                        title={p.owner_kwant_id ? undefined : 'Its bot is gone, so it has no chat'}
                        aria-label={`Open ${p.title} in its chat`}
                        className={`${btnQuiet} min-h-11 shrink-0 px-3.5 text-[14px] sm:min-h-9 sm:text-[13px]`}
                      >
                        Open
                      </button>
                    </li>
                  );
                })}
              </ul>
            )}
          </section>
          <section aria-labelledby="pocket-start" className="space-y-2.5">
            <h2 id="pocket-start" className="text-[12px] font-semibold uppercase tracking-wider text-zinc-400">
              Start one
            </h2>
            <OffBar s={s} justOn={justOn} onTurnedOn={setJustOn} />
            <Gallery s={s} layout={phone ? 'list' : 'page'} onUse={(k) => onUse(k)} onDescribe={() => onUse('')} onTurnedOn={setJustOn} />
          </section>
        </div>
      </div>
    </main>
  );
};
