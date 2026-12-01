// kg1 pocket-gallery: New pocket app in 3 taps (Mira's kwant-guide design.md section B; brief
// autonomy/pocket-gallery/brief.md). Frontend only: "Make it" sends a prefilled message to the chat's bot, which
// makes the pocket app with its own create tool. Everything here is client-side; the defaults are never sent
// anywhere but in that one message.
//
// Each question fills a real field of the kit's create tool (src/server/*_tool.rs, src/pocket/*.rs at main
// e177226; split from #1493's src/pocket/split.rs). A question the design proposed with no matching field is
// dropped, never invented: the bot asks the rest (impl.md lists what was dropped).

/** The kits the gallery knows, in gallery order. An id the install has that isn't here still shows (by its id). */
export interface GalleryKit {
  id: string;
  name: string;
  line: string;
  /** The kit's creature: a ModernAvatar style (quizmaster, santa, traveler, tally, snap, desk, brand). */
  creature: string;
  /** A season tag ("December"), shown only in its season. */
  season?: { label: string; months: number[] };
}

export const GALLERY_KITS: GalleryKit[] = [
  { id: 'quiz', name: 'Quiz', line: 'Questions on a big screen, answers on phones.', creature: 'quizmaster' },
  { id: 'santa', name: 'Secret Santa', line: 'Draw names in secret and share wish lists.', creature: 'santa', season: { label: 'December', months: [10, 11] } },
  { id: 'split', name: 'Split costs', line: 'Log who paid what. Your bot does the maths.', creature: 'traveler' },
  { id: 'gather', name: 'Sign-up', line: 'RSVPs, time slots or a quick vote.', creature: 'tally' },
  { id: 'wall', name: 'Photo wall', line: 'Everyone’s photos on one live wall.', creature: 'snap' },
  { id: 'desk', name: 'Guest guide', line: 'A bot that answers your guests’ questions.', creature: 'desk' },
  { id: 'queue', name: 'Queue ticket', line: 'Take a number, see your turn on your phone.', creature: 'brand' },
];

/** Never listed: the core's test kit (debug builds) and `made`, which has its own "Make your own…" card. */
const HIDDEN = new Set(['test', 'made']);

const VALID_ID = /^[a-z][a-z0-9_-]{0,31}$/;

/** A kit by id; an id missing from the table gets its own id as its name and a plain creature, never a crash. */
export const galleryKit = (id: string): GalleryKit =>
  GALLERY_KITS.find((k) => k.id === id) ?? { id, name: id, line: 'A pocket app on this kwant.', creature: 'brand' };

/** The rows to show: only kits this install has (`pocket_kits`), in gallery order, unknown ids last. */
export const galleryKits = (installKits: readonly unknown[] | null | undefined): GalleryKit[] => {
  const ids = [...new Set((installKits ?? []).filter((k): k is string => typeof k === 'string').map((k) => k.trim().toLowerCase()))].filter(
    (k) => VALID_ID.test(k) && !HIDDEN.has(k),
  );
  const known = GALLERY_KITS.filter((k) => ids.includes(k.id));
  const unknown = ids.filter((id) => !GALLERY_KITS.some((k) => k.id === id)).map(galleryKit);
  return [...known, ...unknown];
};

export const inSeason = (k: GalleryKit, now: Date): boolean => !!k.season && k.season.months.includes(now.getMonth());

/** "Quiz, Secret Santa, Split costs…": the + menu's second line. */
export const kitsTeaser = (kits: GalleryKit[]): string => {
  const names = kits.slice(0, 3).map((k) => k.name);
  if (!names.length) return 'Quiz, Secret Santa and more';
  return `${names.join(', ')}${kits.length > 3 ? '…' : ''}`;
};

// ---------------------------------------------------------------------------------------------------------------
// Switch state: `pocket_apps` is `on`, `off` or a kit list ("quiz,santa"); see pocketSetting.ts.

