// 0.10.0 pocket-default-on: the Settings › All spaces › Bots switch for `pocket_apps` (copy:
// release-0100/copy-pocket-default-on.md section (a), Mira). The stored value is `off`, `on` or a kit list
// (`santa`, `quiz,santa`); a kit list shows as on, with its own hint and "Turn all on".
import { kitLabel } from './components/results/Pocket';
import { pocketEnded } from './deskThread';
import type { PocketCard } from './pocketApi';

export type PocketSwitchState = 'on' | 'off' | 'kits';

export const pocketSwitchState = (stored: string | null | undefined): PocketSwitchState => {
  const v = (stored ?? '').trim().toLowerCase();
  if (v === 'on') return 'on';
  if (v === '' || v === 'off') return 'off';
  return 'kits';
};

/** "A", "A and B", "A, B and C". */
export const joinNames = (names: string[]): string =>
  names.length <= 1 ? names.join('') : `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`;

/** The kits a stored list turns on, as user names, in `pocket_kits` order; never raw ids. */
export const onKitNames = (stored: string, buildKits: string[]): string[] => {
  const listed = stored
    .split(',')
    .map((s) => s.trim().toLowerCase())
    .filter(Boolean);
  const inOrder = buildKits.filter((k) => listed.includes(k));
  return (inOrder.length ? inOrder : listed).map((k) => kitLabel(k));
};

export const POCKET_HINT_ON =
  'Guests join your quizzes, Secret Santas and other pocket apps from their phones, with no account. Off, guests can’t join and bots can’t make pocket apps.';
export const POCKET_HINT_OFF = 'Off: guests can’t join and bots can’t make pocket apps. Turn on to let guests join from their phones.';

export const pocketKitsHint = (names: string[]): string =>
  `Only ${joinNames(names)} ${names.length === 1 ? 'is' : 'are'} on. Guests can join those from their phones; bots can’t make other pocket apps.`;

export const pocketHint = (stored: string, buildKits: string[]): string => {
  const s = pocketSwitchState(stored);
  return s === 'on' ? POCKET_HINT_ON : s === 'off' ? POCKET_HINT_OFF : pocketKitsHint(onKitNames(stored, buildKits));
};

/** The amber line after turning it off: `open` is the open pocket count, or null when it isn't loaded. */
export const pocketOffWarning = (open: number | null): string | null => {
  if (open === null) return 'Guests in open pocket apps can’t play until you turn this back on.';
  if (open <= 0) return null;
  return `Guests in ${open === 1 ? '1 open pocket app' : `${open} open pocket apps`} can’t play until you turn this back on.`;
};

export const pocketSaveError = (stillOn: boolean): string => `Couldn’t save. Pocket apps are still ${stillOn ? 'on' : 'off'}. Try again.`;

export const openPocketCount = (pockets: PocketCard[]): number => pockets.filter((p) => !pocketEnded(p)).length;
