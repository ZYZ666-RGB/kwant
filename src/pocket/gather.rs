//! The gather kit (pa10b): Sign-up, RSVP and Vote on one engine, with the Club Sub Chaser.
//! Spec and design: /home/maus/shared/ship-software-safely/autonomy/pocket-apps/pa10b/
//! (design.md "For Juno (engine)" #1-#8, server-brief.md).
//!
//! One engine, three faces (`face` in the spec):
//! - `rsvp`: Yes / Maybe / No, with plus-ones and food needs when the host chose them, and the
//!   host's own "paid" ticks when the spec names a `price`.
//! - `signup`: slots with a cap each; a full slot keeps a first-come waiting list, and when
//!   someone leaves, the first person waiting moves in at once and on their own.
//! - `vote`: one pick (plurality) or ranked (instant runoff), as a **secret ballot**: who voted
//!   is kept apart from the ballots, and no view, event row or log line pairs a person with a
//!   ballot. The host sees who voted (to nudge) and, once voting closes, the totals; never
//!   anyone's order. Nobody sees a count while voting is open (two reads around one vote would
//!   give that vote away), and at the close the ballots lose their link to a person for good.
//!   While open, a ballot sits under `sha256(token)`, where the token is made and kept by the
//!   voter's own phone and never stored here: nothing beside the ballots leads to a person
//!   (secret-ballot-open-phase). A vote opened by an older version keeps its salted keys until
//!   it closes.
//!
//! Host-only: paid ticks, each person's food needs and plus-ones. Guests get names and
//! Yes / Maybe / No only when `show_names` is on, their own record, and their own paid tick once
//! it's ticked. The host can turn names on or off later (RSVP and sign-up): turned on, anyone who
//! answered while they were hidden stays counted but unnamed until they answer again or tap
//! "Show my name". The Chaser drafts nudges from templates the bot wrote when the pocket was made
//! (no model runs afterwards); nothing here ever sends anything: the host copies a draft and
//! sends it from their own chat, at most once per person every 48 hours.
//!
//! Everything lives in the pocket's kit state on the host's computer and is deleted 7 days after
//! the event (else the closing time). Like Secret Santa, the secret ballot is an app promise, not
//! cryptography: whoever controls the computer could read the database.

use super::kits::{spec_date, Kit, KitCtx, KitError, KitRules, Player, Retention, Viewer, DEFAULT_MAX_PLAYERS};
use super::words;
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc, Weekday};
use ring::rand::SecureRandom;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const ID: &str = "gather";

pub const RSVP: &str = "rsvp";
pub const SIGNUP: &str = "signup";
pub const VOTE: &str = "vote";

pub const OPEN: &str = "open";
pub const TIE: &str = "tie";
pub const CLOSED: &str = "closed";

pub const ONE_PICK: &str = "one_pick";
pub const RANKED: &str = "ranked";

/// One nudge per person in this window (design §2).
pub const NUDGE_HOURS: i64 = 48;
/// A tie's "Vote again" runs this long.
pub const REVOTE_HOURS: i64 = 24;
pub const MAX_PLUS_ONES: u64 = 5;
/// Free text: "Something else" food need, a sign-up note.
pub const NOTE_MAX: usize = 40;
pub const MAX_SLOTS: usize = 20;
pub const MIN_OPTIONS: usize = 2;
pub const MAX_OPTIONS: usize = 10;
pub const TEMPLATE_MAX: usize = 300;
/// Food needs a guest can tick (plus one "Something else" text).
pub const FOOD: &[&str] = &["vegetarian", "vegan", "gluten_free", "dairy_free", "nut_allergy", "halal", "kosher"];
/// The Chaser's draft kinds (and the spec's `templates` keys).
pub const NUDGES: &[&str] = &["maybe", "not_paid", "moved_up", "not_answered"];
/// Where the card puts the join link it already shows (the kit doesn't know the address).
pub const LINK: &str = "{link}";

/// secret-ballot-open-phase: a vote from a page that doesn't send a ballot token (an old cached copy).
pub const UPDATE_THE_PAGE: &str = "Reload this page to vote.";
/// secret-ballot-open-phase: someone who voted asks to change it from a phone without that ballot's token.
pub const VOTED_ON_ANOTHER_PHONE: &str = "You already voted on another phone. Your vote is secret, so only that phone can change it.";

const DATE_FIELDS: &[&str] = &["event_at", "closes_at"];
const RETENTION_DAYS: i64 = 7;
const SPEC_KEYS: &[&str] = &[
    "face", "title", "when", "place", "host_name", "price", "closes_at", "event_at", "fields", "slots", "ballot", "members", "show_names", "show_live_count",
    "waiting_list", "templates",
];

// ---- Counting (pure) ----

pub use super::toolkit::{count_one_pick, count_ranked, Outcome, Round, Tally};

// ---- Kit state ----

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct St {
    v: u32,
    /// `open`, `tie` (a vote's final tie, waiting for the host) or `closed`.
    phase: String,
    /// A "vote again" moved the closing time (else the spec's `closes_at`).
    closes_at: Option<DateTime<Utc>>,
    closed_at: Option<DateTime<Utc>>,
    /// Final: the core ends the pocket (a vote once decided; an RSVP or sign-up once the event,
    /// else the closing time, has passed, so paid ticks work until the day).
    done: bool,
    // RSVP
    answers: BTreeMap<String, Answer>,
    /// Host-only: player id → when the host ticked "paid".
    paid: BTreeMap<String, DateTime<Utc>>,
    // Sign-up
    slots: Vec<Slot>,
    /// Who moved up off a waiting list (player id → where and when): their page shows "You're
    /// in now" and the card drafts a note.
    moved: BTreeMap<String, Moved>,
    // Vote. Who voted and the ballots are kept apart: `voted` has people and times, `ballots`
    // has orders under a key that is not a player id, in key order, not time order.
    // secret-ballot-open-phase: the key is `sha256(token)[..12]` (hex), the token made and kept
    // by the voter's phone, so nothing stored here leads from a person to their ballot; the
    // phone shows and changes its own. A vote an older version opened still has a salt
    // (`sha256(salt:player_id)` keys) until it closes. At the close every ballot gets a random
    // key and any salt is cleared.
    ballot_salt: String,
    voted: BTreeMap<String, DateTime<Utc>>,
    ballots: BTreeMap<String, Vec<usize>>,
    /// How many times the host chose "vote again": a phone keeps its copy of its ballot per
    /// round, so it doesn't show an order from an earlier round.
    revotes: u32,
    /// Options still in after a tie's "vote again" (empty: all).
    only: Vec<usize>,
    tally: Option<Tally>,
    /// The host picked the winner of a tie.
    picked: bool,
    // Chaser: name key → when the host last copied a note for that person.
    copied: BTreeMap<String, DateTime<Utc>>,
    /// pa10c: the host's "Delete answers now" (or "Delete ballots now"): when, and the counts
    /// kept in place of everyone's answers. The vote's `tally` stays as it is (option counts).
    deleted: Option<Kept>,
    // rsvp-names-switch (RSVP and sign-up only). Each is left out of the stored state while
    // unset, so a pocket that never used the switch stores exactly what older builds stored.
    /// The host's "Show names" switch, over the spec's `show_names` (None: the spec decides).
    #[serde(skip_serializing_if = "Option::is_none")]
    names: Option<bool>,
    /// When the host last turned names on (cleared when they turn them off).
    #[serde(skip_serializing_if = "Option::is_none")]
    names_on_at: Option<DateTime<Utc>>,
    /// Player ids who had answered (or held or queued for a slot) while names were hidden, taken
    /// when the host turned names on. They stay counted but unnamed until they answer again or
    /// tap "Show my name" (Ada's privacy rule); everyone else is named as usual.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    unnamed: BTreeSet<String>,
}

/// What stays after "Delete answers now": counts and the summary line, never a name, a note,
/// a food need, a paid tick or a ballot (design rule 8).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Kept {
    at: Option<DateTime<Utc>>,
    summary: String,
    joined: usize,
    answered: usize,
    /// Listed members who never answered (or voted): the card's "N never answered".
    never: usize,
    /// RSVP: yes / maybe / no / plus_ones / coming.
    rsvp: Value,
    /// Sign-up: (filled, waiting) per slot.
    slots: Vec<(usize, usize)>,
    /// Vote: ballots counted (one per voter).
    ballots: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Answer {
    answer: String,
    plus_ones: u64,
    food: Vec<String>,
    food_other: Option<String>,
    at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Slot {
    taken: Vec<Taken>,
    /// Player ids, first in line first.
    waiting: Vec<String>,
    /// signup-waiting-note: the note someone in line typed (player id → note). It moves into
    /// their `Taken` when they move up and is never shown while they wait. A separate map, so a
    /// state from an older build (plain ids, no notes) reads unchanged and an older build reads
    /// this one.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    notes: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Taken {
    id: String,
    note: Option<String>,
    at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Moved {
    slot: usize,
    at: Option<DateTime<Utc>>,
    seen: bool,
}

fn load(state: &Value) -> St {
    serde_json::from_value(state.clone()).unwrap_or_default()
}

fn store(state: &mut Value, s: &St) {
    if let Ok(v) = serde_json::to_value(s) {
        *state = v;
    }
}

/// The name key the core keeps unique (lower case, NFKC).
fn key(name: &str) -> String {
    words::clean_name(name).map(|(_, k)| k).unwrap_or_else(|_| name.trim().to_lowercase())
}

fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    let _ = ring::rand::SystemRandom::new().fill(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// secret-ballot-open-phase: a phone's ballot token is 32 lowercase hex characters (16 random bytes).
fn ballot_token(v: &Value) -> Option<&str> {
    v.as_str().filter(|t| t.len() == 32 && t.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')))
}

/// Where a token's ballot is stored: `sha256(token)`, 12 bytes in hex (the length of every
/// other ballot key).
fn token_key(token: &str) -> String {
    ring::digest::digest(&ring::digest::SHA256, token.as_bytes()).as_ref()[..12].iter().map(|x| format!("{x:02x}")).collect()
}

fn not_now(m: impl Into<String>) -> KitError {
    KitError::NotNow(m.into())
}

fn bad(m: impl Into<String>) -> KitError {
    KitError::BadInput(m.into())
}

fn spec_str<'a>(spec: &'a Value, field: &str) -> Option<&'a str> {
    spec.get(field).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

fn face(spec: &Value) -> &str {
    spec_str(spec, "face").unwrap_or("")
}

fn flag(spec: &Value, field: &str) -> bool {
    spec.get(field).and_then(Value::as_bool).unwrap_or(true)
}

/// Whether guests see names now: the host's switch, else the spec's `show_names`.
fn names_on(spec: &Value, s: &St) -> bool {
    s.names.unwrap_or_else(|| flag(spec, "show_names"))
}

/// The fields the host chose beyond the face's own (plus_ones, food_needs, slot_note).
fn has_field(spec: &Value, field: &str) -> bool {
    spec.get("fields").and_then(Value::as_array).is_some_and(|a| a.iter().any(|f| f.as_str() == Some(field)))
}

fn tracks_paid(spec: &Value) -> bool {
    face(spec) == RSVP && spec_str(spec, "price").is_some()
}

fn slot_specs(spec: &Value) -> Vec<(String, usize)> {
    spec.get("slots")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(|s| (spec_str(s, "name").unwrap_or("").to_string(), s.get("cap").and_then(Value::as_u64).unwrap_or(1) as usize)).collect())
        .unwrap_or_default()
}

fn options(spec: &Value) -> Vec<String> {
    spec.pointer("/ballot/options").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(|s| s.trim().to_string()).collect()).unwrap_or_default()
}

fn ballot_kind(spec: &Value) -> &str {
    spec.pointer("/ballot/kind").and_then(Value::as_str).unwrap_or(ONE_PICK)
}

/// Members the host listed (as typed), deduplicated by name key.
fn members(spec: &Value) -> Vec<String> {
    let mut seen = BTreeSet::new();
    spec.get("members")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).filter_map(|n| words::clean_name(n).ok()).filter(|(_, k)| seen.insert(k.clone())).map(|(shown, _)| shown).collect())
        .unwrap_or_default()
}