export type KitAvailability = 'on' | 'all-off' | 'kit-off';

export const kitAvailability = (stored: string, kit: string): KitAvailability => {
  const v = stored.trim().toLowerCase();
  if (v === 'on') return 'on';
  if (v === '' || v === 'off') return 'all-off';
  return v.split(',').map((s) => s.trim()).includes(kit) ? 'on' : 'kit-off';
};

/** The stored value with one more kit turned on ("quiz" + santa = "quiz,santa"). */
export const withKitOn = (stored: string, kit: string): string => {
  if (stored.trim().toLowerCase() === 'on') return 'on';
  const list = stored
    .split(',')
    .map((s) => s.trim().toLowerCase())
    .filter((s) => s && s !== 'off' && s !== 'on');
  return [...new Set([...list, kit])].join(',');
};

// ---------------------------------------------------------------------------------------------------------------
// Dates. Labels are short ("Fri 6 PM"); the message carries the full day ("Fri, Dec 4, 6 PM") so the bot can
// write the RFC 3339 time with the person's own offset.

const DAY = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
const MONTH = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

const at = (d: Date, h: number, m = 0) => {
  const x = new Date(d);
  x.setHours(h, m, 0, 0);
  return x;
};

/** The coming weekday `wd` at `h`:00; today when that time is still ahead. */
export const nextWeekday = (now: Date, wd: number, h: number): Date => {
  const d = at(now, h);
  let add = (wd - now.getDay() + 7) % 7;
  if (add === 0 && d.getTime() <= now.getTime()) add = 7;
  d.setDate(d.getDate() + add);
  return d;
};

const hour12 = (d: Date) => {
  const h = d.getHours() % 12 || 12;
  const m = d.getMinutes();
  return `${h}${m ? `:${String(m).padStart(2, '0')}` : ''} ${d.getHours() < 12 ? 'AM' : 'PM'}`;
};
export const dayLine = (d: Date) => `${DAY[d.getDay()]}, ${MONTH[d.getMonth()]} ${d.getDate()}`;
export const fullWhen = (d: Date) => `${dayLine(d)}, ${hour12(d)}`;
export const shortWhen = (d: Date) => `${DAY[d.getDay()]} ${hour12(d)}`;

