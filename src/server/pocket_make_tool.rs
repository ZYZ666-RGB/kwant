//! pa12-V1/V2 (autonomy/pocket-apps/pa12/V1/brief.md, V2/brief.md): "Make your own". The bot's
//! `pocket_make` tool, offered beside `desk_create` only while pa12 L1's switch lets `made`
//! through (`pocket_make` on, and `pocket_apps` `on` or naming `made`).
//!
//! Builder path (a), V1's `remix`, **routes; it never makes**:
//! - With no arguments it answers with the order to try things in ([`RULES`]) and the kits that
//!   are on now.
//! - `kit` quiz, santa, desk or split (a kit whose chat tool exists and is on): the answer names
//!   that kit's own create tool (`pocket_create`, `santa_create`, `desk_create`, `split_create`) and carries that kit's
//!   own rules, so the bot makes the pocket through the kit's tool. The kit's card, checks and
//!   smart_results (which find the pocket by the kit tool's name) stay as they are.
//! - A kit that is off, or that has no chat tool on this build (queue, gather, wall here): a plain
//!   "nothing was made" naming the kits that are on.
//! - `kit` none (the ask needs its own lists, fields or steps that no kit has): the answer sends the
//!   bot on to path (b).
//!
//! Builder path (b), V2: a custom app built only from kwant's ready-made blocks, as a `made/1`
//! spec (no bot-written code is served to anyone):
//! - `draft {spec, code?}`: the spec is checked first ([`crate::pocket::made::spec::validate`],
//!   which also checks the blocks); a refusal is the validator's one sentence and makes nothing.
//!   With no `code` it makes a new `made` pocket owned by this bot (nobody gets its link until
//!   publish) and stores the spec as version 1; with the `code` of a made pocket this bot owns it
//!   stores the next version there, so a fix never leaves a second pocket behind.
//! - `check {code, version}`: the validator again, then the server's dry run
//!   ([`crate::pocket::made::dry_run`]) on a throwaway pocket; the result is the version's check
//!   (`versions::set_check`: checking, then passed or failed with the report).
//! - `publish {code, version}`: `versions::go_live`, which takes only a version whose check passed;
//!   the answer carries the guest link the way the kit tools give it.
//!
//! Only `draft`, `check` and `publish` write, and only to a made pocket this bot owns. `why` is never
//! echoed, nor is a code that isn't the bot's own.

use super::continuity::SelfScope;
use super::quizmaster_tools::PocketOrigin;
use super::AppState;
use crate::pocket::made::{dry_run, spec as made_spec, versions};
use crate::pocket::{desk, gather, kits, queue, santa, split, wall, CreateRequest};
use serde_json::{json, Value};

type ToolResult = (String, bool);

pub const TOOL: &str = "pocket_make";
/// Path (a): find the kit that makes this.
pub const REMIX: &str = "remix";
/// Path (b): store a `made/1` spec as a draft version.
pub const DRAFT: &str = "draft";
/// Path (b): the server's dry run on a draft version.
pub const CHECK: &str = "check";
/// Path (b): make a version that passed its check live.
pub const PUBLISH: &str = "publish";
pub const ACTIONS: [&str; 4] = [REMIX, DRAFT, CHECK, PUBLISH];
/// The `kit` that means no kit fits.
pub const NONE: &str = "none";
/// What a `kit: none` answer tells the bot to say, word for word.
pub const CUSTOM_APP: &str = "None of kwant's ready-made apps fits this, so I'll make you a custom one from kwant's building blocks.";
/// What the bot says when even the blocks can't do the ask, word for word.
pub const BLOCKS_CANT: &str = "kwant's building blocks can't do that part yet.";
/// What every refusal for a code that isn't a made pocket this bot owns says (nothing about whether it exists).
/// QA F4: a first draft makes a real pocket, so a bot keeps at most this many it never published.
pub const MAX_UNPUBLISHED: usize = 5;
const NOT_YOURS: &str = "There's no custom app of yours with that code. Nothing was changed.";
/// The longest `why` (one line) a call may carry.
const WHY_MAX_CHARS: usize = 300;

