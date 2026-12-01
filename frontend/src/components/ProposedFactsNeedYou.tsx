import React, { useRef, useState } from 'react';
import { Check, Megaphone, RotateCcw, X } from 'lucide-react';
import { MissionError, factsApi, newIdempotencyKey } from '../missions';
import { factConflictText, type Fact } from '../truthLedger';
import { FACT_OUTCOME_TEXT, PROPOSED_FACT_SUB, factActionError, proposedFactLead, type FactOutcome } from '../proposedFacts';
import { ModernAvatar } from './ModernAvatar';

const btn =
  'shrink-0 inline-flex items-center justify-center gap-1.5 min-h-[44px] sm:min-h-[36px] px-3 py-1.5 rounded-lg text-xs font-medium border aria-disabled:opacity-60 aria-disabled:cursor-default focus-visible:outline focus-visible:outline-2';
const btnConfirm = `${btn} border-teal-400/50 bg-teal-400/15 text-teal-100 hover:bg-teal-400/25 focus-visible:outline-teal-300`;
const btnQuiet = `${btn} border-zinc-700 text-zinc-300 hover:bg-zinc-800 focus-visible:outline-sky-500`;

type Settled = { fact: Fact; outcome: FactOutcome };

/**
 * proposed-fact-inbox-row: a bot proposed a team or space fact, and nothing else tells the person (Mira's
 * ux-pass-bot-remembers fix #2). One Needs-you row per fact in the Inbox's top slot, built like
 * BudgetNeedsYou: Confirm and Not true on the row; after either the row settles to one plain line and
 * stays for this visit, so focus and the result stay put; it goes on the next visit. A failure keeps the
 * row with why and Try again. The app reads the facts (`useProposedFacts`) so the tab title counts them too.
 */