/** `<input type="datetime-local">` / `type="date"` values, in local time. */
const pad = (n: number) => String(n).padStart(2, '0');
export const localDateValue = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
export const localDateTimeValue = (d: Date) => `${localDateValue(d)}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
export const parseLocal = (v: string): Date | null => {
  const m = /^(\d{4})-(\d{2})-(\d{2})(?:T(\d{2}):(\d{2}))?$/.exec(v);
  if (!m) return null;
  const d = new Date(+m[1], +m[2] - 1, +m[3], m[4] ? +m[4] : 0, m[5] ? +m[5] : 0);
  return Number.isNaN(d.getTime()) ? null : d;
};

// ---------------------------------------------------------------------------------------------------------------
// Currency: the locale's own (en-GB → GBP, de-DE → EUR), as the split kit's 14 and the budget chips use.

export const SPLIT_CURRENCIES = ['EUR', 'USD', 'GBP', 'CHF', 'PLN', 'UAH', 'CZK', 'SEK', 'NOK', 'DKK', 'HUF', 'JPY', 'CAD', 'AUD'] as const;

const REGION_CURRENCY: Record<string, string> = {
  US: 'USD', GB: 'GBP', CH: 'CHF', PL: 'PLN', UA: 'UAH', CZ: 'CZK', SE: 'SEK', NO: 'NOK', DK: 'DKK', HU: 'HUF', JP: 'JPY', CA: 'CAD', AU: 'AUD',
};
const LANG_CURRENCY: Record<string, string> = { pl: 'PLN', uk: 'UAH', cs: 'CZK', sv: 'SEK', nb: 'NOK', nn: 'NOK', no: 'NOK', da: 'DKK', hu: 'HUF', ja: 'JPY' };

/** EUR unless the locale's region or language says otherwise; a plain "en" is USD. */
export const localeCurrency = (lang: string | undefined): string => {
  const [l = '', r = ''] = (lang ?? '').split(/[-_]/);
  const region = r.toUpperCase();
  if (REGION_CURRENCY[region]) return REGION_CURRENCY[region];
  if (region) return 'EUR';
  if (l.toLowerCase() === 'en') return 'USD';
  return LANG_CURRENCY[l.toLowerCase()] ?? 'EUR';
};

export const money = (amount: number, currency: string, lang?: string): string => {
  try {
    return new Intl.NumberFormat(lang || 'en', { style: 'currency', currency, maximumFractionDigits: 0, minimumFractionDigits: 0 }).format(amount);
  } catch {
    return `${currency} ${amount}`;
  }
};

/** "lisbon-trip" → "Lisbon trip"; "general" and team rooms give nothing to prefill. */
export const nameFromChannel = (channel: string | null | undefined): string => {
  const c = (channel ?? '').replace(/^[#@]/, '').trim();
  if (!c || c === 'general' || c.startsWith('team-')) return '';
  const words = c.replace(/[-_]+/g, ' ').trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
};

/** "A", "A and B", "A, B and C". */
const join = (xs: string[]) => (xs.length <= 1 ? xs.join('') : `${xs.slice(0, -1).join(', ')} and ${xs[xs.length - 1]}`);
const quote = (s: string) => `“${s.trim().replace(/[“”"]/g, '')}”`;
const clip = (s: string, n: number) => s.trim().slice(0, n);

// ---------------------------------------------------------------------------------------------------------------
// Answers and the message each kit sends. `null` in a pick means "Pick…" with its own value.

export type QuizWhen = 'now' | 'tonight' | 'friday' | 'pick';
export interface QuizAnswers { when: QuizWhen; pick: string; about: string; rounds: 1 | 3 | 5 }
export type SantaDay = 'friday' | 'dec24' | 'pick';
export interface SantaAnswers { title: string; day: SantaDay; pick: string; budget: 0 | 20 | 30 | 50; currency: string }
export interface SplitAnswers { title: string; people: string[]; currency: string }
export interface SignupAnswers { title: string; when: string }
export type WallWhen = 'tonight' | 'saturday' | 'pick' | 'none';
export interface WallAnswers { title: string; when: WallWhen; pick: string }
export interface DeskAnswers { place: string; guide: string }
export interface QueueAnswers { title: string; until: 'none' | '12:00' | '18:00'; askName: boolean }
export interface OtherAnswers { what: string }

export type Answers =
  | { kit: 'quiz'; a: QuizAnswers }
  | { kit: 'santa'; a: SantaAnswers }
  | { kit: 'split'; a: SplitAnswers }
  | { kit: 'gather'; a: SignupAnswers }
  | { kit: 'wall'; a: WallAnswers }
  | { kit: 'desk'; a: DeskAnswers }
  | { kit: 'queue'; a: QueueAnswers }
  | { kit: string; a: OtherAnswers; other: true };

export interface DefaultsContext {
  now: Date;
  channel?: string | null;
  lang?: string;
}

export const tonight8 = (now: Date) => {
  const d = at(now, 20);
  if (d.getTime() <= now.getTime()) d.setDate(d.getDate() + 1);
  return d;
};
export const dec24 = (now: Date) => {
  const d = new Date(now.getFullYear(), 11, 24);
  if (d.getTime() < at(now, 0).getTime()) d.setFullYear(d.getFullYear() + 1);
  return d;
};

export const defaultAnswers = (kit: string, ctx: DefaultsContext): Answers => {
  const named = nameFromChannel(ctx.channel);
  const cur = localeCurrency(ctx.lang);
  switch (kit) {
    case 'quiz':
      return { kit, a: { when: 'friday', pick: localDateTimeValue(nextWeekday(ctx.now, 5, 18)), about: '', rounds: 3 } };
    case 'santa':
      return { kit, a: { title: named ? `${named} Secret Santa` : 'Secret Santa', day: 'friday', pick: localDateValue(dec24(ctx.now)), budget: 20, currency: cur } };
    case 'split':
      return { kit, a: { title: named, people: [], currency: (SPLIT_CURRENCIES as readonly string[]).includes(cur) ? cur : 'EUR' } };
    case 'gather':
      return { kit, a: { title: '', when: '' } };
    case 'wall':
      return { kit, a: { title: named ? `${named} photos` : '', when: 'tonight', pick: localDateTimeValue(tonight8(ctx.now)) } };
    case 'desk':
      return { kit, a: { place: '', guide: '' } };
    case 'queue':
      return { kit, a: { title: '', until: 'none', askName: false } };
    default:
      return { kit, a: { what: '' }, other: true };
  }
};

export const quizWhenDate = (a: QuizAnswers, now: Date): Date | null =>
  a.when === 'now' ? null : a.when === 'tonight' ? tonight8(now) : a.when === 'friday' ? nextWeekday(now, 5, 18) : parseLocal(a.pick);

export const santaGiftDate = (a: SantaAnswers, now: Date): Date | null =>
  a.day === 'friday' ? nextWeekday(now, 5, 0) : a.day === 'dec24' ? dec24(now) : parseLocal(a.pick);

export const wallWhenDate = (a: WallAnswers, now: Date): Date | null =>
  a.when === 'tonight' ? tonight8(now) : a.when === 'saturday' ? nextWeekday(now, 6, 20) : a.when === 'pick' ? parseLocal(a.pick) : null;

/** Whether Make it can go: the required answers are in (B.7 disabled). */
export const answersReady = (x: Answers, now: Date): boolean => {
  switch (x.kit) {
    case 'quiz': {
      const a = x.a as QuizAnswers;
      return a.when !== 'pick' || !!quizWhenDate(a, now);
    }
    case 'santa': {
      const a = x.a as SantaAnswers;
      return !!a.title.trim() && !!santaGiftDate(a, now);
    }
    case 'split': {
      const a = x.a as SplitAnswers;
      return !!a.title.trim();
    }
    case 'gather':
      return !!(x.a as SignupAnswers).title.trim();
    case 'wall': {
      const a = x.a as WallAnswers;
      return !!a.title.trim() && (a.when !== 'pick' || !!parseLocal(a.pick));
    }
    case 'desk': {
      const a = x.a as DeskAnswers;
      return !!a.place.trim();
    }
    case 'queue':
      return !!(x.a as QueueAnswers).title.trim();
    default:
      return true;
  }
};

/** The one message Make it sends to the chat's bot (shown in the dock as "Sends to <bot>: …"). */
export const pocketMessage = (x: Answers, ctx: { now: Date; lang?: string }): string => {
  const { now } = ctx;
  switch (x.kit) {
    case 'quiz': {
      const a = x.a as QuizAnswers;
      const d = quizWhenDate(a, now);
      const when = a.when === 'now' ? 'to play now' : d ? `for ${fullWhen(d)}` : 'for a time I’ll pick';
      const about = a.about.trim() ? `, about ${clip(a.about, 200)}` : ', mixed topics';
      return `Make a quiz ${when}: ${a.rounds} ${a.rounds === 1 ? 'round' : 'rounds'}${about}.`;
    }
    case 'santa': {
      const a = x.a as SantaAnswers;
      const d = santaGiftDate(a, now);
      const budget = a.budget ? `, budget ${money(a.budget, a.currency, ctx.lang)}` : ', no budget limit';
      return `Make a Secret Santa ${quote(clip(a.title, 80))}: gifts on ${d ? dayLine(d) : 'a day I’ll pick'}${budget}.`;
    }
    case 'split': {
      const a = x.a as SplitAnswers;
      const people = ['me', ...a.people.map((p) => clip(p, 40)).filter(Boolean)];
      return `Make Split costs ${quote(clip(a.title, 80))} for ${join(people)}, in ${a.currency}.`;
    }
    case 'gather': {
      const a = x.a as SignupAnswers;
      return `Make a sign-up for ${quote(clip(a.title, 80))}${a.when.trim() ? `, ${clip(a.when, 60)}` : ''}.`;
    }
    case 'wall': {
      const a = x.a as WallAnswers;
      const d = wallWhenDate(a, now);
      return `Make a photo wall ${quote(clip(a.title, 80))}${d ? ` for the party on ${fullWhen(d)}` : ''}.`;
    }
    case 'desk': {
      const a = x.a as DeskAnswers;
      const know = a.guide.trim() ? ` Guests should know: ${clip(a.guide, 1500)}` : '';
      return `Make a guest guide for ${quote(clip(a.place, 60))}.${know}`;
    }
    case 'queue': {
      const a = x.a as QueueAnswers;
      const until = a.until === 'none' ? '' : `, closing at ${a.until}`;
      return `Make a queue ticket ${quote(clip(a.title, 40))}${until}${a.askName ? ', and ask each customer for a first name' : ''}.`;
    }
    default: {
      const a = x.a as OtherAnswers;
      const name = galleryKit(x.kit).name;
      return `Make a ${name} pocket app${a.what.trim() ? `: ${clip(a.what, 500)}` : '.'}`;
    }
  }
};

/** "Describe your own…": what the person typed goes to the bot, which picks the closest kit and asks the rest. */
export const describeMessage = (text: string): string => `Make me a pocket app: ${clip(text, 1000)}`;

/** The "Already set (change later by chat)" rows: only what the kit really does by default. */
export const alreadySet = (kit: string): Array<[string, string]> => {
  switch (kit) {
    case 'quiz':
      // src/kits/quiz/spec.rs DEFAULT_TIME_LIMIT_S = 20 (the mockup's 30 s isn't the real default).
      return [['Each question', '20 seconds'], ['Players', 'anyone with the QR'], ['Big screen', 'this computer or a TV']];
    case 'santa':
      return [['People join', 'with the QR'], ['Names', 'drawn when you tap Draw'], ['Reveal', 'on gift day, 7 PM']];
    case 'split':
      return [['Payments', 'people pay each other directly'], ['Anyone on the list', 'can add costs']];
    case 'gather':
      return [['Guests answer', 'with a first name and a PIN'], ['Account', 'none needed']];
    case 'wall':
      return [['Each photo', 'waits for your OK'], ['Location data', 'removed from every photo'], ['Per guest', 'up to 40 photos']];
    case 'desk':
      return [['Guests', 'can’t see your other chats'], ['You', 'see every conversation']];
    case 'queue':
      return [['Called customer', 'has 3 minutes to reach you'], ['Customers', 'no app, no account, no phone number']];
    default:
      return [['Guests', 'join with the QR, no account']];
  }
};

/** B.7: after 10 s of Making it. */
export const SLOW_MS = 10_000;
export const MAKING = 'Making it…';
export const STILL_WORKING = 'Still working. Your bot is setting it up.';
export const makeError = (reason: string) => `Couldn’t make it: ${reason.replace(/[.\s]+$/, '')}.`;
export const NOT_SENT = 'the message didn’t send';
export const EMPTY_PAGE = 'No pocket apps yet. Make one in 3 taps.';
export const OFF_TITLE = 'Pocket apps are off.';
export const OFF_LINE = 'Turn on so guests can join from their phones. You can undo it.';
export const ON_TITLE = 'Pocket apps are on';
export const onTitleFor = (kitName: string | null) => (kitName ? `${kitName} is on` : ON_TITLE);