/// The kits path (a) can name: (kit id, the name people know it by, what it is for).
const KITS: [(&str, &str, &str); 7] = [
    (crate::kits::quiz::KIT_ID, "quiz", "a pub quiz, class quiz or party quiz that guests play on their phones"),
    (santa::ID, "Secret Santa", "a Secret Santa or gift exchange: kwant draws the names, and each person sees only their own"),
    (desk::ID, "front desk", "a guest guide that answers guests' questions, or a booking desk where people ask for a time"),
    (queue::ID, "queue", "a walk-in queue: people take a ticket on their phone and wait to be called"),
    (gather::ID, "sign-up, RSVP or vote", "people say if they're coming, sign up for a slot, or vote"),
    (wall::ID, "photo wall", "guests send party photos, and the host picks which ones show"),
    (split::ID, "cost split", "a group shares the costs of a trip, a holiday house, a flat or a dinner, and kwant works out who pays whom"),
];

pub fn handles(name: &str) -> bool {
    name == TOOL
}

/// Whether "Make your own" is on: pa12 L1's switch lets `made` through (`pocket_make` on, and
/// `pocket_apps` `on` or naming `made`).
pub async fn enabled(state: &AppState) -> bool {
    crate::pocket::enabled_for(&state.db, kits::MADE_ID).await
}

pub fn tool() -> Value {
    json!({
        "name": TOOL,
        "description": "Pocket app: use this first when the person asks for an app, game or page that their guests or group open on their phones \
            (\"make me an app for our book swap\", \"a game for the party\"). It finds which of kwant's ready-made pocket apps fits (a \
            quiz, a Secret Santa, a front desk or a cost split for a trip) and tells you which tool makes it with the person's own words. If none fits, it makes a \
            custom app from kwant's ready-made blocks: draft a made/1 spec, check it, then publish it. Call it first with no arguments \
            to get the rules.",
        "inputSchema": {"type": "object", "properties": {
            "action": {"type": "string", "enum": ACTIONS,
                "description": "remix: find the kit that makes this. draft: save a made/1 spec. check: try a draft with pretend guests. publish: make a checked version live."},
            "kit": {"type": "string", "enum": ["quiz", "santa", "desk", "queue", "gather", "wall", "split", NONE],
                "description": "remix only: the kit that fits, or none when the app needs its own lists, fields or steps that no kit has"},
            "why": {"type": "string", "description": "remix only: one line, why this kit fits (or why none does)"},
            "spec": {"type": "object", "description": "draft only: the made/1 spec (see the rules)"},
            "code": {"type": "string", "description": "The custom app's code from draft's answer. Leave it out on the first draft; give it on every later draft, check and publish."},
            "version": {"type": "integer", "minimum": 1, "description": "check and publish: the version number from draft's answer"}
        }},
    })
}

/// What a call with no arguments answers (then the kits that are on now, see [`rules`]).
pub const RULES: &str = "Make your own: the rules.

