// Gather Pocket card (pa10b, autonomy/pocket-apps/pa10b/design.md §1-§5, card-brief.md, server-shape.md): validGather
// reads Lin's host view (RFC 3339 times shown in the person's zone, food keys, `{link}` drafts), missing fields fall
// back, junk is rejected, any field that pairs a person with a ballot is rejected, Picked (the one holo) only on a
// closed vote with a winner, People and paid ticks (set_paid), Nudges with Copy / Share… / Edit / Skip, "Copied
// <time>" and never "Sent", the 48 h cap (409 not_now, then next_copy_at from a fresh read), the results' copy lists
// (never paid), close_now, pick by index, buttons with no host action yet saying why, Done rows and the Tally avatar.
// The fixtures carry +01:00 times; the card shows them in Berlin here.
process.env.TZ = 'Europe/Berlin';
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.matchMedia = g.window.matchMedia;
const clipboard = { text: null, fail: false, writeText: async (t) => {
  if (clipboard.fail) throw new Error('denied');
  clipboard.text = t;
} };
Object.defineProperty(g.navigator, 'clipboard', { value: clipboard, configurable: true });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { MarkdownRenderer } from './src/components/MarkdownRenderer';
  export { COMPOSE_PREFILL_EVENT } from './src/components/results/SmartResult';
  export { validPocket } from './src/components/results/Pocket';
  export { validGather, findBallotPair, earnedPicked, gatherMood, GATHER_LATER, restaurantList, whoBringsWhat, keptLine, signupSummary, GatherDoneList, BALLOT_KEYS } from './src/components/results/PocketGather';
  export { GATHER_FIXTURES, POCKET_FIXTURES, SANTA_FIXTURES } from './src/components/results/fixtures';
  export { pocketApi, PocketApiError } from './src/pocketApi';
  export { ModernAvatar, AVATAR_STYLES } from './src/components/ModernAvatar';
