// proposed-fact-inbox-row: a bot proposed a team or space fact, and the person is the one who confirms
// it (Lin's #1445 keeps it from the other bots until then). The Inbox shows it as a Needs-you row, and
// the tab title and Inbox badge count it. Pure helpers plus the app's one shared read.

import { useEffect, useState } from 'react';
import { factsApi, onMission } from './missions';
import type { Fact } from './truthLedger';

/** Only shared facts wait on the person: a bot's own (scope `bot`) never reaches anyone else. */
export function factsWaitingOnYou(facts: readonly Fact[]): Fact[] {
  return facts
    .filter((f) => f.status === 'proposed' && (f.scope === 'team' || f.scope === 'space'))
    .sort((a, b) => a.created_at.localeCompare(b.created_at));
}

/** "ShopHelper wants your team to know" (team) or "… wants everyone to know" (space), like Lin's push title. */
export function proposedFactLead(f: Pick<Fact, 'scope' | 'author_kwant_id'>, names: Readonly<Record<string, string>>): string {
  const who = (f.author_kwant_id && names[f.author_kwant_id]) || 'A bot';
  return `${who} ${f.scope === 'team' ? 'wants your team to know' : 'wants everyone to know'}`;
}

/** The whole row as one line: "ShopHelper wants everyone to know: Shop open Tue–Sat 7:00–15:00". */
export const proposedFactLine = (f: Pick<Fact, 'scope' | 'author_kwant_id' | 'statement'>, names: Readonly<Record<string, string>>) =>
  `${proposedFactLead(f, names)}: ${f.statement}`;

export const PROPOSED_FACT_SUB = 'Your other bots will use it after you confirm';

export type FactOutcome = 'accepted' | 'rejected';
export const FACT_OUTCOME_TEXT: Record<FactOutcome, string> = { accepted: 'Confirmed', rejected: 'Marked not true' };

/** Why a Confirm or Not true failed, in the row's words. */
export function factActionError(action: FactOutcome, why: string): string {
  return `${action === 'accepted' ? 'Couldn’t confirm it' : 'Couldn’t mark it not true'}: ${why.replace(/[.\s]+$/, '')}.`;
}

type ListApi = Pick<typeof factsApi, 'list'>;

/**
 * The space's facts waiting on the person, read once and again on `fact_changed` (propose, accept, reject)
 * and on `refreshKey` (the app bumps it on a `fact_proposed` notice). A server without the ledger, the
 * ledger off or shadow, or a failed read: none, quietly (the board owns the errors).
 */
export function useProposedFacts(spaceId: string, refreshKey?: unknown, api: ListApi = factsApi): { facts: Fact[]; reload: () => void } {
  const [facts, setFacts] = useState<Fact[]>([]);
  const [seq, setSeq] = useState(0);
  useEffect(() => {
    let live = true;
    api.list('proposed').then(
      (r) => live && setFacts(r.setting === 'on' ? factsWaitingOnYou(r.facts) : []),
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, [api, spaceId, refreshKey, seq]);
  useEffect(() => setFacts([]), [spaceId]);
  useEffect(() => {
    let t: ReturnType<typeof setTimeout> | null = null;
    const off = onMission('fact_changed', () => {
      if (t) clearTimeout(t);
      t = setTimeout(() => setSeq((n) => n + 1), 250);
    });
    return () => {
      off();
      if (t) clearTimeout(t);
    };
  }, []);
  return { facts, reload: () => setSeq((n) => n + 1) };
}
