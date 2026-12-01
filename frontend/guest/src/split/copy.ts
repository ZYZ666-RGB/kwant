// The page's own words (design.md G1-G22). Names come from the view: the host's name, "the host" without one. The
// server's `message` is shown as it is when the page has no words of its own for a code.
import type { Fail } from '../api';
import { pinCopy, Problem } from '../santa/pin';
import { Currency, MAX_MINOR, Member, money } from './view';

export type Field = 'what' | 'amount' | 'split' | 'paid_by' | 'form';

/** Who hosts, in a sentence: "Oleks", else "the host". */
export const hostOf = (host: string): string => host || 'the host';
export const hostsOf = (host: string): string => (host ? `${host}'s` : "the host's");
export const cap = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);

/** A refused cost, as the field it belongs to and the words under it (G8). */
export function costErr(code: string | undefined, cur: Currency, message?: string): { field: Field; text: string } {
  switch (code) {
    case 'what_empty':
      return { field: 'what', text: 'Say what it was, like Dinner or Taxi.' };
    case 'what_long':
      return { field: 'what', text: 'Keep it to 60 characters.' };
    case 'what_not_allowed':
      return { field: 'what', text: message ?? "That name can't be used. Try other words." };
    case 'amount_empty':
      return { field: 'amount', text: 'Type the amount, like 47.23.' };
    case 'amount_bad':
      return {
        field: 'amount',
        text: cur.minor === 0 ? 'Type the amount in whole numbers, like 4700.' : 'Type the amount like 47.23 or 47,23: one decimal mark, two digits after it at most.',
      };
    case 'amount_zero':
      return { field: 'amount', text: "The amount can't be 0." };
    case 'amount_too_big':
      return { field: 'amount', text: `That's more than ${money(MAX_MINOR, cur)} for one cost.` };
    case 'split_empty':
      return { field: 'split', text: 'Tick at least one person to split it with.' };
    case 'bad_member':
      return { field: 'split', text: message ?? 'Someone on this cost is no longer on the trip. Check who paid and who is in.' };
    default:
      return { field: 'form', text: message ?? "That didn't save. Try again." };
  }
}

/** A refused join (G1-G3), the trip's codes first, then pa1's PIN words. */
export function joinErr(r: Fail, host: string): Problem {
  const H = hostOf(host);
  if (r.error === 'host_seat') return { title: r.message ?? `That's ${hostsOf(host)} place. ${cap(H)} opens it from kwant.`, field: 'name' };
  if (r.error === 'not_on_list') return { title: "That name isn't on the trip.", sub: `Ask ${H} to add you.`, field: 'name' };
  if (r.error === 'full') return { title: r.message ?? 'A trip has at most 30 people.', field: 'name' };
  if (r.status === 0 || r.status >= 500) return { title: `Couldn't reach ${hostsOf(host)} computer.`, sub: 'Check your signal and try again. What you picked is kept.' };
  return pinCopy(r, H, true);
}

/** "split everyone", "split 4 ways", "split 3 ways, not you" (G5's by-line, one verb on all). */
export function splitWords(split: string[], members: Member[], me: string | null): string {
  if (split.length === members.length) return 'split everyone';
  const n = split.length;
  const people = n === 1 ? (members.find((m) => m.id === split[0])?.id === me ? 'just you' : `just ${members.find((m) => m.id === split[0])?.name ?? ''}`) : `split ${n} ways`;
  return me && !split.includes(me) && n > 1 ? `${people}, not you` : people;
}

/** "Kai or Oleks", "Kai, Ben or Oleks (the host)": who may mark a settle line paid (G14). */
export function whoMayMark(from: string, to: string, host: string, hostInLine: boolean): string {
  const H = hostOf(host);
  if (hostInLine) return `Only ${from} or ${to} can mark this paid.`;
  return `Only ${from}, ${to} or ${H} (the host) can mark this paid.`;
}

/** "1 payment squares everyone", "4 payments square everyone". */
export const paymentsHead = (n: number): string => (n === 1 ? '1 payment squares everyone' : `${n} payments square everyone`);
export const paymentsLeft = (n: number): string => (n === 1 ? '1 payment left' : `${n} payments left`);