/// vote-ties-and-members (m10): a vote with a members list takes ballots only from the people on
/// it (the same name match as "never answered"); without one, anyone with the link votes.
fn may_vote(spec: &Value, name: &str) -> bool {
    let listed = members(spec);
    let k = key(name);
    listed.is_empty() || listed.iter().any(|m| key(m) == k)
}

fn template<'a>(spec: &'a Value, kind: &str) -> Option<&'a str> {
    spec.get("templates").and_then(|t| t.get(kind)).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

fn default_template(face: &str, kind: &str) -> &'static str {
    match (face, kind) {
        (_, "maybe") => "Hi {name}! Still a maybe for {title}? Tap to change your answer: {link}",
        (_, "not_paid") => "Hi {name}, a quick one: your share for {title} ({price}) is still open. Pay {host} whenever suits you before the day. Thanks!",
        (_, "moved_up") => "Hi {name}, good news: a spot opened in {slot} for {title}, so you're in now. If you can't make it, let it go here: {link}",
        (VOTE, _) => "Hi {name}! There's a vote: {title}. It takes a few seconds: {link}",
        (SIGNUP, _) => "Hi {name}! There's a sign-up: {title}. Pick what you'd like to bring: {link}",
        _ => "Hi {name}! Could you answer for {title}? It takes a few seconds: {link}",
    }
}

impl St {
    /// When answers close now (a "vote again" moves it).
    fn closes(&self, spec: &Value) -> Option<DateTime<Utc>> {
        self.closes_at.or_else(|| spec.get("closes_at").and_then(spec_date))
    }

    /// pa10c: keeps the counts and the summary, then forgets every answer, name key, note,
    /// food need, paid tick, waiting list, moved-up note, nudge time and ballot. Again: nothing
    /// left to forget, and the first time stays.
    fn delete_answers(&mut self, ctx: &KitCtx) {
        if self.deleted.is_none() {
            self.deleted = Some(Kept {
                at: Some(ctx.now),
                summary: Gather::summary_line(ctx, self),
                joined: ctx.players.len(),
                answered: self.answered_count(ctx),
                never: self.not_answered(ctx).len(),
                rsvp: Gather::rsvp_counts(self),
                slots: self.slots.iter().map(|x| (x.taken.len(), x.waiting.len())).collect(),
                ballots: self.ballots.len(),
            });
        }
        self.answers.clear();
        self.paid.clear();
        for slot in self.slots.iter_mut() {
            slot.taken.clear();
            slot.waiting.clear();
            slot.notes.clear();
        }
        self.moved.clear();
        self.voted.clear();
        self.ballots.clear();
        self.ballot_salt.clear();
        self.copied.clear();
        self.unnamed.clear();
    }

    /// People who joined (kept after a delete: the players are gone then).
    fn joined(&self, ctx: &KitCtx) -> usize {
        self.deleted.as_ref().map_or(ctx.players.len(), |k| k.joined)
    }

    /// How many listed members never answered (or voted), kept after a delete (the names go).
    fn not_answered_count(&self, ctx: &KitCtx) -> usize {
        self.deleted.as_ref().map_or_else(|| self.not_answered(ctx).len(), |k| k.never)
    }

    /// A slot's (filled, waiting), kept after a delete.
    fn slot_counts(&self, i: usize) -> (usize, usize) {
        match &self.deleted {
            Some(k) => k.slots.get(i).copied().unwrap_or_default(),
            None => self.slots.get(i).map_or((0, 0), |x| (x.taken.len(), x.waiting.len())),
        }
    }

    /// How many voted (= ballots counted), kept after a delete.
    fn ballots_counted(&self) -> usize {
        self.deleted.as_ref().map_or(self.ballots.len(), |k| k.ballots)
    }

    /// Open and not past the closing time (the tick may not have run yet).
    fn taking_answers(&self, spec: &Value, now: DateTime<Utc>) -> bool {
        self.phase == OPEN && self.closes(spec).is_none_or(|c| now < c)
    }

    /// A vote an older version opened: ballots under `sha256(salt:player_id)` until it closes.
    fn salted(&self) -> bool {
        !self.ballot_salt.is_empty()
    }

    fn ballot_key(&self, player_id: &str) -> String {
        let d = ring::digest::digest(&ring::digest::SHA256, format!("{}:{player_id}", self.ballot_salt).as_bytes());
        d.as_ref()[..12].iter().map(|x| format!("{x:02x}")).collect()
    }

    /// The options a ballot may name now.
    fn in_play(&self, spec: &Value) -> Vec<usize> {
        if self.only.is_empty() {
            (0..options(spec).len()).collect()
        } else {
            self.only.clone()
        }
    }

    fn count(&self, spec: &Value) -> Tally {
        let ballots: Vec<Vec<usize>> = self.ballots.values().cloned().collect();
        let opts = self.in_play(spec);
        if ballot_kind(spec) == RANKED {
            count_ranked(&ballots, &opts)
        } else {
            count_one_pick(&ballots, &opts)
        }
    }

    /// secret-ballot-unlinkable: the ballots lose any link to a person. Each gets a new random
    /// key (the map stays in key order, so neither the salted keys nor the voting order survive)
    /// and the salt is cleared, so `sha256(salt:player_id)` can't be recomputed from what is
    /// stored. The count is unchanged: it reads only the orders. False when there is no salt
    /// (already unlinked, or deleted).
    fn unlink_ballots(&mut self) -> bool {
        if self.ballot_salt.is_empty() {
            return false;
        }
        self.rekey();
        self.ballot_salt.clear();
        true
    }

    /// Every ballot gets a new random key; the orders stay.
    fn rekey(&mut self) {
        let orders: Vec<Vec<usize>> = std::mem::take(&mut self.ballots).into_values().collect();
        for (i, order) in orders.into_iter().enumerate() {
            // 12 random bytes don't collide; if the system's randomness failed (all zeros),
            // a numbered key keeps every ballot without a link to anyone
            let mut k = random_hex(12);
            if self.ballots.contains_key(&k) {
                k = format!("{k}{i:04}");
            }
            self.ballots.insert(k, order);
        }
    }

    /// A vote closed before secret-ballot-unlinkable still has its salt beside the ballots:
    /// unlink it now (also any other face's unused salt). True when the state changed.
    fn scrub(&mut self) -> bool {
        self.phase != OPEN && self.unlink_ballots()
    }

    fn slot_of(&self, id: &str) -> Option<usize> {
        self.slots.iter().position(|s| s.taken.iter().any(|t| t.id == id))
    }

    fn waiting_of(&self, id: &str) -> Option<(usize, usize)> {
        self.slots.iter().enumerate().find_map(|(i, s)| s.waiting.iter().position(|w| w == id).map(|p| (i, p)))
    }

    /// Takes `id` out of their slot or waiting list; a freed place goes to the first waiting
    /// person at once (they "moved up").
    fn leave(&mut self, ctx: &mut KitCtx, id: &str, caps: &[(String, usize)]) -> bool {
        self.moved.remove(id);
        if let Some((i, p)) = self.waiting_of(id) {
            self.slots[i].waiting.remove(p);
            self.slots[i].notes.remove(id);
            return true;
        }
        let Some(i) = self.slot_of(id) else { return false };
        self.slots[i].taken.retain(|t| t.id != id);
        let cap = caps.get(i).map_or(0, |c| c.1);
        while self.slots[i].taken.len() < cap && !self.slots[i].waiting.is_empty() {
            let next = self.slots[i].waiting.remove(0);
            // The note they typed while waiting comes with them
            let note = self.slots[i].notes.remove(&next);
            self.slots[i].taken.push(Taken { id: next.clone(), note, at: Some(ctx.now) });
            self.moved.insert(next, Moved { slot: i, at: Some(ctx.now), seen: false });
            // A count, never who
            ctx.event(None, "moved_up", json!({ "slot": i }));
        }
        true
    }

    /// Answers close: a vote is counted (a final tie waits for the host).
    fn close(&mut self, ctx: &mut KitCtx) {
        self.closed_at = Some(ctx.now);
        if face(ctx.spec) == VOTE {
            let tally = self.count(ctx.spec);
            let tie = matches!(tally.outcome, Outcome::Tie { .. });
            self.phase = if tie { TIE } else { CLOSED }.into();
            self.done = !tie;
            ctx.event(None, if tie { "tie" } else { "closed" }, json!({ "ballots_counted": self.ballots.len() }));
            self.tally = Some(tally);
            // A tie too: "vote again" starts over with no ballots, and "pick" reads the tally.
            // secret-ballot-open-phase: token keys get random ones as well, so a phone's token
            // no longer finds its ballot. Whenever there were ballots the old row versions go
            // (`forgot`): each saved version while open had `voted` and `ballots` change
            // together, so the database history pairs a person with a key until then.
            let cast = !self.ballots.is_empty() || !self.voted.is_empty();
            if !self.salted() {
                self.rekey();
            }
            let unlinked = self.unlink_ballots();
            ctx.forgot |= unlinked || cast;
        } else {
            self.phase = CLOSED.into();
            ctx.event(None, "closed", json!({ "answers": self.answered_count(ctx) }));
            self.done = Self::over(ctx.spec, ctx.now);
        }
    }

    /// The event (else the closing time) has passed: an RSVP or sign-up is final then.
    fn over(spec: &Value, now: DateTime<Utc>) -> bool {
        spec.get("event_at").and_then(spec_date).or_else(|| spec.get("closes_at").and_then(spec_date)).is_none_or(|t| now >= t)
    }

    fn answered_count(&self, ctx: &KitCtx) -> usize {
        if let Some(k) = &self.deleted {
            return k.answered;
        }
        match face(ctx.spec) {
            RSVP => self.answers.len(),
            SIGNUP => self.slots.iter().map(|s| s.taken.len() + s.waiting.len()).sum(),
            _ => self.voted.len(),
        }
    }

    /// Has this player answered (RSVP), taken or queued for a slot (sign-up), or voted?
    fn has_answered(&self, spec: &Value, id: &str) -> bool {
        match face(spec) {
            RSVP => self.answers.contains_key(id),
            SIGNUP => self.slot_of(id).is_some() || self.waiting_of(id).is_some(),
            _ => self.voted.contains_key(id),
        }
    }

    /// Everyone with an answer (RSVP) or a held or queued slot (sign-up) now.
    fn answered_ids(&self, spec: &Value) -> BTreeSet<String> {
        match face(spec) {
            RSVP => self.answers.keys().cloned().collect(),
            SIGNUP => self.slots.iter().flat_map(|x| x.taken.iter().map(|t| t.id.clone()).chain(x.waiting.iter().cloned())).collect(),
            _ => BTreeSet::new(),
        }
    }

    /// Guests may see this player's name: names are on and they aren't waiting to opt in.
    fn named(&self, spec: &Value, id: &str) -> bool {
        names_on(spec, self) && !self.unnamed.contains(id)
    }

    /// An answer or slot change from this guest (Lin's review S1). Once the host has turned names
    /// on, it names them only when the page they answered from showed names on (`"names": true` in
    /// the body). A page painted while names were hidden, or an older guest page that doesn't send
    /// the key, keeps them unnamed with the notice, so nobody is listed under a page that promised
    /// they wouldn't be. Before any switch nothing changes.
    fn answered_from(&mut self, id: &str, body: &Value) {
        if self.names_on_at.is_some() && body.get("names").and_then(Value::as_bool) != Some(true) {
            self.unnamed.insert(id.to_string());
        } else {
            self.unnamed.remove(id);
        }
    }

