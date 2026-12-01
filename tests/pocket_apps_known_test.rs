//! pocket-apps-known (autonomy/pocket-apps-known/brief.md): asked for "a pocket app to split trip
//! costs", a bot said kwant's pocket apps are quiz-only, because nothing told it which kits exist
//! or which are off, and only the quiz tools were named `pocket_*`. Now, while any kit is on, the
//! tools section of a turn carries one "Pocket apps" note: every ready-made kit by its plain name,
//! which are on, where the person turns on the ones that are off, "Make your own" only while
//! `made` is on, and the plain "no ready-made pocket app for that yet" answer. Every pocket kit
//! tool's description starts with "Pocket app:", so a tool search for "pocket" finds them all.

mod quizmaster_support;

use kwnt::pocket::{kits, MAKE_SETTING, NO_READY_MADE, SWITCH_PAGE};
use kwnt::server::continuity;
use kwnt::server::{desk_tool, gather_tool, pocket_make_tool, queue_tool, quizmaster_tools, santa_tool, split_tool, wall_tool};
use quizmaster_support::{rpc, setup, tool_names, turn, Env};
use serde_json::Value;

/// The seven kits 0.10.3 ships, by the names the note uses (a kit added later joins by itself).
const SEVEN: [(&str, &str); 7] = [
    ("quiz", "Quiz"),
    ("santa", "Secret Santa"),
    ("gather", "RSVP, sign-up or vote"),
    ("wall", "Photo wall"),
    ("desk", "Guest guide or booking desk"),
    ("queue", "Queue ticket"),
    ("split", "Split costs"),
];

/// Every tool that makes or runs a pocket app from chat.
fn kit_tool_names() -> Vec<&'static str> {
    vec![
        "pocket_create",
        "pocket_update",
        "pocket_dry_run",
        "pocket_open",
        "pocket_close",
        santa_tool::TOOL,
        desk_tool::TOOL,
        queue_tool::TOOL,
        gather_tool::TOOL,
        wall_tool::TOOL,
        split_tool::TOOL,
        pocket_make_tool::TOOL,
    ]
}

async fn switches(e: &Env, apps: &str, make: &str) {
    e.state.db.set_setting(quizmaster_tools::SETTING, apps).await.unwrap();
    e.state.db.set_setting(MAKE_SETTING, make).await.unwrap();
}

/// The tools section a turn of the bot gets.
async fn tools_section(e: &Env) -> String {
    continuity::prompt_block(&e.state, &e.bot, None, None, true).await
}

/// The "Pocket apps" note in `block`, up to the next section.
fn note(block: &str) -> Option<&str> {
    let start = block.find("[Pocket apps]")?;
    let rest = &block[start..];
    let end = rest[1..].find("\n\n[").map(|i| i + 1).unwrap_or(rest.len());
    Some(&rest[..end])
}

async fn tools(e: &Env, token: &str) -> Vec<Value> {
    rpc(e, token, "tools/list", serde_json::json!({})).await["result"]["tools"].as_array().unwrap().clone()
}

