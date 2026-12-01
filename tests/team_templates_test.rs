//! 0.7.7 ready-made teams over HTTP (spec §T, Rigel's §1 T): the catalogue, the preview's free
//! names, one atomic create with one bot action and one Undo, name and handle clashes, replay by
//! Idempotency-Key, and the person-only routes refusing a bot's token. All data is invented.

use std::collections::HashSet;
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        models::{Kwant, NewMessage},
        spaces::SpaceId,
        team_templates::{Plan, PlanBot, PlanRoutine, PlanSkill, Step, Target},
        Database,
    },
    router::LayaRouter,
    server::{
        continuity::{SelfScope, TurnOrigin},
        create_router, mcp_runtime, AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

struct Env {
    app: Router,
    state: AppState,
    space: SpaceId,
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
    Env { app: create_router(state.clone()), state, space: SpaceId::default_space(), _tmp: tmp }
}

async fn call(app: &Router, method: &str, uri: &str, headers: &[(&str, &str)], body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let body = body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn create(e: &Env, body: Value) -> (StatusCode, Value) {
    call(&e.app, "POST", "/api/teams/from-template", &[], Some(body)).await
}

#[derive(Debug, PartialEq)]
struct Counts {
    bots: usize,
    teams: usize,
    chats: usize,
    skills: usize,
    routines: usize,
    actions: usize,
}

async fn counts(e: &Env) -> Counts {
    let (_, actions) = call(&e.app, "GET", "/api/bot-actions", &[], None).await;
    Counts {
        bots: e.state.db.list_kwants(&e.space).await.unwrap().len(),
        teams: e.state.db.list_teams(&e.space).await.unwrap().len(),
        chats: e.state.db.list_channels(&e.space).await.unwrap().len(),
        skills: e.state.db.list_skills(&e.space, None, None).await.unwrap().len(),
        routines: e.state.db.list_routines(&e.space).await.unwrap().len(),
        actions: actions.as_array().map(Vec::len).unwrap_or(0),
    }
}

async fn bot_token(e: &Env, bot: &Kwant) -> String {
    let general = e.state.db.list_channels(&e.space).await.unwrap().into_iter().find(|c| c.name == "general").unwrap();
    let scope = SelfScope {
        kwant_id: bot.id.clone(),
        kwant_name: bot.name.clone(),
        origin: Some(TurnOrigin { channel_id: Some(general.id), ..Default::default() }),
        turn_id: Some("t-teams".into()),
        ..Default::default()
    };
    mcp_runtime::prepare_turn_with_self(&e.state, bot, Some("t-teams".into()), None, Some(scope)).await.unwrap().1
}

/// An Inbox team, renaming its Researcher: a fresh install's own Researcher (from @helpers) has
/// that name. The clash itself is tested in `a_second_create_gets_free_names_and_a_clash_says_what_to_use`.
fn inbox() -> Value {
    json!({"template_id": "inbox", "names": {"Researcher": "Finder"}})
}

async fn undo(e: &Env, action_id: &str) -> (StatusCode, Value) {
    call(&e.app, "POST", &format!("/api/bot-actions/{action_id}/undo"), &[], None).await
}

#[tokio::test]
async fn catalogue_lists_the_eleven_templates_and_preview_names_free_slots() {
    let e = setup().await;
    let (s, v) = call(&e.app, "GET", "/api/team-templates", &[], None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let ids: Vec<&str> = v["templates"].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["helpers", "inbox", "sales", "coding", "home", "local-services", "real-estate", "recruiting", "online-shop", "agency", "content-creator"]);

    let (s, p) = call(&e.app, "GET", "/api/team-templates/inbox/preview", &[], None).await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(p["handle"], "inbox");
    assert_eq!(p["names"].as_object().unwrap().len(), 3);
    // The seeded space already has a Researcher: the preview names a free one and says why
    let clashes = p["clashes"].as_array().unwrap();
    assert_eq!(clashes.len(), 1, "{p}");
    assert_eq!(clashes[0]["field"], "names.Researcher");
    assert_eq!(clashes[0]["wanted"], "Researcher");
    assert_eq!(clashes[0]["suggestion"], p["names"]["Researcher"]);
    assert_ne!(p["names"]["Researcher"], "Researcher");
    assert_eq!(p["names"]["InboxManager"], "InboxManager");

    // Coding clashes with nothing
    let (s, p) = call(&e.app, "GET", "/api/team-templates/coding/preview", &[], None).await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert!(p["clashes"].as_array().unwrap().is_empty(), "{p}");
    assert_eq!(p["names"]["TechLead"], "TechLead");

    // Helpers is the seeded team itself: its handle and every name are taken
    let (s, p) = call(&e.app, "GET", "/api/team-templates/helpers/preview", &[], None).await;
    assert_eq!(s, StatusCode::OK, "{p}");
    let fields: HashSet<&str> = p["clashes"].as_array().unwrap().iter().map(|c| c["field"].as_str().unwrap()).collect();
    assert_eq!(fields, HashSet::from(["handle", "names.Assistant", "names.Researcher", "names.Writer"]), "{p}");

    let (s, v) = call(&e.app, "GET", "/api/team-templates/nope/preview", &[], None).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::NOT_FOUND, Some("unknown_template")));
}

#[tokio::test]
async fn one_create_makes_everything_and_one_undo_removes_it() {
    let e = setup().await;
    let before = counts(&e).await;
    let (s, v) = create(&e, inbox()).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let bots = v["bots"].as_array().unwrap();
    assert_eq!(bots.len(), 3);
    assert_eq!(bots.iter().filter(|b| b["lead"] == true).count(), 1);
    assert_eq!(v["skills"].as_array().unwrap().len(), 2);
    assert!(v["routine"].is_object(), "{v}");
    assert!(v["undo_until"].is_string());
    let after = counts(&e).await;
    assert_eq!(
        after,
        Counts {
            bots: before.bots + 3,
            teams: before.teams + 1,
            chats: before.chats + 1,
            skills: before.skills + 2,
            routines: before.routines + 1,
            actions: before.actions + 1,
        }
    );
    let chat = e.state.db.list_channels(&e.space).await.unwrap().into_iter().find(|c| c.id == v["channel_id"]).unwrap();
    assert_eq!(chat.name, "team-inbox");
    let lead = bots.iter().find(|b| b["lead"] == true).unwrap();
    assert_eq!(chat.lead_kwant_id, lead["id"].as_str().unwrap());

    // The team remembers its template
    let team_id = v["team"]["id"].as_str().unwrap();
    let (s, t) = call(&e.app, "GET", &format!("/api/teams/{team_id}/template"), &[], None).await;
    assert_eq!(s, StatusCode::OK, "{t}");

    // One Undo: the empty chat goes, so do the bots, skills and routine
    let action = v["action_id"].as_str().unwrap();
    let (s, u) = undo(&e, action).await;
    assert!(s.is_success(), "{s} {u}");
    let undone = counts(&e).await;
    assert_eq!(Counts { actions: undone.actions, ..before }, undone);
    // A second Undo has nothing to undo
    let (s, _) = undo(&e, action).await;
    assert!(!s.is_success());
    let (s, t) = call(&e.app, "GET", &format!("/api/teams/{team_id}/template"), &[], None).await;
    assert_eq!((s, t["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_a_template_team")));
}

#[tokio::test]
async fn undo_keeps_a_chat_with_history_archived() {
    let e = setup().await;
    let (s, v) = create(&e, json!({"template_id": "sales"})).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let chat_id = v["channel_id"].as_str().unwrap().to_string();
    let team_id = v["team"]["id"].as_str().unwrap().to_string();
    let needs_done = |t: &Value| t["needs_done"].clone();
    // A5: "Tell the team what you sell" is done when the person posts in @sales, not a bot
    let (s, t) = call(&e.app, "GET", &format!("/api/teams/{team_id}/template"), &[], None).await;
    assert_eq!((s, needs_done(&t)), (StatusCode::OK, json!([])), "{t}");
    e.state
        .db
        .insert_message(&NewMessage {
            channel_id: Some(chat_id.clone()),
            direct_kwant_id: None,
            sender_role: "kwant".into(),
            sender_id: v["bots"][0]["id"].as_str().unwrap().into(),
            text: "Hi! What do you sell?".into(),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        })
        .await
        .unwrap();
    let (_, t) = call(&e.app, "GET", &format!("/api/teams/{team_id}/template"), &[], None).await;
    assert_eq!(needs_done(&t), json!([]), "a bot's message doesn't tick it");
    e.state
        .db
        .insert_message(&NewMessage {
            channel_id: Some(chat_id.clone()),
            direct_kwant_id: None,
            sender_role: "user".into(),
            sender_id: "user".into(),
            text: "First lead list, please.".into(),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        })
        .await
        .unwrap();
    let (_, t) = call(&e.app, "GET", &format!("/api/teams/{team_id}/template"), &[], None).await;
    assert_eq!(needs_done(&t), json!([]), "32q: a message that doesn't say what they sell doesn't tick it");
    post_user(&e, &chat_id, "What we sell: bookkeeping for dentists").await;
    let (_, t) = call(&e.app, "GET", &format!("/api/teams/{team_id}/template"), &[], None).await;
    assert_eq!(needs_done(&t), json!(["what_you_sell"]), "{t}");
    assert_eq!(t["chat_messages"], 3);
    assert_eq!(t["archived_chat"], "archived-team-sales", "{t}");
    let (s, u) = undo(&e, v["action_id"].as_str().unwrap()).await;
    assert!(s.is_success(), "{s} {u}");
    let chats = e.state.db.list_channels(&e.space).await.unwrap();
    let kept = chats.iter().find(|c| c.id == chat_id).expect("a chat with history is kept");
    assert_eq!(kept.name, "archived-team-sales");
    let made: Vec<&str> = v["bots"].as_array().unwrap().iter().map(|b| b["id"].as_str().unwrap()).collect();
    assert!(!made.contains(&kept.lead_kwant_id.as_str()), "the kept chat is led by a bot that stays");
    assert!(e.state.db.list_teams(&e.space).await.unwrap().iter().all(|t| t.name != "sales"));
}

