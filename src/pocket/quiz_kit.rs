//! The Quiz kit (pa2, `crate::kits::quiz`) as a Pocket core kit (pa3b): the `QuizPocket` adapter
//! pa2/impl.md "Registering with pa1" describes. Every call restores the game from the spec and
//! the saved JSON, runs it, and hands the new JSON back for the core to save.
//!
//! The judge's verdicts come in through [`Kit::judge`], which the core calls only from
//! `pocket::judge` (server side, the live judge in `server::quizmaster_live`): no guest or host
//! route reaches it, and the kit itself refuses a judge verdict on anything but a near miss.

use super::kits::{Kit, KitCtx, KitError, KitRules, Player, Retention, Viewer};
use crate::kits::quiz::engine::QuizGame;
use crate::kits::quiz::validate::{CLASS_MAX_PLAYERS, MAX_PLAYERS};
use crate::kits::quiz::{validate, QuizKit, ACTIONS, KIT_ID};
use crate::kits::{self as qk, ActionError, Actor, Kit as _, Role};
use chrono::Utc;
use serde_json::{json, Value};

pub struct QuizPocket;

/// Guest and host action names, as `ACTIONS` lists them by role (a unit test keeps them equal).
const GUEST_ACTIONS: &[&str] = &["answer", "team"];
const HOST_ACTIONS: &[&str] = &["start", "next", "pause", "resume", "end", "judge", "adjust", "remove"];
/// The chat's results card takes at most this many lines.
const MAX_RESULT_LINES: usize = 12;
/// What a class quiz says before anyone types (plan rules 9 and 11; Mira checks the copy).
pub const CLASS_NOTICE: &str = "First names or nicknames only. Everything about players is deleted when the quiz ends. Nothing is shared.";

/// pa11: `settings.class: true` makes a class quiz. Read straight from the JSON so a spec that
/// doesn't validate (never saved) can't make it one by accident.
pub fn is_class(spec: &Value) -> bool {
    spec["settings"]["class"].as_bool() == Some(true)
}

fn kit_error(e: ActionError) -> KitError {
    match e {
        ActionError::BadInput(_) | ActionError::UnknownAction(_) | ActionError::NotAllowed(_) => KitError::BadInput(e.to_string()),
        ActionError::WrongPhase(_) | ActionError::TooLate | ActionError::Full(_) | ActionError::Removed | ActionError::UnknownPlayer => {
            KitError::NotNow(e.to_string())
        }
    }
}

fn quiz_viewer(v: &Viewer) -> qk::Viewer {
    match v {
        Viewer::Guest(id) => qk::Viewer::Guest(id.clone()),
        Viewer::Host => qk::Viewer::Host,
        Viewer::BigScreen => qk::Viewer::BigScreen,
    }
}

/// The running game, or `None` when the saved state doesn't read (never expected: the core saved
/// it). Views then show nothing and actions say so.
fn restore(spec: &Value, state: &Value) -> Option<QuizGame> {
    let spec = validate::parse(&spec.to_string()).ok()?;
    QuizGame::restore(spec, state).ok()
}

fn restore_or_err(spec: &Value, state: &Value) -> Result<QuizGame, KitError> {
    restore(spec, state).ok_or_else(|| KitError::NotNow("this quiz's saved state doesn't read".into()))
}

impl QuizPocket {
    /// Runs one action as `actor` and writes the game back into `state`.
    fn run(ctx: &KitCtx, state: &mut Value, actor: &Actor, name: &str, body: &Value) -> Result<(), KitError> {
        let mut g = restore_or_err(ctx.spec, state)?;
        g.act(actor, name, body, ctx.now).map_err(kit_error)?;
        *state = g.save();
        Ok(())
    }

    /// The near misses waiting for the judge, as the host view lists them.
    pub fn pending(spec: &Value, state: &Value) -> Value {
        restore(spec, state).map_or(json!([]), |g| json!(g.pending_judgements()))
    }
}