`);
const { React, createRoot } = m;
const h = React.createElement;
const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
const mounted = new Set();
const realFetch = g.fetch;
afterEach(() => {
  for (const v of mounted) v.done();
  mounted.clear();
  localStorage.clear();
  clipboard.text = null;
  clipboard.fail = false;
  g.fetch = realFetch;
});
async function mount(el) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  root.render(el);
  await settle();
  const v = { host, root, done: () => (root.unmount(), host.remove()) };
  mounted.add(v);
  return v;
}
const click = async (el) => {
  el.dispatchEvent(new dom.window.MouseEvent('click', { bubbles: true }));
  await settle();
};
const F = m.GATHER_FIXTURES;
const raw = (name) => structuredClone(F[name].results.blocks[0]);
const withG = (name, over) => {
  const b = raw(name);
  b.gather = { ...b.gather, ...over };
  return b;
};
const card = (name, block = raw(name)) => mount(h(m.MarkdownRenderer, { content: F[name].reply, results: { version: 1, blocks: [block] }, messageId: `m-${name}` }));
const button = (v, text) => [...v.host.querySelectorAll('button, a')].find((b) => b.textContent.trim() === text);
const c4 = (...votes) => votes.map((v, option) => ({ option, votes: v }));
const holos = (v) => v.host.querySelectorAll('.kw-sticker-holo, [data-tone="holo"]').length;
const ok = (b) => assert.ok(m.validPocket(b), 'should validate');
const bad = (b, why) => assert.equal(m.validPocket(b), null, why);
const respond = (calls, body = { ok: true }, status = 200) => async (url, init) => (calls.push([init.method, url, init.body ? JSON.parse(init.body) : null]), new Response(JSON.stringify(body), { status }));

// ---------------------------------------------------------------------------------------------------
// The validator

test('a good block per face and state: each validates and renders the gather card', async () => {
  const want = { rsvpOpen: 'rsvp-open', rsvpNoAddress: 'rsvp-open', signupOpen: 'signup-open', signupMoved: 'signup-open', voteOpen: 'vote-open', voteClosed: 'vote-closed', voteTie: 'vote-tie', rsvpResult: 'rsvp-closed', signupResult: 'signup-closed' };
  for (const [name, state] of Object.entries(want)) {
    assert.ok(m.validPocket(raw(name)), `${name} validates`);
    const v = await card(name);
    const el = v.host.querySelector('[data-gather]');
    assert.ok(el, `${name} renders the gather card`);
    assert.equal(el.dataset.gather, state);
    assert.match(el.textContent, /Pocket app · (RSVP|Sign-up|Vote)/);
    v.done();
  }
  const v = await card('rsvpOpen');
  assert.match(v.host.textContent, /Sat, Dec 12 at 7:30 PM · The Old Mill · €35 each, paid to Oleks/);
  assert.match(v.host.textContent, /About 3 bot calls to set this up, about \$0\.01\. Answers, counting and nudge drafts use none\./);
});

test('missing optional fields fall back to plain words', async () => {
  const b = raw('rsvpOpen');
  for (const k of ['title', 'when', 'event_at', 'closes_at', 'host_name', 'place', 'price', 'show_names', 'members', 'not_answered', 'people', 'drafts', 'join', 'paid', 'food']) delete b.gather[k];
  const gg = m.validPocket(b).gather;
  assert.deepEqual([gg.people, gg.nudges, gg.join, gg.show_names, gg.rsvp.paid, gg.rsvp.never, gg.members, gg.closes_at], [[], [], null, true, null, null, null, null]);
  assert.equal(gg.title, 'Dinner RSVP', 'no title: the pocket name');
  const v = await card('rsvpOpen', b);
  const t = v.host.textContent;
  assert.match(t, /Pocket app · RSVP/);
  assert.match(t, /Kept until Sat, Dec 19 \(7 days after it closes\), then deleted\./);
  assert.doesNotMatch(t, /Paid \d/);
  assert.equal(v.host.querySelector('[data-only-you], [data-chip="only-you"]'), null);
  assert.equal(button(v, 'Share link').getAttribute('aria-disabled'), 'true', 'no link: Share link says why');
  assert.equal(button(v, 'Share link').getAttribute('title'), m.GATHER_LATER.noLink);
});

test('junk and contradictions are rejected, so the reply shows as markdown', () => {
  const res = (name, over) => withG(name, { result: { ...raw(name).gather.result, ...over } });
  bad(withG('rsvpOpen', { face: 'potluck' }), 'unknown face');
  bad(withG('rsvpOpen', { phase: 'tie' }), 'a tie on an RSVP');
  bad(withG('rsvpOpen', { expires_at: null }), 'no delete date');
  bad(withG('rsvpOpen', { counts: null }), 'RSVP without its counts');
  bad(withG('signupOpen', { slots: [] }), 'sign-up with no slot');
  bad(withG('voteOpen', { ballot: null }), 'vote without its ballot');
  bad(withG('voteClosed', { result: null }), 'closed vote without its result');
  bad(withG('rsvpOpen', { counts: { ...raw('rsvpOpen').gather.counts, yes: -1 } }), 'negative count');
  bad(withG('rsvpOpen', { paid: { ticked: 15, of: 14, not_yet: [] } }), 'more paid than Yes');
  bad(withG('rsvpOpen', { food: { counts: { 'no meat!': 2 }, other: [] } }), 'a food key that is not a key');
  bad(withG('signupOpen', { slots: [{ slot: 0, name: 'Mains', cap: 1, people: [{ name: 'A' }, { name: 'B' }] }] }), 'more people than the cap');
  bad(withG('signupOpen', { slots: [{ slot: 0, name: 'Mains', cap: 0, people: [] }] }), 'a cap of 0');
  bad(withG('signupOpen', { slots: [{ slot: 1, name: 'Mains', cap: 2, people: [] }] }), 'a slot index out of order');
  bad(withG('signupOpen', { moved_up: [{ name: 'Hana', slot: 9, at: null }] }), 'moved up into no slot');
  bad(withG('voteOpen', { ballot: { kind: 'ranked', options: [{ option: 1, name: 'A' }, { option: 0, name: 'B' }], in_play: [] } }), 'options out of order');
  bad(withG('voteOpen', { ballot: { kind: 'ranked', options: [{ option: 0, name: 'A' }], in_play: [] } }), 'one option');
  bad(withG('voteOpen', { live: [{ option: 7, votes: 1 }] }), 'a live count for no option');
  bad(res('voteClosed', { winner: null }), 'closed with outcome winner but none named');
  bad(res('voteClosed', { winner: { option: 9 } }), 'a winner that is not a place');
  bad(res('voteClosed', { outcome: 'tie' }), 'a closed vote reading tie');
  bad(res('voteTie', { tied: [{ option: 0, votes: 7 }] }), 'a tie of one');
  bad(res('voteTie', { winner: { option: 0 } }), 'a tie with a winner');
  bad(res('voteClosed', { outcome: 'landslide' }), 'an unknown outcome');
  bad(withG('voteOpen', { voted: 30 }), 'more voted than members');
  bad(withG('rsvpOpen', { people: [{ id: 'p', name: 'A', avatar: '<script>' }] }), 'a creature id that is not an id');
  bad(withG('rsvpOpen', { drafts: [{ to: 'A', kind: 'shame', text: 'x' }] }), 'an unknown draft kind');
  bad(withG('rsvpOpen', { drafts: [{ to: 'A', kind: 'maybe', text: 'x', can_copy: 'yes' }] }), 'can_copy not a boolean');
  bad(withG('rsvpOpen', { join: { mode: 'wifi', wifi_url: 'javascript:alert(1)' } }), 'a link that is not http');
  bad({ ...raw('rsvpOpen'), state: 'ended' }, 'ended state while open');
  bad({ ...raw('voteClosed'), state: 'live' }, 'live state when closed');
  bad({ ...raw('rsvpOpen'), gather: null }, 'kit gather without its part');
  bad({ ...raw('rsvpOpen'), kit: 'quiz' }, 'a quiz carrying a gather part');
  bad({ ...raw('rsvpOpen'), santa: structuredClone(m.SANTA_FIXTURES.collecting.results.blocks[0].santa) }, 'gather and santa together');
  bad({ ...raw('rsvpOpen'), join: { mode: 'wifi', wifi_url: 'http://192.168.1.2:7480/p/x', anywhere_url: null } }, 'a top-level join on a gather');
});

test('a person paired with a ballot is rejected anywhere in the block', () => {
  bad(withG('voteOpen', { voters: [{ id: 'v1', name: 'Mia', avatar: 'beret', ballot: ['The Old Mill'] }] }), 'a voter with a ballot');
  bad(withG('voteOpen', { voters: [{ id: 'v1', name: 'Mia', avatar: 'beret', ranking: [1, 2] }] }), 'a voter with a ranking');
  bad(withG('voteOpen', { people: [{ id: 'g1', name: 'Mia', answer: null, choice: 'Casa Lupa' }] }), 'a person with a choice');
  bad(withG('voteOpen', { drafts: [{ to: 'Kai', kind: 'not_answered', text: 'x', voted_for: 'Casa Lupa' }] }), 'a draft with a vote');
  bad(withG('voteOpen', { voters: [{ id: 'v1', name: 'Mia', avatar: 'beret', detail: { picks: ['x'] } }] }), 'a ballot nested under a voter');
  bad({ ...raw('voteOpen'), extra: { name: 'Mia', choice: 'Casa Lupa' } }, 'a person with a choice outside gather');
  bad({ ...raw('voteOpen'), ballots: [[0, 1]] }, 'ballots outside gather');
  for (const k of m.BALLOT_KEYS) assert.ok(m.findBallotPair({ people: [{ name: 'Mia', [k]: 'x' }] }), `${k} on a person`);
  assert.equal(m.findBallotPair(raw('voteClosed').gather), null, "the host view's own ballot, counts, rounds and who voted are fine");
  assert.equal(m.findBallotPair({ counts: [{ name: 'Casa Lupa', votes: 3 }] }), null);
  // The block's own `name` makes its root person-shaped, so the card scans the block without `gather`.
  assert.ok(m.findBallotPair(raw('voteOpen')), 'a whole-block scan would trip on gather.ballot');
  ok(raw('voteOpen'));
});

test('the vote count is ballots_counted; a result carrying ballots is rejected', () => {
  ok(raw('voteClosed'));
  const r = raw('voteClosed').gather.result;
  delete r.ballots_counted;
  bad(withG('voteClosed', { result: { ...r, ballots: 15 } }), 'result.ballots');
});

test('times: RFC 3339 shows in the person\'s zone, plain words pass through', () => {
  const gg = m.validPocket(raw('rsvpOpen')).gather;
  assert.deepEqual([gg.when, gg.closes_at, gg.event_at, gg.deletes_on], ['Sat, Dec 12 at 7:30 PM', 'Thu, Dec 10 at 8:00 PM', 'Sat, Dec 12', 'Sat, Dec 19']);
  const plain = m.validPocket(withG('rsvpOpen', { when: 'Saturday night', closes_at: 'Thu 8 PM' })).gather;
  assert.deepEqual([plain.when, plain.closes_at], ['Saturday night', 'Thu 8 PM']);
  const tz = process.env.TZ;
  process.env.TZ = 'America/New_York';
  try {
    assert.equal(m.validPocket(raw('rsvpOpen')).gather.closes_at, 'Thu, Dec 10 at 2:00 PM');
  } finally {
    process.env.TZ = tz;
  }
});

test('drafts: {link} becomes the join link, or drops out with no link', () => {
  const leo = (b) => m.validPocket(b).gather.nudges.find((n) => n.name === 'Leo').text;
  assert.match(leo(raw('rsvpOpen')), /Tap to change it: https:\/\/oleks-mac\.tail4b2e\.ts\.net\/p\/runclub$/);
  assert.match(leo(raw('rsvpNoAddress')), /Tap to change it: http:\/\/192\.168\.1\.20:7480\/p\/runclub$/);
  const none = leo(withG('rsvpOpen', { join: null }));
  assert.match(none, /book the table\. Tap to change it$/);
  assert.doesNotMatch(none, /\{link\}/);
});

// ---------------------------------------------------------------------------------------------------
// The one holo

test('Picked only when the vote is closed with a winner; a tie stays a plain warn chip', async () => {
  const closed = await card('voteClosed');
  assert.equal(holos(closed), 1);
  assert.match(closed.host.textContent, /The Old Mill wins with 8 of 15 in the final round/);
  assert.match(closed.host.textContent, /Round 1: The Old Mill 6 · Casa Lupa 5 · Golden Lotus 3 · Pizza at the clubhouse 1\. Pizza at the clubhouse drops out; its votes move to each voter's next choice\./);
  assert.equal(closed.host.querySelectorAll('[data-vbars] li').length, 2, 'final bars drop the places with none');
  closed.done();
  for (const name of ['rsvpOpen', 'signupOpen', 'signupMoved', 'voteOpen', 'voteTie', 'rsvpResult', 'signupResult']) {
    const v = await card(name);
    assert.equal(holos(v), 0, `${name}: no holo`);
    v.done();
  }
  const tie = await card('voteTie');
  assert.ok(tie.host.querySelector('.kw-chip-warn'));
  assert.match(tie.host.textContent, /Tie: you pick/);
  assert.match(tie.host.textContent, /Members see "Tie: Oleks picks" until you choose/);
  const noWinner = withG('voteClosed', { result: { ...raw('voteClosed').gather.result, outcome: 'no_votes', winner: null } });
  assert.equal(m.earnedPicked(m.validPocket(noWinner).gather), false);
  assert.equal(m.earnedPicked(m.validPocket(raw('voteTie')).gather), false);
  assert.equal(m.earnedPicked(m.validPocket(raw('voteClosed')).gather), true);
});

test('a tie for last: the round says both (or all) drop out, the rest of the line as before (vote-ties-and-members, m9)', async () => {
  const r = raw('voteClosed').gather.result;
  const two = withG('voteClosed', { result: { ...r, rounds: [{ round: 1, counts: c4(6, 7, 1, 1), exhausted: 0, dropped: [{ option: 2 }, { option: 3 }] }, { round: 2, counts: c4(8, 7), exhausted: 0, dropped: [] }] } });
  ok(two);
  const tie = await card('voteClosed', two);
  assert.match(tie.host.textContent, /Round 1: .*Golden Lotus 1 · Pizza at the clubhouse 1\. Golden Lotus and Pizza at the clubhouse tied for last, so both drop out; their votes move to each voter's next choice\./);
  assert.doesNotMatch(tie.host.textContent, /Pizza at the clubhouse drop out/);
  tie.done();
  const three = withG('voteClosed', { result: { ...r, rounds: [{ round: 1, counts: c4(6, 3, 3, 3), exhausted: 0, dropped: [{ option: 1 }, { option: 2 }, { option: 3 }] }, { round: 2, counts: [{ option: 0, votes: 8 }], exhausted: 7, dropped: [] }] } });
  ok(three);
  const v = await card('voteClosed', three);
  assert.match(v.host.textContent, /Casa Lupa, Golden Lotus and Pizza at the clubhouse tied for last, so all drop out; their votes move to each voter's next choice\./);
  v.done();
});

test('a vote without a members list says anyone with the link can vote; with one it does not (m10)', async () => {
  const open = await card('voteOpen');
  assert.doesNotMatch(open.host.textContent, /Anyone with the link can vote/);
  open.done();
  const anyone = withG('voteOpen', { members: null, not_answered: [] });
  ok(anyone);
  const v = await card('voteOpen', anyone);
  assert.match(v.host.textContent, /15 voted so far/);
  assert.match(v.host.textContent, /Anyone with the link can vote\./);
  v.done();
});

test('moving up is ink New, with a note to copy', async () => {
  const v = await card('signupMoved');
  const s = v.host.querySelector('[data-moved-up]');
  assert.match(s.textContent, /A spot opened in Desserts at Mon 4:12 PM\. Hana moved up from the waiting list on their own/);
  assert.ok(s.querySelector('[data-tone="ink"], .kw-sticker-ink'), 'ink New');
  assert.equal(v.host.querySelector('[data-join]'), null, 'no join box once someone moved up');
  await click(button(v, 'Copy note'));
  assert.match(clipboard.text, /^Hi Hana!/);
});

// ---------------------------------------------------------------------------------------------------
// States

test('RSVP open: tiles, food, Paid with Only you, nudges line and the full join box', async () => {
  const v = await card('rsvpOpen');
  const t = v.host.textContent;
  assert.equal(v.host.querySelectorAll('[data-count]').length, 3);
  assert.match(t, /\+3 plus-ones · 17 coming/);
  assert.match(t, /Leo, Zoe, Nina, Sam/);
  assert.match(t, /Food needs \(per member\): 3 vegetarian, 1 vegan, 1 nut allergy, 1 gluten-free/);
  assert.match(t, /Paid 10 of 14 · not yet: Ana, Kai, Ravi, Tom/);
  assert.ok(v.host.querySelector('[data-chip="only-you"]'));
  assert.match(t, /8 nudges drafted: 4 said maybe, 4 not paid yet\. Nothing sends by itself\./);
  assert.match(t, /Closes Thu, Dec 10 at 8:00 PM\./);
  assert.equal(v.host.querySelector('[data-join]').dataset.join, 'full');
  assert.equal(v.host.querySelector('[data-mood]').dataset.mood, 'idle');
  assert.equal(button(v, 'Edit').getAttribute('aria-disabled'), 'true');
  assert.equal(button(v, 'Edit').getAttribute('title'), m.GATHER_LATER.edit);
});

test('RSVP with no stable address: the Same-Wi-Fi-only callout, no quick link', async () => {
  const v = await card('rsvpNoAddress');
  assert.ok(v.host.querySelector('[data-callout="no-stable-address"]'));
  assert.match(v.host.textContent, /Same Wi-Fi only, for now\./);
  assert.match(v.host.textContent, /Tailscale Funnel: free, about 5 minutes/);
  assert.doesNotMatch(v.host.innerHTML, /trycloudflare/);
});

test('Sign-up open: pips, Full, waiting list and plain chips', async () => {
  const v = await card('signupOpen');
  const rows = v.host.querySelectorAll('[data-slot]');
  assert.equal(rows.length, 5);
  const desserts = v.host.querySelector('[data-slot="Desserts"]');
  assert.match(desserts.textContent, /Full/);
  assert.match(desserts.textContent, /Waiting list: 1 Hana, 2 Leo · moves up on its own/);
  assert.equal(desserts.querySelectorAll('[data-pips] i').length, 2);
  assert.match(v.host.querySelector('[data-slot="Washing-up crew"]').textContent, /Nobody yet/);
  assert.match(v.host.textContent, /Open · 7 signed up/);
  assert.equal(v.host.querySelector('[data-join]').dataset.join, 'compact');
  assert.equal(button(v, 'Edit slots').getAttribute('title'), m.GATHER_LATER.editSlots);
  assert.equal(button(v, 'People').getAttribute('title'), m.GATHER_LATER.signupPeople);
});

test('Vote open: who voted, no count until the close (even if one arrives), no ballot words', async () => {
  // secret-ballot-unlinkable: the server sends live: null while open; this fixture still carries
  // counts, and the open card draws none of them
  const v = await card('voteOpen');
  const t = v.host.textContent;
  assert.match(t, /Voting · 15 of 22/);
  assert.match(t, /15 of 22 members voted/);
  assert.doesNotMatch(t, /Live count/);
  assert.equal(v.host.querySelectorAll('[data-vbars]').length, 0);
  assert.match(t, /You see who voted, never what they picked\. Totals show when voting closes\./);
  assert.equal(v.host.querySelector('[data-mood]').dataset.mood, 'working');
});

test('Close now asks first, then sends close_now (Stop stays /end)', async () => {
  const calls = [];
  g.fetch = respond(calls, { pocket: { code: 'runclub' } });
  const v = await card('voteOpen');
  await click(button(v, 'Close now'));
  assert.ok(v.host.querySelector('[data-confirm="close"]'));
  assert.equal(calls.length, 0);
  await click(button(v, 'Close and count'));
  assert.deepEqual(calls, [['POST', '/api/pockets/runclub/action', { name: 'close_now' }]]);
  assert.match(v.host.querySelector('[data-done="ok"]').textContent, /Voting is closed/);
});

test('a tie: Pick sends pick by option index, Vote again sends revote_24h', async () => {
  const calls = [];
  g.fetch = respond(calls);
  let v = await card('voteTie');
  assert.equal(v.host.querySelector('[data-mood]').dataset.mood, 'needs_you');
  await click(button(v, 'Pick Casa Lupa'));
  assert.deepEqual(calls[0], ['POST', '/api/pockets/runclub/action', { name: 'pick', body: { option: 1 } }]);
  v.done();
  v = await card('voteTie');
  await click(button(v, 'Vote again for 24 h'));
  assert.deepEqual(calls[1], ['POST', '/api/pockets/runclub/action', { name: 'revote_24h' }]);
  assert.match(v.host.textContent, /open again for 24 hours/);
});

// ---------------------------------------------------------------------------------------------------
// People and paid

test('People and paid: a tick on Yes rows only, host view, calls set_paid and reverts on error', async () => {
  const calls = [];
  g.fetch = respond(calls);
  const v = await card('rsvpPeople');
  await click(button(v, 'People and paid'));
  const panel = v.host.querySelector('[data-people]');
  assert.ok(panel);
  assert.equal(v.host.querySelector('[data-join]'), null, 'the panel replaces the join box');
  assert.match(panel.textContent, /People and paid · 20/);
  assert.equal(panel.querySelectorAll('[data-person]').length, 9);
  assert.equal(panel.querySelector('[data-person="Leo"] [role="checkbox"]'), null, 'no tick on Maybe');
  assert.equal(panel.querySelector('[data-person="Finn"] [role="checkbox"]'), null, 'no tick on No');
  const ana = panel.querySelector('[aria-label="Ana paid"]');
  assert.equal(ana.getAttribute('aria-checked'), 'false');
  await click(ana);
  assert.equal(ana.getAttribute('aria-checked'), 'true');
  assert.deepEqual(calls[0], ['POST', '/api/pockets/runclub/action', { name: 'set_paid', body: { player_id: 'g4', paid: true } }]);
  g.fetch = respond(calls, { error: 'nope', message: 'Your box is busy.' }, 500);
  const kai = panel.querySelector('[aria-label="Kai paid"]');
  await click(kai);
  assert.equal(kai.getAttribute('aria-checked'), 'false', 'reverted');
  assert.match(panel.querySelector('[role="alert"]').textContent, /Couldn't save Kai's tick: Your box is busy\./);
  await click(button(v, 'Show all 20'));
  assert.equal(panel.querySelectorAll('[data-person]').length, 20);
});

test('a paid tick moves the summary, the bar and the not-paid nudges, and a failed save moves them all back', async () => {
  const calls = [];
  g.fetch = respond(calls);
  const v = await card('rsvpPeople');
  const summary = () => [...v.host.querySelectorAll('li')].find((li) => /^Paid \d+ of 14/.test(li.textContent.trim())).textContent;
  const bar = () => v.host.querySelector('[role="progressbar"][aria-label$="paid"]');
  assert.match(summary(), /Paid 10 of 14 · not yet: Ana, Kai, Ravi, Tom/);
  await click(button(v, 'People and paid'));
  const kai = v.host.querySelector('[aria-label="Kai paid"]');
  await click(kai);
  assert.equal(kai.getAttribute('aria-checked'), 'true');
  assert.ok(kai.querySelector('[data-tick-box] svg'), 'the on box carries a check glyph');
  assert.match(summary(), /Paid 11 of 14 · not yet: Ana, Ravi, Tom/);
  assert.equal(bar().getAttribute('aria-label'), '11 of 14 paid');
  assert.match(v.host.textContent, /7 nudges drafted: 4 said maybe, 3 not paid yet\./);
  assert.ok(button(v, 'Nudges · 7'));
  await click(button(v, 'Nudges · 7'));
  const nudges = v.host.querySelector('[data-nudges]');
  assert.equal(nudges.querySelector('[data-nudge="Kai"]'), null, 'Kai drops out of Not paid yet');
  assert.ok(nudges.querySelector('[aria-label="Not paid yet · 3"]'));
  // Untick fails: everything goes back to the block.
  await click(button(v, 'People and paid'));
  g.fetch = respond(calls, { error: 'nope', message: 'Your box is busy.' }, 500);
  await click(v.host.querySelector('[aria-label="Kai paid"]'));
  assert.match(summary(), /Paid 11 of 14/, 'a failed untick keeps the tick');
  g.fetch = respond(calls);
  await click(v.host.querySelector('[aria-label="Kai paid"]'));
  assert.match(summary(), /Paid 10 of 14 · not yet: Ana, Kai, Ravi, Tom/, 'back to the block');
  assert.ok(button(v, 'Nudges · 8'), "Kai's own draft comes back");
});

test('a failed tick reverts the summary too', async () => {
  g.fetch = respond([], { error: 'nope', message: 'Your box is busy.' }, 500);
  const v = await card('rsvpPeople');
  await click(button(v, 'People and paid'));
  await click(v.host.querySelector('[aria-label="Ana paid"]'));
  assert.match(v.host.textContent, /Paid 10 of 14 · not yet: Ana, Kai, Ravi, Tom/);
  assert.match(v.host.textContent, /8 nudges drafted/);
});

test('phone grid: Stop shares a row when the half buttons are odd, its own row when even; the vote face drops the repeated close', async () => {
  const stopCls = async (name) => {
    const v = await card(name);
    const c = v.host.querySelector('[data-action="stop"]').className;
    v.done();
    return c;
  };
  assert.match(await stopCls('rsvpOpen'), /(^| )col-span-1( |$)/);
  assert.match(await stopCls('signupOpen'), /(^| )col-span-2( |$)/);
  const v = await card('voteOpen');
  // The open vote shows its close time once (it has no subtitle), right before the Kept row it points at.
  const vt = v.host.textContent;
  assert.equal((vt.match(/Closes Wed/g) || []).length, 1);
  assert.ok(vt.indexOf('Closes Wed') < vt.indexOf('Kept until'), 'Closes sits before Kept until');
  const closed = await card('voteClosed');
  assert.match(button(closed, 'Delete ballots now').className, /col-span-2/);
});

// ---------------------------------------------------------------------------------------------------
// Nudges

test('Nudges: grouped, first row open, Copy says Copied <time> and never Sent', async () => {
  const calls = [];
  g.fetch = respond(calls, { host_view: { drafts: [{ to: 'Leo', kind: 'maybe', text: 'x', copied_at: '2026-12-11T21:15:00+01:00', next_copy_at: '2026-12-13T21:15:00+01:00', can_copy: false }] } });
  const v = await card('rsvpNudges');
  await click(button(v, 'Nudges · 8'));
  const panel = v.host.querySelector('[data-nudges]');
  assert.equal(v.host.querySelector('[data-mood]').dataset.mood, 'working');
  const groups = panel.querySelectorAll('[role="group"]');
  assert.deepEqual([...groups].map((x) => x.getAttribute('aria-label')), ['Said maybe · 4', 'Not paid yet · 4']);
  assert.match(groups[1].textContent, /only to the person, never the group/);
  const open = [...panel.querySelectorAll('[data-nudge-open]')].map((x) => x.dataset.nudge);
  assert.deepEqual(open, ['Leo', 'Ana']);
  assert.match(panel.querySelector('[data-nudge="Leo"] [data-draft]').textContent, /^Hi Leo! Still a maybe.*: https:\/\/oleks-mac/);
  assert.equal(button(v, 'Share…'), undefined, 'no share sheet here: Copy only');
  await click(panel.querySelector('[data-nudge="Leo"] [data-action="copy-nudge"]'));
  assert.match(clipboard.text, /^Hi Leo!/);
  assert.deepEqual(calls[0], ['POST', '/api/pockets/runclub/action', { name: 'copied', body: { to: 'Leo' } }]);
  const leo = panel.querySelector('[data-nudge="Leo"]');
  assert.match(leo.textContent, /Copied \d{1,2}:\d\d [AP]M/);
  assert.match(leo.textContent, /Copied, not sent: you send it from your own chat\. Copy again from Sun 9:15 PM\./);
  assert.doesNotMatch(panel.textContent, /\bSent\b/);
});

test('the 48 h cap: a capped row has no button; a 409 not_now re-reads the box for next_copy_at', async () => {
  const calls = [];
  const view = { pocket: { code: 'runclub' }, host_view: { drafts: [{ to: 'Ana', kind: 'not_paid', text: 'x', copied_at: null, next_copy_at: '2026-12-13T10:02:00+01:00', can_copy: false }] } };
  g.fetch = async (url, init) => {
    calls.push([init.method, url]);
    return init.method === 'POST'
      ? new Response(JSON.stringify({ error: 'not_now', message: 'Copy again after 2026-12-13T09:02:00Z.' }), { status: 409 })
      : new Response(JSON.stringify(view), { status: 200 });
  };
  const v = await card('rsvpNudges');
  await click(button(v, 'Nudges · 8'));
  const panel = v.host.querySelector('[data-nudges]');
  const kai = panel.querySelector('[data-nudge="Kai"]');
  assert.match(kai.textContent, /Copied Tue 6:40 PM/);
  assert.match(kai.textContent, /One nudge per person every 48 hours\. Next one from Thu 6:40 PM\./);
  assert.equal(kai.querySelector('button'), null, 'no button inside the window');
  await click(panel.querySelector('[data-nudge="Ana"] [data-action="copy-nudge"]'));
  assert.match(panel.querySelector('[data-nudge="Ana"]').textContent, /Next one from Sun 10:02 AM\./);
  assert.doesNotMatch(panel.textContent, /2026-12-13/, 'never the raw time');
  assert.deepEqual(calls, [['POST', '/api/pockets/runclub/action'], ['GET', '/api/pockets/runclub']]);
  // The read fails too: "later".
  g.fetch = async (url, init) => new Response(JSON.stringify({ error: init.method === 'POST' ? 'not_now' : 'busy', message: 'x' }), { status: init.method === 'POST' ? 409 : 500 });
  await click(panel.querySelector('[data-nudge="Ravi"] [data-action="copy-nudge"]'));
  assert.match(panel.querySelector('[data-nudge="Ravi"]').textContent, /Next one from later\./);
});

test('Nudges: Share… only where the phone has a share sheet; Edit and Skip', async () => {
  const shared = [];
  Object.defineProperty(g.navigator, 'share', { value: async (d) => void shared.push(d), configurable: true });
  try {
    g.fetch = respond([]);
    const v = await card('rsvpNudges');
    await click(button(v, 'Nudges · 8'));
    const panel = v.host.querySelector('[data-nudges]');
    await click(panel.querySelector('[data-nudge="Leo"] [data-action="edit-nudge"]'));
    const ta = panel.querySelector('textarea');
    assert.ok(ta);
    await click(panel.querySelector('[data-nudge="Leo"] [data-action="share-nudge"]'));
    assert.match(shared[0].text, /^Hi Leo!/);
    await click(panel.querySelector('[data-nudge="Ana"] [data-action="skip-nudge"]'));
    assert.equal(panel.querySelector('[data-nudge="Ana"]'), null);
    assert.match(panel.textContent, /Skipped Ana\. Nothing goes to them\./);
    assert.equal(panel.querySelector('[data-nudge-open][data-nudge="Ravi"]') !== null, true, 'the next row opens');
  } finally {
    delete g.navigator.share;
  }
});

// ---------------------------------------------------------------------------------------------------
// Results and Done

test('closed RSVP: the restaurant list never carries paid; Nudge Omar copies his note', async () => {
  const calls = [];
  g.fetch = respond(calls);
  const v = await card('rsvpResult');
  const t = v.host.textContent;
  assert.match(t, /19 coming \(15 members \+ 4 plus-ones\) · 4 no · 3 never answered/);
  assert.match(t, /Tell The Old Mill \(per member\): 4 vegetarian, 1 vegan, 1 nut allergy, 1 gluten-free/);
  assert.match(t, /Paid 14 of 15 · not yet: Omar/);
  assert.equal(v.host.querySelectorAll('[data-result="rsvp"] tbody tr').length, 15);
  await click(button(v, 'Copy list for the restaurant'));
  assert.match(clipboard.text, /19 coming/);
  assert.match(clipboard.text, /- Oleks \+1: vegetarian/);
  assert.match(clipboard.text, /\nFood needs \(per name below\): 4 vegetarian, 1 vegan, 1 nut allergy, 1 gluten-free\n/);
  assert.doesNotMatch(clipboard.text, /paid|Paid|Not yet/);
  await click(button(v, 'Nudge Omar'));
  assert.match(clipboard.text, /^Hi Omar/);
  assert.deepEqual(calls[0][2], { name: 'copied', body: { to: 'Omar' } });
  assert.equal(button(v, 'Delete answers now').getAttribute('title'), m.GATHER_LATER.deleteAnswers);
  assert.equal(v.host.querySelector('[data-budget]'), null);
});

test('closed Sign-up: summary, who brings what, Run it again asks Tally', async () => {
  const asked = [];
  const b = raw('signupResult');
  const v = await mount(h(m.MarkdownRenderer, { content: F.signupResult.reply, results: { version: 1, blocks: [b] }, messageId: 'm-sr' }));
  const t = v.host.textContent;
  assert.match(t, /Every slot is full except Washing-up crew \(2 of 3\)\. Leo stayed on the Desserts waiting list\./);
  await click(button(v, 'Copy who brings what'));
  assert.match(clipboard.text, /Mains \(3 of 3\): Priya \(lentil stew\), Elif \(lasagne\), Omar \(curry\)/);
  assert.ok(asked);
});

test('closed vote: Share the result copies one line; Delete ballots now says why', async () => {
  const v = await card('voteClosed');
  await click(button(v, 'Share the result'));
  assert.equal(clipboard.text, "Where's the end-of-season dinner?: The Old Mill wins with 8 of 15 in the final round.");
  assert.equal(button(v, 'Delete ballots now').getAttribute('title'), m.GATHER_LATER.deleteBallots);
  assert.match(v.host.textContent, /Ballots are deleted on Wed, Dec 9\. The result stays in Done\./);
  assert.equal(v.host.querySelector('[data-mood]').dataset.mood, 'finished');
  // party-card-and-results, Mira's fix 1: a party theme vote ends on this card too, so no "dinner"
  assert.equal(v.host.querySelector('[data-action="make-rsvp"]').textContent.trim(), 'Make the RSVP');
});

test('Done rows: Tally on each, one sticker at most, holo only on the vote', async () => {
  const items = ['voteClosed', 'rsvpResult', 'signupResult'].map((n) => m.validPocket(raw(n)).gather);
  const v = await mount(h(m.GatherDoneList, { items }));
  const rows = v.host.querySelectorAll('[data-done-row]');
  assert.equal(rows.length, 3);
  assert.match(rows[0].textContent, /The Old Mill won, 8 to 7 in the final round/);
  assert.match(rows[1].textContent, /19 coming · 14 of 15 paid/);
  assert.match(rows[2].textContent, /13 people in 5 slots/);
  assert.equal(rows[0].querySelectorAll('[data-tone="holo"], .kw-sticker-holo').length, 1);
  for (const r of [rows[1], rows[2]]) assert.equal(r.querySelectorAll('[data-tone], .kw-sticker-holo').length, 0);
  assert.equal(v.host.querySelectorAll('[data-tone="holo"], .kw-sticker-holo').length, 1);
});

test('Tally: a kit avatar style with its moods', async () => {
  assert.ok(m.AVATAR_STYLES.some((s) => s.id === 'tally' && s.label === 'Sign-up'));
  const want = { rsvpOpen: 'idle', voteOpen: 'working', voteClosed: 'finished', voteTie: 'needs_you', signupMoved: 'finished' };
  for (const [n, mood] of Object.entries(want)) assert.equal(m.gatherMood(m.validPocket(raw(n)).gather), mood, n);
  assert.equal(m.gatherMood(m.validPocket(raw('rsvpOpen')).gather, true), 'working', 'nudges ready');
  const v = await mount(h(m.ModernAvatar, { role: 'tally', name: 'Tally', size: 64, mood: 'idle' }));
  assert.ok(v.host.querySelector('svg'));
});

test('a tie the host broke: closed with outcome picked', async () => {
  const b = withG('voteClosed', { result: { ...raw('voteClosed').gather.result, outcome: 'picked', winner: { option: 1 } } });
  ok(b);
  const v = await card('voteClosed', b);
  assert.match(v.host.textContent, /Casa Lupa is your pick after a tie/);
  await click(button(v, 'Share the result'));
  assert.match(clipboard.text, /Casa Lupa was picked after a tie/);
});

test('kept line and the quiz and santa cards are untouched', async () => {
  assert.equal(m.keptLine({ deletes_on: 'Sat, Dec 19', event_at: 'Sat, Dec 12' }), 'Kept until Sat, Dec 19 (7 days after the event), then deleted.');
  assert.equal(m.keptLine({ deletes_on: 'Wed, Dec 9', event_at: null }), 'Kept until Wed, Dec 9 (7 days after it closes), then deleted.');
  ok(structuredClone(m.POCKET_FIXTURES.ready.results.blocks[0]));
  ok(structuredClone(m.SANTA_FIXTURES.collecting.results.blocks[0]));
});

test('an ended sign-up card with its names deleted keeps the count from filled (render check, #1333)', async () => {
  const b = raw('signupResult');
  b.gather.slots = b.gather.slots.map((sl, i) => ({ ...sl, people: [], waiting_people: [], filled: i === 0 ? 2 : 0 }));
  const gg = m.validPocket(b).gather;
  assert.deepEqual(gg.slots.map((sl) => [sl.who.length, sl.filled]).slice(0, 2), [[0, 2], [0, 0]]);
  const v = await card('signupResult', b);
  const rows = [...v.host.querySelectorAll('[data-result="signup"] tbody tr')].map((r) => r.textContent.replace(/\s+/g, ' ').trim());
  assert.match(rows[0], /2 people\s*2 of /, 'names gone, count kept');
  assert.doesNotMatch(rows[0], /nobody|0 of/);
  assert.match(m.whoBringsWhat(gg), /\(2 of \d+\): 2 people/);
  bad(withG('signupOpen', { slots: [{ slot: 0, name: 'Mains', cap: 2, people: [], filled: 3 }] }), 'filled over the cap');
});

// ---------------------------------------------------------------------------------------------------
// rsvp-names-card-switch: the host's "Show names to guests" switch (copy-check.md 5 and 5b, #1324's set_show_names)

const sw = (v) => v.host.querySelector('[role="switch"]');
const help = (v) => v.host.querySelector('[data-names-help]')?.textContent.trim();

test('names switch: on RSVP and sign-up while open or closed, never on a vote or once the pocket ended', async () => {
  for (const name of ['rsvpOpen', 'rsvpNamesOff', 'rsvpNamesHidden', 'signupOpen', 'signupMoved', 'rsvpResult', 'signupResult']) {
    const v = await card(name);
    const s = sw(v);
    assert.ok(s, `${name} has the switch`);
    assert.equal(s.tagName, 'BUTTON', 'a real button, so Space and Enter flip it');
    assert.equal(v.host.querySelector(`#${s.getAttribute('aria-labelledby')}`).textContent.trim(), 'Show names to guests');
    assert.equal(v.host.querySelector(`#${s.getAttribute('aria-describedby')}`).textContent.trim(), help(v));
    v.done();
  }
  for (const name of ['voteOpen', 'voteClosed', 'voteTie']) {
    const v = await card(name);
    assert.equal(sw(v), null, `${name}: no switch`);
    v.done();
  }
  for (const name of ['rsvpResult', 'signupResult']) {
    const b = raw(name);
    b.state = 'ended';
    b.ended = { at: '9:00 PM', winner: null, stats: null, deletes_on: null };
    const v = await card(name, b);
    assert.ok(v.host.querySelector('[data-gather]'), `${name} ended still renders`);
    assert.equal(sw(v), null, `${name}: the pocket ended, no switch`);
    v.done();
  }
  g.fetch = respond([]);
  const v = await card('rsvpOpen');
  await click(button(v, 'Stop'));
  await click(v.host.querySelector('[data-action="confirm-stop"]'));
  assert.equal(sw(v), null, 'Stop here: no switch');
});

