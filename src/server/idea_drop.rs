//! bot-drops-idea: `idea_drop`, a bot's one way into the person's Idea jar. A bot that notices
//! something outside its task leaves a one-line note and carries on, instead of fixing it unasked
//! or stopping to ask. The note is an idea like the person's (`new`, so the jar's peek and take
//! handle it, and the person decides with Do it / Not now), marked with `from_kwant_id`.
//!
//! Every `/api/ideas` route stays the person's (a bot's turn token gets 403 there, see
//! `auth::person_only`); this tool only adds, never reads, edits or picks. Limits, all server
//! side: [`MAX_CHARS`] characters, one note per turn, [`PER_DAY`] per bot per UTC day, and no
//! second copy of a note the jar already has open.

use super::continuity::SelfScope;
use super::AppState;
use crate::db::ideas::BotDrop;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use std::collections::{hash_map::Entry, HashMap};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

pub const TOOL: &str = "idea_drop";
/// Longest note, in characters.
pub const MAX_CHARS: usize = 500;
/// Most notes one bot leaves per UTC day.
pub const PER_DAY: i64 = 5;
/// How much of the note the answer quotes back.
const ECHO_CHARS: usize = 60;

pub const OVER_DAY_TEXT: &str = "The jar already has your notes for today; mention it in your reply instead.";
pub const OVER_TURN_TEXT: &str = "You already left a note in the Idea jar this turn; mention anything else in your reply instead.";
pub const ALREADY_TEXT: &str = "That's already in the Idea jar. Carry on with your task.";

/// Turns (or, for a scope without a turn id, bots) that left their note, and when: one per turn.
/// Entries older than a day are dropped as new ones come in.
static DROPPED: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(Default::default);
const FORGET_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

pub fn tool() -> Value {
    json!({
        "name": TOOL,
        "description": "Leave a note in the person's Idea jar about something you noticed but that is outside this task. \
            Use it instead of fixing it unasked or stopping to ask. One sentence on what you saw and where. Never secrets. \
            At most one note per turn and 5 a day, 500 characters each.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "text": {"type": "string", "description": "What you noticed and where, in one sentence (max 500 characters)"},
            },
            "required": ["text"],
        },
    })
}

fn turn_key(scope: &SelfScope) -> String {
    match scope.turn_id.as_deref().filter(|t| !t.is_empty()) {
        Some(t) => format!("turn:{t}"),
        None => format!("bot:{}", scope.kwant_id),
    }
}

/// Takes the turn's one note; false when it already left it.
fn claim_turn(key: &str) -> bool {
    let mut seen = DROPPED.lock().unwrap_or_else(|e| e.into_inner());
    seen.retain(|_, at| at.elapsed() < FORGET_AFTER);
    match seen.entry(key.to_string()) {
        Entry::Occupied(_) => false,
        Entry::Vacant(v) => {
            v.insert(Instant::now());
            true
        }
    }
}

fn release_turn(key: &str) {
    DROPPED.lock().unwrap_or_else(|e| e.into_inner()).remove(key);
}

/// The note as it is stored: one line, spaces collapsed; or why it can't be one.
pub fn clean(text: &str) -> Result<String, String> {
    let t = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() {
        return Err("text is required: one sentence on what you noticed and where.".into());
    }
    let n = t.chars().count();
    if n > MAX_CHARS {
        return Err(format!("That note is {n} characters; keep it to {MAX_CHARS}. One sentence on what you saw and where."));
    }
    Ok(t)
}

/// Midnight UTC of `now`'s day.
fn day_start(now: DateTime<Utc>) -> DateTime<Utc> {
    now.date_naive().and_hms_opt(0, 0, 0).expect("midnight exists").and_utc()
}

pub async fn call(state: &AppState, scope: &SelfScope, args: &Value) -> (String, bool) {
    let text = match clean(args["text"].as_str().unwrap_or("")) {
        Ok(t) => t,
        Err(e) => return (e, true),
    };
    let Some(space) = state.db.space_of_kwant(&scope.kwant_id).await.ok().flatten() else {
        return ("I couldn't find your space.".into(), true);
    };
    if super::spaces::ensure_active(state, &space).await.is_err() {
        return ("Your space is archived, so its Idea jar takes no notes; mention it in your reply instead.".into(), true);
    }
    let key = turn_key(scope);
    if !claim_turn(&key) {
        return (OVER_TURN_TEXT.into(), true);
    }
    match state.db.drop_bot_idea(&space, &scope.kwant_id, &text, day_start(Utc::now()), PER_DAY).await {
        Ok(BotDrop::Added(idea)) => {
            super::idea_jar::emit(state, &idea.id, &idea.status, &idea.space_id);
            tracing::info!(kwant = %scope.kwant_id, idea = %idea.id, "a bot left a note in the idea jar");
            let mut echo: String = idea.text.chars().take(ECHO_CHARS).collect();
            if idea.text.chars().count() > ECHO_CHARS {
                echo.push('…');
            }
            (format!("Left in the Idea jar: {echo}. Carry on with your task."), false)
        }
        Ok(BotDrop::AlreadyOpen) => {
            release_turn(&key);
            (ALREADY_TEXT.into(), false)
        }
        Ok(BotDrop::DailyLimit) => {
            release_turn(&key);
            (OVER_DAY_TEXT.into(), true)
        }
        Err(e) => {
            release_turn(&key);
            tracing::warn!(error = %e, "idea_drop failed");
            ("Couldn't leave the note; mention it in your reply instead.".into(), true)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_is_one_line_of_at_most_500_characters() {
        assert_eq!(clean("  the  README\nlinks a dead page ").unwrap(), "the README links a dead page");
        assert!(clean("   \n").is_err());
        assert_eq!(clean(&"a".repeat(MAX_CHARS)).unwrap().chars().count(), MAX_CHARS);
        let long = clean(&"a".repeat(MAX_CHARS + 1)).unwrap_err();
        assert!(long.contains("501") && long.contains("500"), "{long}");
        // Characters, not bytes
        assert!(clean(&"é".repeat(MAX_CHARS)).is_ok());
    }

    #[test]
    fn one_note_per_turn() {
        let key = "turn:idea-drop-unit-1";
        assert!(claim_turn(key));
        assert!(!claim_turn(key), "the second in the same turn");
        assert!(claim_turn("turn:idea-drop-unit-2"), "another turn is untouched");
        release_turn(key);
        assert!(claim_turn(key), "a refused drop gives the turn its note back");
    }

    #[test]
    fn the_day_starts_at_midnight_utc() {
        let t = DateTime::parse_from_rfc3339("2026-11-30T23:59:59Z").unwrap().with_timezone(&Utc);
        assert_eq!(day_start(t).to_rfc3339(), "2026-11-30T00:00:00+00:00");
    }

    #[test]
    fn the_description_says_what_the_brief_asks() {
        let d = tool()["description"].as_str().unwrap().to_string();
        assert!(d.starts_with("Leave a note in the person's Idea jar about something you noticed but that is outside this task."));
        assert!(d.contains("instead of fixing it unasked or stopping to ask") && d.contains("Never secrets"));
    }
}