impl Kit for QuizPocket {
    fn id(&self) -> &'static str {
        KIT_ID
    }
    fn name(&self) -> &'static str {
        "Quiz"
    }

    /// The normal quiz keeps guest data 7 days after the end; a class quiz (pa11) keeps nothing
    /// once it ends.
    fn rules(&self, spec: &Value) -> KitRules {
        let days = match QuizKit::INFO.retention {
            qk::Retention::AfterEnd { days } => i64::from(days),
            _ => 7,
        };
        let retention = if is_class(spec) { Retention::AtEnd } else { Retention::AfterEnd { days } };
        let max = spec["settings"]["max_players"].as_u64().map_or(QuizKit::INFO.max_players as usize, |n| n as usize);
        KitRules {
            retention,
            needs_pin: QuizKit::INFO.needs_pin,
            max_players: max.clamp(1, self.player_ceiling(spec)),
            guest_actions: GUEST_ACTIONS,
            host_actions: HOST_ACTIONS,
        }
    }

    /// 60, or 120 for a class quiz (which then gets no quick link: the core checks).
    fn player_ceiling(&self, spec: &Value) -> usize {
        if is_class(spec) {
            CLASS_MAX_PLAYERS as usize
        } else {
            MAX_PLAYERS as usize
        }
    }

    fn first_names_only(&self, spec: &Value) -> bool {
        is_class(spec)
    }

    fn notice(&self, spec: &Value) -> Option<&'static str> {
        is_class(spec).then_some(CLASS_NOTICE)
    }

    fn validate_spec(&self, spec: &Value) -> Result<(), String> {
        QuizKit.validate(&spec.to_string()).map_err(|p| p.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("\n"))
    }

    fn init(&self, spec: &Value) -> Value {
        let seed = uuid::Uuid::new_v4().as_u64_pair().0;
        QuizKit.start(&spec.to_string(), seed, Utc::now()).map_or(Value::Null, |g| g.save())
    }

    fn on_join(&self, ctx: &mut KitCtx, state: &mut Value, player: &Player) {
        let Some(mut g) = restore(ctx.spec, state) else { return };
        if g.join(&player.id, &player.name, ctx.now).is_err() {
            return;
        }
        g.set_avatar(&player.id, &player.avatar);
        if let Some(team) = &player.team {
            // A team the kit refuses (full, or teams are off) leaves the player without one
            let _ = g.act(&Actor::Guest(player.id.clone()), "team", &json!({ "name": team }), ctx.now);
        }
        *state = g.save();
    }

    fn on_remove(&self, ctx: &mut KitCtx, state: &mut Value, player_id: &str) {
        let _ = Self::run(ctx, state, &Actor::Host, "remove", &json!({ "player": player_id }));
    }

    fn act(&self, ctx: &mut KitCtx, state: &mut Value, actor: &Viewer, name: &str, body: &Value) -> Result<(), KitError> {
        let actor = match actor {
            Viewer::Guest(id) => Actor::Guest(id.clone()),
            Viewer::Host => Actor::Host,
            Viewer::BigScreen => return Err(KitError::BadInput("the big screen sends no actions".into())),
        };
        Self::run(ctx, state, &actor, name, body)
    }

    fn judge(&self, ctx: &mut KitCtx, state: &mut Value, body: &Value) -> Result<(), KitError> {
        Self::run(ctx, state, &Actor::Judge, "judge", body)
    }

    fn tick(&self, ctx: &mut KitCtx, state: &mut Value) -> bool {
        let Some(mut g) = restore(ctx.spec, state) else { return false };
        if !g.tick(ctx.now) {
            return false;
        }
        *state = g.save();
        true
    }

    fn view(&self, ctx: &KitCtx, state: &Value, viewer: &Viewer) -> Value {
        let Some(mut g) = restore(ctx.spec, state) else { return Value::Null };
        // A game saved before players kept their creature: take it from the pocket's player rows
        for p in ctx.players {
            if g.player(&p.id).is_some_and(|q| q.avatar.is_none()) {
                g.set_avatar(&p.id, &p.avatar);
            }
        }
        qk::KitGame::view(&g, &quiz_viewer(viewer), ctx.now)
    }

    fn lobby(&self, ctx: &KitCtx, state: &Value) -> Value {
        restore(ctx.spec, state).map_or(Value::Null, |g| qk::KitGame::lobby(&g))
    }

    /// Counts only: the phase, players still in, answers in for the open question, near misses
    /// waiting.
    fn host_summary(&self, ctx: &KitCtx, state: &Value) -> Value {
        let Some(g) = restore(ctx.spec, state) else { return json!({}) };
        let v = qk::KitGame::view(&g, &qk::Viewer::Host, ctx.now);
        json!({
            "phase": v["phase"],
            "players": g.leaderboard().len(),
            "answered": v["answered"]["count"],
            "pending": g.pending_judgements().len(),
        })
    }

    fn finished(&self, state: &Value) -> bool {
        state["phase"] == json!("final")
    }

    /// Teams mode: one line per team (its name). Solo: one line per player, labelled "Player N"
    /// with the guest's name only in `members` (blanked when the data goes). Best first, at most 12.
    fn results(&self, ctx: &KitCtx, state: &Value) -> Value {
        let Some(g) = restore(ctx.spec, state) else { return Value::Null };
        let board = g.leaderboard();
        let lines: Vec<(String, usize, i64, Vec<String>)> = if g.spec().teams.mode == crate::kits::quiz::spec::TeamMode::Teams {
            g.team_board()
                .into_iter()
                .map(|t| {
                    let members = board.iter().filter(|r| r.team.as_deref() == Some(t.team.as_str())).map(|r| r.name.clone()).collect();
                    (t.team, t.members, t.score, members)
                })
                .collect()
        } else {
            board.iter().enumerate().map(|(i, r)| (format!("Player {}", i + 1), 1, r.score, vec![r.name.clone()])).collect()
        };
        if lines.is_empty() {
            return Value::Null;
        }
        let margin = match lines.as_slice() {
            [a, b, ..] => json!(a.2 - b.2),
            _ => Value::Null,
        };
        let teams: Vec<Value> = lines
            .into_iter()
            .take(MAX_RESULT_LINES)
            .map(|(name, players, points, members)| json!({ "name": name, "players": players, "points": points, "palette": null, "members": members }))
            .collect();
        json!({ "teams": teams, "margin": margin, "missed": [], "near_misses": null, "near_misses_accepted": null })
    }
}

