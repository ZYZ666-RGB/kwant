// Dev mode Frameworks (df6a, Pixel): the Frameworks card in Settings › This space (design.md §1), the picker
// sheet with "When should the team stop for your OK?" (§2), and the team-settings row ("Other places").
// Data: Lin's df2 routes (#1487), client in ../frameworks. Not here: the composer chip (§6, needs df3) and
// the Building tab (Iris, after df3).

import React, { useEffect, useId, useRef, useState, useSyncExternalStore } from 'react';
import { createPortal } from 'react-dom';
import { Layers, Loader2, Plus, X } from 'lucide-react';
import {
  DEFAULT_FRAMEWORK,
  Framework,
  FrameworkError,
  Hat,
  MissingRole,
  STOP_CARDS,
  STOP_LINE,
  StopMode,
  TeamFrameworkFields,
  changedBody,
  comingLater,
  frameworkName,
  frameworksApi,
  hatLines,
  isCodingTeam,
  primaryLabel,
  stepLine,
  teamFrameworkId,
  teamStop,
} from '../frameworks';
import { useDevMode } from './DevModeSwitch';
import { devApi, devStore } from '../devMode';
import { ModernAvatar } from './ModernAvatar';
import { NewTag } from './NewTag';
import { markNewSeen } from '../whatsNew';
import { useEscapeLayer } from '../escape';

export interface FrameworkTeam extends TeamFrameworkFields {
  id: string;
  name: string;
  lead_kwant_id?: string;
  repo_url?: string | null;
  created_from_template?: string | null;
}
export interface FrameworkBot {
  id: string;
  name: string;
  avatar_sprite: string;
}

// ---------------------------------------------------------------------------
// What a save changed, so the card, the sheet and Manage team agree before the teams reload.

const saved = new Map<string, TeamFrameworkFields>();
const listeners = new Set<() => void>();
let version = 0;
const subscribe = (fn: () => void) => {
  listeners.add(fn);
  return () => listeners.delete(fn);
};
function remember(teamId: string, fields: TeamFrameworkFields) {
  saved.set(teamId, fields);
  version++;
  listeners.forEach((fn) => fn());
}
function useTeamView<T extends FrameworkTeam>(team: T): T {
  useSyncExternalStore(subscribe, () => version, () => 0);
  const s = saved.get(team.id);
  return s ? { ...team, ...s } : team;
}

