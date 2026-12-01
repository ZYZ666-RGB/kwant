//! bot-drops-idea: `idea_drop`, a bot's one way into the person's Idea jar. A note from a bot's
//! turn is a `new` idea marked with the bot (`from_kwant_id`), while the person's own ideas keep it
//! null; one per turn, five per bot per UTC day, 500 characters, no second copy of an open idea;
//! and every `/api/ideas` route still refuses a bot's real turn token.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{ideas::Idea, models::Kwant, spaces::SpaceId, Database},
    router::LayaRouter,
    server::{
        continuity::SelfScope,
        create_router, idea_drop, mcp_runtime, AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

struct Env {
    app: Router,
    state: AppState,
    bot: Kwant,
    other: Kwant,
    _tmp: TempDir,
}

async fn setup() -> Env {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), ..Config::default() };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    let kwants = state.db.list_kwants(&SpaceId::default_space()).await.unwrap();
    Env { app: create_router(state.clone()), bot: kwants[0].clone(), other: kwants[1].clone(), state, _tmp: tmp }
}

async fn call(app: &Router, method: &str, uri: &str, auth: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    if let Some(token) = auth {
        req = req.header("authorization", format!("Bearer {token}"));
    }
    let body = body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn rpc(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
}

/// A turn of `bot` with its own tools; returns the turn token. Turn ids are unique per test:
/// the one-per-turn guard is shared by the whole test binary.
async fn turn(e: &Env, bot: &Kwant, turn_id: &str) -> String {
    let scope = SelfScope { kwant_id: bot.id.clone(), kwant_name: bot.name.clone(), turn_id: Some(turn_id.into()), ..Default::default() };
    mcp_runtime::prepare_turn_with_self(&e.state, bot, Some(turn_id.into()), None, Some(scope)).await.unwrap().1
}

async fn drop_note(e: &Env, token: &str, text: &str) -> (String, bool) {
    let (status, v) = call(&e.app, "POST", "/api/mcp/self", Some(token), Some(rpc("tools/call", json!({"name": "idea_drop", "arguments": {"text": text}})))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    (v["result"]["content"][0]["text"].as_str().unwrap_or("").to_string(), v["result"]["isError"].as_bool().unwrap_or(false))
}

async fn ideas(e: &Env) -> Vec<Idea> {
    e.state.db.list_ideas(&SpaceId::default_space(), None).await.unwrap()
}

#[tokio::test]
async fn a_bots_note_lands_in_the_jar_as_new_and_names_the_bot() {
    let e = setup().await;
    // Offered in a plain turn
    let token = turn(&e, &e.bot, "drop-lands-1").await;
    let (_, v) = call(&e.app, "POST", "/api/mcp/self", Some(token.as_str()), Some(rpc("tools/list", json!({})))).await;
    assert!(v["result"]["tools"].as_array().unwrap().iter().any(|t| t["name"] == "idea_drop"), "idea_drop is offered");

    let note = "The settings page links to /docs/setup, which returns 404; noticed while fixing the login form.";
    let (text, err) = drop_note(&e, &token, note).await;
    assert!(!err, "{text}");
    assert_eq!(text, format!("Left in the Idea jar: {}…. Carry on with your task.", note.chars().take(60).collect::<String>()));
    let jar = ideas(&e).await;
    assert_eq!(jar.len(), 1);
    assert_eq!((jar[0].text.as_str(), jar[0].status.as_str()), (note, "new"), "a new idea, so the jar's peek and take handle it");
    assert_eq!(jar[0].from_kwant_id.as_deref(), Some(e.bot.id.as_str()));
    assert_eq!(jar[0].kwant_id, None, "nobody is peeking at it yet");

    // The person's own idea keeps from_kwant_id null
    let (s, v) = call(&e.app, "POST", "/api/ideas", None, Some(json!({"text": "A dark mode"}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert!(v["idea"]["from_kwant_id"].is_null(), "{v}");
    let mine = e.state.db.get_idea(v["idea"]["id"].as_str().unwrap()).await.unwrap().unwrap();
    assert_eq!(mine.from_kwant_id, None);

    // GET /api/ideas shows who left each one
    let (s, v) = call(&e.app, "GET", "/api/ideas", None, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let list = v["ideas"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    let by_text = |t: &str| list.iter().find(|i| i["text"] == t).unwrap().clone();
    assert_eq!(by_text(note)["from_kwant_id"], json!(e.bot.id));
    assert!(by_text("A dark mode").get("from_kwant_id").is_some_and(Value::is_null), "the field is there, null");
}

#[tokio::test]
async fn one_note_per_turn() {
    let e = setup().await;
    let token = turn(&e, &e.bot, "drop-per-turn-1").await;
    assert!(!drop_note(&e, &token, "The footer year is 2024.").await.1);
    let (text, err) = drop_note(&e, &token, "The favicon is blurry on retina screens.").await;
    assert!(err, "{text}");
    assert_eq!(text, idea_drop::OVER_TURN_TEXT);
    assert_eq!(ideas(&e).await.len(), 1, "the second note in the turn isn't added");
    // The next turn may leave one again
    let next = turn(&e, &e.bot, "drop-per-turn-2").await;
    assert!(!drop_note(&e, &next, "The favicon is blurry on retina screens.").await.1);
    assert_eq!(ideas(&e).await.len(), 2);
}

#[tokio::test]
async fn five_a_day_per_bot() {
    let e = setup().await;
    for n in 1..=5 {
        let token = turn(&e, &e.bot, &format!("drop-per-day-{n}")).await;
        let (text, err) = drop_note(&e, &token, &format!("Noticed thing number {n} in the backlog.")).await;
        assert!(!err, "note {n}: {text}");
    }
    let sixth = turn(&e, &e.bot, "drop-per-day-6").await;
    let (text, err) = drop_note(&e, &sixth, "Noticed thing number 6 in the backlog.").await;
    assert!(err, "{text}");
    assert_eq!(text, "The jar already has your notes for today; mention it in your reply instead.");
    assert_eq!(ideas(&e).await.len(), 5);
    // Per bot: another bot still has its own five
    let other = turn(&e, &e.other, "drop-per-day-other").await;
    assert!(!drop_note(&e, &other, "Noticed thing number 6 in the backlog.").await.1);
    assert_eq!(ideas(&e).await.len(), 6);
    // The sixth turn tries again: refused for the day, not for the turn (a refusal isn't its note)
    let (text, _) = drop_note(&e, &sixth, "Noticed thing number 7 in the backlog.").await;
    assert_eq!(text, idea_drop::OVER_DAY_TEXT);
}

#[tokio::test]
async fn over_500_characters_is_refused_with_why() {
    let e = setup().await;
    let token = turn(&e, &e.bot, "drop-too-long-1").await;
    let (text, err) = drop_note(&e, &token, &"a".repeat(501)).await;
    assert!(err, "{text}");
    assert!(text.contains("501 characters") && text.contains("500"), "{text}");
    assert!(ideas(&e).await.is_empty());
    let (text, err) = drop_note(&e, &token, "   ").await;
    assert!(err, "{text}");
    // A refused note leaves the turn its one note; exactly 500 fits
    let (text, err) = drop_note(&e, &token, &"b".repeat(500)).await;
    assert!(!err, "{text}");
    assert_eq!(ideas(&e).await[0].text.chars().count(), 500);
}

#[tokio::test]
async fn the_same_note_is_not_added_twice() {
    let e = setup().await;
    let (s, _) = call(&e.app, "POST", "/api/ideas", None, Some(json!({"text": "Add a dark mode"}))).await;
    assert_eq!(s, StatusCode::CREATED);
    let token = turn(&e, &e.bot, "drop-dup-1").await;
    let (text, err) = drop_note(&e, &token, "add a  dark\nmode").await;
    assert!(!err, "already there isn't a failure: {text}");
    assert_eq!(text, idea_drop::ALREADY_TEXT);
    assert_eq!(ideas(&e).await.len(), 1, "not added twice");
    // The turn still has its one note
    assert!(!drop_note(&e, &token, "The search box ignores accents.").await.1);
    // A bot's own open note isn't added again either, by any bot
    let next = turn(&e, &e.other, "drop-dup-2").await;
    assert_eq!(drop_note(&e, &next, "The search box ignores accents.").await.0, idea_drop::ALREADY_TEXT);
    assert_eq!(ideas(&e).await.len(), 2);
    // Once it's no longer open (put off with Not now), the same note may come back
    let accents = ideas(&e).await.into_iter().find(|i| i.text.contains("accents")).unwrap();
    assert!(e.state.db.set_idea_status(&accents.id, "new", "later").await.unwrap());
    assert!(!drop_note(&e, &next, "The search box ignores accents.").await.1);
    assert_eq!(ideas(&e).await.len(), 3);
}

#[tokio::test]
async fn every_idea_route_still_refuses_a_real_turn_token() {
    let e = setup().await;
    let token = turn(&e, &e.bot, "drop-routes-1").await;
    assert!(!drop_note(&e, &token, "The changelog skips 0.9.3.").await.1);
    let id = ideas(&e).await[0].id.clone();
    for (method, uri, body) in [
        ("GET", "/api/ideas".to_string(), None),
        ("POST", "/api/ideas".to_string(), Some(json!({"text": "from a bot"}))),
        ("GET", format!("/api/ideas/{id}"), None),
        ("PATCH", format!("/api/ideas/{id}"), Some(json!({"text": "edited by a bot"}))),
        ("POST", format!("/api/ideas/{id}/look"), None),
        ("POST", format!("/api/ideas/{id}/pick"), None),
        ("POST", format!("/api/ideas/{id}/later"), None),
        ("POST", format!("/api/ideas/{id}/restore"), None),
        ("DELETE", format!("/api/ideas/{id}"), None),
    ] {
        let (s, _) = call(&e.app, method, &uri, Some(token.as_str()), body).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{method} {uri}");
    }
    let jar = ideas(&e).await;
    assert_eq!(jar.len(), 1);
    assert_eq!((jar[0].text.as_str(), jar[0].status.as_str()), ("The changelog skips 0.9.3.", "new"), "nothing the routes got changed it");
}