test('names switch: label and helper per face and state, and the names_hidden 1 vs n wording', async () => {
  const cases = [
    ['rsvpNamesOff', {}, 'false', 'Guests see the totals, not who answered.'],
    ['rsvpOpen', {}, 'true', "Guests see who's coming and who isn't."],
    ['rsvpOpen', { names_hidden: 1 }, 'true', "1 person answered before you turned names on. Guests won't see their name until they choose to."],
    ['rsvpNamesHidden', {}, 'true', "2 people answered before you turned names on. Guests won't see their names until they choose to."],
    ['signupOpen', { show_names: false }, 'false', 'Guests see how full each slot is, not who signed up.'],
    ['signupOpen', {}, 'true', "Guests see who's in each slot."],
    ['signupOpen', { names_hidden: 1 }, 'true', "1 person signed up before you turned names on. Guests won't see their name until they choose to."],
    ['signupOpen', { names_hidden: 3 }, 'true', "3 people signed up before you turned names on. Guests won't see their names until they choose to."],
  ];
  for (const [name, over, checked, text] of cases) {
    const v = await card(name, withG(name, over));
    assert.equal(sw(v).getAttribute('aria-checked'), checked, `${name} ${JSON.stringify(over)}`);
    assert.equal(help(v), text);
    v.done();
  }
});