function useFrameworks() {
  const [list, setList] = useState<Framework[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [seq, setSeq] = useState(0);
  useEffect(() => {
    let live = true;
    setError(null);
    frameworksApi.list().then(
      (l) => live && setList(l),
      (e: unknown) => live && setError(e instanceof Error ? e.message : 'Couldn’t load Frameworks.'),
    );
    return () => {
      live = false;
    };
  }, [seq]);
  return { list, error, retry: () => setSeq((n) => n + 1) };
}

// ---------------------------------------------------------------------------
// Shared bits

const ghostBtn =
  'inline-flex items-center justify-center gap-1.5 h-9 max-md:h-11 px-3 rounded-lg text-xs font-medium text-zinc-200 border border-zinc-700/60 bg-transparent hover:bg-white/[.06] transition-colors disabled:opacity-50 disabled:cursor-not-allowed kw-focus';
const primaryBtn =
  'inline-flex items-center justify-center gap-1.5 h-9 max-md:h-11 px-3.5 rounded-lg text-[13px] font-semibold text-white bg-sky-600 hover:bg-sky-700 transition-colors disabled:opacity-50 disabled:cursor-not-allowed kw-focus';

const Names: React.FC<{ ids: string[]; bots: Map<string, FrameworkBot> }> = ({ ids, bots }) => {
  const names = ids.map((id) => bots.get(id)?.name ?? 'A bot');
  return (
    <>
      {names.map((n, i) => (
        <React.Fragment key={ids[i]}>
          {i > 0 && (i === names.length - 1 ? ' and ' : ', ')}
          <b className="font-semibold text-zinc-100">{n}</b>
        </React.Fragment>
      ))}
    </>
  );
};

// ---------------------------------------------------------------------------
// §2 · The picker sheet

const FrameworkCard: React.FC<{
  f: Framework;
  name: string;
  checked: boolean;
  onPick: () => void;
  current: boolean;
  hats: Hat[];
  missing: MissingRole[];
  leadId: string | null;
  bots: Map<string, FrameworkBot>;
  teamName: string;
}> = ({ f, name, checked, onPick, current, hats, missing, leadId, bots, teamName }) => {
  const lines = current ? hatLines(f, hats, leadId) : [];
  const leadName = leadId ? bots.get(leadId)?.name ?? 'The lead' : 'The lead';
  return (
    <label
      className={`relative block rounded-xl border p-4 max-md:p-3.5 cursor-pointer transition-colors has-[:focus-visible]:ring-2 has-[:focus-visible]:ring-sky-400 has-[:focus-visible]:ring-offset-2 has-[:focus-visible]:ring-offset-zinc-900 ${
        checked ? 'border-sky-400 ring-1 ring-sky-400 bg-sky-500/[.06] shadow-[0_0_24px_-8px] shadow-sky-500/50' : 'border-zinc-800 bg-zinc-950/40 hover:border-zinc-700'
      }`}
      data-framework-card={f.id}
    >
      <div className="flex items-start gap-3">
        <input type="radio" name="fw-framework" value={f.id} checked={checked} onChange={onPick} className="sr-only" />
        <span aria-hidden="true" className={`mt-0.5 w-5 h-5 shrink-0 rounded-full border-2 grid place-items-center ${checked ? 'border-sky-400' : 'border-zinc-600'}`}>
          {checked && <span className="w-2.5 h-2.5 rounded-full bg-sky-400" />}
        </span>
        <div className="min-w-0 flex-1 space-y-2">
          <div>
            <p className="text-sm font-semibold text-zinc-100">{name}</p>
            <p className="text-xs leading-5 text-zinc-300">{f.best_for}</p>
          </div>
          {f.steps.length > 0 && (
            <div className="text-xs leading-5 text-zinc-300">
              <p>
                <span className="text-zinc-400">Steps: </span>
                {stepLine(f)}
              </p>
              {f.short_steps && (
                <p>
                  <span className="text-zinc-400">Small fixes: </span>
                  {stepLine(f, f.short_steps)}
                </p>
              )}
            </div>
          )}
          {lines.length > 0 && (
            <ul className="space-y-1" aria-label="Who does what">
              {lines.map((l) => (
                <li key={`${l.lead}-${l.roles}`} className="flex items-center gap-2 text-xs leading-5 text-zinc-300">
                  <span className="flex gap-0.5 shrink-0">
                    {l.bot_ids.slice(0, 3).map((id) => (
                      <ModernAvatar key={id} role={bots.get(id)?.avatar_sprite} name={bots.get(id)?.name} size={20} modelBadge={false} />
                    ))}
                  </span>
                  <span>
                    <Names ids={l.bot_ids} bots={bots} />
                    {l.lead && ' (lead)'}: {l.roles}
                  </span>
                </li>
              ))}
              {missing.map((m) => (
                <li key={m.role_id} className="flex items-center gap-2 text-xs leading-5 text-zinc-300" data-missing-role={m.role_id}>
                  <span aria-hidden="true" className="w-5 h-5 shrink-0 rounded-md border border-dashed border-zinc-500" />
                  <span>
                    <b className="font-semibold text-zinc-100">{m.label}</b>: nobody yet, {m.covered_by_bot_id ? bots.get(m.covered_by_bot_id)?.name ?? leadName : leadName} covers it
                  </span>
                </li>
              ))}
            </ul>
          )}
          {!current && f.roles.length > 0 && (
            <p className="text-xs leading-5 text-zinc-400">
              Roles: {f.roles.map((r) => r.label).join(', ')}. The lead covers any role nobody on {teamName} has.
            </p>
          )}
          <div className="space-y-0.5 text-[11px] leading-4 text-zinc-400">
            <p>
              Cost:{' '}
              <b className="font-semibold text-zinc-200">
                {f.cost_line ? `${f.cost_line}.` : 'Not measured yet'}
              </b>
              {f.id === DEFAULT_FRAMEWORK && f.cost_line ? ' Other Frameworks are measured against it.' : ''}
            </p>
            {f.files_line && <p>{f.files_line}</p>}
            {f.source_line && <p>{f.source_line}</p>}
          </div>
        </div>
      </div>
    </label>
  );
};

export const FrameworkSheet: React.FC<{
  team: FrameworkTeam;
  frameworks: Framework[];
  bots: FrameworkBot[];
  onClose: () => void;
  save?: typeof frameworksApi.putTeam;
}> = ({ team, frameworks, bots, onClose, save = frameworksApi.putTeam }) => {
  const rootRef = useRef<HTMLDivElement>(null);
  const titleId = useId();
  const current = { framework_id: teamFrameworkId(team), stop_mode: teamStop(team) };
  const [fw, setFw] = useState(current.framework_id);
  const [stop, setStop] = useState<StopMode>(current.stop_mode);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const body = changedBody(current, { framework_id: fw, stop_mode: stop });
  useEscapeLayer(rootRef, true, () => !busy && onClose(), { modal: true, unsaved: !!body });

  const available = frameworks.filter((f) => f.available);
  const later = comingLater(frameworks);
  const byId = new Map(bots.map((b) => [b.id, b]));
  const pickedName = frameworkName(frameworks, fw);

  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    // The sheet is portalled, but React still bubbles its submit to Manage team's <form>: stop it there.
    e.stopPropagation();
    if (busy) return;
    if (!body) return onClose();
    setBusy(true);
    setError(null);
    save(team.id, body).then(
      (r) => {
        remember(team.id, { framework_id: r.framework_id, stop_mode: r.stop_mode, hats: r.hats, missing_roles: r.missing_roles });
        onClose();
      },
      (err: unknown) => {
        setBusy(false);
        const status = err instanceof FrameworkError ? err.status : 0;
        setError(status === 400 || status === 403 ? (err as Error).message : '');
      },
    );
  };

  return createPortal(
    <div className="kw-dialog kw-dialog-bottom fixed inset-0 z-50 flex items-center justify-center p-4 bg-zinc-950/70 backdrop-blur-sm kw-scrim-in" data-framework-sheet>
      <div
        ref={rootRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        data-fw-sheet
        className="kw-dialog-panel kw-sheet !pb-0 outline-none w-full max-w-[680px] max-h-[90vh] overflow-y-auto rounded-2xl border border-zinc-800 bg-zinc-900 text-zinc-100 shadow-2xl"
      >
        <form onSubmit={submit}>
          <div className="px-6 pt-5 max-md:px-4 max-md:pt-2">
            <span aria-hidden="true" className="md:hidden mx-auto mb-3 block w-9 h-1 rounded-full bg-zinc-700" />
            <div className="flex items-start gap-3">
              <div className="flex-1 min-w-0">
                <h2 id={titleId} className="text-base font-semibold tracking-tight text-zinc-50">
                  Framework for {team.name}
                </h2>
                <p className="mt-1 text-xs leading-5 text-zinc-300">How this team builds: who does what, in which steps, and where it stops for your OK.</p>
              </div>
              <button type="button" aria-label="Close" onClick={onClose} disabled={busy} className="w-9 h-9 max-md:w-11 max-md:h-11 -mr-2 shrink-0 grid place-items-center rounded-lg text-zinc-400 hover:text-zinc-100 hover:bg-white/[.06] kw-focus">
                <X size={17} aria-hidden="true" />
              </button>
            </div>
          </div>

          <div className="px-6 max-md:px-4 py-4 space-y-3">
            <div role="radiogroup" aria-label="Framework" className="space-y-3">
              {available.map((f) => (
                <FrameworkCard
                  key={f.id}
                  f={f}
                  name={f.name}
                  checked={fw === f.id}
                  onPick={() => setFw(f.id)}
                  current={f.id === current.framework_id}
                  hats={team.hats ?? []}
                  missing={f.id === current.framework_id ? team.missing_roles ?? [] : []}
                  leadId={team.lead_kwant_id ?? null}
                  bots={byId}
                  teamName={team.name}
                />
              ))}
            </div>
            {later && <p className="text-xs text-zinc-400" data-coming-later>{later}</p>}
          </div>

          <fieldset className="px-6 max-md:px-4 pb-4">
            <legend className="text-sm font-semibold text-zinc-100">When should the team stop for your OK?</legend>
            <p className="mt-0.5 text-xs text-zinc-400">For {team.name} only.</p>
            <div className="mt-3 grid gap-2.5 md:grid-cols-3">
              {STOP_CARDS.map((c) => {
                const on = stop === c.id;
                return (
                  <label
                    key={c.id}
                    data-stop-card={c.id}
                    className={`rounded-xl border p-3 cursor-pointer transition-colors has-[:focus-visible]:ring-2 has-[:focus-visible]:ring-sky-400 has-[:focus-visible]:ring-offset-2 has-[:focus-visible]:ring-offset-zinc-900 ${
                      on ? 'border-sky-400 ring-1 ring-sky-400 bg-sky-500/[.06]' : 'border-zinc-800 bg-zinc-950/40 hover:border-zinc-700'
                    } ${c.id === 'before_build' ? 'max-md:order-first' : ''}`}
                  >
                    <input type="radio" name="fw-stop" value={c.id} checked={on} onChange={() => setStop(c.id)} className="sr-only" />
                    <span className="flex items-center gap-2">
                      <span aria-hidden="true" className={`w-4 h-4 shrink-0 rounded-full border-2 grid place-items-center ${on ? 'border-sky-400' : 'border-zinc-600'}`}>
                        {on && <span className="w-2 h-2 rounded-full bg-sky-400" />}
                      </span>
                      <span className="flex flex-wrap items-baseline gap-x-1.5 min-w-0">
                        <span className="text-[13px] font-semibold text-zinc-100">{c.title}</span>
                        {c.id === 'before_build' && <span className="whitespace-nowrap text-[11px] text-zinc-400">· Default</span>}
                      </span>
                    </span>
                    <span className="mt-1.5 block text-xs leading-5 text-zinc-300">{c.body}</span>
                  </label>
                );
              })}
            </div>
          </fieldset>

          <div className="sticky bottom-0 border-t border-zinc-800 bg-zinc-900 px-6 max-md:px-4 pt-3 pb-[max(0.75rem,calc(env(safe-area-inset-bottom)+0.75rem))] space-y-2">
            {error !== null && (
              <p role="alert" className="text-xs text-bad" data-framework-error>
                Couldn’t save. Try again.{error ? ` ${error}` : ''}
              </p>
            )}
            <p className="text-[11px] leading-4 text-zinc-400">Changes apply to new requests. Work already started finishes with the Framework it began with.</p>
            <div className="flex items-center justify-end gap-2 max-md:[&>button]:flex-1">
              <button type="button" className={ghostBtn} onClick={onClose} disabled={busy}>
                Cancel
              </button>
              <button type="submit" className={primaryBtn} disabled={busy} aria-busy={busy || undefined} data-framework-save>
                {busy && <Loader2 size={14} aria-hidden="true" className="animate-spin motion-reduce:animate-none" />}
                {busy ? 'Saving…' : primaryLabel(body, pickedName)}
              </button>
            </div>
          </div>
        </form>
      </div>
    </div>,
    document.body,
  );
};

// ---------------------------------------------------------------------------
// §1 · The Frameworks card in Settings › This space

const card = 'rounded-xl border border-zinc-800 bg-zinc-950/60 p-4';

const CardHead: React.FC = () => (
  <>
    <div className="flex items-center gap-2.5">
      <span className="w-8 h-8 shrink-0 rounded-lg grid place-items-center bg-white/[.04] text-sky-300">
        <Layers size={16} aria-hidden="true" />
      </span>
      <h3 id="fw-title" className="text-sm font-semibold text-zinc-100">
        Frameworks
      </h3>
      <NewTag id="frameworks" />
    </div>
    <p className="mt-2 text-xs leading-5 text-zinc-300">How each coding team builds: its steps, who does each one, and where it stops for your OK.</p>
  </>
);

const TeamRow: React.FC<{ team: FrameworkTeam; frameworks: Framework[]; bots: Map<string, FrameworkBot>; onChange: () => void }> = ({ team: raw, frameworks, bots, onChange }) => {
  const team = useTeamView(raw);
  const lead = team.lead_kwant_id ? bots.get(team.lead_kwant_id) : undefined;
  return (
    <li className="flex items-center gap-3 min-h-14 py-2" data-framework-team={team.id}>
      <ModernAvatar role={lead?.avatar_sprite ?? 'tech_lead'} name={lead?.name} size={28} modelBadge={false} />
      <div className="flex-1 min-w-0">
        <p className="text-[13px] font-semibold text-zinc-100 truncate">{team.name}</p>
        <p className="text-xs text-zinc-400">
          <b className="font-semibold text-zinc-200">{frameworkName(frameworks, teamFrameworkId(team))}</b> · {STOP_LINE[teamStop(team)]}
        </p>
      </div>
      <button type="button" className={ghostBtn} onClick={onChange} aria-label={`Change the Framework for ${team.name}`}>
        Change
      </button>
    </li>
  );
};

const DefaultSelect: React.FC<{ spaceId: string; frameworks: Framework[] }> = ({ spaceId, frameworks }) => {
  const [value, setValue] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    frameworksApi.getSpace(spaceId).then(setValue, () => setValue(DEFAULT_FRAMEWORK));
  }, [spaceId]);
  const change = (next: string) => {
    const prev = value;
    setValue(next);
    setBusy(true);
    setError(null);
    frameworksApi.putSpace(spaceId, next).then(
      (v) => {
        setValue(v);
        setBusy(false);
      },
      (e: unknown) => {
        setValue(prev);
        setBusy(false);
        setError(`Couldn’t save. Try again.${e instanceof FrameworkError && (e.status === 400 || e.status === 403) ? ` ${e.message}` : ''}`);
      },
    );
  };
  return (
    <div className="pt-3 mt-1 border-t border-white/[.06]">
      <div className="flex items-center gap-3 max-md:flex-wrap">
        <label htmlFor="fw-default" className="flex-1 text-xs font-medium text-zinc-300">
          New coding teams start with
        </label>
        <span className="flex items-center gap-2 max-md:w-full">
          {busy && <Loader2 size={13} aria-label="Saving" className="text-zinc-400 animate-spin motion-reduce:animate-none" />}
          <select
            id="fw-default"
            value={value ?? DEFAULT_FRAMEWORK}
            disabled={value === null || busy}
            onChange={(e) => change(e.target.value)}
            className="h-9 max-md:h-11 max-md:flex-1 rounded-lg border border-zinc-700/60 bg-zinc-950 px-2.5 text-xs text-zinc-100 disabled:opacity-50 kw-focus"
          >
            {frameworks
              .filter((f) => f.available)
              .map((f) => (
                <option key={f.id} value={f.id}>
                  {f.name}
                </option>
              ))}
          </select>
        </span>
      </div>
      {error && (
        <p role="alert" className="mt-1.5 text-xs text-bad">
          {error}
        </p>
      )}
    </div>
  );
};