    /// Answered while names were hidden and not shown yet (the host's `names_hidden`).
    fn names_hidden(&self, spec: &Value) -> usize {
        if !names_on(spec, self) {
            return 0;
        }
        self.unnamed.iter().filter(|id| self.has_answered(spec, id)).count()
    }

    /// Listed members who haven't answered (or voted) yet, as the host typed them.
    fn not_answered(&self, ctx: &KitCtx) -> Vec<String> {
        if self.deleted.is_some() {
            return vec![];
        }
        members(ctx.spec)
            .into_iter()
            .filter(|m| {
                let k = key(m);
                !ctx.players.iter().any(|p| key(&p.name) == k && self.has_answered(ctx.spec, &p.id))
            })
            .collect()
    }

    /// The Chaser: one draft per person who said Maybe, said Yes and isn't ticked paid, just
    /// moved up, or (with a member list) hasn't answered. Rate-limited per person.
    fn drafts(&self, ctx: &KitCtx) -> Vec<Value> {
        let spec = ctx.spec;
        let f = face(spec);
        let open = self.phase == OPEN;
        let mut out: Vec<Nudge> = Vec::new();
        let mut seen = BTreeSet::new();
        for p in ctx.players {
            let kind = match f {
                RSVP => match self.answers.get(&p.id).map(|a| a.answer.as_str()) {
                    Some("maybe") if open => Some("maybe"),
                    Some("yes") if tracks_paid(spec) && !self.done && !self.paid.contains_key(&p.id) => Some("not_paid"),
                    _ => None,
                },
                SIGNUP => self.moved.get(&p.id).filter(|m| open && m.at.is_some_and(|at| self.copied.get(&key(&p.name)).is_none_or(|c| *c < at))).map(|_| "moved_up"),
                _ => None,
            };
            if let Some(kind) = kind {
                let k = key(&p.name);
                seen.insert(k.clone());
                out.push(Nudge { to: p.name.clone(), key: k, player: Some(p), kind, slot: self.moved.get(&p.id).map(|m| m.slot) });
            }
        }
        if open {
            for m in self.not_answered(ctx) {
                let k = key(&m);
                if seen.insert(k.clone()) {
                    let p = ctx.players.iter().find(|p| key(&p.name) == k);
                    out.push(Nudge { to: m, key: k, player: p, kind: "not_answered", slot: None });
                }
            }
        }
        out.into_iter()
            .map(|Nudge { to: name, key: k, player: p, kind, slot }| {
                let copied_at = self.copied.get(&k).copied();
                let next = copied_at.map(|c| c + Duration::hours(NUDGE_HOURS)).filter(|n| *n > ctx.now);
                json!({
                    "to": name,
                    "player_id": p.map(|p| p.id.clone()),
                    "kind": kind,
                    "text": fill(spec, kind, &name, slot),
                    "copied_at": copied_at,
                    "next_copy_at": next,
                    "can_copy": next.is_none(),
                })
            })
            .collect()
    }
}

/// One person the Chaser drafts a note for, before the text is filled in.
struct Nudge<'a> {
    to: String,
    key: String,
    player: Option<&'a Player>,
    kind: &'static str,
    slot: Option<usize>,
}

/// A draft from the spec's template (else a plain default): `{name}`, `{title}`, `{when}`,
/// `{place}`, `{host}`, `{slot}`, `{price}` are filled here; `{link}` stays for the card, which
/// knows the join link it shows. With no price, a bracketed " ({price})" goes with its brackets.
fn fill(spec: &Value, kind: &str, name: &str, slot: Option<usize>) -> String {
    let t = template(spec, kind).unwrap_or_else(|| default_template(face(spec), kind));
    let slot_name = slot.and_then(|i| slot_specs(spec).get(i).map(|s| s.0.clone())).unwrap_or_default();
    let t = match spec_str(spec, "price") {
        Some(price) => t.replace("{price}", price),
        None => t.replace(" ({price})", "").replace("({price})", "").replace("{price}", ""),
    };
    t.replace("{name}", name)
        .replace("{title}", spec_str(spec, "title").unwrap_or(""))
        .replace("{when}", spec_str(spec, "when").unwrap_or(""))
        .replace("{place}", spec_str(spec, "place").unwrap_or(""))
        .replace("{host}", spec_str(spec, "host_name").unwrap_or("the host"))
        .replace("{slot}", &slot_name)
}

/// signup-waiting-note m4: a time for the host to read, "Sun 1:37 AM", in the host's own zone:
/// the UTC offset the host's bot wrote on `event_at` (else `closes_at`), else the box's zone.
/// Never RFC 3339, never "UTC". Within the week a nudge waits, the weekday is enough.
fn host_time(spec: &Value, t: DateTime<Utc>) -> String {
    const SHOWN: &str = "%a %-I:%M %p";
    let offset = DATE_FIELDS.iter().find_map(|f| spec_str(spec, f).and_then(|v| DateTime::parse_from_rfc3339(v).ok()).map(|d| *d.offset()));
    match offset {
        Some(o) => t.with_timezone(&o).format(SHOWN).to_string(),
        None => t.with_timezone(&chrono::Local).format(SHOWN).to_string(),
    }
}

