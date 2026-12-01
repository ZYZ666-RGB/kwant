//! The `made` kit (pa12 "Make your own", L2): a pocket a bot made from a `made/1` spec
//! ([`spec`]). Plan and security review: autonomy/pocket-apps/pa12/plan.md section 1 and
//! security-review.md. It runs only while `pocket_make` is on as well as `pocket_apps`
//! (`super::Switch`, pa12 L1).
//!
//! L2 is the data part: collections of rows with one read rule and one write rule each
//! ([`collections`]), the guest and host action `put`, and the guest action `take_back`. L4 adds
//! the other server actions ([`actions`]: answer, vote, draw, timer, lock, turns, reveal, step,
//! adjust); the app document and its versions come in L5. L7 adds [`secrets`]: the scan for the
//! spec's secrets in any text, the redacted spec the builder sees, and the check that no public
//! string of the spec gives a secret away.
//!
//! Every viewer gets only its own view, built on the box from the read rules. `secrets` is in the
//! spec only: no view, lobby or summary reads it, and the kit state never copies it.

pub mod actions;
pub mod blocks;
pub mod collections;
pub mod dry_run;
pub mod lint;
pub mod secrets;
pub mod spec;
pub mod versions;

use super::kits::{Kit, KitCtx, KitError, KitRules, Player, Retention, Viewer, DEFAULT_MAX_PLAYERS, MADE_ID};
use super::words;
use serde_json::{json, Map, Value};

/// `after_date` keeps the data until 7 days after `reveal_at`.
const DATE_FIELDS: &[&str] = &["reveal_at"];
const RETENTION_DAYS: i64 = 7;

pub struct Made;

/// L2's `put`/`take_back`, then [`actions::GUEST`].
pub const GUEST_ACTIONS: &[&str] = &["put", "take_back", "answer", "vote"];
/// L2's `put`, then [`actions::HOST`].
pub const HOST_ACTIONS: &[&str] = &["put", "draw", "timer_start", "timer_stop", "lock", "unlock", "turn_next", "turn_skip", "reveal", "step", "adjust"];

/// The spec's `words`, each cleaned as the validator checked it; one that no longer passes is left out.
fn clean_words(spec: &Value) -> Value {
    let mut out = Map::new();
    if let Some(w) = spec["words"].as_object() {
        for (k, v) in w {
            if let Some(t) = v.as_str().and_then(|s| words::clean_text(s, spec::WORD_MAX).ok()) {
                out.insert(k.clone(), json!(t));
            }
        }
    }
    Value::Object(out)
}

/// The action by name, unchecked for size ([`Made::act`] checks that).
fn act(ctx: &mut KitCtx, state: &mut Value, actor: &Viewer, name: &str, body: &Value) -> Result<(), KitError> {
    match name {
        "put" => collections::put(ctx, state, actor, body),
        "take_back" => collections::take_back(ctx, state, actor, body),
        "answer" => actions::answer(ctx, state, actor, body),
        "vote" => actions::vote(ctx, state, actor, body),
        // The core lets only the host send these (HOST_ACTIONS)
        "draw" => actions::draw(ctx, state, body),
        "timer_start" => actions::timer_start(ctx, state, body),
        "timer_stop" => actions::timer_stop(ctx, state, body),
        "lock" => actions::lock(ctx, state, body, true),
        "unlock" => actions::lock(ctx, state, body, false),
        "turn_next" => actions::turn(ctx, state, body, false),
        "turn_skip" => actions::turn(ctx, state, body, true),
        "reveal" => actions::reveal(ctx, state, body),
        "step" => actions::step(ctx, state, body),
        "adjust" => actions::adjust(ctx, state, body),
        _ => Err(KitError::BadInput(format!("unknown action {name}"))),
    }
}