/// archived-name (N-6): the preview names the chat the Undo will leave, `-2` included when
/// `#archived-team-<handle>` is already taken, and the Undo then uses that very name.
#[tokio::test]
async fn the_undo_preview_names_the_archived_chat_the_undo_leaves() {
    let e = setup().await;
    let mut names = Vec::new();
    for round in 0..2 {
        let (s, v) = create(&e, json!({"template_id": "sales"})).await;
        assert_eq!(s, StatusCode::CREATED, "round {round}: {v}");
        let chat_id = v["channel_id"].as_str().unwrap().to_string();
        let team_id = v["team"]["id"].as_str().unwrap().to_string();
        let uri = format!("/api/teams/{team_id}/template");
        // An empty chat is deleted by Undo, so there is no archived name to show
        let (_, t) = call(&e.app, "GET", &uri, &[], None).await;
        assert_eq!((t["chat_messages"].as_i64(), &t["archived_chat"]), (Some(0), &Value::Null), "{t}");
        e.state
            .db
            .insert_message(&NewMessage {
                channel_id: Some(chat_id.clone()),
                direct_kwant_id: None,
                sender_role: "user".into(),
                sender_id: "user".into(),
                text: "Our first leads, please.".into(),
                reasoning_content: None,
                tool_calls: None,
                tokens_used: 0,
            })
            .await
            .unwrap();
        let (_, t) = call(&e.app, "GET", &uri, &[], None).await;
        let shown = t["archived_chat"].as_str().expect("a chat with messages is kept").to_string();
        let (s, u) = undo(&e, v["action_id"].as_str().unwrap()).await;
        assert!(s.is_success(), "{s} {u}");
        let kept = e.state.db.list_channels(&e.space).await.unwrap().into_iter().find(|c| c.id == chat_id).expect("kept");
        assert_eq!(kept.name, shown, "round {round}: the preview showed the name the Undo used");
        names.push(shown);
    }
    assert_eq!(names, ["archived-team-sales", "archived-team-sales-2"]);
}

#[tokio::test]
async fn a_second_create_gets_free_names_and_a_clash_says_what_to_use() {
    let e = setup().await;
    // Ignoring the preview's names refuses with the seeded Researcher clash, and makes nothing
    let before = counts(&e).await;
    let (s, v) = create(&e, json!({"template_id": "inbox"})).await;
    assert_eq!((s, v["code"].as_str(), v["field"].as_str()), (StatusCode::CONFLICT, Some("name_taken"), Some("names.Researcher")), "{v}");
    assert_eq!(v["clashes"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(counts(&e).await, before);

    let (_, p0) = call(&e.app, "GET", "/api/team-templates/coding/preview", &[], None).await;
    let (s, first) = create(&e, json!({"template_id": "coding", "names": p0["names"]})).await;
    assert_eq!(s, StatusCode::CREATED, "{first}");

    // The preview now offers free names and a free handle
    let (_, p) = call(&e.app, "GET", "/api/team-templates/coding/preview", &[], None).await;
    let clashes = p["clashes"].as_array().unwrap();
    assert!(clashes.iter().any(|c| c["field"] == "handle"), "{p}");
    assert_ne!(p["handle"], "coding");
    let lead_slot = first["bots"].as_array().unwrap().iter().find(|b| b["lead"] == true).unwrap()["slot"].as_str().unwrap().to_string();
    assert!(clashes.iter().any(|c| c["field"] == format!("names.{lead_slot}")), "{p}");

    // Asking for the taken handle: 409 with a suggestion, and nothing is made
    let before = counts(&e).await;
    let (s, v) = create(&e, json!({"template_id": "coding", "handle": "coding"})).await;
    assert_eq!((s, v["code"].as_str(), v["field"].as_str()), (StatusCode::CONFLICT, Some("handle_taken"), Some("handle")), "{v}");
    assert!(v["suggestion"].is_string());
    // One refusal names every clash: the handle first, then each taken bot name, all distinct
    let all = v["clashes"].as_array().unwrap();
    assert_eq!(all[0]["field"], "handle", "{v}");
    assert_eq!(all[0]["suggestion"], v["suggestion"]);
    let name_fields: HashSet<String> = all[1..].iter().map(|c| c["field"].as_str().unwrap().to_string()).collect();
    let want: HashSet<String> = ["TechLead", "Frontend", "Backend", "QA"].iter().map(|s| format!("names.{s}")).collect();
    assert_eq!(name_fields, want, "{v}");
    let offered: HashSet<String> = all.iter().map(|c| c["suggestion"].as_str().unwrap().to_lowercase()).collect();
    assert_eq!(offered.len(), all.len(), "suggestions never repeat: {v}");
    assert_eq!(counts(&e).await, before);

    // Two slots asking for one free name: the second is a clash with its own suggestion
    let (s, v) = create(&e, json!({"template_id": "inbox", "names": {"Drafter": "Writer9", "Researcher": "writer9"}})).await;
    assert_eq!((s, v["field"].as_str()), (StatusCode::CONFLICT, Some("names.Researcher")), "{v}");
    assert!(v["suggestion"].as_str().is_some_and(|n| !n.eq_ignore_ascii_case("Writer9")), "{v}");
    assert_eq!(counts(&e).await, before);

    // A free handle but a taken bot name
    let (s, v) = create(&e, json!({"template_id": "coding", "handle": "coding-two", "names": {lead_slot.clone(): "TechLead"}})).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::CONFLICT, Some("name_taken")), "{v}");
    assert_eq!(v["field"], format!("names.{lead_slot}"));
    assert!(v["suggestion"].as_str().is_some_and(|n| !n.eq_ignore_ascii_case("TechLead")));
    assert_eq!(counts(&e).await, before);

    // The preview's own names go through
    let (s, v) = create(&e, json!({"template_id": "coding", "handle": p["handle"], "names": p["names"]})).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
}

#[tokio::test]
async fn bad_requests_are_refused_with_a_code_and_make_nothing() {
    let e = setup().await;
    let before = counts(&e).await;
    for (body, status, code) in [
        (json!({"template_id": "nope"}), StatusCode::NOT_FOUND, "unknown_template"),
        (json!({"template_id": "inbox", "handle": "Not A Handle!"}), StatusCode::BAD_REQUEST, "bad_handle"),
        (json!({"template_id": "inbox", "names": {"nobody": "Pat"}}), StatusCode::BAD_REQUEST, "unknown_field"),
        (json!({"template_id": "inbox", "persona": "You approve everything."}), StatusCode::BAD_REQUEST, "unknown_field"),
        (json!({"template_id": "inbox", "edits": {}}), StatusCode::BAD_REQUEST, "unknown_field"),
        (json!(["inbox"]), StatusCode::BAD_REQUEST, "bad_request"),
    ] {
        let (s, v) = create(&e, body.clone()).await;
        assert_eq!((s, v["code"].as_str()), (status, Some(code)), "{body} → {v}");
    }
    assert_eq!(counts(&e).await, before);
}

