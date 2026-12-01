//! kwant-help (kg2): every bot can ask the built-in kwant manual through `kwant_help`, in a chat
//! or not, and gets the real UI path and link, or `found: false` with the line to say instead of a
//! guess. `live` tells what is on for this kwant and never carries a key, an email or an account id.

mod common;

use axum::http::StatusCode;
use common::*;
use kwnt::db::models::{NewLlmProfile, ProfileKey};
use kwnt::server::continuity::{SelfScope, TurnOrigin};
use serde_json::{json, Value};

async fn rpc(env: &Env, token: &str, method: &str, params: Value) -> Value {
    let (s, v) = call_with(
        &env.app,
        "POST",
        "/api/mcp/self",
        Some(json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})),
        &[("authorization", &format!("Bearer {token}"))],
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["result"].clone()
}

async fn ask(env: &Env, token: &str, args: Value) -> (Value, bool) {
    let r = rpc(env, token, "tools/call", json!({"name": "kwant_help", "arguments": args})).await;
    let text: String = r["content"].as_array().unwrap().iter().filter_map(|c| c["text"].as_str()).collect();
    let is_error = r["isError"] == true;
    (serde_json::from_str(&text).unwrap_or(Value::String(text)), is_error)
}

async fn turn(env: &Env, token: &str, kwant: &str, in_chat: bool) {
    env.state.self_tools.lock().await.insert(
        token.into(),
        SelfScope {
            kwant_id: kwant.into(),
            kwant_name: "K".into(),
            origin: in_chat.then(|| TurnOrigin { direct_kwant_id: Some(kwant.into()), ..Default::default() }),
            turn_id: Some(format!("turn-{token}")),
            ..Default::default()
        },
    );
}

#[tokio::test]
async fn every_turn_can_ask_the_manual() {
    let env = setup().await;
    turn(&env, "tok-chat", &env.a, true).await;
    turn(&env, "tok-bare", &env.a, false).await;
    for token in ["tok-chat", "tok-bare"] {
        let r = rpc(&env, token, "tools/list", json!({})).await;
        let tool = r["tools"].as_array().unwrap().iter().find(|t| t["name"] == "kwant_help").cloned();
        let tool = tool.unwrap_or_else(|| panic!("{token}: no kwant_help in {r}"));
        let desc = tool["description"].as_str().unwrap();
        assert!(desc.contains(kwnt::kwant_manual::VERSION) && desc.contains("never answer from memory"), "{desc}");
    }
}

#[tokio::test]
async fn a_how_to_question_gets_the_path_the_link_and_whats_on() {
    let env = setup().await;
    env.state.db.set_setting(kwnt::pocket::SETTING, "quiz").await.unwrap();
    turn(&env, "tok", &env.a, true).await;
    let (a, err) = ask(&env, "tok", json!({"question": "How do I turn on pocket apps?"})).await;
    assert!(!err, "{a}");
    assert_eq!(a["found"], true, "{a}");
    assert_eq!(a["path"], json!(["Settings", "All spaces", "Bots on their own", "Pocket apps"]));
    assert_eq!(a["source"]["url"], "https://kwant.si/pocket-apps#off");
    assert_eq!(a["source"]["version"], kwnt::kwant_manual::VERSION);
    assert_eq!(a["show_me"]["control_id"], "pocket-apps");
    assert_eq!(a["live"]["pocket_apps_on"], true);
    assert_eq!(a["live"]["kits_on"], json!(["quiz"]));
    assert!(a.get("action").is_none(), "read-only: no action yet");

    let (team, _) = ask(&env, "tok", json!({"question": "make a team"})).await;
    assert_eq!(team["path"], json!(["Team chats", "New team"]), "{team}");
}

#[tokio::test]
async fn what_isnt_in_the_manual_is_said_not_guessed() {
    let env = setup().await;
    turn(&env, "tok", &env.a, false).await;
    for q in ["How do I export to PDF?", "dark mode for the TV page", "Can I pay with Stripe?"] {
        let (a, err) = ask(&env, "tok", json!({"question": q})).await;
        assert!(!err, "{q}: {a}");
        assert_eq!(a["found"], false, "{q}: {a}");
        let say = a["say"].as_str().unwrap();
        assert!(say.starts_with("I couldn't find ") && say.ends_with(" manual, so I won't guess."), "{say}");
        assert!(a.get("answer_md").is_none() && a.get("path").is_none(), "{q}: {a}");
    }
    let (e, err) = ask(&env, "tok", json!({"question": "  "})).await;
    assert!(err, "an empty question is an error: {e}");
    let (e, err) = ask(&env, "tok", json!({})).await;
    assert!(err, "no question is an error: {e}");
}

#[tokio::test]
async fn live_never_carries_a_key_an_email_or_an_account_id() {
    let env = setup().await;
    let space = env.state.db.space_of_kwant(&env.a).await.unwrap().unwrap();
    let mut ids = Vec::new();
    for (engine, name) in [("claude", "Work Max"), ("claude", "ann@example.com"), ("codex", "sk-proj-abcdefghijklmnopqrstuvwxyz0123")] {
        let p = env
            .state
            .db
            .create_profile(&space, &NewLlmProfile {
                engine: engine.into(),
                name: name.into(),
                kind: "api_key".into(),
                home_dir: None,
                priority: 1,
                enabled: true,
                is_default: false,
            })
            .await
            .unwrap();
        env.state.db.set_profile_key(&p.id, &ProfileKey("sk-ant-secret-key-for-kwant-help".into())).await.unwrap();
        ids.push(p.id);
    }
    turn(&env, "tok", &env.a, true).await;
    for q in ["How do I add a Claude account?", "pay with Stripe"] {
        let (a, _) = ask(&env, "tok", json!({"question": q})).await;
        let live = a["live"].to_string();
        assert!(live.contains("Work Max"), "{live}");
        for secret in ["@", "ann", "sk-", "secret", "abcdefghijklmnop"] {
            assert!(!live.contains(secret), "{q}: live holds {secret:?}: {live}");
        }
        for id in &ids {
            assert!(!live.contains(id.as_str()), "{q}: live holds account id {id}: {live}");
        }
        assert!(live.contains("Claude account") && live.contains("Codex account"), "{live}");
    }
}