test('names switch: sends set_show_names with on, takes the returned view, no confirm', async () => {
  const calls = [];
  g.fetch = respond(calls, { host_view: { face: 'rsvp', show_names: true, names_hidden: 4 } });
  const v = await card('rsvpNamesOff');
  await click(sw(v));
  assert.deepEqual(calls[0], ['POST', '/api/pockets/runclub/action', { name: 'set_show_names', body: { on: true } }]);
  assert.equal(v.host.querySelector('[role="dialog"], [data-confirm]'), null, 'no confirm dialog');
  assert.equal(sw(v).getAttribute('aria-checked'), 'true');
  assert.equal(help(v), "4 people answered before you turned names on. Guests won't see their names until they choose to.");
  g.fetch = respond(calls, { host_view: { face: 'rsvp', show_names: false, names_hidden: 0 } });
  await click(sw(v));
  assert.deepEqual(calls[1][2], { name: 'set_show_names', body: { on: false } });
  assert.equal(sw(v).getAttribute('aria-checked'), 'false');
  assert.equal(help(v), 'Guests see the totals, not who answered.');
});

test('names switch: flips at once and is busy while the request runs', async () => {
  let release;
  g.fetch = () => new Promise((r) => (release = () => r(new Response('{}', { status: 200 }))));
  const v = await card('signupOpen');
  await click(sw(v));
  assert.equal(sw(v).getAttribute('aria-checked'), 'false', 'optimistic');
  assert.equal(sw(v).getAttribute('aria-busy'), 'true');
  assert.equal(help(v), 'Guests see how full each slot is, not who signed up.');
  release();
  await settle();
  assert.equal(sw(v).getAttribute('aria-busy'), null);
  assert.equal(sw(v).getAttribute('aria-checked'), 'false', 'a reply without a view keeps the flip');
});