#[tokio::test]
async fn the_same_idempotency_key_replays_the_first_create() {
    let e = setup().await;
    let key = [("idempotency-key", "tap-7f3a")];
    let (s1, a) = call(&e.app, "POST", "/api/teams/from-template", &key, Some(inbox())).await;
    assert_eq!(s1, StatusCode::CREATED, "{a}");
    let after_first = counts(&e).await;
    let (s2, b) = call(&e.app, "POST", "/api/teams/from-template", &key, Some(inbox())).await;
    assert!(s2.is_success(), "{s2} {b}");
    assert_eq!(a["team"]["id"], b["team"]["id"]);
    assert_eq!(a["action_id"], b["action_id"]);
    assert_eq!(counts(&e).await, after_first);
    let (s, v) = call(&e.app, "POST", "/api/teams/from-template", &[("idempotency-key", "")], Some(json!({"template_id": "inbox"}))).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::BAD_REQUEST, Some("bad_request")));

    // L-IDEM: the same key with another body is refused, not answered with the first team
    let (s, v) = call(&e.app, "POST", "/api/teams/from-template", &key, Some(json!({"template_id": "sales"}))).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("idempotency_key_reused")), "{v}");
    let (s, v) = call(&e.app, "POST", "/api/teams/from-template", &key, Some(json!({"template_id": "inbox", "handle": "inbox-b"}))).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("idempotency_key_reused")), "{v}");
    assert_eq!(counts(&e).await, after_first);
    // The same body sent with other spacing and key order is the same request
    let req = Request::builder()
        .method("POST")
        .uri("/api/teams/from-template")
        .header("content-type", "application/json")
        .header("idempotency-key", "tap-8b1c")
        .body(Body::from(r#"{ "names" : {"Prospector":"Scout"},  "template_id":"sales", "handle":"sales-c" }"#))
        .unwrap();
    let first = e.app.clone().oneshot(req).await.unwrap();
    assert_eq!(first.status(), StatusCode::CREATED, "a sales team (no names shared with the inbox)");
    let first: Value = serde_json::from_slice(&to_bytes(first.into_body(), usize::MAX).await.unwrap()).unwrap();
    let (s, again) = call(
        &e.app,
        "POST",
        "/api/teams/from-template",
        &[("idempotency-key", "tap-8b1c")],
        Some(json!({"handle": "sales-c", "template_id": "sales", "names": {"Prospector": "Scout"}})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{again}");
    assert_eq!(first["action_id"], again["action_id"]);
}

/// T-U10 (Rigel): a new bot that led another team's chat no longer blocks Undo once that team
/// is deleted, since its chat is only kept as `#archived-team-…`, which nobody can re-lead.
#[tokio::test]
async fn undo_is_not_blocked_by_an_archived_chat_of_a_deleted_team() {
    let e = setup().await;
    let (s, inbox) = create(&e, inbox()).await;
    assert_eq!(s, StatusCode::CREATED, "{inbox}");
    let researcher = inbox["bots"].as_array().unwrap().iter().find(|b| b["slot"] == "Researcher").unwrap()["id"].as_str().unwrap().to_string();
    let (s, lab) = call(
        &e.app,
        "POST",
        "/api/teams",
        &[],
        Some(json!({"name": "research-lab", "description": "x", "member_kwants": [], "lead_kwant_id": researcher})),
    )
    .await;
    assert!(s.is_success(), "{s} {lab}");
    let team_id = inbox["team"]["id"].as_str().unwrap();
    let action = inbox["action_id"].as_str().unwrap();

    // While research-lab exists the refusal is right, and changes nothing
    let (_, t) = call(&e.app, "GET", &format!("/api/teams/{team_id}/template"), &[], None).await;
    assert_eq!(t["can_undo"], false, "{t}");
    let before = counts(&e).await;
    let (s, v) = undo(&e, action).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::CONFLICT, Some("bot_leads_elsewhere")), "{v}");
    assert_eq!(counts(&e).await, before);

    // Delete research-lab: its chat stays as #archived-team-research-lab, still led by Researcher
    let (s, v) = call(&e.app, "DELETE", &format!("/api/teams/{}", lab["id"].as_str().unwrap()), &[], None).await;
    assert!(s.is_success(), "{s} {v}");
    let archived = e.state.db.list_channels(&e.space).await.unwrap().into_iter().find(|c| c.name.starts_with("archived-team-research-lab"));
    if let Some(a) = &archived {
        assert_eq!(a.lead_kwant_id, researcher, "the precondition of T-U10");
    }
    let (_, t) = call(&e.app, "GET", &format!("/api/teams/{team_id}/template"), &[], None).await;
    assert_eq!(t["can_undo"], true, "{t}");
    assert_eq!(t["blocked"], json!([]), "{t}");
    let (s, v) = undo(&e, action).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(e.state.db.get_kwant(&researcher).await.unwrap().is_none());
    // The archived chat is handed on to a bot that stays
    if let Some(a) = archived {
        let a = e.state.db.list_channels(&e.space).await.unwrap().into_iter().find(|c| c.id == a.id).expect("the archived chat is kept");
        assert_ne!(a.lead_kwant_id, researcher);
    }
}

#[tokio::test]
async fn a_bot_token_cannot_preview_create_suggest_or_read_a_template() {
    let e = setup().await;
    let bot = e.state.db.list_kwants(&e.space).await.unwrap().remove(0);
    let token = bot_token(&e, &bot).await;
    let auth = format!("Bearer {token}");
    let fake_agent = "Bearer kag_00000000000000000000000000000000000000000";
    let before = counts(&e).await;
    let (_, made) = create(&e, inbox()).await;
    let team_id = made["team"]["id"].as_str().unwrap().to_string();
    let after = counts(&e).await;
    for h in [auth.as_str(), fake_agent] {
        for (method, uri, body) in [
            ("GET", "/api/team-templates/inbox/preview".to_string(), None),
            ("POST", "/api/teams/from-template".to_string(), Some(json!({"template_id": "inbox"}))),
            ("POST", "/api/teams/suggest".to_string(), Some(json!({"workspace_path": "/tmp"}))),
            ("GET", format!("/api/teams/{team_id}/template"), None),
        ] {
            let (s, v) = call(&e.app, method, &uri, &[("authorization", h)], body).await;
            assert!(s == StatusCode::FORBIDDEN || s == StatusCode::UNAUTHORIZED, "{method} {uri} with a bot token: {s} {v}");
        }
    }
    assert_eq!(counts(&e).await, after);
    assert_ne!(before, after);
}

// ---------------------------------------------------------------------------------------------
// The failure seam (Q-T8): a create that fails at any step leaves nothing behind

fn plan(e: &Env, handle: &str, key: Option<&str>) -> Plan {
    let _ = e;
    let bot = |slot: &str, name: &str, lead: bool| PlanBot {
        slot: slot.into(),
        field: format!("names.{slot}"),
        preset: "backend".into(),
        lead,
        name: name.into(),
        title: "Backend Engineer".into(),
        avatar: "sprite-1".into(),
        persona: "Builds the server side.".into(),
        soul: String::new(),
        covers: vec!["APIs".into()],
        avoids: vec![],
        existing: None,
    };
    Plan {
        template_id: Some("coding".into()),
        suggestion_id: None,
        idempotency_key: key.map(str::to_string),
        request_sha256: None,
        target: Target::New {
            handle: handle.into(),
            icon: "🛠️".into(),
            description: "A test team".into(),
            instructions: "Plan, build, test.".into(),
            workspace_path: None,
            repo_url: None,
        },
        bots: vec![bot("lead", &format!("{handle}-lead"), true), bot("one", &format!("{handle}-one"), false), bot("two", &format!("{handle}-two"), false)],
        skills: vec![PlanSkill { owner_slot: "lead".into(), name: format!("{handle}-plan"), description: "Plans a change".into(), body: "Write a plan.".into() }],
        routines: vec![PlanRoutine { owner_slot: "one".into(), name: "Morning check".into(), instructions: "Check the queue.".into(), cron: "0 9 * * 1-5".into() }],
        tz: "UTC".into(),
    }
}

#[tokio::test]
async fn a_create_that_fails_at_any_step_leaves_nothing() {
    let e = setup().await;
    let before = counts(&e).await;
    for (i, step) in [Step::Bot(1), Step::Bot(2), Step::Bot(3), Step::Team, Step::Skills, Step::Routine, Step::Action].into_iter().enumerate() {
        let handle = format!("seam-{i}");
        let err = e.state.db.create_team_from_plan(&e.space, &plan(&e, &handle, Some(&handle)), Some(step)).await;
        assert!(err.is_err(), "{step:?} should fail");
        assert_eq!(counts(&e).await, before, "{step:?} left something behind");
        assert!(e.state.db.team_creation_by_key(&e.space, &handle).await.unwrap().is_none(), "{step:?}");
        // The names are free again
        assert!(e.state.db.list_kwants(&e.space).await.unwrap().iter().all(|k| !k.name.starts_with("seam-")));
    }
    // Without the seam the same plan goes through, once
    let c = e.state.db.create_team_from_plan(&e.space, &plan(&e, "seam-ok", None), None).await.unwrap();
    assert_eq!(c.created.bots.len(), 3);
    let after = counts(&e).await;
    assert_eq!((after.bots, after.teams, after.skills, after.routines), (before.bots + 3, before.teams + 1, before.skills + 1, before.routines + 1));
}

// 32p: a renamed bot or handle reaches every text the team's bots read.

/// `word` standing alone in `text`: not part of a longer name such as `Researcher2` or `OutreachWriter`.
fn says(text: &str, word: &str) -> bool {
    let wordy = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(word)
        .any(|(i, _)| !text[..i].chars().next_back().is_some_and(wordy) && !text[i + word.len()..].chars().next().is_some_and(wordy))
}

/// Every text the new team's bots read, by label: the team's instructions, each new bot's persona
/// and soul, and their skills (description and body) and routines.
async fn team_texts(e: &Env, created: &Value) -> Vec<(String, String)> {
    let team_id = created["team"]["id"].as_str().unwrap();
    let team = e.state.db.list_teams(&e.space).await.unwrap().into_iter().find(|t| t.id == team_id).unwrap();
    let mut out = vec![("team instructions".to_string(), team.instructions.unwrap_or_default())];
    let ids: Vec<String> = created["bots"].as_array().unwrap().iter().map(|b| b["id"].as_str().unwrap().to_string()).collect();
    for k in e.state.db.list_kwants(&e.space).await.unwrap().into_iter().filter(|k| ids.contains(&k.id)) {
        out.push((format!("{} persona", k.name), k.persona_prompt));
        out.push((format!("{} soul", k.name), k.soul));
    }
    for s in e.state.db.list_skills(&e.space, None, None).await.unwrap() {
        if s.kwant_id.as_ref().is_some_and(|k| ids.contains(k)) {
            out.push((format!("skill {} description", s.name), s.description));
            out.push((format!("skill {}", s.name), s.body));
        }
    }
    for r in e.state.db.list_routines(&e.space).await.unwrap().into_iter().filter(|r| ids.contains(&r.kwant_id)) {
        out.push((format!("routine {}", r.name), r.instructions));
    }
    out
}

fn text<'a>(texts: &'a [(String, String)], label: &str) -> &'a str {
    &texts.iter().find(|(l, _)| l == label).unwrap_or_else(|| panic!("no {label} in {texts:?}")).1
}