fn tally_json(spec: &Value, s: &St) -> Value {
    let Some(t) = &s.tally else { return Value::Null };
    let names = options(spec);
    let name = |o: usize| names.get(o).cloned().unwrap_or_default();
    let (kind, winner, tied) = match &t.outcome {
        Outcome::Winner { option } => ("winner", Some(*option), vec![]),
        Outcome::Tie { options } => (if s.picked { "picked" } else { "tie" }, None, options.clone()),
        Outcome::NoVotes => ("no_votes", None, vec![]),
    };
    let rounds: Vec<Value> = t
        .rounds
        .iter()
        .enumerate()
        .map(|(i, r)| {
            json!({
                "round": i + 1,
                "counts": r.counts.iter().map(|(o, c)| json!({ "option": o, "name": name(*o), "votes": c })).collect::<Vec<_>>(),
                "exhausted": r.exhausted,
                "dropped": r.dropped.iter().map(|o| json!({ "option": o, "name": name(*o) })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let last = t.rounds.last();
    let votes_of = |o: usize| last.and_then(|r| r.counts.iter().find(|(x, _)| *x == o)).map_or(0, |(_, c)| *c);
    json!({
        "outcome": if s.picked { "picked" } else { kind },
        "winner": winner.map(|o| json!({ "option": o, "name": name(o), "votes": votes_of(o) })),
        "tied": tied.iter().map(|o| json!({ "option": o, "name": name(*o), "votes": votes_of(*o) })).collect::<Vec<_>>(),
        "ballots_counted": s.ballots_counted(),
        "final_round_active": last.map(|r| r.counts.iter().map(|(_, c)| c).sum::<u32>()),
        "rounds": rounds,
    })
}

pub struct Gather;

impl Gather {
    fn person(p: &Player) -> Value {
        json!({ "id": p.id, "name": p.name, "avatar": p.avatar })
    }

    /// Facts anyone with the link may see (lobby, info, the top of every view): never a guest's
    /// name, answer, ballot or tick.
    fn facts(ctx: &KitCtx, s: &St) -> Value {
        let spec = ctx.spec;
        let f = face(spec);
        let mut fields: Vec<&str> = vec!["name"];
        fields.push(match f {
            RSVP => "answer",
            SIGNUP => "slot",
            _ => "ballot",
        });
        for extra in ["plus_ones", "food_needs", "slot_note"] {
            if has_field(spec, extra) {
                fields.push(extra);
            }
        }
        let mut v = json!({
            "face": f,
            "phase": s.phase,
            "when": spec_str(spec, "when"),
            "place": spec_str(spec, "place"),
            "host_name": spec_str(spec, "host_name"),
            "price": spec_str(spec, "price"),
            "closes_at": s.closes(spec),
            "event_at": spec.get("event_at").and_then(spec_date),
            "fields": fields,
            "show_names": names_on(spec, s),
            "joined": s.joined(ctx),
            "members": members(spec).len(),
        });
        match f {
            RSVP => {
                v["food_choices"] = json!(if has_field(spec, "food_needs") { FOOD } else { &[] });
                v["max_plus_ones"] = json!(if has_field(spec, "plus_ones") { MAX_PLUS_ONES } else { 0 });
                v["note_max"] = json!(NOTE_MAX);
            }
            SIGNUP => {
                v["waiting_list"] = json!(flag(spec, "waiting_list"));
                v["note_max"] = json!(NOTE_MAX);
                v["slots"] = json!(slot_specs(spec)
                    .iter()
                    .enumerate()
                    .map(|(i, (name, cap))| {
                        let (filled, waiting) = s.slot_counts(i);
                        json!({ "slot": i, "name": name, "cap": cap, "filled": filled, "full": filled >= *cap, "waiting": waiting })
                    })
                    .collect::<Vec<_>>());
            }
            _ => {
                v["show_live_count"] = json!(flag(spec, "show_live_count"));
                v["ballot"] = json!({
                    "kind": ballot_kind(spec),
                    "options": options(spec).iter().enumerate().map(|(i, n)| json!({ "option": i, "name": n })).collect::<Vec<_>>(),
                    "in_play": s.in_play(spec),
                    "revotes": s.revotes,
                });
                v["voted"] = json!(s.ballots_counted());
            }
        }
        v
    }

    fn rsvp_counts(s: &St) -> Value {
        if let Some(k) = &s.deleted {
            return k.rsvp.clone();
        }
        let n = |a: &str| s.answers.values().filter(|x| x.answer == a).count();
        let plus: u64 = s.answers.values().filter(|x| x.answer == "yes").map(|x| x.plus_ones).sum();
        json!({ "yes": n("yes"), "maybe": n("maybe"), "no": n("no"), "plus_ones": plus, "coming": n("yes") as u64 + plus })
    }

    fn guest_view(ctx: &KitCtx, s: &St, me: &str) -> Value {
        let spec = ctx.spec;
        let mut v = Self::facts(ctx, s);
        let names = names_on(spec, s);
        match face(spec) {
            RSVP => {
                let c = Self::rsvp_counts(s);
                // Counts only: plus-ones per person are the host's
                v["counts"] = json!({ "yes": c["yes"], "maybe": c["maybe"], "no": c["no"], "coming": c["coming"] });
                v["people"] = if names {
                    json!(ctx
                        .players
                        .iter()
                        .filter(|p| s.named(spec, &p.id))
                        .filter_map(|p| s.answers.get(&p.id).map(|a| {
                            let mut row = Self::person(p);
                            row["answer"] = json!(a.answer);
                            row
                        }))
                        .collect::<Vec<_>>())
                } else {
                    Value::Null
                };
                let mine = s.answers.get(me);
                v["me"] = json!({
                    "answer": mine.map(|a| a.answer.clone()),
                    "plus_ones": mine.map(|a| a.plus_ones),
                    "food": mine.map(|a| a.food.clone()),
                    "food_other": mine.and_then(|a| a.food_other.clone()),
                    "answered_at": mine.and_then(|a| a.at),
                    // Only their own, and only once the host ticked it
                    "paid": s.paid.get(me).map(|at| json!({ "at": at })),
                });
            }
            SIGNUP => {
                let caps = slot_specs(spec);
                v["slots"] = json!(caps
                    .iter()
                    .enumerate()
                    .map(|(i, (name, cap))| {
                        let slot = s.slots.get(i).cloned().unwrap_or_default();
                        let people: Vec<Value> = slot
                            .taken
                            .iter()
                            .filter(|t| s.named(spec, &t.id))
                            .filter_map(|t| {
                                let p = ctx.player(&t.id)?;
                                let mut row = Self::person(p);
                                row["note"] = json!(t.note);
                                Some(row)
                            })
                            .collect();
                        let waiting: Vec<Value> = slot.waiting.iter().filter(|w| s.named(spec, w)).filter_map(|w| ctx.player(w).map(Self::person)).collect();
                        let (filled, queued) = s.slot_counts(i);
                        json!({
                            "slot": i, "name": name, "cap": cap, "filled": filled, "full": filled >= *cap,
                            "people": if names { json!(people) } else { Value::Null },
                            "waiting": queued,
                            "waiting_people": if names { json!(waiting) } else { Value::Null },
                        })
                    })
                    .collect::<Vec<_>>());
                let slot = s.slot_of(me);
                v["me"] = json!({
                    "slot": slot,
                    "note": slot.and_then(|i| s.slots[i].taken.iter().find(|t| t.id == me).and_then(|t| t.note.clone())),
                    "waiting": s.waiting_of(me).map(|(i, p)| json!({ "slot": i, "position": p + 1 })),
                    "moved_up": s.moved.get(me).map(|m| json!({ "slot": m.slot, "at": m.at, "new": !m.seen })),
                });
            }
            _ => {
                // An older version's open vote: their own order (to change it). A token vote's
                // order is only on the phone that cast it; after the close there's no link left
                let mine = (s.phase == OPEN && s.salted() && s.voted.contains_key(me)).then(|| s.ballots.get(&s.ballot_key(me)).cloned()).flatten();
                // m10: the page can say it before they rank; the vote action refuses it either way
                let can_vote = may_vote(spec, ctx.player(me).map_or("", |p| p.name.as_str()));
                v["me"] = json!({ "voted": s.voted.contains_key(me), "ballot": mine, "can_vote": can_vote });
                // secret-ballot-unlinkable: no count while open, whatever `show_live_count` says
                // (the 2nd voter would learn the 1st's pick); the totals are `result` at the close
                v["live"] = Value::Null;
                v["result"] = tally_json(spec, s);
            }
        }
        if face(spec) != VOTE {
            // Answered while names were hidden: the host has since turned them on, and this
            // guest's name stays off everyone's list until they answer again or show it.
            v["names_notice"] = json!(names && s.unnamed.contains(me) && s.has_answered(spec, me));
        }
        v
    }

    /// The host's view: everything a guest sees with names, plus the host-only data (paid
    /// ticks, food needs, plus-ones) and the Chaser's drafts. Never a person's ballot.
    fn host_view(ctx: &KitCtx, s: &St) -> Value {
        let spec = ctx.spec;
        let mut v = Self::facts(ctx, s);
        // The pocket's own title and deletion date (the core's `pocket.title` and
        // `pocket.expires_at`, from the same `title()` and retention rule), so the chat card's
        // `gather` is this view as it is. Host only: the guest page reads them from `pocket`.
        v["title"] = json!(Gather.title(spec));
        v["expires_at"] = json!(Gather.rules(spec).retention.expires_at(spec, None));
        match face(spec) {
            RSVP => {
                v["counts"] = Self::rsvp_counts(s);
                let mut food: BTreeMap<String, u64> = FOOD.iter().map(|f| (f.to_string(), 0)).collect();
                let mut other = Vec::new();
                for a in s.answers.values().filter(|a| a.answer == "yes") {
                    for f in &a.food {
                        *food.entry(f.clone()).or_default() += 1;
                    }
                    other.extend(a.food_other.clone());
                }
                v["food"] = json!({ "counts": food, "other": other });
                v["people"] = json!(ctx
                    .players
                    .iter()
                    .map(|p| {
                        let a = s.answers.get(&p.id);
                        let mut row = Self::person(p);
                        row["answer"] = json!(a.map(|a| a.answer.clone()));
                        row["plus_ones"] = json!(a.map(|a| a.plus_ones));
                        row["food"] = json!(a.map(|a| a.food.clone()));
                        row["food_other"] = json!(a.and_then(|a| a.food_other.clone()));
                        row["answered_at"] = json!(a.and_then(|a| a.at));
                        row["paid_at"] = json!(s.paid.get(&p.id));
                        row
                    })
                    .collect::<Vec<_>>());
                let yes: Vec<&String> = s.answers.iter().filter(|(_, a)| a.answer == "yes").map(|(id, _)| id).collect();
                v["paid"] = if tracks_paid(spec) {
                    json!({
                        "ticked": yes.iter().filter(|id| s.paid.contains_key(id.as_str())).count(),
                        "of": yes.len(),
                        "not_yet": ctx.players.iter().filter(|p| yes.contains(&&p.id) && !s.paid.contains_key(&p.id)).map(|p| p.name.clone()).collect::<Vec<_>>(),
                    })
                } else {
                    Value::Null
                };
            }
            SIGNUP => {
                let caps = slot_specs(spec);
                v["slots"] = json!(caps
                    .iter()
                    .enumerate()
                    .map(|(i, (name, cap))| {
                        let slot = s.slots.get(i).cloned().unwrap_or_default();
                        let people: Vec<Value> = slot
                            .taken
                            .iter()
                            .filter_map(|t| {
                                let p = ctx.player(&t.id)?;
                                let mut row = Self::person(p);
                                row["note"] = json!(t.note);
                                row["at"] = json!(t.at);
                                Some(row)
                            })
                            .collect();
                        let waiting: Vec<Value> = slot.waiting.iter().filter_map(|w| ctx.player(w).map(Self::person)).collect();
                        let (filled, queued) = s.slot_counts(i);
                        json!({ "slot": i, "name": name, "cap": cap, "filled": filled, "full": filled >= *cap, "people": people, "waiting": queued, "waiting_people": waiting })
                    })
                    .collect::<Vec<_>>());
                v["moved_up"] = json!(ctx
                    .players
                    .iter()
                    .filter_map(|p| s.moved.get(&p.id).map(|m| json!({ "id": p.id, "name": p.name, "slot": m.slot, "at": m.at, "seen": m.seen })))
                    .collect::<Vec<_>>());
            }
            _ => {
                // Who voted and when; no ballot, no order
                v["voters"] = json!(ctx
                    .players
                    .iter()
                    .filter_map(|p| s.voted.get(&p.id).map(|at| {
                        let mut row = Self::person(p);
                        row["at"] = json!(at);
                        row
                    }))
                    .collect::<Vec<_>>());
                // No count while open: two reads around one vote would pair the voter with it
                v["live"] = Value::Null;
                v["result"] = tally_json(spec, s);
            }
        }
        v["not_answered"] = json!(s.not_answered(ctx));
        // pa10c: the count stays after "Delete answers now", when the list above is empty
        v["not_answered_count"] = json!(s.not_answered_count(ctx));
        v["drafts"] = json!(s.drafts(ctx));
        v["needs_you"] = json!(s.phase == TIE);
        v["summary"] = json!(Self::summary_line(ctx, s));
        v["answers_deleted_at"] = json!(s.deleted.as_ref().and_then(|k| k.at));
        if face(spec) != VOTE {
            v["names_on_at"] = json!(s.names_on_at);
            v["names_hidden"] = json!(s.names_hidden(spec));
        }
        v
    }

    /// One line for the card foot and Done: counts and the winner, never a name of a guest.
    fn summary_line(ctx: &KitCtx, s: &St) -> String {
        if let Some(k) = &s.deleted {
            return k.summary.clone();
        }
        let spec = ctx.spec;
        match face(spec) {
            RSVP => {
                let c = Self::rsvp_counts(s);
                format!("{} coming · {} maybe · {} no", c["coming"], c["maybe"], c["no"])
            }
            SIGNUP => {
                let caps = slot_specs(spec);
                let filled: usize = s.slots.iter().map(|x| x.taken.len()).sum();
                let total: usize = caps.iter().map(|c| c.1).sum();
                let waiting: usize = s.slots.iter().map(|x| x.waiting.len()).sum();
                if waiting > 0 {
                    format!("{filled} of {total} spots taken · {waiting} waiting")
                } else {
                    format!("{filled} of {total} spots taken")
                }
            }
            _ => {
                let t = tally_json(spec, s);
                match (s.phase.as_str(), t["outcome"].as_str()) {
                    (OPEN, _) => format!("{} voted", s.voted.len()),
                    (TIE, _) => {
                        let tied: Vec<String> = t["tied"].as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str().map(str::to_string)).collect()).unwrap_or_default();
                        format!("Tie: {}", tied.join(" and "))
                    }
                    (_, Some("no_votes")) => "Nobody voted".to_string(),
                    (_, Some("picked")) => format!("{} (picked after a tie)", t["winner"]["name"].as_str().unwrap_or("")),
                    _ => {
                        let w = t["winner"]["name"].as_str().unwrap_or("");
                        let rounds = s.tally.as_ref().map_or(0, |x| x.rounds.len());
                        let last = s.tally.as_ref().and_then(|x| x.rounds.last());
                        match last.map(|r| r.counts.as_slice()) {
                            Some([(_, a), (_, b), ..]) if rounds > 1 => format!("{w} wins, {a} to {b} in the last round"),
                            // After "Delete ballots now" (or the sweep) the ballots are gone but the
                            // count stays: the round's own total, never "of 0"
                            Some(c @ [(_, a), ..]) => {
                                let of = if s.ballots.is_empty() { c.iter().map(|(_, n)| *n as usize).sum() } else { s.ballots.len() };
                                format!("{w} wins with {a} of {of}")
                            }
                            _ => format!("{w} wins"),
                        }
                    }
                }
            }
        }
    }
}

fn check_text(spec: &Value, f: &str, max: usize) -> Result<(), String> {
    match spec.get(f) {
        None | Some(Value::Null) => Ok(()),
        Some(Value::String(t)) if t.chars().count() <= max => Ok(()),
        Some(Value::String(_)) => Err(format!("{f} is at most {max} characters.")),
        Some(_) => Err(format!("{f} must be text.")),
    }
}

fn check_bool(spec: &Value, f: &str) -> Result<(), String> {
    match spec.get(f) {
        None | Some(Value::Null) | Some(Value::Bool(_)) => Ok(()),
        Some(_) => Err(format!("{f} must be true or false.")),
    }
}

/// The one weekday a `when` line names (Fri, Friday, fri.), or `None` when it names none or more
/// than one ("Fri night to Sat"). Whole words only: "Saturnalia" names none.
pub(crate) fn weekday_in(line: &str) -> Option<Weekday> {
    const DAYS: [(Weekday, &str, &[&str]); 7] = [
        (Weekday::Mon, "monday", &["mon"]),
        (Weekday::Tue, "tuesday", &["tue", "tues"]),
        (Weekday::Wed, "wednesday", &["wed"]),
        (Weekday::Thu, "thursday", &["thu", "thur", "thurs"]),
        (Weekday::Fri, "friday", &["fri"]),
        (Weekday::Sat, "saturday", &["sat"]),
        (Weekday::Sun, "sunday", &["sun"]),
    ];
    let mut found: Option<Weekday> = None;
    for w in line.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()) {
        let w = w.to_lowercase();
        if let Some((d, _, _)) = DAYS.iter().find(|(_, full, short)| w == *full || short.contains(&w.as_str())) {
            match found {
                Some(f) if f != *d => return None,
                _ => found = Some(*d),
            }
        }
    }
    found
}

/// `event_at`'s own calendar day (in its own offset; a YYYY-MM-DD is that date), or `None` when
/// it isn't a date.
fn event_day(v: &Value) -> Option<NaiveDate> {
    let s = v.as_str()?.trim();
    DateTime::parse_from_rfc3339(s).map(|t| t.date_naive()).ok().or_else(|| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
}

pub(crate) fn day_name(d: Weekday) -> &'static str {
    match d {
        Weekday::Mon => "Monday",
        Weekday::Tue => "Tuesday",
        Weekday::Wed => "Wednesday",
        Weekday::Thu => "Thursday",
        Weekday::Fri => "Friday",
        Weekday::Sat => "Saturday",
        Weekday::Sun => "Sunday",
    }
}

/// A `when` line naming one weekday that isn't `event_at`'s own day ("Fri, Dec 12" for a Saturday).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WrongWeekday {
    /// The weekday the line names.
    pub said: Weekday,
    /// `event_at`'s day.
    pub day: NaiveDate,
    /// The nearest day with the weekday the line names (within 3 days either way), so both dates
    /// can be offered without anyone counting days.
    pub other: NaiveDate,
}

impl WrongWeekday {
    /// The kit's refusal: "when says Friday, but event_at is Saturday, Dec 12, 2026. Do you mean
    /// Saturday, Dec 12, or Friday, Dec 11?"
    pub(crate) fn sentence(&self) -> String {
        let actual = day_name(self.day.weekday());
        format!(
            "when says {said}, but event_at is {actual}, {date}. Do you mean {actual}, {short}, or {other}?",
            said = day_name(self.said),
            date = self.day.format("%b %-d, %Y"),
            short = self.day.format("%b %-d"),
            other = self.other.format("%A, %b %-d"),
        )
    }
}

/// The one rule for `when` against `event_at` (the kit's validate and the gather_create tool both
/// use it): `Some` when the line names exactly one weekday and it isn't event_at's day. No
/// weekday, two weekdays, or no event_at: not checked.
pub(crate) fn wrong_weekday(spec: &Value) -> Option<WrongWeekday> {
    let said = weekday_in(spec.get("when")?.as_str()?)?;
    let day = event_day(spec.get("event_at")?)?;
    if said == day.weekday() {
        return None;
    }
    let d = (said.num_days_from_monday() as i64 - day.weekday().num_days_from_monday() as i64).rem_euclid(7);
    let other = day + Duration::days(if d > 3 { d - 7 } else { d });
    Some(WrongWeekday { said, day, other })
}

fn validate(spec: &Value, now: DateTime<Utc>) -> Result<(), String> {
    let obj: &Map<String, Value> = spec.as_object().ok_or("The spec must be a JSON object.")?;
    if let Some(k) = obj.keys().find(|k| !SPEC_KEYS.contains(&k.as_str())) {
        return Err(format!("{k} isn't something this pocket app knows. It takes: {}.", SPEC_KEYS.join(", ")));
    }
    let f = face(spec);
    if ![RSVP, SIGNUP, VOTE].contains(&f) {
        return Err("face must be rsvp, signup or vote.".into());
    }
    match spec_str(spec, "title") {
        None => return Err("The spec needs a title.".into()),
        Some(t) if t.chars().count() > 80 => return Err("title is at most 80 characters.".into()),
        _ => {}
    }
    check_text(spec, "when", 60)?;
    if spec_str(spec, "when").is_some_and(|w| chrono::DateTime::parse_from_rfc3339(w).is_ok()) {
        return Err("when is the line people read, like \"Sat, Dec 12, 7:30 PM\". Put the event's time in event_at.".into());
    }
    check_text(spec, "place", 60)?;
    check_text(spec, "host_name", 40)?;
    check_text(spec, "price", 24)?;
    if spec_str(spec, "price").is_some() && f != RSVP {
        return Err("price is for an RSVP (the host ticks who paid).".into());
    }
    let date = |name: &str| -> Result<Option<DateTime<Utc>>, String> {
        match spec.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => spec_date(v).map(Some).ok_or_else(|| format!("{name} must be a date (YYYY-MM-DD) or an RFC 3339 time.")),
        }
    };
    let closes = date("closes_at")?.ok_or("The spec needs closes_at, when answers close.")?;
    if closes <= now {
        return Err("closes_at is already past. Pick a time when answers should close.".into());
    }
    if let Some(e) = date("event_at")? {
        if e < closes {
            return Err("event_at is before closes_at. Answers close on or before the event.".into());
        }
        if let Some(w) = wrong_weekday(spec) {
            return Err(w.sentence());
        }
    }
    for b in ["show_names", "show_live_count", "waiting_list"] {
        check_bool(spec, b)?;
    }
    if let Some(fields) = spec.get("fields").filter(|v| !v.is_null()) {
        let list = fields.as_array().ok_or("fields must be a list.")?;
        let core = match f {
            RSVP => "answer",
            SIGNUP => "slot",
            _ => "ballot",
        };
        let extras: &[&str] = match f {
            RSVP => &["plus_ones", "food_needs"],
            SIGNUP => &["slot_note"],
            _ => &[],
        };
        for x in list {
            let x = x.as_str().ok_or("fields must be a list of field names.")?;
            if x != "name" && x != core && !extras.contains(&x) {
                return Err(match extras.is_empty() {
                    true => format!("A {f} has no field {x:?}: its guests give a name and a ballot."),
                    false => format!("A {f} has no field {x:?}. It can add: {}.", extras.join(", ")),
                });
            }
        }
    }
    match (f, spec.get("slots").filter(|v| !v.is_null())) {
        (SIGNUP, None) => return Err("A sign-up needs slots, like [{\"name\": \"Desserts\", \"cap\": 2}].".into()),
        (SIGNUP, Some(slots)) => {
            let slots = slots.as_array().ok_or("slots must be a list.")?;
            if slots.is_empty() || slots.len() > MAX_SLOTS {
                return Err(format!("A sign-up has 1 to {MAX_SLOTS} slots."));
            }
            let mut names = BTreeSet::new();
            for s in slots {
                let name = spec_str(s, "name").ok_or("Each slot needs a name.")?;
                if name.chars().count() > 40 {
                    return Err("A slot's name is at most 40 characters.".into());
                }
                if !names.insert(name.to_lowercase()) {
                    return Err(format!("Two slots are called {name:?}."));
                }
                match s.get("cap").and_then(Value::as_u64) {
                    Some(c) if (1..=DEFAULT_MAX_PLAYERS as u64).contains(&c) => {}
                    _ => return Err(format!("{name}: cap must be a whole number from 1 to {DEFAULT_MAX_PLAYERS}.")),
                }
            }
        }
        (_, Some(_)) => return Err("slots are for a sign-up.".into()),
        _ => {}
    }
    match (f, spec.get("ballot").filter(|v| !v.is_null())) {
        (VOTE, None) => return Err("A vote needs a ballot, like {\"kind\": \"ranked\", \"options\": [\"The Old Mill\", \"Casa Lupa\"]}.".into()),
        (VOTE, Some(b)) => {
            match b.get("kind").and_then(Value::as_str) {
                Some(ONE_PICK) | Some(RANKED) => {}
                _ => return Err("ballot.kind must be one_pick or ranked.".into()),
            }
            let opts = b.get("options").and_then(Value::as_array).ok_or("ballot.options must be a list of choices.")?;
            if opts.len() < MIN_OPTIONS || opts.len() > MAX_OPTIONS {
                return Err(format!("A vote has {MIN_OPTIONS} to {MAX_OPTIONS} options."));
            }
            let mut seen = BTreeSet::new();
            for o in opts {
                let o = o.as_str().map(str::trim).filter(|o| !o.is_empty()).ok_or("Each option is a short text.")?;
                if o.chars().count() > 60 {
                    return Err("An option is at most 60 characters.".into());
                }
                if !seen.insert(o.to_lowercase()) {
                    return Err(format!("{o:?} is in the options twice."));
                }
            }
            if let Some(k) = b.as_object().and_then(|m| m.keys().find(|k| *k != "kind" && *k != "options")) {
                return Err(format!("ballot.{k} isn't something a vote knows (kind, options)."));
            }
        }
        (_, Some(_)) => return Err("ballot is for a vote.".into()),
        _ => {}
    }
    if let Some(m) = spec.get("members").filter(|v| !v.is_null()) {
        let names = m.as_array().ok_or("members must be a list of names.")?;
        if names.len() > DEFAULT_MAX_PLAYERS {
            return Err(format!("members holds at most {DEFAULT_MAX_PLAYERS} names."));
        }
        for n in names {
            let n = n.as_str().ok_or("members must be a list of names.")?;
            words::clean_name(n).map_err(|e| format!("{n:?} in members: {}", e.message()))?;
        }
    }
    if let Some(t) = spec.get("templates").filter(|v| !v.is_null()) {
        let t = t.as_object().ok_or("templates must be an object of notes (maybe, not_paid, moved_up, not_answered).")?;
        for (k, v) in t {
            if !NUDGES.contains(&k.as_str()) {
                return Err(format!("templates.{k} isn't a nudge this pocket drafts ({}).", NUDGES.join(", ")));
            }
            let text = v.as_str().ok_or(format!("templates.{k} must be text."))?;
            if text.chars().count() > TEMPLATE_MAX {
                return Err(format!("templates.{k} is at most {TEMPLATE_MAX} characters."));
            }
        }
    }
    Ok(())
}