/// The action names `ACTIONS` gives a role (the unit test below and the docs).
pub fn actions_for(role: Role) -> Vec<&'static str> {
    ACTIONS.iter().filter(|a| a.by.contains(&role)).map(|a| a.name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kits::quiz::EXAMPLE;

    fn spec() -> Value {
        let mut v: Value = serde_json::from_str(EXAMPLE).unwrap();
        v["teams"] = json!({ "mode": "solo" });
        v
    }

    fn player(id: &str, name: &str) -> Player {
        Player { id: id.into(), name: name.into(), avatar: String::new(), team: None, joined_at: Utc::now() }
    }

    #[test]
    fn a_class_quiz_keeps_nothing_and_takes_up_to_120_the_normal_one_is_unchanged() {
        let normal = spec();
        let r = QuizPocket.rules(&normal);
        assert_eq!((r.retention, r.max_players), (Retention::AfterEnd { days: 7 }, 60));
        assert!(!QuizPocket.first_names_only(&normal) && QuizPocket.notice(&normal).is_none());
        let mut class = spec();
        class["settings"]["class"] = json!(true);
        assert_eq!(QuizPocket.validate_spec(&class), Ok(()));
        let r = QuizPocket.rules(&class);
        assert_eq!((r.retention, r.max_players), (Retention::AtEnd, 60), "no max_players asked: still 60");
        assert!(QuizPocket.first_names_only(&class));
        assert_eq!(QuizPocket.notice(&class), Some(CLASS_NOTICE));
        class["settings"]["max_players"] = json!(120);
        assert_eq!(QuizPocket.validate_spec(&class), Ok(()));
        assert_eq!(QuizPocket.rules(&class).max_players, 120);
        class["settings"]["max_players"] = json!(121);
        assert!(QuizPocket.validate_spec(&class).unwrap_err().contains("use 1 to 120"));
        let mut big = spec();
        big["settings"]["max_players"] = json!(61);
        assert!(QuizPocket.validate_spec(&big).unwrap_err().contains("class: true"), "says how to get more");
        // Unvalidated JSON (never saved) still can't go past the ceiling
        assert_eq!(QuizPocket.rules(&big).max_players, 60);
        // The engine takes the 61st player of a big class quiz
        let mut class = spec();
        class["settings"]["class"] = json!(true);
        class["settings"]["max_players"] = json!(70);
        let mut state = QuizPocket.init(&class);
        let players: Vec<Player> = (0..71).map(|i| player(&i.to_string(), &format!("Kid{i}"))).collect();
        let mut ctx = KitCtx::new(&class, &players, Utc::now());
        for p in &players {
            QuizPocket.on_join(&mut ctx, &mut state, p);
        }
        assert_eq!(QuizPocket.host_summary(&ctx, &state)["players"], json!(70));
    }

    #[test]
    fn action_lists_match_the_quiz_kit() {
        assert_eq!(GUEST_ACTIONS, actions_for(Role::Guest).as_slice());
        assert_eq!(HOST_ACTIONS, actions_for(Role::Host).as_slice());
        assert!(!GUEST_ACTIONS.contains(&"judge"), "a guest never sends a verdict");
    }

    #[test]
    fn the_example_plays_through_the_core_shape() {
        let spec = spec();
        assert_eq!(QuizPocket.validate_spec(&spec), Ok(()));
        assert!(QuizPocket.validate_spec(&json!({ "version": 1, "kit": "quiz", "rounds": [] })).unwrap_err().starts_with("1. "));
        let rules = QuizPocket.rules(&spec);
        assert_eq!(rules.retention, Retention::AfterEnd { days: 7 });
        assert!(!rules.needs_pin);
        let mut state = QuizPocket.init(&spec);
        assert_eq!(state["phase"], json!("lobby"));
        let players = [player("1", "Ann"), player("2", "Bob")];
        let mut ctx = KitCtx::new(&spec, &players, Utc::now());
        for p in &players {
            QuizPocket.on_join(&mut ctx, &mut state, p);
        }
        QuizPocket.act(&mut ctx, &mut state, &Viewer::Host, "start", &json!({})).unwrap();
        assert_eq!(QuizPocket.view(&ctx, &state, &Viewer::Host)["phase"], json!("question"));
        assert_eq!(QuizPocket.host_summary(&ctx, &state)["players"], json!(2));
        // A guest can't send a host action, and the big screen sends nothing
        assert!(matches!(QuizPocket.act(&mut ctx, &mut state, &Viewer::Guest("1".into()), "next", &json!({})), Err(KitError::BadInput(_))));
        assert!(QuizPocket.act(&mut ctx, &mut state, &Viewer::BigScreen, "answer", &json!({})).is_err());
        // A judge verdict on an item that isn't a near miss is refused
        assert!(QuizPocket.judge(&mut ctx, &mut state, &json!({ "q": 0, "player": "1", "verdict": "yes" })).is_err());
        QuizPocket.act(&mut ctx, &mut state, &Viewer::Host, "end", &json!({})).unwrap();
        assert!(QuizPocket.finished(&state));
        let r = QuizPocket.results(&ctx, &state);
        assert_eq!(r["teams"].as_array().unwrap().len(), 2, "{r}");
        assert_eq!(r["teams"][0]["name"], json!("Player 1"), "a label, not the guest's name");
        let names: Vec<&str> = r["teams"].as_array().unwrap().iter().map(|t| t["members"][0].as_str().unwrap()).collect();
        assert!(names.contains(&"Ann") && names.contains(&"Bob"), "{r}");
    }

    /// What the big screen draws each guest as: (name, creature) from its `lobby` rows.
    fn screen_creatures(ctx: &KitCtx, state: &Value) -> Vec<(String, Value)> {
        let v = QuizPocket.view(ctx, state, &Viewer::BigScreen);
        v["lobby"].as_array().expect("the big screen gets the roster").iter().map(|r| (r["name"].as_str().unwrap().to_string(), r["avatar"].clone())).collect()
    }

    #[test]
    fn the_big_screen_shows_each_guest_as_the_creature_they_picked() {
        // Mira's pub quiz (ux-pass-0952 #4): the TV drew guests in join order, not as their pick.
        // Creatures 7, 0, 4 and 2 of frontend/guest/src/dom.ts AVATARS, joined in that order.
        let spec = spec();
        let mut state = QuizPocket.init(&spec);
        let picks = [("1", "Ana", "horns"), ("2", "Ben", "antenna"), ("3", "Cleo", "beret"), ("4", "Dan", "visor")];
        let players: Vec<Player> =
            picks.iter().map(|(id, name, a)| Player { avatar: (*a).to_string(), ..player(id, name) }).collect();
        let mut ctx = KitCtx::new(&spec, &players, Utc::now());
        for p in &players {
            QuizPocket.on_join(&mut ctx, &mut state, p);
        }
        let want: Vec<(String, Value)> = picks.iter().map(|(_, n, a)| (n.to_string(), json!(a))).collect();
        assert_eq!(screen_creatures(&ctx, &state), want, "the TV lobby");
        // Kept in the saved game at the join, not only looked up when drawn
        let saved: Vec<&Value> = state["players"].as_array().unwrap().iter().map(|p| &p["avatar"]).collect();
        assert_eq!(saved, [&json!("horns"), &json!("antenna"), &json!("beret"), &json!("visor")]);
        // After the start the big screen still gets the roster (answered row, podium crews), so a TV
        // that opens late or reloads draws the same creatures; guests get no roster outside the lobby
        QuizPocket.act(&mut ctx, &mut state, &Viewer::Host, "start", &json!({})).unwrap();
        assert_eq!(QuizPocket.view(&ctx, &state, &Viewer::BigScreen)["phase"], json!("question"));
        assert_eq!(screen_creatures(&ctx, &state), want, "the TV after the start");
        assert!(QuizPocket.view(&ctx, &state, &Viewer::Guest("1".into()))["lobby"].is_null());
        QuizPocket.act(&mut ctx, &mut state, &Viewer::Host, "end", &json!({})).unwrap();
        assert_eq!(screen_creatures(&ctx, &state), want, "the TV podium");
        // A guest with no creature (pocket's blank) has none, so the TV picks one as before
        let mut state = QuizPocket.init(&spec);
        let blank = [player("9", "Eve")];
        let mut ctx = KitCtx::new(&spec, &blank, Utc::now());
        QuizPocket.on_join(&mut ctx, &mut state, &blank[0]);
        assert!(state["players"][0].get("avatar").is_none(), "{state}");
        assert_eq!(screen_creatures(&ctx, &state), [("Eve".to_string(), Value::Null)]);
    }

    #[test]
    fn a_quiz_saved_before_creatures_were_kept_draws_them_from_the_players() {
        let spec = spec();
        let mut state = QuizPocket.init(&spec);
        let players = [Player { avatar: "beret".into(), ..player("1", "Cleo") }, Player { avatar: "visor".into(), ..player("2", "Dan") }];
        let mut ctx = KitCtx::new(&spec, &players, Utc::now());
        for p in &players {
            QuizPocket.on_join(&mut ctx, &mut state, p);
        }
        // As main cf87adfc saved it: players without the key
        for p in state["players"].as_array_mut().unwrap() {
            p.as_object_mut().unwrap().remove("avatar");
        }
        assert!(!state.to_string().contains("avatar"));
        assert_eq!(screen_creatures(&ctx, &state), [("Cleo".to_string(), json!("beret")), ("Dan".to_string(), json!("visor"))]);
        QuizPocket.act(&mut ctx, &mut state, &Viewer::Host, "start", &json!({})).unwrap();
        assert_eq!(QuizPocket.view(&ctx, &state, &Viewer::Host)["phase"], json!("question"), "it still plays");
    }
}