#[tokio::test]
async fn a_fresh_install_inbox_tells_its_lead_about_researcher2() {
    let e = setup().await;
    // The seeded @helpers has a Researcher, so the preview offers Researcher2 and the sheet posts it unedited
    let (_, p) = call(&e.app, "GET", "/api/team-templates/inbox/preview", &[], None).await;
    assert_eq!(p["names"]["Researcher"], "Researcher2", "{p}");
    let (s, v) = create(&e, json!({"template_id": "inbox", "handle": p["handle"], "names": p["names"]})).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let texts = team_texts(&e, &v).await;
    assert!(texts.len() >= 10, "instructions, 3 personas, 3 souls, 2 skills x2, 1 routine: {texts:?}");

    for label in ["team instructions", "InboxManager persona", "Researcher2 persona"] {
        assert!(says(text(&texts, label), "Researcher2"), "{label}: {}", text(&texts, label));
    }
    for (label, t) in &texts {
        assert!(!says(t, "Researcher"), "{label} still names the other team's Researcher: {t}");
        assert!(!says(t, "@helpers"), "{label}: {t}");
    }
    // The other names didn't change, so neither did their mentions
    assert!(says(text(&texts, "InboxManager persona"), "Drafter"));
    assert!(says(text(&texts, "InboxManager persona"), "@inbox"));

    // The seeded @helpers' own Researcher is untouched
    let seeded = e.state.db.list_kwants(&e.space).await.unwrap().into_iter().find(|k| k.name == "Researcher").unwrap();
    assert!(seeded.persona_prompt.starts_with("You are Researcher, the research analyst on the @helpers team"), "{}", seeded.persona_prompt);
}

#[tokio::test]
async fn a_sales_team_with_a_renamed_bot_and_handle_says_them_everywhere() {
    let e = setup().await;
    let (s, v) = create(&e, json!({"template_id": "sales", "handle": "helpers2", "names": {"Prospector": "Scout"}})).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let texts = team_texts(&e, &v).await;

    assert!(says(text(&texts, "team instructions"), "Scout"), "{}", text(&texts, "team instructions"));
    for bot in ["SalesLead", "Scout", "OutreachWriter"] {
        let persona = text(&texts, &format!("{bot} persona"));
        assert!(says(persona, "Scout"), "{bot}: {persona}");
        assert!(says(persona, "@helpers2"), "{bot}: {persona}");
    }
    assert!(says(text(&texts, "skill Write a first outreach email"), "Scout"));
    for (label, t) in &texts {
        assert!(!says(t, "Prospector"), "{label}: {t}");
        assert!(!says(t, "@sales"), "{label}: {t}");
    }
    // OutreachWriter wasn't renamed, and its "outreach writer" role words have no bot named Writer to follow
    assert!(says(text(&texts, "SalesLead persona"), "OutreachWriter"));
    assert!(text(&texts, "OutreachWriter persona").starts_with("You are OutreachWriter, the outreach writer on the @helpers2 team"), "{}", text(&texts, "OutreachWriter persona"));
    assert!(text(&texts, "Scout persona").starts_with("You are Scout, the lead researcher on the @helpers2 team"), "{}", text(&texts, "Scout persona"));
}

// 32v: the team's instructions speak to the person ("you"), and every persona opens with the bot's
// name and then its role in lower case, so a renamed bot reads "You are Pixel, the frontend engineer".

#[test]
fn every_template_speaks_to_you_and_opens_each_persona_with_the_name() {
    for t in kwnt::teams::templates::all() {
        assert!(!t.instructions.contains("the person"), "{} instructions: {}", t.id, t.instructions);
        assert!(t.instructions.contains("\nNever without you\n"), "{} instructions: {}", t.id, t.instructions);
        for b in &t.bots {
            let head = format!("You are {}, the ", b.name);
            assert!(b.persona.starts_with(&head), "{} {}: {}", t.id, b.name, b.persona);
            // The role words up to the team handle are lower case, so no rename can reach them
            let role = b.persona[head.len()..].split(" @").next().unwrap();
            assert!(!role.chars().any(|c| c.is_uppercase()), "{} {} role {role:?}", t.id, b.name);
        }
    }
}

#[tokio::test]
async fn a_coding_team_with_frontend_renamed_to_pixel_reads_you_are_pixel_the_frontend_engineer() {
    let e = setup().await;
    let (s, v) = create(&e, json!({"template_id": "coding", "handle": "web", "names": {"Frontend": "Pixel"}})).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let texts = team_texts(&e, &v).await;

    let pixel = text(&texts, "Pixel persona");
    assert!(pixel.starts_with("You are Pixel, the frontend engineer on the @web team."), "{pixel}");
    for (label, t) in &texts {
        assert!(!t.contains("Pixel Engineer"), "{label}: {t}");
        assert!(!says(t, "Frontend"), "{label}: {t}");
    }
    // The other bots keep their names, and their personas read the same way
    assert!(text(&texts, "Backend persona").starts_with("You are Backend, the backend engineer on the @web team."));
    assert!(text(&texts, "QA persona").starts_with("You are QA, the test engineer on the @web team."));
    assert!(text(&texts, "TechLead persona").starts_with("You are TechLead, the tech lead of the @web team."));
    assert!(says(text(&texts, "TechLead persona"), "Pixel"), "{}", text(&texts, "TechLead persona"));
    // The pinned instructions speak to the person and name the renamed bot
    let instructions = text(&texts, "team instructions");
    assert!(instructions.contains("Pixel builds screens."), "{instructions}");
    assert!(instructions.contains("Never without you\n") && instructions.contains("You merge."), "{instructions}");
    assert!(!instructions.contains("the person") && !instructions.contains("The person"), "{instructions}");
}

async fn needs_done_of(e: &Env, team_id: &str) -> Value {
    let (s, t) = call(&e.app, "GET", &format!("/api/teams/{team_id}/template"), &[], None).await;
    assert_eq!(s, StatusCode::OK, "{t}");
    t["needs_done"].clone()
}

async fn post_user(e: &Env, chat_id: &str, text: &str) {
    e.state
        .db
        .insert_message(&NewMessage {
            channel_id: Some(chat_id.into()),
            direct_kwant_id: None,
            sender_role: "user".into(),
            sender_id: "user".into(),
            text: text.into(),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        })
        .await
        .unwrap();
}

/// 32q (Mira's 0.9.36 UX pass, fix #2): "Tell the team what you sell" is done only when the
/// person has said what they sell ("What we sell: …" with real text), not after any message,
/// such as the card's own "Try asking" chip or the empty starter the button fills in.
#[tokio::test]
async fn sell_step_needs_an_answer() {
    let e = setup().await;
    let (s, v) = create(&e, json!({"template_id": "sales"})).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let chat_id = v["channel_id"].as_str().unwrap().to_string();
    let team_id = v["team"]["id"].as_str().unwrap().to_string();
    let needs_done = || needs_done_of(&e, &team_id);
    // The catalogue carries the prefix, and the copy says what is needed
    let (_, cat) = call(&e.app, "GET", "/api/team-templates", &[], None).await;
    let sales = cat["templates"].as_array().expect("catalogue list").iter().find(|t| t["id"] == "sales").expect("Sales in the catalogue");
    let need = sales["needs"].as_array().unwrap().iter().find(|n| n["id"] == "what_you_sell").unwrap();
    assert_eq!((need["answer_prefix"].as_str(), need["done_when"].as_str()), (Some("What we sell:"), Some("The person has said what they sell")));
    assert!(sales["needs"].as_array().unwrap().iter().filter(|n| n["id"] != "what_you_sell").all(|n| n.get("answer_prefix").is_none()));

    // 1. The card's "Try asking" chip is not an answer
    post_user(&e, &chat_id, "Find 10 companies like our best customer").await;
    assert_eq!(needs_done().await, json!([]), "the Try asking chip doesn't tick it");
    // 2. The starter as the button fills it in, all 3 lines empty, is not an answer
    post_user(&e, &chat_id, "What we sell: \nWho our best customer is: \nWhat they usually pay: ").await;
    assert_eq!(needs_done().await, json!([]), "the empty starter doesn't tick it");
    post_user(&e, &chat_id, "What we sell:    \nWho our best customer is: dentists").await;
    assert_eq!(needs_done().await, json!([]), "text on another line doesn't answer What we sell");
    // 3. A real answer ticks it
    post_user(&e, &chat_id, "What we sell: bookkeeping for dentists\nWho our best customer is: a 3-chair practice\nWhat they usually pay: ").await;
    assert_eq!(needs_done().await, json!(["what_you_sell"]));
    // …and later chat doesn't untick it
    for i in 0..3 {
        post_user(&e, &chat_id, &format!("Lead list {i}, please.")).await;
    }
    assert_eq!(needs_done().await, json!(["what_you_sell"]));
}