export const ProposedFactsNeedYou: React.FC<{
  facts: Fact[];
  names: Readonly<Record<string, string>>;
  /** After Confirm or Not true (and after a 409): read the list again. */
  onChanged?: () => void;
  api?: Pick<typeof factsApi, 'accept' | 'reject'>;
}> = ({ facts, names, onChanged, api = factsApi }) => {
  const [settled, setSettled] = useState<Record<string, Settled>>({});
  const [busy, setBusy] = useState<Record<string, FactOutcome>>({});
  const [failed, setFailed] = useState<Record<string, { fact: Fact; action: FactOutcome; text: string }>>({});
  const keys = useRef<Record<string, string>>({});

  const open = facts.filter((f) => !settled[f.id]);
  // A settled row, and one whose Confirm failed with a conflict (gone from the list on the re-read), stay for this visit.
  const kept = new Map<string, Fact>(open.map((f) => [f.id, f]));
  for (const s of Object.values(settled)) kept.set(s.fact.id, s.fact);
  for (const x of Object.values(failed)) if (!kept.has(x.fact.id)) kept.set(x.fact.id, x.fact);
  const rows = [...kept.values()].sort((a, b) => a.created_at.localeCompare(b.created_at));
  const waiting = rows.some((f) => !settled[f.id]);
  if (rows.length === 0) return null;

  const decide = async (f: Fact, action: FactOutcome) => {
    const key = (keys.current[`${f.id}:${action}`] ??= newIdempotencyKey());
    setBusy((p) => ({ ...p, [f.id]: action }));
    setFailed(({ [f.id]: _, ...rest }) => rest);
    try {
      await (action === 'accepted' ? api.accept : api.reject)(f.id, key);
      setSettled((p) => ({ ...p, [f.id]: { fact: f, outcome: action } }));
      onChanged?.();
    } catch (e) {
      const conflict = e instanceof MissionError && e.status === 409;
      const why = conflict ? factConflictText(e as MissionError) : e instanceof Error && e.message ? e.message : 'the server didn’t answer';
      setFailed((p) => ({ ...p, [f.id]: { fact: f, action, text: factActionError(action, why) } }));
      if (conflict) onChanged?.();
    } finally {
      setBusy(({ [f.id]: _, ...rest }) => rest);
    }
  };

  return (
    // All rows settled: the block drops data-needs-you, so the all-clear line can come back.
    <section aria-labelledby="needs-facts-h" data-needs-facts data-needs-you={waiting ? '' : undefined}>
      <h3 id="needs-facts-h" className="mb-2 flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">
        <Megaphone size={12} aria-hidden="true" />
        Needs you
      </h3>
      <ul role="list" className="space-y-2">
        {rows.map((f) => {
          const id = `needs-fact-${f.id}`;
          const done = settled[f.id];
          const who = f.author_kwant_id ? names[f.author_kwant_id] ?? 'A bot' : 'A bot';
          const doing = busy[f.id];
          const fail = failed[f.id];
          return (
            <li
              key={f.id}
              data-needs-fact={f.id}
              data-state={done ? done.outcome : fail ? 'failed' : doing ? 'saving' : 'open'}
              className={`rounded-xl border px-3.5 py-2.5 sm:px-4 ${done ? 'border-zinc-800 bg-zinc-900/40' : 'border-amber-500/30 bg-amber-950/20'}`}
            >
              <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
                <div className="flex min-w-0 flex-1 basis-56 items-start gap-2.5">
                  <span className="mt-0.5 shrink-0">
                    <ModernAvatar role={who} name={who} size={28} kwantId={f.author_kwant_id ?? undefined} />
                  </span>
                  <div className="min-w-0 flex-1">
                    <p id={id} className={`text-sm [overflow-wrap:anywhere] ${done ? 'text-zinc-400' : 'text-zinc-200'}`} data-needs-fact-line>
                      <span className="font-semibold text-zinc-100">{proposedFactLead(f, names)}:</span> {f.statement}
                    </p>
                    {done ? (
                      <p className="mt-0.5 flex items-center gap-1.5 text-xs text-zinc-300" data-needs-fact-done role="status">
                        {done.outcome === 'accepted' ? (
                          <Check size={13} className="shrink-0 text-ok" aria-hidden="true" />
                        ) : (
                          <X size={13} className="shrink-0 text-zinc-500" aria-hidden="true" />
                        )}
                        {FACT_OUTCOME_TEXT[done.outcome]}
                      </p>
                    ) : (
                      <p className="mt-0.5 text-xs text-amber-200/70" data-needs-fact-sub>
                        {PROPOSED_FACT_SUB}
                      </p>
                    )}
                    {fail && !done && (
                      <p role="alert" className="mt-1 text-xs text-rose-300 [overflow-wrap:anywhere]" data-needs-fact-error>
                        {fail.text}
                      </p>
                    )}
                  </div>
                </div>
                {!done && (
                  <div className="flex shrink-0 flex-wrap items-center gap-2 pl-[38px] sm:pl-0">
                    <button type="button" aria-disabled={doing ? true : undefined} onClick={() => { if (doing) return; void decide(f, 'accepted'); }} className={btnConfirm} aria-describedby={id} data-fact-confirm>
                      {fail?.action === 'accepted' && !doing ? <RotateCcw size={13} aria-hidden="true" /> : <Check size={13} aria-hidden="true" />}
                      {doing === 'accepted' ? 'Confirming…' : fail?.action === 'accepted' ? 'Try again' : 'Confirm'}
                    </button>
                    <button type="button" aria-disabled={doing ? true : undefined} onClick={() => { if (doing) return; void decide(f, 'rejected'); }} className={btnQuiet} aria-describedby={id} data-fact-reject>
                      {fail?.action === 'rejected' && !doing && <RotateCcw size={13} aria-hidden="true" />}
                      {doing === 'rejected' ? 'Saving…' : fail?.action === 'rejected' ? 'Try again' : 'Not true'}
                    </button>
                  </div>
                )}
              </div>
            </li>
          );
        })}
      </ul>
    </section>
  );
};
