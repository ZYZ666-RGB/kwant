// keep-file-for-bot (Mira's UX pass "a bot that remembers you", fix #1): a chat file belongs to that chat only.
// "Keep for <bot>" puts a doc-kind file into the space's documents through spaceDocsApi.add, so every chat's
// bots can read it. Words, the who-label, the outcome mapping and the "can't see it in this chat" matcher live
// here as small pure functions; Attachments.tsx and ChatView.tsx only draw them.

import { attachmentUrl } from './attachments';
import { AddResult, DOC_MAX_BYTES, checkFile, spaceDocsApi } from './spaceDocs';
import { problemText } from './components/SpaceDocsTab';

/** Who a kept file is for: the chat's one bot, or null in a channel or team chat ("your bots"). */
export interface KeepTarget {
  space: string;
  bot: string | null;
}

/** Only files Space docs would take: .md, .markdown, .txt, .csv, .pdf, a good name, at most 2 MB. */
export function canKeep(file: { name: string; size: number }): boolean {
  return file.size <= DOC_MAX_BYTES && checkFile(file) === null;
}

export const keepLabel = (bot: string | null) => (bot ? `Keep for ${bot}` : 'Keep for your bots');
export const keepSubline = (bot: string | null) =>
  bot ? `${bot} and your other bots can read it in any chat` : 'Your bots can read it in any chat';
export const keepChipLabel = (bot: string | null) => (bot ? `Keep files for ${bot}` : 'Keep files for your bots');

/** What the tile shows after a try. `hide`: this view can't add (an older server, or not the person's view). */
export type KeepOutcome =
  | { state: 'kept' }
  | { state: 'exists' }
  | { state: 'hide' }
  | { state: 'problem'; text: string; retry: boolean };

/** Maps spaceDocsApi.add's answer to the tile's words, reusing the Documents tab's refusal words. */
export function keepOutcome(r: AddResult, file: { name: string; size: number }): KeepOutcome {
  if (r.ok) return { state: 'kept' };
  if (r.kind === 'exists') return { state: 'exists' };
  if (r.kind === 'no_route' || r.kind === 'person_only') return { state: 'hide' };
  return { state: 'problem', text: problemText(r.kind, file), retry: r.kind === 'failed' };
}

/** Fetches the chat file's bytes and adds them to the space's documents under the same name. */
export async function keepFile(space: string, file: { id: string; name: string; size: number; mime?: string }, replace = false): Promise<KeepOutcome> {
  let body: Blob;
  try {
    const r = await fetch(attachmentUrl(file.id), { cache: 'no-store' });
    if (!r.ok) return keepOutcome({ ok: false, kind: 'failed' }, file);
    body = await r.blob();
  } catch {
    return keepOutcome({ ok: false, kind: 'failed' }, file);
  }
  const doc = new File([body], file.name, { type: file.mime || body.type || '' });
  return keepOutcome(await spaceDocsApi.add(space, doc, replace), file);
}

/**
 * A bot reply that says it can't see a file in this chat ("I can't see your price list in this chat").
 * English only, no model call: the bot itself as the subject, a can't-see verb, and "in this chat" (or
 * conversation) later in the same sentence.
 */
const CANT_SEE =
  /\bI(?:\s+(?:can['’]?t|cannot|can not|couldn['’]?t|could not|am unable to|am not able to|don['’]?t|do not)|['’]m (?:unable|not able) to)\s+see\b(?:[^.!?\n]|\.(?=\w)){0,120}?\bin this (?:chat|conversation|thread)\b/i;
export function saysCantSeeFile(text: string): boolean {
  return CANT_SEE.test(text);
}

/** Opens Space settings › Documents; `focusAdd` puts focus on its Add (Choose files) button. */
export const OPEN_SPACE_DOCS_EVENT = 'kwnt:open-space-docs';
export const openSpaceDocs = (focusAdd = false) =>
  window.dispatchEvent(new CustomEvent(OPEN_SPACE_DOCS_EVENT, { detail: { focusAdd } }));