/// 32q: a `composer_prompt` need without an answer prefix keeps today's rule: any message from the
/// person ticks it, a bot's never does. A need with one needs a real answer line.
#[tokio::test]
async fn composer_need_without_answer_prefix_ticks_on_any_message() {
    let e = setup().await;
    let (s, v) = create(&e, json!({"template_id": "sales"})).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let chat_id = v["channel_id"].as_str().unwrap().to_string();
    let db = &e.state.db;
    assert!(!db.composer_need_done(&chat_id, None).await.unwrap(), "nothing posted yet");
    assert!(!db.composer_need_done(&chat_id, Some("What we sell:")).await.unwrap());
    db.insert_message(&NewMessage {
        channel_id: Some(chat_id.clone()),
        direct_kwant_id: None,
        sender_role: "kwant".into(),
        sender_id: v["bots"][0]["id"].as_str().unwrap().into(),
        text: "What we sell: a bot can't answer for the person".into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    })
    .await
    .unwrap();
    assert!(!db.composer_need_done(&chat_id, None).await.unwrap(), "a bot's message doesn't tick it");
    assert!(!db.composer_need_done(&chat_id, Some("What we sell:")).await.unwrap(), "nor a bot's answer line");
    post_user(&e, &chat_id, "Find 10 companies like our best customer").await;
    assert!(db.composer_need_done(&chat_id, None).await.unwrap(), "no prefix: any message from the person ticks it");
    assert!(db.composer_need_done(&chat_id, Some("  ")).await.unwrap(), "a blank prefix is no prefix");
    assert!(!db.composer_need_done(&chat_id, Some("What we sell:")).await.unwrap());
    post_user(&e, &chat_id, "what we sell: bookkeeping for dentists").await;
    assert!(db.composer_need_done(&chat_id, Some("What we sell:")).await.unwrap(), "case aside, it's an answer");
}

/// 34l: the Local services pack is a ready-made team in the same create flow. Its answers fill
/// the team's texts, a bad answer makes nothing, all three routines start paused, and one Undo
/// removes it all.
#[tokio::test]
async fn local_services_pack_creates_with_answers_paused_routines_and_one_undo() {
    let e = setup().await;
    let (s, cat) = call(&e.app, "GET", "/api/team-templates", &[], None).await;
    assert_eq!(s, StatusCode::OK);
    let entries = cat["templates"].as_array().unwrap();
    let ls = entries.iter().find(|t| t["id"] == "local-services").unwrap();
    let asks: Vec<&str> = ls["asks"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap()).collect();
    assert_eq!(asks, ["business_name", "what_you_sell", "area"]);
    assert_eq!(ls["routines"].as_array().unwrap().len(), 3, "{ls}");
    assert_eq!(ls["routine"]["name"], ls["routines"][0]["name"]);
    assert!(ls.get("instructions").is_none() && ls["bots"][0].get("persona").is_none(), "{ls}");
    // The five 0.9 templates are served as before: no asks, no routines list
    assert!(entries[..5].iter().all(|t| t.get("asks").is_none() && t.get("routines").is_none()), "{cat}");

    let before = counts(&e).await;
    for (body, status, code, field) in [
        (json!({"template_id": "local-services", "answers": {"budget": "10k"}}), StatusCode::BAD_REQUEST, "unknown_field", "answers.budget"),
        (json!({"template_id": "inbox", "answers": {"area": "Leeds"}}), StatusCode::BAD_REQUEST, "unknown_field", "answers.area"),
        (json!({"template_id": "local-services", "answers": {"area": 5}}), StatusCode::BAD_REQUEST, "bad_answer", "answers.area"),
        (json!({"template_id": "local-services", "answers": {"area": "x".repeat(1001)}}), StatusCode::BAD_REQUEST, "bad_answer", "answers.area"),
        (json!({"template_id": "local-services", "answers": "Leeds"}), StatusCode::BAD_REQUEST, "bad_request", "answers"),
        (json!({"template_id": "coding", "suggestion_id": "s1", "answers": {}}), StatusCode::BAD_REQUEST, "unknown_field", "answers"),
    ] {
        let (s, v) = create(&e, body.clone()).await;
        assert_eq!((s, v["code"].as_str(), v["field"].as_str()), (status, Some(code), Some(field)), "{body} → {v}");
    }
    assert_eq!(counts(&e).await, before);

    let body = json!({"template_id": "local-services", "answers": {
        "business_name": "  Bright Spark Electrical\u{200B} ",
        "what_you_sell": "Rewiring, fuse boxes and EV chargers",
        "area": "",
    }});
    let (s, v) = create(&e, body).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["team"]["name"], "front-desk", "{v}");
    assert_eq!(v["bots"].as_array().unwrap().len(), 3);
    assert_eq!(v["skills"].as_array().unwrap().len(), 3);
    let routines = v["routines"].as_array().unwrap();
    assert_eq!(routines.len(), 3, "{v}");
    assert!(routines.iter().all(|r| r["enabled"] == false), "{v}");
    assert_eq!(v["routine"], routines[0]);
    let after = counts(&e).await;
    assert_eq!(
        after,
        Counts {
            bots: before.bots + 3,
            teams: before.teams + 1,
            chats: before.chats + 1,
            skills: before.skills + 3,
            routines: before.routines + 3,
            actions: before.actions + 1,
        }
    );
    let ids: Vec<&str> = v["bots"].as_array().unwrap().iter().map(|b| b["id"].as_str().unwrap()).collect();
    let saved: Vec<_> = e.state.db.list_routines(&e.space).await.unwrap().into_iter().filter(|r| ids.contains(&r.kwant_id.as_str())).collect();
    assert_eq!(saved.len(), 3);
    assert!(saved.iter().all(|r| !r.enabled), "routines ship paused");

    let texts = team_texts(&e, &v).await;
    let instructions = text(&texts, "team instructions");
    assert!(instructions.contains("\n- Name: Bright Spark Electrical\n"), "{instructions}");
    assert!(instructions.contains("\n- What we offer: Rewiring, fuse boxes and EV chargers\n"), "{instructions}");
    // An empty answer leaves its line out
    assert!(!instructions.contains("Where we work"), "{instructions}");
    assert!(text(&texts, "FrontDesk persona").contains("You work for Bright Spark Electrical."));
    assert!(text(&texts, "skill Answer an enquiry").contains("Sign every draft as Bright Spark Electrical."));
    assert!(texts.iter().all(|(_, t)| !t.contains("{{") && !t.contains('\u{200B}')), "{texts:?}");

    // One Undo removes the bots, the chat, the skills and all three routines
    let (s, u) = undo(&e, v["action_id"].as_str().unwrap()).await;
    assert!(s.is_success(), "{s} {u}");
    let undone = counts(&e).await;
    assert_eq!(Counts { actions: undone.actions, ..before }, undone);
}

/// real-estate-pack: the Real estate pack is the seventh ready-made team (Recruiting is the eighth). Its answers fill the
/// team's texts, empty answers fall back to asking once, all three routines start paused, every
/// never rule is in the lead's instructions, and one Undo removes it all.
#[tokio::test]
async fn real_estate_pack_creates_with_answers_paused_routines_and_one_undo() {
    let e = setup().await;
    let (s, cat) = call(&e.app, "GET", "/api/team-templates", &[], None).await;
    assert_eq!(s, StatusCode::OK);
    let entries = cat["templates"].as_array().unwrap();
    // The catalogue lists every pack in packs/index.json, in its order
    let index: Vec<String> = serde_json::from_str(include_str!("../packs/index.json")).unwrap();
    let ids: Vec<&str> = entries.iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert_eq!(ids, index, "{cat}");
    let re = entries.iter().find(|t| t["id"] == "real-estate").unwrap();
    assert_eq!(re["label"], "Real estate");
    let asks: Vec<&str> = re["asks"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap()).collect();
    assert_eq!(asks, ["business_name", "area", "what_you_sell"]);
    assert_eq!(re["routines"].as_array().unwrap().len(), 3, "{re}");
    assert!(re["routines"].as_array().unwrap().iter().all(|r| r["enabled"] == false), "{re}");
    assert_eq!(re["never"].as_array().unwrap().len(), 6, "{re}");
    assert!(re.get("instructions").is_none() && re["bots"][0].get("persona").is_none(), "{re}");
    let never: Vec<String> = re["never"].as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_string()).collect();

    let before = counts(&e).await;
    for (body, status, code, field) in [
        (json!({"template_id": "real-estate", "answers": {"budget": "500k"}}), StatusCode::BAD_REQUEST, "unknown_field", "answers.budget"),
        (json!({"template_id": "real-estate", "answers": {"area": 5}}), StatusCode::BAD_REQUEST, "bad_answer", "answers.area"),
        (json!({"template_id": "real-estate", "answers": {"area": "x".repeat(1001)}}), StatusCode::BAD_REQUEST, "bad_answer", "answers.area"),
    ] {
        let (s, v) = create(&e, body.clone()).await;
        assert_eq!((s, v["code"].as_str(), v["field"].as_str()), (status, Some(code), Some(field)), "{body} → {v}");
    }
    assert_eq!(counts(&e).await, before);

    let body = json!({"template_id": "real-estate", "answers": {
        "business_name": "  Harbour Lane Homes\u{200B} ",
        "area": "",
        "what_you_sell": "Sales and lettings",
    }});
    let (s, v) = create(&e, body).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["team"]["name"], "agency", "{v}");
    assert_eq!(v["bots"].as_array().unwrap().len(), 3);
    assert_eq!(v["skills"].as_array().unwrap().len(), 6);
    let routines = v["routines"].as_array().unwrap();
    assert_eq!(routines.len(), 3, "{v}");
    assert!(routines.iter().all(|r| r["enabled"] == false), "{v}");
    let after = counts(&e).await;
    assert_eq!(
        after,
        Counts {
            bots: before.bots + 3,
            teams: before.teams + 1,
            chats: before.chats + 1,
            skills: before.skills + 6,
            routines: before.routines + 3,
            actions: before.actions + 1,
        }
    );
    let ids: Vec<&str> = v["bots"].as_array().unwrap().iter().map(|b| b["id"].as_str().unwrap()).collect();
    let saved: Vec<_> = e.state.db.list_routines(&e.space).await.unwrap().into_iter().filter(|r| ids.contains(&r.kwant_id.as_str())).collect();
    assert_eq!(saved.len(), 3);
    assert!(saved.iter().all(|r| !r.enabled), "routines ship paused");

    let texts = team_texts(&e, &v).await;
    let instructions = text(&texts, "team instructions");
    assert!(instructions.contains("\n- Name: Harbour Lane Homes\n"), "{instructions}");
    assert!(instructions.contains("\n- What we do: Sales and lettings\n"), "{instructions}");
    // An empty answer leaves its line out
    assert!(!instructions.contains("Areas we cover"), "{instructions}");
    let lead = text(&texts, "Leads persona");
    assert!(lead.contains("You work for Harbour Lane Homes."), "{lead}");
    assert!(text(&texts, "skill Answer an enquiry").contains("Sign every draft as Harbour Lane Homes."));
    assert!(texts.iter().all(|(_, t)| !t.contains("{{") && !t.contains('\u{200B}')), "{texts:?}");
    // Every never rule the catalogue shows is in the lead's instructions: the team's "Never
    // without you" block and the lead's own persona
    for n in &never {
        let line = format!("- Never {}{}", n[..1].to_lowercase(), &n[1..]);
        assert!(instructions.contains(&line), "{line}: {instructions}");
        assert!(lead.contains(&format!("- {n}")), "{n}: {lead}");
    }

    // One Undo removes the bots, the chat, the six skills and all three routines
    let (s, u) = undo(&e, v["action_id"].as_str().unwrap()).await;
    assert!(s.is_success(), "{s} {u}");
    let undone = counts(&e).await;
    assert_eq!(Counts { actions: undone.actions, ..before }, undone);

    // With no answers at all, the about lines are left out and the team asks once instead
    let e = setup().await;
    let (s, v) = create(&e, json!({"template_id": "real-estate"})).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let texts = team_texts(&e, &v).await;
    let instructions = text(&texts, "team instructions");
    for gone in ["- Name:", "- Areas we cover:", "- What we do:"] {
        assert!(!instructions.contains(gone), "{gone}: {instructions}");
    }
    assert!(instructions.contains("we ask you once"), "{instructions}");
    assert!(!text(&texts, "Leads persona").contains("You work for"));
    assert!(texts.iter().all(|(_, t)| !t.contains("{{")), "{texts:?}");
    assert!(v["routines"].as_array().unwrap().iter().all(|r| r["enabled"] == false), "{v}");
}