export const FrameworkSettings: React.FC<{
  spaceId: string;
  teams: FrameworkTeam[];
  bots: FrameworkBot[];
  onNewTeam?: () => void;
}> = ({ spaceId, teams, bots, onNewTeam }) => {
  const dev = useDevMode(spaceId);
  const { list, error, retry } = useFrameworks();
  const [open, setOpen] = useState<FrameworkTeam | null>(null);
  // The Dev mode card above loads it too; whichever answers first fills the shared store.
  useEffect(() => {
    if (!dev) devApi.get(spaceId).then((d) => devStore.set(spaceId, d), () => {});
  }, [spaceId, dev]);
  if (!dev?.on) return null;

  const coding = teams.filter(isCodingTeam);
  const byId = new Map(bots.map((b) => [b.id, b]));
  const openSheet = (t: FrameworkTeam) => {
    markNewSeen('frameworks');
    setOpen(t);
  };

  let body: React.ReactNode;
  if (error) {
    body = (
      <div className="mt-3 flex items-center gap-3 flex-wrap" data-framework-state="error">
        <span className="kw-chip kw-chip-bad">Can’t load Frameworks</span>
        <span className="text-xs text-zinc-300 flex-1 min-w-[12rem]">{error}</span>
        <button type="button" className={ghostBtn} onClick={retry}>
          Try again
        </button>
      </div>
    );
  } else if (!list) {
    body = (
      <ul className="mt-3 space-y-2" aria-busy="true" aria-label="Loading Frameworks" data-framework-state="loading">
        {[0, 1].map((i) => (
          <li key={i} className="flex items-center gap-3 min-h-14">
            <span className="w-7 h-7 rounded-full bg-zinc-800 animate-pulse motion-reduce:animate-none" />
            <span className="flex-1 space-y-1.5">
              <span className="block h-3 w-28 rounded bg-zinc-800 animate-pulse motion-reduce:animate-none" />
              <span className="block h-2.5 w-44 rounded bg-zinc-800/70 animate-pulse motion-reduce:animate-none" />
            </span>
          </li>
        ))}
      </ul>
    );
  } else if (coding.length === 0) {
    body = (
      <div className="mt-3 flex items-center gap-3 rounded-xl border border-dashed border-zinc-700 p-4 max-md:flex-col max-md:text-center" data-framework-state="empty">
        <ModernAvatar role="tech_lead" name="Tech lead" size={44} modelBadge={false} />
        <div className="flex-1">
          <p className="text-[13px] font-semibold text-zinc-100">No coding teams yet.</p>
          <p className="text-xs text-zinc-400">Add a Coding team and pick its Framework here.</p>
        </div>
        {onNewTeam && (
          <button type="button" className={`${ghostBtn} max-md:w-full`} onClick={onNewTeam}>
            <Plus size={14} aria-hidden="true" /> Add a Coding team
          </button>
        )}
      </div>
    );
  } else {
    body = (
      <>
        <ul className="mt-2 divide-y divide-white/[.06]">
          {coding.map((t) => (
            <TeamRow key={t.id} team={t} frameworks={list} bots={byId} onChange={() => openSheet(t)} />
          ))}
        </ul>
        <DefaultSelect spaceId={spaceId} frameworks={list} />
      </>
    );
  }

  return (
    <section className={card} aria-labelledby="fw-title" data-framework-settings>
      <CardHead />
      {body}
      {open && list && <SheetFor team={open} frameworks={list} bots={bots} onClose={() => setOpen(null)} />}
    </section>
  );
};