#[tokio::test]
async fn the_note_lists_every_kit_and_where_the_off_ones_are_turned_on() {
    let e = setup(true).await;
    let token = turn(&e, &e.bot, "turn-pocket-known").await;
    let names: Vec<&str> = kits::ready_made_kits().iter().map(|k| k.name()).collect();
    for (id, name) in SEVEN {
        assert!(kits::ready_made_kits().iter().any(|k| k.id() == id && k.name() == name), "{id} is listed as {name}: {names:?}");
    }
    assert!(!kits::ready_made_kits().iter().any(|k| k.id() == "test" || k.id() == kits::MADE_ID), "{names:?}");

    // the page has one switch and "Turn all on", no switch per app: that is the way the note gives
    let turn_on = format!(
        "The person turns them on with \"Turn all on\" under Pocket apps in {SWITCH_PAGE}; there is no switch for one app.\n"
    );

    // `quiz` only: the other kits on one Off line, with the Settings page that turns them on, once
    switches(&e, "quiz", "off").await;
    let block = tools_section(&e).await;
    let n = note(&block).unwrap_or_else(|| panic!("a note while the quiz is on: {block}"));
    assert!(n.contains("- On now: Quiz.\n"), "{n}");
    let others: Vec<&str> = names.iter().copied().filter(|n| *n != "Quiz").collect();
    assert_eq!(others.len(), 6, "{names:?}");
    assert!(n.contains(&format!("- Off: {}. {turn_on}", others.join("; "))), "{n}");
    assert_eq!(n.matches(SWITCH_PAGE).count(), 1, "{n}");
    assert!(!n.contains(" is off in ") && !n.contains("All of them are on"), "{n}");
    assert!(!n.contains("Make your own") && !n.contains(pocket_make_tool::TOOL), "{n}");
    assert!(n.contains(NO_READY_MADE) && n.contains("Never say pocket apps are only quizzes"), "{n}");
    assert!(n.contains("offer to do it in chat. Never say pocket apps are only quizzes"), "one line while made is off: {n}");
    assert!(n.contains("standalone HTML file"), "{n}");
    assert!(n.contains("starts with \"Pocket app:\""), "{n}");
    assert_eq!(block.matches("[Pocket apps]").count(), 1, "one note: {block}");

    // `on` (the default): "All of them are on.", not the list a second time, and nothing off
    switches(&e, "on", "off").await;
    let block = tools_section(&e).await;
    let n = note(&block).unwrap_or_else(|| panic!("a note while every kit is on: {block}"));
    assert!(n.contains("- All of them are on.\n"), "{n}");
    assert!(!n.contains("- On now:") && !n.contains("- Off:") && !n.contains(SWITCH_PAGE), "{n}");
    assert_eq!(n.matches(&names.join("; ")).count(), 1, "the list once: {n}");
    assert!(!n.contains("Make your own"), "pocket_make is off: {n}");

    // `on` with pocket_make on: Make your own is named, and it (not the note) answers a request no
    // kit fits, with a custom app, so the note drops the "no ready-made pocket app" line
    switches(&e, "on", "on").await;
    let n = note(&tools_section(&e).await).unwrap().to_string();
    assert!(n.contains(&format!("- Make your own is on: `{}`", pocket_make_tool::TOOL)), "{n}");
    assert!(n.contains("when none fits it makes a custom one from kwant's building blocks. Call it first and follow its answer.\n- Never say pocket apps are only quizzes"), "{n}");
    assert!(!n.contains(NO_READY_MADE) && n.contains("Never say pocket apps are only quizzes"), "{n}");

    // only `made`: none of the ready-made kits is on, one line with the way to turn them on
    switches(&e, kits::MADE_ID, "on").await;
    let n = note(&tools_section(&e).await).unwrap_or_else(|| panic!("a note while made is on")).to_string();
    assert!(n.contains(&format!("- None of them is on now. {turn_on}")), "{n}");
    assert!(!n.contains("- On now:") && !n.contains("- Off:") && n.contains("- Make your own is on:"), "{n}");
    assert!(!n.contains(NO_READY_MADE) && n.contains("Never say pocket apps are only quizzes"), "{n}");

    // `off`: no note, and none of the pocket tools
    switches(&e, "off", "on").await;
    let block = tools_section(&e).await;
    assert!(note(&block).is_none() && !block.contains("Pocket app"), "{block}");
    let offered = tool_names(&e, &token).await;
    for t in kit_tool_names() {
        assert!(!offered.iter().any(|n| n == t), "{t} isn't offered while pocket apps are off: {offered:?}");
    }

    // a turn without kwant's own tools gets no note
    switches(&e, "on", "on").await;
    let plain = continuity::prompt_block(&e.state, &e.bot, None, None, false).await;
    assert!(note(&plain).is_none(), "{plain}");
}

#[tokio::test]
async fn every_pocket_kit_tool_description_starts_with_pocket_app() {
    let e = setup(true).await;
    let token = turn(&e, &e.bot, "turn-pocket-prefix").await;
    switches(&e, "off", "off").await;
    let without: Vec<String> = tool_names(&e, &token).await;
    switches(&e, "on", "on").await;
    let with = tools(&e, &token).await;
    // what switching every kit on adds is the pocket kit tools, whatever kits this build has
    let added: Vec<&Value> = with.iter().filter(|t| !without.iter().any(|n| t["name"] == n.as_str())).collect();
    for name in kit_tool_names() {
        assert!(added.iter().any(|t| t["name"] == name), "{name} is offered: {added:?}");
    }
    for t in &added {
        let d = t["description"].as_str().unwrap_or("");
        assert!(d.starts_with("Pocket app: "), "{}: {d}", t["name"]);
    }
    // and the tools behind them, called directly
    let mut direct = quizmaster_tools::tools();
    direct.extend([santa_tool::tool(), desk_tool::tool(), queue_tool::tool(), gather_tool::tool(), wall_tool::tool(), split_tool::tool(), pocket_make_tool::tool()]);
    assert_eq!(direct.len(), kit_tool_names().len());
    for t in &direct {
        let d = t["description"].as_str().unwrap_or("");
        assert!(d.starts_with("Pocket app: "), "{}: {d}", t["name"]);
    }
    // no other tool claims to be one
    for t in with.iter().filter(|t| !added.iter().any(|a| a["name"] == t["name"])) {
        assert!(!t["description"].as_str().unwrap_or("").starts_with("Pocket app:"), "{}", t["name"]);
    }
}