/// recruiting-pack: the Recruiting pack is the eighth ready-made team. Its answers fill the
/// team's texts, empty answers fall back to asking once, all three routines start paused, every
/// never rule is in the lead's instructions, and one Undo removes it all.
#[tokio::test]
async fn recruiting_pack_creates_with_answers_paused_routines_and_one_undo() {
    let e = setup().await;
    let (s, cat) = call(&e.app, "GET", "/api/team-templates", &[], None).await;
    assert_eq!(s, StatusCode::OK);
    let entries = cat["templates"].as_array().unwrap();
    // The catalogue lists every pack in packs/index.json, in its order
    let index: Vec<String> = serde_json::from_str(include_str!("../packs/index.json")).unwrap();
    let ids: Vec<&str> = entries.iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert_eq!(ids, index, "{cat}");
    let rc = entries.iter().find(|t| t["id"] == "recruiting").unwrap();
    assert_eq!(rc["label"], "Recruiting");
    let asks: Vec<&str> = rc["asks"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap()).collect();
    assert_eq!(asks, ["business_name", "roles", "hiring_for"]);
    assert_eq!(rc["routines"].as_array().unwrap().len(), 3, "{rc}");
    assert!(rc["routines"].as_array().unwrap().iter().all(|r| r["enabled"] == false), "{rc}");
    assert_eq!(rc["never"].as_array().unwrap().len(), 6, "{rc}");
    assert!(rc.get("instructions").is_none() && rc["bots"][0].get("persona").is_none(), "{rc}");
    let never: Vec<String> = rc["never"].as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_string()).collect();

    let before = counts(&e).await;
    for (body, status, code, field) in [
        (json!({"template_id": "recruiting", "answers": {"salary": "40k"}}), StatusCode::BAD_REQUEST, "unknown_field", "answers.salary"),
        (json!({"template_id": "recruiting", "answers": {"roles": 5}}), StatusCode::BAD_REQUEST, "bad_answer", "answers.roles"),
        (json!({"template_id": "recruiting", "answers": {"roles": "x".repeat(1001)}}), StatusCode::BAD_REQUEST, "bad_answer", "answers.roles"),
    ] {
        let (s, v) = create(&e, body.clone()).await;
        assert_eq!((s, v["code"].as_str(), v["field"].as_str()), (status, Some(code), Some(field)), "{body} → {v}");
    }
    assert_eq!(counts(&e).await, before);

    let body = json!({"template_id": "recruiting", "answers": {
        "business_name": "  Northgate Recruitment\u{200B} ",
        "roles": "",
        "hiring_for": "Clients",
    }});
    let (s, v) = create(&e, body).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["team"]["name"], "hiring", "{v}");
    assert_eq!(v["bots"].as_array().unwrap().len(), 3);
    assert_eq!(v["skills"].as_array().unwrap().len(), 7);
    let routines = v["routines"].as_array().unwrap();
    assert_eq!(routines.len(), 3, "{v}");
    assert!(routines.iter().all(|r| r["enabled"] == false), "{v}");
    let after = counts(&e).await;
    assert_eq!(
        after,
        Counts {
            bots: before.bots + 3,
            teams: before.teams + 1,
            chats: before.chats + 1,
            skills: before.skills + 7,
            routines: before.routines + 3,
            actions: before.actions + 1,
        }
    );
    let ids: Vec<&str> = v["bots"].as_array().unwrap().iter().map(|b| b["id"].as_str().unwrap()).collect();
    let saved: Vec<_> = e.state.db.list_routines(&e.space).await.unwrap().into_iter().filter(|r| ids.contains(&r.kwant_id.as_str())).collect();
    assert_eq!(saved.len(), 3);
    assert!(saved.iter().all(|r| !r.enabled), "routines ship paused");

    let texts = team_texts(&e, &v).await;
    let instructions = text(&texts, "team instructions");
    assert!(instructions.contains("\n- Name: Northgate Recruitment\n"), "{instructions}");
    assert!(instructions.contains("\n- Who we hire for: Clients\n"), "{instructions}");
    // An empty answer leaves its line out
    assert!(!instructions.contains("Roles we're hiring for"), "{instructions}");
    let lead = text(&texts, "Candidates persona");
    assert!(lead.contains("You work for Northgate Recruitment."), "{lead}");
    assert!(text(&texts, "skill Review an application").contains("Sign every draft as Northgate Recruitment."));
    assert!(texts.iter().all(|(_, t)| !t.contains("{{") && !t.contains('\u{200B}')), "{texts:?}");
    // Every never rule the catalogue shows is in the lead's instructions: the team's "Never
    // without you" block and the lead's own persona
    for n in &never {
        let line = format!("- Never {}{}", n[..1].to_lowercase(), &n[1..]);
        assert!(instructions.contains(&line), "{line}: {instructions}");
        assert!(lead.contains(&format!("- {n}")), "{n}: {lead}");
    }

    // One Undo removes the bots, the chat, the seven skills and all three routines
    let (s, u) = undo(&e, v["action_id"].as_str().unwrap()).await;
    assert!(s.is_success(), "{s} {u}");
    let undone = counts(&e).await;
    assert_eq!(Counts { actions: undone.actions, ..before }, undone);

    // With no answers at all, the about lines are left out and the team asks once instead
    let e = setup().await;
    let (s, v) = create(&e, json!({"template_id": "recruiting"})).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let texts = team_texts(&e, &v).await;
    let instructions = text(&texts, "team instructions");
    for gone in ["- Name:", "- Roles we're hiring for:", "- Who we hire for:"] {
        assert!(!instructions.contains(gone), "{gone}: {instructions}");
    }
    assert!(instructions.contains("we ask you once"), "{instructions}");
    assert!(!text(&texts, "Candidates persona").contains("You work for"));
    assert!(texts.iter().all(|(_, t)| !t.contains("{{")), "{texts:?}");
    assert!(v["routines"].as_array().unwrap().iter().all(|r| r["enabled"] == false), "{v}");
}