impl Kit for Made {
    fn id(&self) -> &'static str {
        MADE_ID
    }

    fn rules(&self, spec: &Value) -> KitRules {
        let retention = match spec["retention"].as_str() {
            Some("at_end") => Retention::AtEnd,
            Some("after_date") => Retention::AfterDate { fields: DATE_FIELDS, days: RETENTION_DAYS },
            _ => Retention::AfterEnd { days: RETENTION_DAYS },
        };
        let max_players = spec["max_players"].as_u64().map_or(DEFAULT_MAX_PLAYERS, |n| (n as usize).clamp(1, DEFAULT_MAX_PLAYERS));
        KitRules { retention, needs_pin: false, max_players, guest_actions: GUEST_ACTIONS, host_actions: HOST_ACTIONS }
    }

    fn validate_spec(&self, spec: &Value) -> Result<(), String> {
        spec::validate(spec)
    }

    /// The title as the validator checked it: no invisible or direction characters, no links.
    fn title(&self, spec: &Value) -> String {
        spec["title"].as_str().and_then(|s| words::clean_text(s, spec::TITLE_MAX).ok()).unwrap_or_default()
    }

    fn init(&self, _spec: &Value) -> Value {
        json!({ "rows": {}, "locked": {}, "revealed": false, "secrets_shown": [], "timer": null, "turn": null, "step": null, "draw": null, "ballots": {}, "vote_locked": false, "adjust": [] })
    }

    fn on_join(&self, ctx: &mut KitCtx, state: &mut Value, player: &Player) {
        actions::on_join(ctx, state, player);
    }

    fn may_remove(&self, _ctx: &KitCtx, state: &Value, _player_id: &str) -> Result<(), KitError> {
        actions::may_remove(state)
    }

    fn on_remove(&self, _ctx: &mut KitCtx, state: &mut Value, player_id: &str) {
        collections::forget(state, player_id);
        actions::forget(state, player_id);
    }

    /// The action, then L6's state cap: a state over [`spec::MAX_STATE_BYTES`] is a 409 `full`.
    /// The core saves a kit's state only on `Ok`, so nothing of that action is kept.
    fn act(&self, ctx: &mut KitCtx, state: &mut Value, actor: &Viewer, name: &str, body: &Value) -> Result<(), KitError> {
        act(ctx, state, actor, name, body)?;
        if collections::json_len(state) > spec::MAX_STATE_BYTES {
            return Err(KitError::Coded { status: 409, code: "full", message: spec::STATE_FULL.into(), extra: json!({ "max_bytes": spec::MAX_STATE_BYTES }) });
        }
        Ok(())
    }

    /// A timer that ran out locks its collection, and `reveal_at` passing is the full reveal
    /// (the `after_reveal` rows and the reveal's secret groups), so open sockets get them.
    fn tick(&self, ctx: &mut KitCtx, state: &mut Value) -> bool {
        actions::tick(ctx, state)
    }

    fn view(&self, ctx: &KitCtx, state: &Value, viewer: &Viewer) -> Value {
        let players: Vec<Value> = ctx.players.iter().map(|p: &Player| json!({ "id": p.id, "name": p.name, "avatar": p.avatar })).collect();
        let mut out = json!({
            "title": self.title(ctx.spec),
            "words": clean_words(ctx.spec),
            "collections": collections::view(ctx.spec, state, viewer, ctx.now),
            "players": players,
        });
        // revealed, step, timer, turn, scores, vote and draw, each per viewer (actions.rs)
        if let Some(o) = out.as_object_mut() {
            o.extend(actions::view_parts(ctx.spec, state, ctx.players, viewer, ctx.now));
        }
        // L6: at most the newest 200 rows a list and 64 KB in all, with true counts
        collections::bound(&mut out, state);
        out
    }

    /// Before joining: the title, the words and how many rows each `everyone` collection has.
    fn lobby(&self, ctx: &KitCtx, state: &Value) -> Value {
        json!({
            "title": self.title(ctx.spec),
            "words": clean_words(ctx.spec),
            "counts": collections::counts(ctx.spec, state, |c| c.read == "everyone"),
        })
    }

    /// The person's card: how many rows each collection has, nothing else.
    fn host_summary(&self, ctx: &KitCtx, state: &Value) -> Value {
        json!({ "counts": collections::counts(ctx.spec, state, |_| true) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};

    /// A month ahead: inside the validator's year, and after every `Utc::now()` in these tests.
    fn reveal_at() -> chrono::DateTime<Utc> {
        let t = Utc::now() + Duration::days(30);
        chrono::DateTime::from_timestamp(t.timestamp() - t.timestamp() % 86_400, 0).unwrap()
    }

    fn spec() -> Value {
        json!({
            "format": "made/1",
            "title": "Book swap",
            "reveal_at": reveal_at().to_rfc3339(),
            "collections": {
                "shelf": { "read": "everyone", "write": "guest_many", "max_per_guest": 2,
                           "fields": { "title": {"type":"text","max":20} } },
                "guesses": { "read": "mine", "write": "guest_one", "fields": { "text": {"type":"text","max":50} } },
                "notes": { "read": "host", "write": "guest_one", "fields": { "line": {"type":"text","max":50} } },
                "picks": { "read": "after_reveal", "write": "guest_one", "fields": { "pick": {"type":"row","of":"shelf"} } },
                "board": { "read": "everyone", "write": "host", "fields": { "n": {"type":"int","min":0,"max":9}, "on": {"type":"bool"}, "at": {"type":"time"} } },
                "tally": { "read": "everyone", "write": "server", "fields": { "n": {"type":"int","min":0,"max":9} } }
            },
            "secrets": { "answers": ["moby-dick-secret"] }
        })
    }

    fn players() -> Vec<Player> {
        ["a", "b"].iter().map(|id| Player { id: id.to_string(), name: id.to_uppercase(), avatar: "cat".into(), team: None, joined_at: Utc::now() }).collect()
    }

    fn put(ctx: &mut KitCtx, st: &mut Value, who: &Viewer, coll: &str, values: Value) -> Result<(), KitError> {
        Made.act(ctx, st, who, "put", &json!({ "collection": coll, "values": values }))
    }

    #[test]
    fn put_follows_each_write_rule_and_field_type() {
        let (spec, ps) = (spec(), players());
        assert_eq!(Made.validate_spec(&spec), Ok(()));
        let mut ctx = KitCtx::new(&spec, &ps, Utc::now());
        let mut st = Made.init(&spec);
        let (a, b, host) = (Viewer::Guest("a".into()), Viewer::Guest("b".into()), Viewer::Host);
        // guest_one overwrites, keeping the row id
        put(&mut ctx, &mut st, &a, "guesses", json!({ "text": "first" })).unwrap();
        let id = st["rows"]["guesses"][0]["id"].clone();
        put(&mut ctx, &mut st, &a, "guesses", json!({ "text": "  second   try " })).unwrap();
        assert_eq!(st["rows"]["guesses"].as_array().unwrap().len(), 1);
        assert_eq!((st["rows"]["guesses"][0]["id"].clone(), st["rows"]["guesses"][0]["values"]["text"].clone()), (id, json!("second try")));
        // guest_many caps at max_per_guest, per guest
        put(&mut ctx, &mut st, &a, "shelf", json!({ "title": "Emma" })).unwrap();
        put(&mut ctx, &mut st, &a, "shelf", json!({ "title": "Ulysses" })).unwrap();
        assert!(matches!(put(&mut ctx, &mut st, &a, "shelf", json!({ "title": "Third" })), Err(KitError::NotNow(m)) if m.contains("at most 2")));
        put(&mut ctx, &mut st, &b, "shelf", json!({ "title": "Beloved" })).unwrap();
        // host is the host's only; server refuses everyone
        assert!(matches!(put(&mut ctx, &mut st, &a, "board", json!({ "n": 1, "on": true, "at": "2026-12-18" })), Err(KitError::NotNow(_))));
        put(&mut ctx, &mut st, &host, "board", json!({ "n": 1, "on": true, "at": "2026-12-18" })).unwrap();
        assert_eq!(st["rows"]["board"][0]["values"]["at"], "2026-12-18T23:59:59Z");
        assert_eq!(st["rows"]["board"][0]["owner"], collections::HOST_OWNER);
        for who in [&a, &host] {
            assert!(matches!(put(&mut ctx, &mut st, who, "tally", json!({ "n": 1 })), Err(KitError::NotNow(m)) if m.contains("only the app itself")));
        }
        // field types
        for (coll, values, want) in [
            ("board", json!({ "n": 10, "on": true, "at": "2026-12-18" }), "n: send a whole number from 0 to 9."),
            ("board", json!({ "n": 1.5, "on": true, "at": "2026-12-18" }), "n: send a whole number from 0 to 9."),
            ("board", json!({ "n": 1, "on": "yes", "at": "2026-12-18" }), "on: send true or false."),
            ("board", json!({ "n": 1, "on": true, "at": "soon" }), "at: send a date"),
            ("board", json!({ "n": 1, "on": true }), "at: fill this in."),
            ("board", json!({ "n": 1, "on": true, "at": "2026-12-18", "x": 1 }), "\"board\" has no field called \"x\"."),
            ("nope", json!({}), "There's no collection called \"nope\"."),
        ] {
            match put(&mut ctx, &mut st, &host, coll, values) {
                Err(KitError::BadInput(m)) => assert!(m.starts_with(want), "want {want:?}, got {m:?}"),
                other => panic!("{coll}: {other:?}"),
            }
        }
        assert!(matches!(put(&mut ctx, &mut st, &a, "shelf", json!({ "title": "x".repeat(21) })), Err(KitError::BadInput(m)) if m.contains("at most 20")));
        // a row field: an existing visible row only
        let shelf_id = st["rows"]["shelf"][2]["id"].as_str().unwrap().to_string();
        put(&mut ctx, &mut st, &a, "picks", json!({ "pick": shelf_id })).unwrap();
        assert!(matches!(put(&mut ctx, &mut st, &a, "picks", json!({ "pick": "r_0000000000000000" })), Err(KitError::BadInput(m)) if m.contains("no such row")));
    }

    #[test]
    fn take_back_deletes_only_the_guests_own_row_and_says_the_same_otherwise() {
        let (spec, ps) = (spec(), players());
        let mut ctx = KitCtx::new(&spec, &ps, Utc::now());
        let mut st = Made.init(&spec);
        let (a, b) = (Viewer::Guest("a".into()), Viewer::Guest("b".into()));
        put(&mut ctx, &mut st, &a, "guesses", json!({ "text": "mine" })).unwrap();
        let id = st["rows"]["guesses"][0]["id"].as_str().unwrap().to_string();
        fn back(ctx: &mut KitCtx, st: &mut Value, who: &Viewer, id: &str) -> Result<(), KitError> {
            Made.act(ctx, st, who, "take_back", &json!({ "collection": "guesses", "id": id }))
        }
        let theirs = back(&mut ctx, &mut st, &b, &id).unwrap_err();
        let missing = back(&mut ctx, &mut st, &b, "r_nope").unwrap_err();
        assert_eq!(theirs, missing, "another guest's row answers like a missing one");
        back(&mut ctx, &mut st, &a, &id).unwrap();
        assert_eq!(st["rows"]["guesses"], json!([]));
    }

    #[test]
    fn the_reveal_flips_at_reveal_at_and_removed_guests_rows_go() {
        let (spec, ps) = (spec(), players());
        let before = reveal_at() - Duration::minutes(1);
        let mut ctx = KitCtx::new(&spec, &ps, before);
        let mut st = Made.init(&spec);
        assert!(!Made.tick(&mut ctx, &mut st));
        let mut later = KitCtx::new(&spec, &ps, before + Duration::minutes(2));
        assert!(Made.tick(&mut later, &mut st) && !Made.tick(&mut later, &mut st), "once");
        assert_eq!(st["revealed"], true);
        put(&mut later, &mut st, &Viewer::Guest("a".into()), "guesses", json!({ "text": "bye" })).unwrap();
        Made.on_remove(&mut later, &mut st, "a");
        assert_eq!(st["rows"]["guesses"], json!([]));
    }

    #[test]
    fn the_title_guests_see_has_no_invisible_or_direction_characters_or_links() {
        let mut spec = spec();
        spec["title"] = json!("Book\u{202E} swap\u{200B} https://evil.example/x  night");
        assert_eq!(Made.validate_spec(&spec), Ok(()));
        let ps = players();
        let ctx = KitCtx::new(&spec, &ps, Utc::now());
        assert_eq!(Made.title(&spec), "Book swap night");
        let st = Made.init(&spec);
        for out in [Made.view(&ctx, &st, &Viewer::Guest("a".into())), Made.lobby(&ctx, &st)] {
            assert_eq!(out["title"], "Book swap night");
        }
    }

    #[test]
    fn a_hand_made_row_with_odd_state_never_panics_and_shows_nothing_private() {
        let ps = players();
        for spec in [json!({}), json!({ "collections": 3 }), spec()] {
            for st in [json!({}), json!(null), json!({ "rows": [] }), json!({ "rows": { "guesses": "x" } })] {
                let ctx = KitCtx::new(&spec, &ps, Utc::now());
                for v in [Viewer::Guest("a".into()), Viewer::Host, Viewer::BigScreen] {
                    let out = Made.view(&ctx, &st, &v).to_string();
                    assert!(!out.contains("moby-dick-secret"), "{out}");
                }
                assert!(!Made.lobby(&ctx, &st).to_string().contains("moby"));
                assert!(!Made.host_summary(&ctx, &st).to_string().contains("moby"));
            }
        }
    }
}