impl Kit for Gather {
    fn id(&self) -> &'static str {
        ID
    }
    fn name(&self) -> &'static str {
        "RSVP, sign-up or vote"
    }

    fn rules(&self, _spec: &Value) -> KitRules {
        KitRules {
            retention: Retention::AfterDate { fields: DATE_FIELDS, days: RETENTION_DAYS },
            needs_pin: true,
            max_players: DEFAULT_MAX_PLAYERS,
            guest_actions: &["answer", "take", "leave", "let_go", "seen", "vote", "show_my_name"],
            host_actions: &["set_paid", "copied", "pick", "revote_24h", "close_now", "delete_answers", "set_show_names"],
        }
    }

    fn validate_spec(&self, spec: &Value) -> Result<(), String> {
        validate(spec, Utc::now())
    }

    fn init(&self, spec: &Value) -> Value {
        let s = St {
            v: 1,
            phase: OPEN.into(),
            slots: vec![Slot::default(); slot_specs(spec).len()],
            // secret-ballot-open-phase: no salt; a ballot's key comes from its phone's token
            ..St::default()
        };
        serde_json::to_value(&s).unwrap_or(Value::Null)
    }

    fn admit(&self, ctx: &KitCtx, state: &Value, _name_key: &str) -> Result<(), KitError> {
        if load(state).taking_answers(ctx.spec, ctx.now) {
            Ok(())
        } else {
            Err(not_now("Answers are closed. If you answered before, open your page with your name and PIN."))
        }
    }

    fn on_remove(&self, ctx: &mut KitCtx, state: &mut Value, player_id: &str) {
        let mut s = load(state);
        s.answers.remove(player_id);
        s.paid.remove(player_id);
        s.unnamed.remove(player_id);
        let caps = slot_specs(ctx.spec);
        if s.phase == OPEN {
            s.leave(ctx, player_id, &caps);
        } else {
            for slot in s.slots.iter_mut() {
                slot.taken.retain(|t| t.id != player_id);
                slot.waiting.retain(|w| w != player_id);
                slot.notes.remove(player_id);
            }
            s.moved.remove(player_id);
        }
        // A token ballot stays in the box: without that phone's token nothing here says which
        // ballot was theirs. An older version's open vote still finds and drops it.
        if s.voted.remove(player_id).is_some() && s.phase == OPEN && s.salted() {
            let k = s.ballot_key(player_id);
            s.ballots.remove(&k);
        }
        store(state, &s);
    }

    fn act(&self, ctx: &mut KitCtx, state: &mut Value, actor: &Viewer, name: &str, body: &Value) -> Result<(), KitError> {
        let mut s = load(state);
        let now = ctx.now;
        let spec = ctx.spec;
        let f = face(spec);
        let wrong_face = |want: &str| bad(format!("This pocket is a {f}; {name} is for a {want}."));
        if let Viewer::Guest(_) = actor {
            // Neither changes an answer, so both still work once answers close
            if !["seen", "show_my_name"].contains(&name) && !s.taking_answers(spec, now) {
                return Err(not_now(match s.phase.as_str() {
                    TIE => "Voting has closed: it's a tie, and the host picks.",
                    _ => "Answers are closed.",
                }));
            }
        }
        // pa10c: after "Delete answers now" nothing may bring a name back (a Chaser copy, a
        // paid tick); only the delete itself repeats.
        if s.deleted.is_some() && name != "delete_answers" {
            return Err(not_now("Answers were deleted."));
        }
        match (actor, name) {
            (Viewer::Guest(me), "answer") => {
                if f != RSVP {
                    return Err(wrong_face(RSVP));
                }
                let answer = body.get("answer").and_then(Value::as_str).filter(|a| ["yes", "maybe", "no"].contains(a)).ok_or_else(|| bad("answer is yes, maybe or no"))?;
                let plus_ones = match body.get("plus_ones").filter(|v| !v.is_null()) {
                    None => 0,
                    Some(_) if !has_field(spec, "plus_ones") => return Err(bad("This RSVP doesn't ask for plus-ones.")),
                    Some(v) => v.as_u64().filter(|n| *n <= MAX_PLUS_ONES).ok_or_else(|| bad(format!("plus_ones is 0 to {MAX_PLUS_ONES}")))?,
                };
                let mut food = Vec::new();
                if let Some(list) = body.get("food").filter(|v| !v.is_null()) {
                    if !has_field(spec, "food_needs") {
                        return Err(bad("This RSVP doesn't ask for food needs."));
                    }
                    for x in list.as_array().ok_or_else(|| bad("food is a list"))? {
                        let x = x.as_str().filter(|x| FOOD.contains(x)).ok_or_else(|| bad(format!("food choices are: {}", FOOD.join(", "))))?;
                        if !food.iter().any(|y| y == x) {
                            food.push(x.to_string());
                        }
                    }
                }
                let food_other = match body.get("food_other").and_then(Value::as_str).filter(|t| !t.trim().is_empty()) {
                    None => None,
                    Some(_) if !has_field(spec, "food_needs") => return Err(bad("This RSVP doesn't ask for food needs.")),
                    Some(t) => Some(words::clean_text(t, NOTE_MAX).map_err(|e| bad(e.message()))?),
                };
                // Plus-ones and food matter only for people coming
                let coming = answer == "yes";
                s.answers.insert(
                    me.clone(),
                    Answer {
                        answer: answer.into(),
                        plus_ones: if coming { plus_ones } else { 0 },
                        food: if coming { food } else { vec![] },
                        food_other: if coming { food_other } else { None },
                        at: Some(now),
                    },
                );
                if !coming {
                    s.paid.remove(me);
                }
                s.answered_from(me, body);
            }
            (Viewer::Guest(me), "take") => {
                if f != SIGNUP {
                    return Err(wrong_face(SIGNUP));
                }
                let caps = slot_specs(spec);
                let i = body.get("slot").and_then(Value::as_u64).map(|i| i as usize).filter(|i| *i < caps.len()).ok_or_else(|| bad("slot is the number of one of the slots"))?;
                let note = match body.get("note").and_then(Value::as_str).filter(|t| !t.trim().is_empty()) {
                    None => None,
                    Some(_) if !has_field(spec, "slot_note") => return Err(bad("This sign-up doesn't take notes.")),
                    Some(t) => Some(words::clean_text(t, NOTE_MAX).map_err(|e| bad(e.message()))?),
                };
                if s.slot_of(me) == Some(i) {
                    if let Some(t) = s.slots[i].taken.iter_mut().find(|t| t.id == *me) {
                        t.note = note;
                    }
                } else if s.waiting_of(me).map(|w| w.0) == Some(i) {
                    // Already in line for it: a new note replaces the old one, none clears it
                    match note {
                        Some(n) => s.slots[i].notes.insert(me.clone(), n),
                        None => s.slots[i].notes.remove(me),
                    };
                } else {
                    let full = s.slots[i].taken.len() >= caps[i].1;
                    if full && !flag(spec, "waiting_list") {
                        return Err(not_now(format!("{} is full.", caps[i].0)));
                    }
                    s.leave(ctx, me, &caps);
                    if full {
                        s.slots[i].waiting.push(me.clone());
                        if let Some(n) = note {
                            s.slots[i].notes.insert(me.clone(), n);
                        }
                    } else {
                        s.slots[i].taken.push(Taken { id: me.clone(), note, at: Some(now) });
                    }
                }
                s.answered_from(me, body);
            }
            (Viewer::Guest(me), "leave" | "let_go") => {
                if f != SIGNUP {
                    return Err(wrong_face(SIGNUP));
                }
                let caps = slot_specs(spec);
                if !s.leave(ctx, me, &caps) {
                    return Err(not_now("You're not in a slot or on a waiting list."));
                }
                // Nothing of theirs is listed now; a later take is an answer after the switch
                s.unnamed.remove(me);
            }
            (Viewer::Guest(me), "seen") => {
                if let Some(m) = s.moved.get_mut(me) {
                    m.seen = true;
                }
            }
            (Viewer::Guest(me), "show_my_name") => {
                if f == VOTE {
                    return Err(bad("A vote never shows who picked what."));
                }
                if !names_on(spec, &s) {
                    return Err(not_now("Names are hidden now, so only the host sees who answered."));
                }
                s.unnamed.remove(me);
            }
            (Viewer::Guest(me), "vote") => {
                if f != VOTE {
                    return Err(wrong_face(VOTE));
                }
                // m10: refused before anything is read or stored, so no ballot and no `voted` row
                if !may_vote(spec, ctx.player(me).map_or("", |p| p.name.as_str())) {
                    let host = spec_str(spec, "host_name").unwrap_or("the host");
                    return Err(bad(format!("Only the people {host} listed can vote. Ask {host} to add you.")));
                }
                let in_play = s.in_play(spec);
                let ranking: Vec<usize> = body
                    .get("ranking")
                    .and_then(Value::as_array)
                    .ok_or_else(|| bad("ranking is a list of option numbers, 1st choice first"))?
                    .iter()
                    .map(|x| x.as_u64().map(|x| x as usize).filter(|x| in_play.contains(x)).ok_or_else(|| bad("ranking names an option that isn't on the ballot")))
                    .collect::<Result<_, _>>()?;
                if ranking.is_empty() {
                    return Err(bad("Pick at least one option."));
                }
                if ranking.iter().collect::<BTreeSet<_>>().len() != ranking.len() {
                    return Err(bad("Each option can be ranked once."));
                }
                if ballot_kind(spec) == ONE_PICK && ranking.len() != 1 {
                    return Err(bad("This vote takes one pick."));
                }
                let k = if s.salted() {
                    // An older version's open vote: its salted keys until it closes
                    s.ballot_key(me)
                } else {
                    // secret-ballot-open-phase: the key is the phone's token's hash; the token
                    // itself is never stored, logged or sent back
                    let k = body.get("token").and_then(ballot_token).map(token_key).ok_or_else(|| bad(UPDATE_THE_PAGE))?;
                    match (s.voted.contains_key(me), s.ballots.contains_key(&k)) {
                        // A 2nd phone (or a cleared one) would add a 2nd ballot
                        (true, false) => return Err(bad(VOTED_ON_ANOTHER_PHONE)),
                        // Someone else's ballot: never replaced
                        (false, true) => return Err(bad(UPDATE_THE_PAGE)),
                        _ => k,
                    }
                };
                s.ballots.insert(k, ranking);
                s.voted.insert(me.clone(), now);
                // No event: an event row next to a ballot change would pair the two
            }
            (Viewer::Host, "set_paid") => {
                if !tracks_paid(spec) {
                    return Err(bad("This pocket doesn't track who paid (an RSVP with a price does)."));
                }
                let id = body.get("player_id").and_then(Value::as_str).ok_or_else(|| bad("player_id is required"))?;
                if ctx.player(id).is_none() {
                    return Err(bad("That person isn't in this pocket."));
                }
                let paid = body.get("paid").and_then(Value::as_bool).unwrap_or(true);
                if paid {
                    if s.answers.get(id).map(|a| a.answer.as_str()) != Some("yes") {
                        return Err(not_now("Only people who said Yes can be ticked as paid."));
                    }
                    s.paid.entry(id.to_string()).or_insert(now);
                } else {
                    s.paid.remove(id);
                }
            }
            (Viewer::Host, "set_show_names") => {
                if f == VOTE {
                    return Err(bad("A vote never shows who picked what."));
                }
                let on = body.get("on").and_then(Value::as_bool).ok_or_else(|| bad("on is true or false"))?;
                if on && !names_on(spec, &s) {
                    // Whoever answered while names were hidden stays unnamed until they've seen this
                    s.unnamed = s.answered_ids(spec);
                    s.names_on_at = Some(now);
                } else if !on {
                    s.unnamed.clear();
                    s.names_on_at = None;
                }
                s.names = Some(on);
            }
            (Viewer::Host, "copied") => {
                let to = body.get("to").and_then(Value::as_str).ok_or_else(|| bad("to is the name on the draft"))?;
                let k = key(to);
                let drafts = s.drafts(ctx);
                let d = drafts.iter().find(|d| d["to"].as_str().map(key).as_deref() == Some(k.as_str())).ok_or_else(|| not_now(format!("There's no note for {to} right now.")))?;
                if let Some(until) = d["next_copy_at"].as_str().and_then(|t| DateTime::parse_from_rfc3339(t).ok()) {
                    // The view carries the same time as next_copy_at
                    return Err(not_now(format!("One nudge per person every {NUDGE_HOURS} hours. The next one for {to} is from {}.", host_time(spec, until.with_timezone(&Utc)))));
                }
                s.copied.insert(k, now);
            }
            (Viewer::Host, "pick") => {
                if s.phase != TIE {
                    return Err(not_now("There's no tie to pick from."));
                }
                let o = body.get("option").and_then(Value::as_u64).map(|o| o as usize).ok_or_else(|| bad("option is required"))?;
                let tied = match s.tally.as_ref().map(|t| &t.outcome) {
                    Some(Outcome::Tie { options }) => options.clone(),
                    _ => vec![],
                };
                if !tied.contains(&o) {
                    return Err(bad("Pick one of the tied options."));
                }
                if let Some(t) = s.tally.as_mut() {
                    t.outcome = Outcome::Winner { option: o };
                }
                s.picked = true;
                s.phase = CLOSED.into();
                s.done = true;
                ctx.event(None, "picked", json!({}));
            }
            (Viewer::Host, "revote_24h") => {
                if s.phase != TIE {
                    return Err(not_now("Voting again is for a tie."));
                }
                let tied = match s.tally.as_ref().map(|t| &t.outcome) {
                    Some(Outcome::Tie { options }) => options.clone(),
                    _ => vec![],
                };
                s.only = tied;
                s.ballots.clear();
                s.voted.clear();
                // A new round under phone tokens, also for a vote an older version opened
                s.ballot_salt.clear();
                s.revotes += 1;
                s.tally = None;
                s.phase = OPEN.into();
                s.closed_at = None;
                s.closes_at = Some(now + Duration::hours(REVOTE_HOURS));
                ctx.event(None, "revote", json!({ "options": s.only.len() }));
            }
            (Viewer::Host, "close_now") => {
                if s.phase != OPEN {
                    return Err(not_now("Answers are already closed."));
                }
                s.close(ctx);
            }
            (Viewer::Host, "delete_answers") => {
                match s.phase.as_str() {
                    CLOSED => {}
                    TIE => return Err(not_now("Pick the winner or vote again first.")),
                    _ => return Err(not_now("Close answers first.")),
                }
                if s.deleted.is_none() {
                    // A count, never who
                    ctx.event(None, "answers_deleted", json!({ "answers": s.answered_count(ctx) }));
                }
                s.delete_answers(ctx);
            }
            _ => return Err(bad(format!("unknown action {name}"))),
        }
        store(state, &s);
        Ok(())
    }

    fn tick(&self, ctx: &mut KitCtx, state: &mut Value) -> bool {
        let mut s = load(state);
        let now = ctx.now;
        let changed = if s.phase == OPEN && s.closes(ctx.spec).is_some_and(|c| now >= c) {
            s.close(ctx);
            true
        } else if s.phase == CLOSED && !s.done && St::over(ctx.spec, now) {
            s.done = true;
            true
        } else {
            false
        };
        if changed {
            store(state, &s);
        }
        changed
    }

    fn ticks_unwatched(&self) -> bool {
        true
    }

    fn scrub(&self, state: &mut Value) -> bool {
        let mut s = load(state);
        let changed = s.scrub();
        if changed {
            store(state, &s);
        }
        changed
    }

    fn stable_address_only(&self) -> bool {
        true
    }

    /// pa10c: a decided vote or a past event ends the pocket, and its data stays until the
    /// deletion date; "Delete answers now" still works then.
    fn host_actions_after_end(&self) -> &'static [&'static str] {
        &["delete_answers"]
    }

    fn forgets_everyone(&self, state: &Value) -> bool {
        load(state).deleted.is_some()
    }

    fn kept_players(&self, state: &Value) -> Option<usize> {
        load(state).deleted.map(|k| k.joined)
    }

    /// party-card-and-results (m1): an RSVP or sign-up counts people, not players.
    fn taking_part(&self) -> (&'static str, &'static str) {
        ("person", "people")
    }

    /// party-card-and-results (m1): a closed vote's ended line names the winner, the card's own
    /// summary ("Winter wonderland wins with 6 of 8."); an RSVP or sign-up keeps the count.
    fn ended_line(&self, ctx: &KitCtx, state: &Value) -> Option<String> {
        let s = load(state);
        if face(ctx.spec) != VOTE || s.phase != CLOSED {
            return None;
        }
        let line = Self::summary_line(ctx, &s);
        let line = line.trim();
        if line.is_empty() {
            return None;
        }
        Some(if line.ends_with(['.', '!', '?']) { line.to_string() } else { format!("{line}.") })
    }

    fn view(&self, ctx: &KitCtx, state: &Value, viewer: &Viewer) -> Value {
        let s = load(state);
        match viewer {
            Viewer::Guest(me) => Self::guest_view(ctx, &s, me),
            Viewer::Host => Self::host_view(ctx, &s),
            // No big screen: the public facts only
            Viewer::BigScreen => Self::facts(ctx, &s),
        }
    }

    fn lobby(&self, ctx: &KitCtx, state: &Value) -> Value {
        Self::facts(ctx, &load(state))
    }

    fn host_summary(&self, ctx: &KitCtx, state: &Value) -> Value {
        let s = load(state);
        let mut v = json!({
            "face": face(ctx.spec),
            "phase": s.phase,
            "joined": s.joined(ctx),
            "answered": s.answered_count(ctx),
            "not_answered": s.not_answered_count(ctx),
            "drafts": s.drafts(ctx).len(),
            "needs_you": s.phase == TIE,
            "summary": Self::summary_line(ctx, &s),
            "answers_deleted_at": s.deleted.as_ref().and_then(|k| k.at),
        });
        if face(ctx.spec) == RSVP {
            v["counts"] = Self::rsvp_counts(&s);
        }
        v
    }

    fn finished(&self, state: &Value) -> bool {
        load(state).done
    }

    /// A decided vote as pa7's results card: the options as "teams", winner first, with their
    /// final-round votes; never a name. An RSVP or sign-up has no teams: Null (the card and
    /// Done show the summary line from `host_summary`).
    fn results(&self, ctx: &KitCtx, state: &Value) -> Value {
        let s = load(state);
        if face(ctx.spec) != VOTE {
            return Value::Null;
        }
        let Some(t) = s.tally.as_ref() else { return Value::Null };
        let Outcome::Winner { option: w } = t.outcome else { return Value::Null };
        let names = options(ctx.spec);
        let last = t.rounds.last().map(|r| r.counts.clone()).unwrap_or_default();
        let mut order: Vec<(usize, u32)> = last.clone();
        if let Some(k) = order.iter().position(|(o, _)| *o == w) {
            let win = order.remove(k);
            order.insert(0, win);
        } else {
            order.insert(0, (w, 0));
        }
        let teams: Vec<Value> = order.iter().take(12).map(|(o, c)| json!({ "name": names.get(*o).cloned().unwrap_or_default(), "players": null, "points": c, "palette": null, "members": [] })).collect();
        json!({ "teams": teams, "margin": null, "missed": [], "near_misses": null, "near_misses_accepted": null, "summary": Self::summary_line(ctx, &s) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(v: &[usize], n: usize) -> Vec<Vec<usize>> {
        vec![v.to_vec(); n]
    }

    /// The design's sample: Old Mill 0, Casa Lupa 1, Golden Lotus 2, Pizza 3.
    /// Round 1 6/5/3/1, round 2 6/6/3, round 3 Old Mill 8 to 7.
    #[test]
    fn the_designs_dinner_vote_counts_in_three_rounds() {
        let mut ballots = Vec::new();
        ballots.extend(b(&[0, 1], 6));
        ballots.extend(b(&[1, 0], 5));
        ballots.extend(b(&[2, 0], 2));
        ballots.extend(b(&[2, 1], 1));
        ballots.extend(b(&[3, 1], 1));
        let t = count_ranked(&ballots, &[0, 1, 2, 3]);
        assert_eq!(t.outcome, Outcome::Winner { option: 0 });
        let counts: Vec<Vec<(usize, u32)>> = t.rounds.iter().map(|r| r.counts.clone()).collect();
        assert_eq!(counts, vec![vec![(0, 6), (1, 5), (2, 3), (3, 1)], vec![(0, 6), (1, 6), (2, 3)], vec![(0, 8), (1, 7)]]);
        assert_eq!(t.rounds[0].dropped, vec![3]);
        assert_eq!(t.rounds[1].dropped, vec![2]);
        assert!(t.rounds[2].dropped.is_empty());
    }

    /// secret-ballot-unlinkable: the re-key keeps every order, leaves no salted key and no
    /// salt, and does nothing to an open vote or a second time.
    #[test]
    fn unlinking_keeps_the_orders_and_drops_every_salted_key() {
        let mut s = St { phase: OPEN.into(), ballot_salt: random_hex(16), ..St::default() };
        let ids = ["pl_a", "pl_b", "pl_c", "pl_d"];
        for (i, id) in ids.iter().enumerate() {
            let k = s.ballot_key(id);
            s.ballots.insert(k, vec![i % 2, 2]);
        }
        let before = s.clone();
        assert!(!s.scrub(), "open: a voter still finds their own ballot");
        assert_eq!(s, before);
        s.phase = CLOSED.into();
        assert!(s.scrub());
        assert!(s.ballot_salt.is_empty());
        let mut a: Vec<_> = s.ballots.values().cloned().collect();
        let mut b: Vec<_> = before.ballots.values().cloned().collect();
        a.sort();
        b.sort();
        assert_eq!(a, b);
        for id in ids {
            assert!(!s.ballots.contains_key(&before.ballot_key(id)));
            assert!(!s.ballots.contains_key(&s.ballot_key(id)));
        }
        assert!(s.ballots.keys().all(|k| k.len() == 24 && k.bytes().all(|c| c.is_ascii_hexdigit())));
        assert!(!s.scrub(), "once");
    }

    /// secret-ballot-open-phase: only a phone's 32 lowercase hex characters count as a token,
    /// and its key is `sha256(token)` in 24 hex characters, never the token itself.
    #[test]
    fn a_ballot_token_is_32_lowercase_hex_and_keyed_by_its_hash() {
        let t = "0123456789abcdef0123456789abcdef";
        assert_eq!(ballot_token(&json!(t)), Some(t));
        for bad in [json!(""), json!(t.to_uppercase()), json!(&t[..31]), json!(format!("{t}0")), json!("0123456789abcdeg0123456789abcdef"), json!(7), Value::Null] {
            assert_eq!(ballot_token(&bad), None, "{bad}");
        }
        let k = token_key(t);
        assert_eq!(k.len(), 24);
        assert!(k.bytes().all(|c| c.is_ascii_hexdigit()) && !t.contains(&k) && !k.contains(&t[..12]));
        assert_eq!(k, token_key(t), "the same token finds the same ballot");
        assert_ne!(k, token_key("0123456789abcdef0123456789abcdee"));
    }

    #[test]
    fn exhausted_ballots_leave_the_majority_count() {
        // A 4, B 3, C 2 (C voters ranked only C): C drops, its ballots are exhausted, A wins 4 of 7
        let mut ballots = b(&[0], 4);
        ballots.extend(b(&[1], 3));
        ballots.extend(b(&[2], 2));
        let t = count_ranked(&ballots, &[0, 1, 2]);
        assert_eq!(t.outcome, Outcome::Winner { option: 0 });
        assert_eq!(t.rounds[1].exhausted, 2);
        assert_eq!(t.rounds[1].counts, vec![(0, 4), (1, 3)]);
    }

    #[test]
    fn a_tie_for_last_drops_the_one_with_fewer_first_choices() {
        // Round 1: A 4, B 3, C 2, D 2 → C and D both drop (same 1st choices), leaving A and B.
        // C's ballots go to B, D's to A: round 2 A 6, B 5.
        let mut ballots = b(&[0], 4);
        ballots.extend(b(&[1], 3));
        ballots.extend(b(&[2, 1], 2));
        ballots.extend(b(&[3, 0], 2));
        let t = count_ranked(&ballots, &[0, 1, 2, 3]);
        assert_eq!(t.rounds[0].dropped, vec![2, 3]);
        assert_eq!(t.outcome, Outcome::Winner { option: 0 });
        // Round 2 ties B and C for last, but C had fewer 1st choices: only C drops
        // R1: A 5, B 3, C 2, D 1 (D → C). R2: A 5, B 3, C 3 → C drops (2 < 3 first choices).
        let mut ballots = b(&[0], 5);
        ballots.extend(b(&[1], 3));
        ballots.extend(b(&[2, 1], 2));
        ballots.extend(b(&[3, 2], 1));
        let t = count_ranked(&ballots, &[0, 1, 2, 3]);
        assert_eq!(t.rounds[1].counts, vec![(0, 5), (1, 3), (2, 3)]);
        assert_eq!(t.rounds[1].dropped, vec![2]);
        // R3: C's two ballots go to B; D's ballot ranked only D and C, so it is exhausted.
        // A 5, B 5 is a tie for last again, and B had fewer 1st choices (3 < 5): B drops, A wins.
        assert_eq!(t.rounds[2].counts, vec![(0, 5), (1, 5)]);
        assert_eq!(t.rounds[2].exhausted, 1);
        assert_eq!(t.rounds[2].dropped, vec![1]);
        assert_eq!(t.outcome, Outcome::Winner { option: 0 });
        // The mirror: now the lower-numbered option has fewer 1st choices, so option order
        // alone can't pass both cases. R1: A 5, B 2, C 3, D 1 (D → B). R2: A 5, B 3, C 3 →
        // B drops (2 < 3 first choices). R3: B's ballots go to C: A 5, C 6 → C wins.
        let mut ballots = b(&[0], 5);
        ballots.extend(b(&[1, 2], 2));
        ballots.extend(b(&[2], 3));
        ballots.extend(b(&[3, 1, 2], 1));
        let t = count_ranked(&ballots, &[0, 1, 2, 3]);
        assert_eq!(t.rounds[0].dropped, vec![3]);
        assert_eq!(t.rounds[1].counts, vec![(0, 5), (1, 3), (2, 3)]);
        assert_eq!(t.rounds[1].dropped, vec![1]);
        assert_eq!(t.rounds[2].counts, vec![(2, 6), (0, 5)]);
        assert_eq!(t.outcome, Outcome::Winner { option: 2 });
    }

    #[test]
    fn a_two_way_final_with_equal_first_choices_is_a_tie_and_one_leader_over_two_tied_wins() {
        let mut ballots = b(&[0, 1], 3);
        ballots.extend(b(&[1, 0], 3));
        let t = count_ranked(&ballots, &[0, 1]);
        assert_eq!(t.outcome, Outcome::Tie { options: vec![0, 1] });
        assert_eq!(t.rounds.len(), 1);
        // Three-way, all equal: a 3-way final tie
        let mut ballots = b(&[0], 2);
        ballots.extend(b(&[1], 2));
        ballots.extend(b(&[2], 2));
        assert_eq!(count_ranked(&ballots, &[0, 1, 2]).outcome, Outcome::Tie { options: vec![0, 1, 2] });
        // A 5 with B 3 and C 3 behind (equal 1st choices): both trailers drop, A wins
        let mut ballots = b(&[0], 5);
        ballots.extend(b(&[1], 3));
        ballots.extend(b(&[2], 3));
        let t = count_ranked(&ballots, &[0, 1, 2]);
        assert_eq!(t.rounds[0].dropped, vec![1, 2]);
        assert_eq!(t.outcome, Outcome::Winner { option: 0 });
        // Equal final round, but A had more 1st choices: B drops and A wins
        // R1: A 4, B 3, C 2 (C → B). R2: A 4, B 5? No: make R2 equal: C → B gives 5. Use C 1.
        let mut ballots = b(&[0], 4);
        ballots.extend(b(&[1], 3));
        ballots.extend(b(&[2, 1], 1));
        let t = count_ranked(&ballots, &[0, 1, 2]);
        assert_eq!(t.rounds[1].counts, vec![(0, 4), (1, 4)]);
        assert_eq!(t.rounds[1].dropped, vec![1], "B had 3 first choices to A's 4");
        assert_eq!(t.outcome, Outcome::Winner { option: 0 });
    }

    #[test]
    fn one_pick_is_plurality_with_ties_and_no_votes() {
        let mut ballots = b(&[0], 3);
        ballots.extend(b(&[1], 2));
        ballots.extend(b(&[2], 2));
        assert_eq!(count_one_pick(&ballots, &[0, 1, 2]).outcome, Outcome::Winner { option: 0 }, "3 of 7 wins without a majority");
        ballots.extend(b(&[1], 1));
        assert_eq!(count_one_pick(&ballots, &[0, 1, 2]).outcome, Outcome::Tie { options: vec![0, 1] });
        assert_eq!(count_one_pick(&[], &[0, 1]).outcome, Outcome::NoVotes);
        assert_eq!(count_ranked(&[], &[0, 1]).outcome, Outcome::NoVotes);
        // A vote again among the tied: ballots naming dropped options are skipped
        assert_eq!(count_one_pick(&b(&[2], 5), &[0, 1]).outcome, Outcome::NoVotes);
    }

    #[test]
    fn a_ranked_count_always_ends_and_never_drops_a_majority() {
        // Small exhaustive-ish sweep: every ballot set of up to 7 ballots over 3 options from a
        // fixed pool ends with a winner who had a majority in the last round, or a tie
        let pool: Vec<Vec<usize>> = vec![vec![0], vec![1], vec![2], vec![0, 1], vec![1, 2], vec![2, 0], vec![0, 2, 1], vec![1, 0]];
        let mut n = 0;
        for mask in 0u32..(1 << pool.len()) {
            let ballots: Vec<Vec<usize>> = pool.iter().enumerate().filter(|(i, _)| mask & (1 << i) != 0).map(|(_, b)| b.clone()).collect();
            let t = count_ranked(&ballots, &[0, 1, 2]);
            match &t.outcome {
                Outcome::Winner { option } => {
                    let last = t.rounds.last().unwrap();
                    let active: u32 = last.counts.iter().map(|c| c.1).sum();
                    let mine = last.counts.iter().find(|c| c.0 == *option).unwrap().1;
                    assert!(2 * mine > active, "{ballots:?}");
                }
                Outcome::Tie { options } => assert!(options.len() >= 2, "{ballots:?}"),
                Outcome::NoVotes => assert!(ballots.is_empty()),
            }
            n += 1;
        }
        assert_eq!(n, 256);
    }

    #[test]
    fn specs_are_checked_in_plain_words() {
        let now = Utc::now();
        let close = (now + Duration::days(5)).to_rfc3339();
        let ok = json!({ "face": "rsvp", "title": "Dinner", "closes_at": close, "event_at": (now + Duration::days(7)).to_rfc3339(), "fields": ["plus_ones", "food_needs"], "price": "€35" });
        assert_eq!(validate(&ok, now), Ok(()));
        let with = |k: &str, v: Value| {
            let mut s = ok.clone();
            s[k] = v;
            validate(&s, now).unwrap_err()
        };
        assert!(with("face", json!("poll")).contains("face must be"));
        assert!(with("color", json!("red")).starts_with("color isn't something"));
        assert!(with("when", json!("2026-12-12T19:30:00Z")).contains("event_at"), "an RFC 3339 when would start the core's lobby clock");
        assert!(with("closes_at", json!((now - Duration::hours(1)).to_rfc3339())).contains("already past"));
        assert!(with("event_at", json!((now + Duration::days(1)).to_rfc3339())).contains("before closes_at"));
        assert!(with("fields", json!(["slot_note"])).contains("can add: plus_ones, food_needs"));
        assert!(with("slots", json!([{ "name": "x", "cap": 1 }])).contains("for a sign-up"));
        assert!(with("templates", json!({ "group": "hi" })).contains("isn't a nudge"));
        assert!(with("members", json!(["Ana", ""])).contains("in members"));
        let vote = json!({ "face": "vote", "title": "Where?", "closes_at": close, "ballot": { "kind": "ranked", "options": ["A", "B"] } });
        assert_eq!(validate(&vote, now), Ok(()));
        let mut v = vote.clone();
        v["ballot"]["options"] = json!(["A", "a"]);
        assert!(validate(&v, now).unwrap_err().contains("twice"));
        v["ballot"]["options"] = json!(["A"]);
        assert!(validate(&v, now).unwrap_err().contains("2 to 10"));
        v["price"] = json!("€5");
        assert!(validate(&v, now).is_err());
        let signup = json!({ "face": "signup", "title": "Potluck", "closes_at": close, "slots": [{ "name": "Mains", "cap": 3 }, { "name": "mains", "cap": 1 }] });
        assert!(validate(&signup, now).unwrap_err().contains("Two slots"));
        assert!(validate(&json!({ "face": "signup", "title": "P", "closes_at": close, "slots": [{ "name": "Mains", "cap": 0 }] }), now).unwrap_err().contains("cap"));
    }

    /// when-weekday-checked (office party m6): the kit refuses a `when` naming another weekday
    /// than event_at's own day, whichever way the pocket is made.
    #[test]
    fn when_must_name_event_ats_own_weekday() {
        let now: DateTime<Utc> = "2026-11-20T09:00:00Z".parse().unwrap();
        let s = |when: Option<&str>, event_at: Option<&str>| {
            let mut v = json!({ "face": "rsvp", "title": "Office party", "closes_at": "2026-12-10T18:00:00+01:00" });
            if let Some(w) = when {
                v["when"] = json!(w);
            }
            if let Some(e) = event_at {
                v["event_at"] = json!(e);
            }
            validate(&v, now)
        };
        let sat = "2026-12-12T18:00:00+01:00";
        assert_eq!(
            s(Some("Fri, Dec 12, 6 PM"), Some(sat)).unwrap_err(),
            "when says Friday, but event_at is Saturday, Dec 12, 2026. Do you mean Saturday, Dec 12, or Friday, Dec 11?"
        );
        assert_eq!(s(Some("Sat, Dec 12, 6 PM"), Some(sat)), Ok(()));
        assert_eq!(s(Some("Dec 12, 6 PM"), Some(sat)), Ok(()), "no weekday: not checked");
        assert_eq!(s(Some("Fri to Sat"), Some(sat)), Ok(()), "two weekdays: not checked");
        assert_eq!(s(Some("Saturnalia at Monaco"), Some(sat)), Ok(()), "whole words only");
        // 23:30 in Los Angeles is Saturday there (Sunday in UTC): event_at's own offset decides.
        assert_eq!(s(Some("Sat late"), Some("2026-12-12T23:30:00-08:00")), Ok(()));
        assert!(s(Some("Sun"), Some("2026-12-12T23:30:00-08:00")).unwrap_err().starts_with("when says Sunday, but event_at is Saturday"));
        // A YYYY-MM-DD event_at is that date.
        assert_eq!(s(Some("Sat"), Some("2026-12-12")), Ok(()));
        assert!(s(Some("Wed"), Some("2026-12-12")).unwrap_err().ends_with("or Wednesday, Dec 9?"), "the nearest Wednesday is 3 days before");
        // No event_at: not checked.
        assert_eq!(s(Some("Fri, Dec 12"), None), Ok(()));
    }

    #[test]
    fn retention_is_seven_days_after_the_event_else_the_close() {
        let spec = json!({ "event_at": "2026-12-12T19:30:00Z", "closes_at": "2026-12-10T20:00:00Z" });
        let r = Gather.rules(&spec).retention;
        assert_eq!(r.expires_at(&spec, None).unwrap().to_rfc3339(), "2026-12-19T19:30:00+00:00");
        let spec = json!({ "closes_at": "2026-12-02T20:00:00Z" });
        assert_eq!(r.expires_at(&spec, None).unwrap().to_rfc3339(), "2026-12-09T20:00:00+00:00");
    }

    #[test]
    fn drafts_fill_the_template_and_keep_the_link_for_the_card() {
        let spec = json!({ "face": "rsvp", "title": "the club dinner", "when": "Sat", "place": "The Old Mill", "host_name": "Oleks", "templates": { "maybe": "Hi {name}! Still a maybe for {title} on {when} at {place}? Tap to change it: {link}" } });
        assert_eq!(fill(&spec, "maybe", "Leo", None), "Hi Leo! Still a maybe for the club dinner on Sat at The Old Mill? Tap to change it: {link}");
        assert!(fill(&spec, "not_paid", "Ana", None).contains("Pay Oleks"), "the default when there's no template");
    }

    /// signup-waiting-note m3: the default not-paid nudge names the price, and with no price
    /// leaves no "()" behind.
    #[test]
    fn the_not_paid_default_names_the_price_or_drops_its_brackets() {
        let spec = json!({ "face": "rsvp", "title": "Office party", "host_name": "Nina", "price": "EUR 15 each" });
        assert_eq!(fill(&spec, "not_paid", "Cleo", None), "Hi Cleo, a quick one: your share for Office party (EUR 15 each) is still open. Pay Nina whenever suits you before the day. Thanks!");
        let spec = json!({ "face": "rsvp", "title": "Office party", "host_name": "Nina" });
        assert_eq!(fill(&spec, "not_paid", "Cleo", None), "Hi Cleo, a quick one: your share for Office party is still open. Pay Nina whenever suits you before the day. Thanks!");
    }
}
