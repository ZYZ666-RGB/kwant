// Dev mode Frameworks (df6a, Pixel): the client for Lin's df2 routes (#1487, autonomy/method-format/impl.md
// "API") and the words the picker card, the sheet and the team-settings row share.
// Design: autonomy/frameworks-design/design.md §1, §2 and "Other places".

import { personFetch } from './auth';

export type StopMode = 'every' | 'before_build' | 'never';
export const STOP_MODES: StopMode[] = ['every', 'before_build', 'never'];
export const DEFAULT_STOP: StopMode = 'before_build';
export const DEFAULT_FRAMEWORK = 'kwant';

export interface FrameworkStep {
  id: string;
  label: string;
  role_id: string | null;
  asks_person: boolean;
}

/** One card of GET /api/frameworks, kwant first. `available:false` is the "Coming later" line. */
export interface Framework {
  id: string;
  name: string;
  available: boolean;
  best_for: string;
  steps: FrameworkStep[];
  short_steps: string[] | null;
  roles: { role_id: string; label: string }[];
  files_line: string | null;
  source_line: string | null;
  cost_line: string | null;
}

export interface Hat {
  bot_id: string;
  role_ids: string[];
}
export interface MissingRole {
  role_id: string;
  label: string;
  covered_by_bot_id: string | null;
}

/** What df2 adds to every team payload (flattened next to the team's own fields). */
export interface TeamFrameworkFields {
  framework_id?: string;
  stop_mode?: StopMode;
  hats?: Hat[];
  missing_roles?: MissingRole[];
}

export class FrameworkError extends Error {
  constructor(message: string, readonly status: number) {
    super(message);
  }
}