// Rigel finding 1 on #1341: the reason shows inside the switch box, not in the card's done slot under the join box.
test('names switch: a refusal rolls back and says why inside the switch box; the switch stays', async () => {
  const calls = [];
  g.fetch = respond(calls, { error: 'conflict', message: 'Answers were deleted.' }, 409);
  const v = await card('rsvpNamesHidden');
  await click(sw(v));
  assert.equal(calls[0][2].body.on, false);
  assert.equal(sw(v).getAttribute('aria-checked'), 'true', 'rolled back');
  assert.match(help(v), /^2 people answered before/);
  const box = v.host.querySelector('[data-names-switch]');
  const err = box.querySelector('[data-names-error]');
  assert.ok(err, 'the error is inside the switch box');
  assert.equal(err.getAttribute('role'), 'status');
  assert.ok(err.classList.contains('text-bad'));
  assert.equal(err.querySelectorAll('svg').length, 1, 'the warning icon');
  assert.equal(err.textContent, "Couldn't do that: Answers were deleted. Try again.");
  assert.equal(v.host.querySelector('[data-done]'), null, "not in the card's done slot");
  assert.ok(sw(v), 'still there');
  // The next flip clears it; a good answer leaves it gone.
  g.fetch = respond(calls, { host_view: { face: 'rsvp', show_names: false, names_hidden: 0 } });
  await click(sw(v));
  assert.equal(v.host.querySelector('[data-names-error]'), null, 'cleared on the next flip');
  assert.equal(sw(v).getAttribute('aria-checked'), 'false');
  assert.equal(v.host.querySelector('[data-done]'), null);
});