Try these in order:
(a) Remix a kit first. Most asks are a kit kwant already has, with the person's own words: \"a Secret Santa for a book swap\" is a \
Secret Santa, and \"a pub quiz about poetry\" is a quiz. Pick the kit and call pocket_make with {\"action\": \"remix\", \"kit\": \
\"<kit>\", \"why\": \"<one line>\"}. Its answer names the tool that makes it and gives that kit's own rules. Make it with that tool, so \
the person gets the kit's normal card and checks.
(b) Only if no kit fits, because the app needs its own lists, fields or steps that no kit has, make a custom app from kwant's \
ready-made blocks. First check that the blocks can do the whole ask. They can't do sound, drawing, maps, photos, payments or sign-ins: \
if the ask needs one, name that part in the person's words, say \"kwant's building blocks can't do that part yet.\", offer the closest \
app the blocks can make, and go on only if the person wants it. When the blocks can do it all, tell the person \"None of kwant's \
ready-made apps fits this, so I'll make you a custom one from kwant's building blocks.\" Then:
1. Draft: {\"action\": \"draft\", \"spec\": {...}}, with the made/1 spec below. The answer gives the app's code and version 1. If the \
spec is refused, the answer is one sentence: fix that one thing and draft again. Give the code on every later draft, so it stays one app.
2. Check: {\"action\": \"check\", \"code\": \"<code>\", \"version\": <n>}. Pretend guests try every action on a copy. If it fails, fix \
what the report says, draft again with the code, and check the new version.
3. Publish: {\"action\": \"publish\", \"code\": \"<code>\", \"version\": <n>}, only after its check passed. The answer has the guest link.
Stop after 3 refused drafts or failed checks in a row. Tell the person in one plain line what you couldn't make, in their words, with \
no spec words (block, collection, version, code). If they ask you to try again, keep the same code, so it stays one app.

The made/1 spec:
{\"format\": \"made/1\", \"title\": \"<at most 80 characters>\", \"collections\": {...}, \"actions\": {...}, \"screens\": {...}}, and if \
needed \"secrets\", \"steps\", \"words\" (short texts by name), \"max_players\" (1 to 60) and \"reveal_at\" (a date like \
2026-12-18 or a time like 2026-12-18T19:00:00Z, at most a year away).
Names are lower-case letters, digits and _, starting with a letter, at most 24 characters.
- collections: 1 to 12, each {\"read\": R, \"write\": W, \"fields\": {\"<name>\": F}} with 1 to 12 fields.
  read: everyone (every guest sees every row), mine (each guest sees only their own), host (only the host), after_reveal (everyone, \
after the reveal).
  write: guest_one (one row per guest, replaced), guest_many (add \"max_per_guest\": 1 to 50), host, server (only the app writes it: \
the guesses of answer).
  F: {\"type\": \"text\", \"max\": 1-500}, {\"type\": \"int\", \"min\": a, \"max\": b}, {\"type\": \"choice\", \"of\": [2 to 20 \
options]}, {\"type\": \"bool\"}, {\"type\": \"time\"}, {\"type\": \"row\", \"of\": \"<collection>\"}.
- actions, only the ones the app needs:
  vote {\"collection\": c}: guests vote for a row of c (read everyone). Add \"count\": \"ranked\" for ranked votes, \"tally\": \
\"after_reveal\" to hide counts until the reveal.
  answer {\"collection\": c, \"against\": \"secrets.<group>\"}: guesses checked against a secret group; c has write server, read mine \
and a text field \"text\" (plus an int field \"q\", min 0, max items-1, when the group has more than one item).
  reveal {\"secrets\": [groups], \"collections\": [after_reveal collections]}. timer {\"seconds\": 5-3600}. turns {\"order\": \"join\" \
or \"shuffled\"}. draw {} (each guest draws another guest; needs 3 guests).
- secrets: {\"<group>\": [\"<text>\", ...]}. Nobody sees a secret until the reveal, so never write one anywhere else in the spec. \
The check can't spot a secret shorter than 4 letters or digits, so take extra care with those.
- steps: a list the host goes through with Next, each {\"say\": \"<line>\", \"open\": c, \"timer\": seconds, \"lock\": c, \"reveal\": \
true}.
- screens: {\"phone\": {\"blocks\": [...]}, \"screen\": {...}, \"remote\": {...}}: phone is what each guest sees, screen the big \
screen (it shows, never writes), remote the host's controls. Always give phone, and put everything guests do there. Until kwant shows this app's card \
in the chat, the person has no button for the remote or the big screen, so never promise them host buttons, a remote or a big screen. \
1 to 12 blocks each:
  say {\"type\": \"say\", \"text\": \"<up to 280>\"} or {\"type\": \"say\", \"from\": \"step\", \"size\": \"big\"}
  form {\"type\": \"form\", \"into\": c, \"fields\": [{\"name\": f, \"label\": \"<shown>\"}], \"submit\": \"<button>\", \
\"done\": \"<line after>\", \"noun\": [\"book\", \"books\"]}: one entry for every field of c, so c may only have text, int, choice \
or bool fields. An answer form has \"action\": \"answer\", goes on the phone, fills the answer collection and needs its field \
\"text\", plus \"q\" when that collection has one, so a guest can pick which item they answer.
  list {\"type\": \"list\", \"from\": c, \"show\": [1 to 3 fields], \"label\": \"<heading>\", \"empty\": \"<line>\", \"take_back\": true}
  board {\"type\": \"board\", \"from\": <the vote's collection>, \"show\": f, \"vote\": <the vote's collection again>, \"label\": \"<heading>\"}: \
the options and the votes.
  timer {\"type\": \"timer\"}, scores {\"type\": \"scores\", \"top\": 10}, turn {\"type\": \"turn\"}, reveal {\"type\": \"reveal\", \
\"secret\": <group>, \"show\": \"text\", \"hidden\": \"<line until then>\"}
  Every text is plain words: no links, no code.
Example, \"a shelf where everyone adds a book and votes for the next read\":
{\"format\": \"made/1\", \"title\": \"Book swap shelf\", \"collections\": {\"shelf\": {\"read\": \"everyone\", \"write\": \
\"guest_many\", \"max_per_guest\": 3, \"fields\": {\"title\": {\"type\": \"text\", \"max\": 80}}}}, \"actions\": {\"vote\": \
{\"collection\": \"shelf\"}}, \"screens\": {\"phone\": {\"blocks\": [{\"type\": \"form\", \"into\": \"shelf\", \"fields\": [{\"name\": \
\"title\", \"label\": \"Book title\"}], \"submit\": \"Add to the shelf\"}, {\"type\": \"board\", \"from\": \"shelf\", \
\"show\": \"title\", \"vote\": \"shelf\", \"label\": \"Vote for the next read\"}]}}}

Don't write code, HTML or scripts for a pocket app yourself, and never make two pockets for one ask.

Kits:";

/// [`RULES`], each kit on one line, and which ones are on now.
fn rules(on: &[&str]) -> String {
    let mut out = String::from(RULES);
    for (id, name, what) in KITS {
        if id == name {
            out.push_str(&format!("\n- {id}: {what}."));
        } else {
            out.push_str(&format!("\n- {id} ({name}): {what}."));
        }
    }
    out.push_str(&format!("\n\n{}", on_now(on)));
    out
}

/// The tool that makes `kit` from chat on this build, and that kit's own rules. `None`: this build
/// has no chat tool for it (queue, gather and wall on this base).
fn kit_tool(kit: &str) -> Option<(&'static str, String)> {
    match kit {
        crate::kits::quiz::KIT_ID => Some(("pocket_create", super::quizmaster_tools::template())),
        santa::ID => Some((super::santa_tool::TOOL, super::santa_tool::RULES.to_string())),
        desk::ID => Some((super::desk_tool::TOOL, super::desk_tool::RULES.to_string())),
        split::ID => Some((super::split_tool::TOOL, super::split_tool::RULES.to_string())),
        _ => None,
    }
}

/// The kits with a chat tool that are on now, in [`KITS`] order.
async fn kits_on(state: &AppState) -> Vec<&'static str> {
    let mut on = Vec::new();
    for (id, ..) in KITS {
        if kit_tool(id).is_some() && crate::pocket::enabled_for(&state.db, id).await {
            on.push(id);
        }
    }
    on
}

/// "On this kwant now: quiz (pocket_create), santa (santa_create)." or that none is.
fn on_now(on: &[&str]) -> String {
    if on.is_empty() {
        return "On this kwant now: no kit you can make from chat.".into();
    }
    let list: Vec<String> = on.iter().filter_map(|id| kit_tool(id).map(|(t, _)| format!("{id} ({t})"))).collect();
    format!("On this kwant now: {}.", list.join(", "))
}

fn name_of(kit: &str) -> &'static str {
    KITS.iter().find(|(id, ..)| *id == kit).map(|(_, n, _)| *n).unwrap_or("kit")
}

fn fail(msg: impl Into<String>) -> ToolResult {
    (msg.into(), true)
}

/// A string argument: `Ok(None)` when absent, null or blank.
fn str_arg<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.trim())),
        Some(_) => Err(format!("`{key}` must be a string.")),
    }
}

pub async fn call(state: &AppState, scope: &SelfScope, args: &Value) -> ToolResult {
    if !enabled(state).await {
        return fail("Making your own pocket apps is off on this kwant. Nothing was made.");
    }
    if !args.is_object() && !args.is_null() {
        return fail("The arguments must be a JSON object.");
    }
    let action = match str_arg(args, "action") {
        Ok(a) => a.map(str::to_ascii_lowercase),
        Err(e) => return fail(format!("{e} Nothing was made.")),
    };
    match action.as_deref() {
        Some(DRAFT) => draft(state, scope, args).await,
        Some(CHECK) => check(state, scope, args).await,
        Some(PUBLISH) => publish(state, scope, args).await,
        None | Some(REMIX) => remix(state, args).await,
        Some(_) => fail("pocket_make's actions are remix, draft, check and publish. Nothing was made."),
    }
}

/// Path (a): route to the kit that makes this (V1).
async fn remix(state: &AppState, args: &Value) -> ToolResult {
    let (action, kit, why) = match (str_arg(args, "action"), str_arg(args, "kit"), str_arg(args, "why")) {
        (Ok(a), Ok(k), Ok(w)) => (a, k, w),
        (Err(e), ..) | (_, Err(e), _) | (.., Err(e)) => return fail(format!("{e} Nothing was made.")),
    };
    if why.is_some_and(|w| w.chars().count() > WHY_MAX_CHARS) {
        return fail(format!("`why` is one line, at most {WHY_MAX_CHARS} characters. Nothing was made."));
    }
    let on = kits_on(state).await;
    let kit = match (action, kit) {
        (None, None) => return (rules(&on), false),
        (Some(_), Some(k)) => k.to_ascii_lowercase(),
        _ => return fail("A remix needs both action \"remix\" and kit. Call pocket_make with no arguments for the rules. Nothing was made."),
    };
    if kit == NONE {
        return (
            format!(
                "No kit fits, so nothing was made yet. First check that kwant's building blocks can do the whole ask (path (b) of the \
                 rules). If they can, tell the person, in one line: \"{CUSTOM_APP}\" Then call pocket_make with {{\"action\": \"draft\", \
                 \"spec\": {{...}}}} and a made/1 spec built only from the ready-made blocks, then check it and publish it. If they can't do \
                 part of it, name that part in the person's words, say \"{BLOCKS_CANT}\", offer the closest app they can make, and draft it \
                 only if the person says yes. Don't write code, and don't make it with another kit's tool unless the person picks that kit."
            ),
            false,
        );
    }
    if !KITS.iter().any(|(id, ..)| *id == kit) {
        let names: Vec<&str> = KITS.iter().map(|(id, ..)| *id).chain([NONE]).collect();
        return fail(format!("kit must be one of {}. Nothing was made.", names.join(", ")));
    }
    let name = name_of(&kit);
    let Some((next, kit_rules)) = kit_tool(&kit) else {
        return fail(format!(
            "kwant can't make a {name} from chat yet, so nothing was made. Tell the person plainly, and offer a kit that's on if one fits. {}",
            on_now(&on)
        ));
    };
    if !on.contains(&kit.as_str()) {
        return fail(format!(
            "The {name} kit is off on this kwant, so nothing was made. Tell the person plainly, and offer a kit that's on if one fits. {}",
            on_now(&on)
        ));
    }
    (
        format!(
            "Remix: make it as a {name} with {next}. Nothing was made yet. Call {next} next, with the person's own words in the kit's own \
             fields, and follow its rules below. Its card and checks come with it. Tell the person what you're making in their words (\"a \
             Secret Santa for your book swap\"), not \"remix\" or \"kit\".\n\n{kit_rules}"
        ),
        false,
    )
}

// ---- Path (b): draft, check, publish ----------------------------------------------------------

/// `spec`: an object, or a JSON text of one (some models send it as a string).
fn spec_arg(args: &Value) -> Result<Value, String> {
    let v = match args.get("spec") {
        None | Some(Value::Null) => return Err("A draft needs spec: the made/1 spec. Call pocket_make with no arguments for the rules.".into()),
        Some(Value::String(s)) => serde_json::from_str::<Value>(s).map_err(|_| "spec isn't valid JSON.".to_string())?,
        Some(v) => v.clone(),
    };
    if !v.is_object() {
        return Err("spec must be a JSON object.".into());
    }
    Ok(v)
}

fn version_arg(args: &Value) -> Result<i64, String> {
    match args.get("version") {
        Some(v) if v.as_i64().is_some_and(|n| n >= 1) => Ok(v.as_i64().unwrap_or(1)),
        Some(Value::String(s)) if s.trim().parse::<i64>().is_ok_and(|n| n >= 1) => Ok(s.trim().parse().unwrap_or(1)),
        _ => Err("Give version: the version number from draft's answer.".into()),
    }
}

/// A made pocket this bot owns, by `code`: its snapshot, or [`NOT_YOURS`] (also for a bad code,
/// another kit, another bot's pocket or one that's gone, so nothing tells them apart).
async fn owned(state: &AppState, scope: &SelfScope, code: &str) -> Result<std::sync::Arc<crate::pocket::Snapshot>, String> {
    if !crate::pocket::keys::valid_code(code) {
        return Err(NOT_YOURS.into());
    }
    match crate::pocket::snapshot(state, code).await {
        Ok(Some(s)) if s.row.kit == kits::MADE_ID && s.row.owner_kwant_id.as_deref() == Some(scope.kwant_id.as_str()) => Ok(s),
        _ => Err(NOT_YOURS.into()),
    }
}

/// `code` and `version`, both needed by check and publish, and the bot's own pocket.
async fn target(state: &AppState, scope: &SelfScope, args: &Value, action: &str) -> Result<(std::sync::Arc<crate::pocket::Snapshot>, i64), String> {
    let code = match str_arg(args, "code") {
        Ok(Some(c)) => c,
        Ok(None) => return Err(format!("A {action} needs code and version from draft's answer. Nothing was changed.")),
        Err(e) => return Err(format!("{e} Nothing was changed.")),
    };
    let version = version_arg(args).map_err(|e| format!("{e} Nothing was changed."))?;
    Ok((owned(state, scope, code).await?, version))
}

/// How a refused draft says to try again.
enum Retry<'a> {
    /// No code was given (or the new pocket was removed again).
    New,
    /// A code was given but isn't proven to be this bot's yet, so it isn't echoed (Mira F6).
    SameCode,
    /// The bot's own code, proven by [`owned`].
    Code(&'a str),
}

/// "Nothing was made: <the validator's sentence> Fix it and call pocket_make draft again."
fn refused_spec(msg: &str, retry: Retry) -> ToolResult {
    let again = match retry {
        Retry::New => "call pocket_make draft again".into(),
        Retry::SameCode => "call pocket_make draft again with the same code".into(),
        Retry::Code(c) => format!("call pocket_make draft again with code \"{c}\""),
    };
    fail(format!("Nothing was made: {msg} Fix that one thing and {again}."))
}

/// The codes of this owner's custom apps that are still open and have never had a live version.
async fn unpublished(state: &AppState, owner: &str) -> Vec<String> {
    let Ok(all) = state.db.pocket_list().await else { return Vec::new() };
    let mut out = Vec::new();
    for p in all.into_iter().filter(|p| p.kit == kits::MADE_ID && p.owner_kwant_id.as_deref() == Some(owner) && p.ended_at.is_none()) {
        if matches!(versions::list(state, &p.code).await, Ok((_, None))) {
            out.push(p.code);
        }
    }
    out
}

async fn draft(state: &AppState, scope: &SelfScope, args: &Value) -> ToolResult {
    let spec = match spec_arg(args) {
        Ok(s) => s,
        Err(e) => return fail(format!("{e} Nothing was made.")),
    };
    let code = match str_arg(args, "code") {
        Ok(c) => c,
        Err(e) => return fail(format!("{e} Nothing was made.")),
    };
    // Checked before anything is made, so a refused spec leaves nothing behind
    if let Err(m) = made_spec::validate(&spec) {
        return refused_spec(&m, if code.is_some() { Retry::SameCode } else { Retry::New });
    }
    let made_by = Some(scope.kwant_id.clone());
    let (code, new) = match code {
        Some(c) => match owned(state, scope, c).await {
            Ok(s) => (s.row.code.clone(), false),
            Err(e) => return fail(e),
        },
        None => {
            if state.db.get_kwant(&scope.kwant_id).await.ok().flatten().is_none() {
                return fail("Could not find your space. Nothing was made.");
            }
            let waiting = unpublished(state, &scope.kwant_id).await;
            if waiting.len() >= MAX_UNPUBLISHED {
                return fail(format!(
                    "Nothing was made: you have {} custom apps that were never published ({}). Carry on with one of them: call pocket_make draft with its code.",
                    waiting.len(),
                    waiting.join(", ")
                ));
            }
            let o = PocketOrigin::of(scope);
            let req = CreateRequest {
                kit: kits::MADE_ID.into(),
                spec: spec.clone(),
                owner_kwant_id: Some(o.kwant_id.clone()),
                opens_at: None,
                closes_at: None,
                origin: Some(crate::pocket::schedule::Origin { kwant_id: o.kwant_id, channel_id: o.channel_id, thread_id: o.thread_id }),
            };
            match crate::pocket::create(state, req).await {
                Ok((snap, _host_key)) => (snap.row.code.clone(), true),
                Err(e) => return refused_spec(&e.message, Retry::New),
            }
        }
    };
    let d = versions::Draft { spec, phone: None, screen: None, made_by };
    let version = match versions::draft(state, &code, d).await {
        Ok(v) => v,
        Err(e) => {
            // A first draft that can't be stored takes its new pocket with it
            if new {
                let _ = crate::pocket::delete(state, &code).await;
                return refused_spec(&e.message, Retry::New);
            }
            return refused_spec(&e.message, Retry::Code(&code));
        }
    };
    (
        format!(
            "Draft saved: version {version} of the custom app {code}. It isn't live yet, and nobody has its link. Next, call pocket_make \
             with {{\"action\": \"check\", \"code\": \"{code}\", \"version\": {version}}}. Don't tell the person it's ready until it's \
             published."
        ),
        false,
    )
}

async fn check(state: &AppState, scope: &SelfScope, args: &Value) -> ToolResult {
    let (snap, version) = match target(state, scope, args, CHECK).await {
        Ok(t) => t,
        Err(e) => return fail(e),
    };
    let code = snap.row.code.clone();
    let row = match state.db.pocket_app_version(&code, version).await {
        Ok(Some(r)) => r,
        _ => return fail(format!("The custom app {code} has no version {version}. Nothing was changed.")),
    };
    let publish_next = format!("{{\"action\": \"publish\", \"code\": \"{code}\", \"version\": {version}}}");
    match row.state.as_str() {
        versions::DRAFT => {}
        versions::PASSED => return (format!("Version {version} passed its check already. Next, call pocket_make with {publish_next}."), false),
        versions::LIVE => return (format!("Version {version} is live already. Nothing was changed."), false),
        _ => {
            return fail(format!(
                "Version {version} can't be checked again: it failed its check, was replaced or didn't finish. Fix the spec, call \
                 pocket_make draft with code \"{code}\", and check the new version."
            ))
        }
    }
    if let Err(e) = versions::set_check(state, &code, version, versions::CHECKING, None).await {
        return fail(format!("The check couldn't start: {} Nothing was changed.", e.message));
    }
    let spec: Value = serde_json::from_str(&row.spec).unwrap_or(Value::Null);
    let result = match made_spec::validate(&spec) {
        Err(m) => Err(m),
        Ok(()) => dry_run::run(state, &spec).await,
    };
    match result {
        Ok(done) => {
            let report = format!("Dry run passed: {}.", done.join(", "));
            if let Err(e) = versions::set_check(state, &code, version, versions::PASSED, Some(&report)).await {
                return fail(format!("The check ran but couldn't be saved: {} Check again.", e.message));
            }
            (
                format!(
                    "Check passed for version {version}: pretend guests tried {} and nothing was refused, and no secret showed before \
                     the reveal. Next, call pocket_make with {publish_next}.",
                    done.join(", ")
                ),
                false,
            )
        }
        Err(report) => {
            if let Err(e) = versions::set_check(state, &code, version, versions::FAILED, Some(&report)).await {
                tracing::warn!("pocket_make check: saving the failed check: {}", e.message);
            }
            fail(format!(
                "Check failed for version {version}: {report} Nothing is live. Fix that in the spec, call pocket_make draft with code \
                 \"{code}\", then check the new version."
            ))
        }
    }
}

async fn publish(state: &AppState, scope: &SelfScope, args: &Value) -> ToolResult {
    let (snap, version) = match target(state, scope, args, PUBLISH).await {
        Ok(t) => t,
        Err(e) => return fail(e),
    };
    let code = snap.row.code.clone();
    if let Err(e) = versions::go_live(state, &code, version).await {
        let why = match e.code {
            "not_passed" => format!("version {version} hasn't passed its check. Call pocket_make check with code \"{code}\" and version {version} first."),
            "no_such_version" => format!("the custom app {code} has no version {version}."),
            _ => e.message.clone(),
        };
        return fail(format!("Nothing was published: {why}"));
    }
    let snap = match crate::pocket::snapshot(state, &code).await {
        Ok(Some(s)) => s,
        _ => snap,
    };
    let join = super::santa_tool::santa_join(&crate::pocket::address::join(state, &snap).await);
    super::santa_tool::remember_join(&code, join.clone());
    (published_text(&code, &snap.row.title, version, join.as_ref()), false)
}

/// The answer to a publish: the link the way the kit tools give it (desk_tool's `made_text`).
fn published_text(code: &str, title: &str, version: i64, join: Option<&Value>) -> String {
    let link = join.and_then(|j| j["anywhere_url"].as_str().or(j["wifi_url"].as_str()));
    const TELL: &str = "Tell the person in two or three lines what guests can do in it, in their words, and give them the link.";
    let link_lines = match (link, join.map(|j| j["mode"].as_str() == Some("wifi"))) {
        (Some(u), Some(true)) => format!(
            "Guest link: {u}\nIt works only for phones on the same Wi-Fi as this computer. For guests elsewhere, kwant needs an address \
             that stays the same: the person's own https address or Tailscale Funnel.\n{TELL}"
        ),
        (Some(u), _) => format!("Guest link: {u}\n{TELL}"),
        (None, _) => "No guest link works on this kwant yet, so guests can't open the app. Tell the person in one line that it's made but \
                      can't be shared until kwant can be reached on the same Wi-Fi or has an address that stays the same (their own https \
                      address or Tailscale Funnel). Don't write a link yourself, and don't call it ready."
            .into(),
    };
    format!("Published: \"{title}\" (custom app {code}, version {version}) is live.\n{link_lines}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kit_is_a_real_kit_and_only_four_have_a_chat_tool() {
        for (id, ..) in KITS {
            assert!(kits::kit(id).is_some(), "{id} is a kit");
            assert_ne!(id, kits::MADE_ID);
        }
        let with_tool: Vec<&str> = KITS.iter().map(|(id, ..)| *id).filter(|id| kit_tool(id).is_some()).collect();
        assert_eq!(with_tool, ["quiz", "santa", "desk", "split"]);
    }

    #[test]
    fn the_rules_name_the_order_and_every_kit() {
        let r = rules(&["quiz", "santa"]);
        assert!(r.find("(a) Remix a kit first").unwrap() < r.find("(b) Only if no kit fits").unwrap(), "{r}");
        assert!(r.contains(CUSTOM_APP), "{r}");
        for (id, ..) in KITS {
            assert!(r.contains(&format!("\n- {id}")), "{id} in {r}");
        }
        assert!(r.ends_with("On this kwant now: quiz (pocket_create), santa (santa_create)."), "{r}");
        assert!(rules(&[]).ends_with("On this kwant now: no kit you can make from chat."));
    }

    #[test]
    fn the_rules_explain_path_b_and_every_block() {
        assert!(RULES.contains(BLOCKS_CANT), "{RULES}");
        for a in [DRAFT, CHECK, PUBLISH] {
            assert!(RULES.contains(&format!("{{\"action\": \"{a}\"")), "{a} in {RULES}");
        }
        for b in crate::pocket::made::blocks::BLOCK_TYPES {
            assert!(RULES.contains(&format!("{{\"type\": \"{b}\"")), "block {b} in {RULES}");
        }
        for r in ["everyone", "mine", "host", "after_reveal", "guest_one", "guest_many", "server"] {
            assert!(RULES.contains(r), "{r} in {RULES}");
        }
        assert!(!RULES.contains("can't make a custom app"), "{RULES}");
        // Decide what the blocks can't do before promising the custom app (Mira F1)
        assert!(RULES.find(BLOCKS_CANT).unwrap() < RULES.find(CUSTOM_APP).unwrap(), "{RULES}");
        assert!(RULES.contains("never promise them host buttons, a remote or a big screen"), "{RULES}");
    }

    #[test]
    fn the_shelf_example_in_the_rules_passes_the_validator() {
        let at = RULES.find("{\"format\": \"made/1\", \"title\": \"Book swap shelf\"").expect("the shelf example");
        let tail = &RULES[at..];
        let end = tail.find("\n\n").unwrap_or(tail.len());
        let spec: Value = serde_json::from_str(&tail[..end].replace('\n', "")).expect("the example is JSON");
        made_spec::validate(&spec).expect("the example is a valid made/1 spec");
    }

    #[test]
    fn spec_and_version_arguments() {
        assert!(spec_arg(&json!({"spec": {"format": "made/1"}})).is_ok());
        assert_eq!(spec_arg(&json!({"spec": "{\"format\": \"made/1\"}"})).unwrap()["format"], "made/1");
        assert_eq!(spec_arg(&json!({"spec": "{nope"})).unwrap_err(), "spec isn't valid JSON.");
        assert_eq!(spec_arg(&json!({"spec": [1]})).unwrap_err(), "spec must be a JSON object.");
        assert!(spec_arg(&json!({})).unwrap_err().starts_with("A draft needs spec"));
        assert_eq!(version_arg(&json!({"version": 2})), Ok(2));
        assert_eq!(version_arg(&json!({"version": " 3 "})), Ok(3));
        for bad in [json!({}), json!({"version": 0}), json!({"version": -1}), json!({"version": 1.5}), json!({"version": "x"})] {
            assert!(version_arg(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_published_answer_gives_the_link_like_the_kit_tools() {
        let any = json!({"mode": "anywhere", "anywhere_url": "https://a.example/p/ABC"});
        let t = published_text("ABC", "Shelf", 1, Some(&any));
        assert!(t.ends_with("Guest link: https://a.example/p/ABC\nTell the person in two or three lines what guests can do in it, in their words, and give them the link."), "{t}");
        let wifi = json!({"mode": "wifi", "wifi_url": "http://192.168.1.2:8790/p/ABC"});
        let t = published_text("ABC", "Shelf", 2, Some(&wifi));
        assert!(t.contains("Guest link: http://192.168.1.2:8790/p/ABC\nIt works only for phones on the same Wi-Fi") && t.contains("Tailscale Funnel"), "{t}");
        let t = published_text("ABC", "Shelf", 1, None);
        assert!(t.contains("No guest link works on this kwant yet") && t.ends_with("Don't write a link yourself, and don't call it ready."), "{t}");
        assert!(!t.contains("give them the link"), "no link to give (Mira F3): {t}");
        assert!(t.starts_with("Published: \"Shelf\" (custom app ABC, version 1) is live."), "{t}");
    }
}