async function call<T>(url: string, method = 'GET', body?: unknown, send: typeof fetch = (...a) => personFetch(a[0] as string, a[1])): Promise<T> {
  let res: Response;
  try {
    res = await send(url, {
      method,
      cache: 'no-store',
      headers: body === undefined ? undefined : { 'Content-Type': 'application/json' },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  } catch {
    throw new FrameworkError('Couldn’t reach the server.', 0);
  }
  const data = await res.json().catch(() => null);
  if (res.ok) return data as T;
  const err = data && typeof data === 'object' ? (data as Record<string, unknown>).error : null;
  if (res.status === 403) throw new FrameworkError('Only you can change this, from your own sign-in.', 403);
  throw new FrameworkError(typeof err === 'string' && err.trim() ? err : `Something went wrong (HTTP ${res.status}).`, res.status);
}

const enc = encodeURIComponent;

const asStop = (v: unknown): StopMode => (STOP_MODES.includes(v as StopMode) ? (v as StopMode) : DEFAULT_STOP);

export function parseFrameworks(raw: unknown): Framework[] {
  if (!Array.isArray(raw)) throw new FrameworkError('The server sent Frameworks in a shape this app doesn’t know.', 500);
  return raw
    .filter((f): f is Record<string, unknown> => !!f && typeof f === 'object' && typeof (f as { id?: unknown }).id === 'string')
    .map((f) => ({
      id: f.id as string,
      name: typeof f.name === 'string' ? f.name : (f.id as string),
      available: f.available !== false,
      best_for: typeof f.best_for === 'string' ? f.best_for : '',
      steps: Array.isArray(f.steps) ? (f.steps as FrameworkStep[]) : [],
      short_steps: Array.isArray(f.short_steps) ? (f.short_steps as string[]) : null,
      roles: Array.isArray(f.roles) ? (f.roles as Framework['roles']) : [],
      files_line: typeof f.files_line === 'string' ? f.files_line : null,
      source_line: typeof f.source_line === 'string' ? f.source_line : null,
      cost_line: typeof f.cost_line === 'string' ? f.cost_line : null,
    }));
}

export interface TeamFrameworkSaved {
  framework_id: string;
  stop_mode: StopMode;
  hats: Hat[];
  missing_roles: MissingRole[];
  previous: { framework_id: string; stop_mode: StopMode } | null;
}

let listCache: Promise<Framework[]> | null = null;

export const frameworksApi = {
  /** GET /api/frameworks, once per page load (the packs ship with the app); a failure isn't cached. */
  list(send?: typeof fetch): Promise<Framework[]> {
    if (!listCache) {
      listCache = call<unknown>('/api/frameworks', 'GET', undefined, send).then(parseFrameworks);
      listCache.catch(() => (listCache = null));
    }
    return listCache;
  },
  /** PUT /api/teams/:id/framework: person-only; sends only what changed. */
  async putTeam(team: string, body: { framework_id?: string; stop_mode?: StopMode }, send?: typeof fetch): Promise<TeamFrameworkSaved> {
    const r = await call<Record<string, unknown>>(`/api/teams/${enc(team)}/framework`, 'PUT', body, send);
    const prev = r?.previous as Record<string, unknown> | undefined;
    return {
      framework_id: typeof r?.framework_id === 'string' ? r.framework_id : body.framework_id ?? DEFAULT_FRAMEWORK,
      stop_mode: asStop(r?.stop_mode ?? body.stop_mode),
      hats: Array.isArray(r?.hats) ? (r.hats as Hat[]) : [],
      missing_roles: Array.isArray(r?.missing_roles) ? (r.missing_roles as MissingRole[]) : [],
      previous: prev && typeof prev.framework_id === 'string' ? { framework_id: prev.framework_id, stop_mode: asStop(prev.stop_mode) } : null,
    };
  },
  async getSpace(space: string, send?: typeof fetch): Promise<string> {
    const r = await call<Record<string, unknown>>(`/api/spaces/${enc(space)}/framework`, 'GET', undefined, send);
    return typeof r?.default_framework_id === 'string' ? r.default_framework_id : DEFAULT_FRAMEWORK;
  },
  async putSpace(space: string, default_framework_id: string, send?: typeof fetch): Promise<string> {
    const r = await call<Record<string, unknown>>(`/api/spaces/${enc(space)}/framework`, 'PUT', { default_framework_id }, send);
    return typeof r?.default_framework_id === 'string' ? r.default_framework_id : default_framework_id;
  },
  /** Tests only. */
  reset() {
    listCache = null;
  },
};

// ---------------------------------------------------------------------------
// Words (design.md §1 and §2)

export const STOP_LINE: Record<StopMode, string> = {
  every: 'Stops at every check',
  before_build: 'Stops before building',
  never: 'Stops only to merge',
};

export const STOP_CARDS: { id: StopMode; title: string; body: string }[] = [
  { id: 'every', title: 'At every check', body: 'You approve each file the Framework asks a person to read, like the PRD and the architecture.' },
  { id: 'before_build', title: 'Before building', body: 'You approve the plan, or the stories, once. Then the team builds.' },
  { id: 'never', title: 'Never', body: 'The team decides on its own. You still merge the pull request, and production steps still wait for you.' },
];

export const teamStop = (t: TeamFrameworkFields): StopMode => asStop(t.stop_mode);
export const teamFrameworkId = (t: TeamFrameworkFields): string => t.framework_id || DEFAULT_FRAMEWORK;

export const frameworkName = (list: Framework[] | null, id: string): string =>
  list?.find((f) => f.id === id)?.name ?? id;

/** "Brief → PRD → Build"; the short track by its step ids. */
export const stepLine = (f: Framework, ids?: string[] | null): string => {
  const steps = ids ? ids.map((id) => f.steps.find((s) => s.id === id)?.label ?? id) : f.steps.map((s) => s.label);
  return steps.join(' → ');
};

/** "Coming later: OpenSpec · Spec Kit · Superpowers", or null when every Framework is available. */
export const comingLater = (list: Framework[]): string | null => {
  const later = list.filter((f) => !f.available).map((f) => f.name);
  return later.length ? `Coming later: ${later.join(' · ')}` : null;
};

/** "Pip and Bea", "Otto, Pip and Bea". */
export const joinNames = (names: string[]): string =>
  names.length <= 1 ? names.join('') : `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`;

export interface HatLine {
  bot_ids: string[];
  lead: boolean;
  roles: string;
}

/**
 * Who does what: one line per set of bots holding the same roles, the lead first ("Otto (lead): Analyst,
 * Product manager" · "Pip and Bea: Developer"). Role labels come from the Framework, in its order.
 */
export function hatLines(f: Framework, hats: Hat[], leadId: string | null): HatLine[] {
  const label = (id: string) => f.roles.find((r) => r.role_id === id)?.label ?? id;
  const order = (id: string) => {
    const i = f.roles.findIndex((r) => r.role_id === id);
    return i < 0 ? 999 : i;
  };
  const groups = new Map<string, HatLine>();
  for (const h of hats) {
    if (!h.role_ids.length) continue;
    const roles = [...h.role_ids].sort((a, b) => order(a) - order(b)).map(label).join(', ');
    const lead = h.bot_id === leadId;
    const key = lead ? `lead:${roles}` : roles;
    const g = groups.get(key);
    if (g) g.bot_ids.push(h.bot_id);
    else groups.set(key, { bot_ids: [h.bot_id], lead, roles });
  }
  return [...groups.values()].sort((a, b) => Number(b.lead) - Number(a.lead));
}

/** What the sheet sends: only the fields that changed; null when nothing did. */
export function changedBody(
  current: { framework_id: string; stop_mode: StopMode },
  picked: { framework_id: string; stop_mode: StopMode },
): { framework_id?: string; stop_mode?: StopMode } | null {
  const body: { framework_id?: string; stop_mode?: StopMode } = {};
  if (picked.framework_id !== current.framework_id) body.framework_id = picked.framework_id;
  if (picked.stop_mode !== current.stop_mode) body.stop_mode = picked.stop_mode;
  return Object.keys(body).length ? body : null;
}

/** "Use BMad Method" when the Framework changes; "Save" when only the stop choice did. */
export const primaryLabel = (body: ReturnType<typeof changedBody>, name: string): string => (body && !body.framework_id ? 'Save' : `Use ${name}`);

/**
 * A coding team: made from the Coding ready team, or one with a repo link. The server has no flag for it
 * yet (impl.md "For Lin").
 */
export const isCodingTeam = (t: { created_from_template?: string | null; repo_url?: string | null }): boolean =>
  t.created_from_template === 'coding' || !!t.repo_url;