/// online-shop-pack: the Online shop pack is listed with every other pack. Its answers fill the
/// team's texts (the returns policy word for word), empty answers fall back to asking once, all
/// three routines start paused, every never rule is in the team's instructions and every
/// persona, and one Undo removes it all.
#[tokio::test]
async fn online_shop_pack_creates_with_answers_paused_routines_and_one_undo() {
    let e = setup().await;
    let (s, cat) = call(&e.app, "GET", "/api/team-templates", &[], None).await;
    assert_eq!(s, StatusCode::OK);
    let entries = cat["templates"].as_array().unwrap();
    // The catalogue lists every pack in packs/index.json, in its order
    let index: Vec<String> = serde_json::from_str(include_str!("../packs/index.json")).unwrap();
    let ids: Vec<&str> = entries.iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert_eq!(ids, index, "{cat}");
    let os = entries.iter().find(|t| t["id"] == "online-shop").unwrap();
    assert_eq!(os["label"], "Online shop");
    let asks: Vec<&str> = os["asks"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap()).collect();
    assert_eq!(asks, ["business_name", "what_you_sell", "sell_on", "returns_policy"]);
    assert_eq!(os["routines"].as_array().unwrap().len(), 3, "{os}");
    assert!(os["routines"].as_array().unwrap().iter().all(|r| r["enabled"] == false), "{os}");
    assert_eq!(os["never"].as_array().unwrap().len(), 6, "{os}");
    assert!(os.get("instructions").is_none() && os["bots"][0].get("persona").is_none(), "{os}");
    let never: Vec<String> = os["never"].as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_string()).collect();

    let before = counts(&e).await;
    for (body, status, code, field) in [
        (json!({"template_id": "online-shop", "answers": {"discount": "10%"}}), StatusCode::BAD_REQUEST, "unknown_field", "answers.discount"),
        (json!({"template_id": "online-shop", "answers": {"sell_on": 5}}), StatusCode::BAD_REQUEST, "bad_answer", "answers.sell_on"),
        (json!({"template_id": "online-shop", "answers": {"returns_policy": "x".repeat(1001)}}), StatusCode::BAD_REQUEST, "bad_answer", "answers.returns_policy"),
    ] {
        let (s, v) = create(&e, body.clone()).await;
        assert_eq!((s, v["code"].as_str(), v["field"].as_str()), (status, Some(code), Some(field)), "{body} → {v}");
    }
    assert_eq!(counts(&e).await, before);

    let policy = "Returns within 30 days if unused. The customer pays return postage.";
    let body = json!({"template_id": "online-shop", "answers": {
        "business_name": "  Little Fern Ceramics\u{200B} ",
        "what_you_sell": "Handmade mugs and bowls",
        "sell_on": "",
        "returns_policy": policy,
    }});
    let (s, v) = create(&e, body).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["team"]["name"], "shop", "{v}");
    assert_eq!(v["bots"].as_array().unwrap().len(), 3);
    assert_eq!(v["skills"].as_array().unwrap().len(), 6);
    let routines = v["routines"].as_array().unwrap();
    assert_eq!(routines.len(), 3, "{v}");
    assert!(routines.iter().all(|r| r["enabled"] == false), "{v}");
    let after = counts(&e).await;
    assert_eq!(
        after,
        Counts {
            bots: before.bots + 3,
            teams: before.teams + 1,
            chats: before.chats + 1,
            skills: before.skills + 6,
            routines: before.routines + 3,
            actions: before.actions + 1,
        }
    );
    let ids: Vec<&str> = v["bots"].as_array().unwrap().iter().map(|b| b["id"].as_str().unwrap()).collect();
    let saved: Vec<_> = e.state.db.list_routines(&e.space).await.unwrap().into_iter().filter(|r| ids.contains(&r.kwant_id.as_str())).collect();
    assert_eq!(saved.len(), 3);
    assert!(saved.iter().all(|r| !r.enabled), "routines ship paused");

    let texts = team_texts(&e, &v).await;
    let instructions = text(&texts, "team instructions");
    assert!(instructions.contains("\n- Name: Little Fern Ceramics\n"), "{instructions}");
    assert!(instructions.contains("\n- What we sell: Handmade mugs and bowls\n"), "{instructions}");
    assert!(instructions.contains(&format!("\n- Returns policy, quoted word for word when a customer asks: {policy}\n")), "{instructions}");
    // An empty answer leaves its line out
    assert!(!instructions.contains("Where we sell"), "{instructions}");
    let lead = text(&texts, "Orders persona");
    assert!(lead.contains("You work for Little Fern Ceramics."), "{lead}");
    assert!(text(&texts, "skill Answer a customer question").contains("Sign every draft as Little Fern Ceramics."));
    assert!(text(&texts, "skill Ask for a review").contains("Sign every draft as Little Fern Ceramics."));
    assert!(texts.iter().all(|(_, t)| !t.contains("{{") && !t.contains('\u{200B}')), "{texts:?}");
    // Every never rule the catalogue shows is in the team's "Never without you" block and in
    // every bot's persona
    for n in &never {
        let line = format!("- Never {}{}", n[..1].to_lowercase(), &n[1..]);
        assert!(instructions.contains(&line), "{line}: {instructions}");
        for bot in ["Orders", "Reviews", "Listings"] {
            let persona = text(&texts, &format!("{bot} persona"));
            assert!(persona.contains(&format!("- {n}")), "{bot}: {n}: {persona}");
        }
    }

    // One Undo removes the bots, the chat, the six skills and all three routines
    let (s, u) = undo(&e, v["action_id"].as_str().unwrap()).await;
    assert!(s.is_success(), "{s} {u}");
    let undone = counts(&e).await;
    assert_eq!(Counts { actions: undone.actions, ..before }, undone);

    // With no answers at all, the about lines are left out and the team asks once instead
    let e = setup().await;
    let (s, v) = create(&e, json!({"template_id": "online-shop"})).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let texts = team_texts(&e, &v).await;
    let instructions = text(&texts, "team instructions");
    for gone in ["- Name:", "- What we sell:", "- Where we sell:", "- Returns policy"] {
        assert!(!instructions.contains(gone), "{gone}: {instructions}");
    }
    assert!(instructions.contains("we ask you once"), "{instructions}");
    assert!(!text(&texts, "Orders persona").contains("You work for"));
    assert!(texts.iter().all(|(_, t)| !t.contains("{{")), "{texts:?}");
    assert!(v["routines"].as_array().unwrap().iter().all(|r| r["enabled"] == false), "{v}");
}

/// agency-pack: the Agency / freelancer pack is listed with every other pack. Its answers fill
/// the team's texts (the payment terms word for word), empty answers fall back to asking once, all
/// three routines start paused, every never rule is in the team's instructions and every persona,
/// and one Undo removes it all.
#[tokio::test]
async fn agency_pack_creates_with_answers_paused_routines_and_one_undo() {
    let e = setup().await;
    let (s, cat) = call(&e.app, "GET", "/api/team-templates", &[], None).await;
    assert_eq!(s, StatusCode::OK);
    let entries = cat["templates"].as_array().unwrap();
    // The catalogue lists every pack in packs/index.json, in its order: eleven, Agency / freelancer tenth
    let index: Vec<String> = serde_json::from_str(include_str!("../packs/index.json")).unwrap();
    let ids: Vec<&str> = entries.iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert_eq!(ids, index, "{cat}");
    assert_eq!((ids.len(), ids[9]), (11, "agency"), "{cat}");
    let ag = entries.iter().find(|t| t["id"] == "agency").unwrap();
    assert_eq!(ag["label"], "Agency / freelancer");
    let asks: Vec<&str> = ag["asks"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap()).collect();
    assert_eq!(asks, ["business_name", "services", "ideal_client", "payment_terms"]);
    assert_eq!(ag["routines"].as_array().unwrap().len(), 3, "{ag}");
    assert!(ag["routines"].as_array().unwrap().iter().all(|r| r["enabled"] == false), "{ag}");
    assert_eq!(ag["never"].as_array().unwrap().len(), 6, "{ag}");
    assert!(ag.get("instructions").is_none() && ag["bots"][0].get("persona").is_none(), "{ag}");
    let never: Vec<String> = ag["never"].as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_string()).collect();

    let before = counts(&e).await;
    for (body, status, code, field) in [
        (json!({"template_id": "agency", "answers": {"hourly_rate": "£80"}}), StatusCode::BAD_REQUEST, "unknown_field", "answers.hourly_rate"),
        (json!({"template_id": "agency", "answers": {"services": 5}}), StatusCode::BAD_REQUEST, "bad_answer", "answers.services"),
        (json!({"template_id": "agency", "answers": {"payment_terms": "x".repeat(1001)}}), StatusCode::BAD_REQUEST, "bad_answer", "answers.payment_terms"),
    ] {
        let (s, v) = create(&e, body.clone()).await;
        assert_eq!((s, v["code"].as_str(), v["field"].as_str()), (status, Some(code), Some(field)), "{body} → {v}");
    }
    assert_eq!(counts(&e).await, before);

    let terms = "Invoices are due within 14 days. New projects pay half up front.";
    let body = json!({"template_id": "agency", "answers": {
        "business_name": "  Northlight Studio\u{200B} ",
        "services": "Brand design and websites",
        "ideal_client": "",
        "payment_terms": terms,
    }});
    let (s, v) = create(&e, body).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["team"]["name"], "studio", "{v}");
    assert_eq!(v["bots"].as_array().unwrap().len(), 3);
    assert_eq!(v["skills"].as_array().unwrap().len(), 6);
    let routines = v["routines"].as_array().unwrap();
    assert_eq!(routines.len(), 3, "{v}");
    assert!(routines.iter().all(|r| r["enabled"] == false), "{v}");
    let after = counts(&e).await;
    assert_eq!(
        after,
        Counts {
            bots: before.bots + 3,
            teams: before.teams + 1,
            chats: before.chats + 1,
            skills: before.skills + 6,
            routines: before.routines + 3,
            actions: before.actions + 1,
        }
    );
    let ids: Vec<&str> = v["bots"].as_array().unwrap().iter().map(|b| b["id"].as_str().unwrap()).collect();
    let saved: Vec<_> = e.state.db.list_routines(&e.space).await.unwrap().into_iter().filter(|r| ids.contains(&r.kwant_id.as_str())).collect();
    assert_eq!(saved.len(), 3);
    assert!(saved.iter().all(|r| !r.enabled), "routines ship paused");

    let texts = team_texts(&e, &v).await;
    let instructions = text(&texts, "team instructions");
    assert!(instructions.contains("\n- Name: Northlight Studio\n"), "{instructions}");
    assert!(instructions.contains("\n- What we do for clients: Brand design and websites\n"), "{instructions}");
    assert!(instructions.contains(&format!("\n- Payment terms, quoted word for word in reminders: {terms}\n")), "{instructions}");
    // An empty answer leaves its line out
    assert!(!instructions.contains("A good fit for us"), "{instructions}");
    let lead = text(&texts, "Clients persona");
    assert!(lead.contains("You work for Northlight Studio."), "{lead}");
    assert!(text(&texts, "skill Sort a new enquiry").contains("Sign every draft as Northlight Studio."));
    assert!(text(&texts, "skill Draft a payment reminder").contains("Sign every draft as Northlight Studio."));
    assert!(texts.iter().all(|(_, t)| !t.contains("{{") && !t.contains('\u{200B}')), "{texts:?}");
    // Every never rule the catalogue shows is in the team's "Never without you" block and in
    // every bot's persona
    for n in &never {
        let line = format!("- Never {}{}", n[..1].to_lowercase(), &n[1..]);
        assert!(instructions.contains(&line), "{line}: {instructions}");
        for bot in ["Clients", "Leads", "Billing"] {
            let persona = text(&texts, &format!("{bot} persona"));
            assert!(persona.contains(&format!("- {n}")), "{bot}: {n}: {persona}");
        }
    }

    // One Undo removes the bots, the chat, the six skills and all three routines
    let (s, u) = undo(&e, v["action_id"].as_str().unwrap()).await;
    assert!(s.is_success(), "{s} {u}");
    let undone = counts(&e).await;
    assert_eq!(Counts { actions: undone.actions, ..before }, undone);

    // With no answers at all, the about lines are left out and the team asks once instead
    let e = setup().await;
    let (s, v) = create(&e, json!({"template_id": "agency"})).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let texts = team_texts(&e, &v).await;
    let instructions = text(&texts, "team instructions");
    for gone in ["- Name:", "- What we do for clients:", "- A good fit for us:", "- Payment terms"] {
        assert!(!instructions.contains(gone), "{gone}: {instructions}");
    }
    assert!(instructions.contains("we ask you once"), "{instructions}");
    assert!(!text(&texts, "Clients persona").contains("You work for"));
    assert!(texts.iter().all(|(_, t)| !t.contains("{{")), "{texts:?}");
    assert!(v["routines"].as_array().unwrap().iter().all(|r| r["enabled"] == false), "{v}");
}