/** The sheet with the team's latest saved fields. */
const SheetFor: React.FC<{ team: FrameworkTeam; frameworks: Framework[]; bots: FrameworkBot[]; onClose: () => void }> = ({ team, ...rest }) => {
  const view = useTeamView(team);
  return <FrameworkSheet team={view} {...rest} />;
};

// ---------------------------------------------------------------------------
// "Other places" · the row in Manage team

export const TeamFrameworkRow: React.FC<{ team: FrameworkTeam; bots: FrameworkBot[]; onSheet?: (open: boolean) => void }> = ({ team: raw, bots, onSheet }) => {
  const team = useTeamView(raw);
  const { list } = useFrameworks();
  const [open, setOpen] = useState(false);
  if (!list) return null;
  const set = (v: boolean) => {
    if (v) markNewSeen('frameworks');
    setOpen(v);
    onSheet?.(v);
  };
  return (
    <div className="flex items-center gap-2 text-xs text-zinc-300" data-team-framework-row>
      <span className="flex-1 min-w-0">
        <span className="text-zinc-400">Framework: </span>
        <b className="font-semibold text-zinc-100">{frameworkName(list, teamFrameworkId(team))}</b> · {STOP_LINE[teamStop(team)]}
      </span>
      <button type="button" className={ghostBtn} onClick={() => set(true)} aria-label={`Change the Framework for ${team.name}`}>
        Change
      </button>
      {open && <FrameworkSheet team={team} frameworks={list} bots={bots} onClose={() => set(false)} />}
    </div>
  );
};