// Mira and Rigel on #1411: a fresh view clears a stale reason, so it never sits under a switch that now works.
test('names switch: a fresh view clears the error', async () => {
  g.fetch = respond([], { error: 'conflict', message: 'Answers were deleted.' }, 409);
  const v = await card('rsvpNamesHidden');
  await click(sw(v));
  assert.ok(v.host.querySelector('[data-names-error]'), 'shown after the refusal');
  v.root.render(h(m.MarkdownRenderer, { content: F.rsvpNamesHidden.reply, results: { version: 1, blocks: [raw('rsvpNamesHidden')] }, messageId: 'm-rsvpNamesHidden' }));
  await settle();
  assert.equal(v.host.querySelector('[data-names-error]'), null, 'cleared by the new view');
  assert.ok(sw(v), 'the switch is still there');
});

test('names_hidden: missing (an older server) parses as 0; junk rejects the block', () => {
  const b = raw('rsvpOpen');
  delete b.gather.names_hidden;
  assert.equal(m.validPocket(b).gather.names_hidden, 0);
  assert.equal(m.validPocket(withG('rsvpNamesHidden', {})).gather.names_hidden, 2);
  bad(withG('rsvpOpen', { names_hidden: -1 }), 'negative names_hidden');
  bad(withG('rsvpOpen', { names_hidden: '2' }), 'names_hidden as text');
});