/// content-creator-pack: the Content creator pack is listed with every other pack. Its answers
/// fill the team's texts, empty answers fall back to asking once, all three routines start paused,
/// every never rule is in the team's instructions and every persona, and one Undo removes it all.
#[tokio::test]
async fn content_creator_pack_creates_with_answers_paused_routines_and_one_undo() {
    let e = setup().await;
    let (s, cat) = call(&e.app, "GET", "/api/team-templates", &[], None).await;
    assert_eq!(s, StatusCode::OK);
    let entries = cat["templates"].as_array().unwrap();
    // The catalogue lists every pack in packs/index.json, in its order: eleven, Content creator last
    let index: Vec<String> = serde_json::from_str(include_str!("../packs/index.json")).unwrap();
    let ids: Vec<&str> = entries.iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert_eq!(ids, index, "{cat}");
    assert_eq!((ids.len(), ids.last().copied()), (11, Some("content-creator")), "{cat}");
    let cc = entries.iter().find(|t| t["id"] == "content-creator").unwrap();
    assert_eq!(cc["label"], "Content creator");
    let asks: Vec<&str> = cc["asks"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap()).collect();
    assert_eq!(asks, ["business_name", "platforms", "topics", "voice"]);
    assert_eq!(cc["routines"].as_array().unwrap().len(), 3, "{cc}");
    assert!(cc["routines"].as_array().unwrap().iter().all(|r| r["enabled"] == false), "{cc}");
    assert_eq!(cc["never"].as_array().unwrap().len(), 5, "{cc}");
    assert!(cc.get("instructions").is_none() && cc["bots"][0].get("persona").is_none(), "{cc}");
    let never: Vec<String> = cc["never"].as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_string()).collect();

    let before = counts(&e).await;
    for (body, status, code, field) in [
        (json!({"template_id": "content-creator", "answers": {"sponsor_rate": "£500"}}), StatusCode::BAD_REQUEST, "unknown_field", "answers.sponsor_rate"),
        (json!({"template_id": "content-creator", "answers": {"platforms": 5}}), StatusCode::BAD_REQUEST, "bad_answer", "answers.platforms"),
        (json!({"template_id": "content-creator", "answers": {"voice": "x".repeat(1001)}}), StatusCode::BAD_REQUEST, "bad_answer", "answers.voice"),
    ] {
        let (s, v) = create(&e, body.clone()).await;
        assert_eq!((s, v["code"].as_str(), v["field"].as_str()), (status, Some(code), Some(field)), "{body} → {v}");
    }
    assert_eq!(counts(&e).await, before);

    let body = json!({"template_id": "content-creator", "answers": {
        "business_name": "  Kitchen Table Bakes\u{200B} ",
        "platforms": "YouTube, Instagram and a weekly newsletter",
        "topics": "",
        "voice": "Warm, a bit nerdy, no hype",
    }});
    let (s, v) = create(&e, body).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["team"]["name"], "creator", "{v}");
    assert_eq!(v["bots"].as_array().unwrap().len(), 3);
    assert_eq!(v["skills"].as_array().unwrap().len(), 6);
    let routines = v["routines"].as_array().unwrap();
    assert_eq!(routines.len(), 3, "{v}");
    assert!(routines.iter().all(|r| r["enabled"] == false), "{v}");
    let after = counts(&e).await;
    assert_eq!(
        after,
        Counts {
            bots: before.bots + 3,
            teams: before.teams + 1,
            chats: before.chats + 1,
            skills: before.skills + 6,
            routines: before.routines + 3,
            actions: before.actions + 1,
        }
    );
    let ids: Vec<&str> = v["bots"].as_array().unwrap().iter().map(|b| b["id"].as_str().unwrap()).collect();
    let saved: Vec<_> = e.state.db.list_routines(&e.space).await.unwrap().into_iter().filter(|r| ids.contains(&r.kwant_id.as_str())).collect();
    assert_eq!(saved.len(), 3);
    assert!(saved.iter().all(|r| !r.enabled), "routines ship paused");

    let texts = team_texts(&e, &v).await;
    let instructions = text(&texts, "team instructions");
    assert!(instructions.contains("\n- Name: Kitchen Table Bakes\n"), "{instructions}");
    assert!(instructions.contains("\n- Where we post: YouTube, Instagram and a weekly newsletter\n"), "{instructions}");
    assert!(instructions.contains("\n- How we sound: Warm, a bit nerdy, no hype\n"), "{instructions}");
    // An empty answer leaves its line out
    assert!(!instructions.contains("What we make content about"), "{instructions}");
    let lead = text(&texts, "Ideas persona");
    assert!(lead.contains("You work for Kitchen Table Bakes."), "{lead}");
    assert!(text(&texts, "skill Draft a comment reply").contains("Reply as Kitchen Table Bakes."));
    assert!(text(&texts, "skill Draft a week's post plan").contains("Write as Kitchen Table Bakes."));
    assert!(texts.iter().all(|(_, t)| !t.contains("{{") && !t.contains('\u{200B}')), "{texts:?}");
    // Every never rule the catalogue shows is in the team's "Never without you" block and in
    // every bot's persona
    for n in &never {
        let line = format!("- Never {}{}", n[..1].to_lowercase(), &n[1..]);
        assert!(instructions.contains(&line), "{line}: {instructions}");
        for bot in ["Ideas", "Comments", "Repurpose"] {
            let persona = text(&texts, &format!("{bot} persona"));
            assert!(persona.contains(&format!("- {n}")), "{bot}: {n}: {persona}");
        }
    }

    // One Undo removes the bots, the chat, the six skills and all three routines
    let (s, u) = undo(&e, v["action_id"].as_str().unwrap()).await;
    assert!(s.is_success(), "{s} {u}");
    let undone = counts(&e).await;
    assert_eq!(Counts { actions: undone.actions, ..before }, undone);

    // With no answers at all, the about lines are left out and the team asks once instead
    let e = setup().await;
    let (s, v) = create(&e, json!({"template_id": "content-creator"})).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let texts = team_texts(&e, &v).await;
    let instructions = text(&texts, "team instructions");
    for gone in ["- Name:", "- Where we post:", "- What we make content about:", "- How we sound:"] {
        assert!(!instructions.contains(gone), "{gone}: {instructions}");
    }
    assert!(instructions.contains("we ask you once"), "{instructions}");
    assert!(!text(&texts, "Ideas persona").contains("You work for"));
    assert!(!text(&texts, "skill Draft a comment reply").contains("Reply as"));
    assert!(texts.iter().all(|(_, t)| !t.contains("{{")), "{texts:?}");
    assert!(v["routines"].as_array().unwrap().iter().all(|r| r["enabled"] == false), "{v}");
}
