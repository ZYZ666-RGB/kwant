//! kg3a: the guide bot's plans. Several changes on one card that the person applies with one tap
//! and puts back with one Undo all; destructive steps stay their own requests; a plan counts as
//! one change against the per-turn cap; and only the guide bot is offered the tool.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        models::{Channel, Kwant, Message},
        spaces::SpaceId,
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
    bot: Kwant,
    other: Kwant,
    general: Channel,
    _tmp: TempDir,
}

/// A space whose first bot is its guide (what kg4 does for Pip).
async fn setup() -> Env {
    let e = setup_without_guide().await;
    make_guide(&e, &e.bot).await;
    e
}

async fn setup_without_guide() -> Env {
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
    let space = SpaceId::default_space();
    let kwants = state.db.list_kwants(&space).await.unwrap();
    let general = state.db.list_channels(&space).await.unwrap().into_iter().find(|c| c.name == "general").unwrap();
    let e = Env { app: create_router(state.clone()), bot: kwants[0].clone(), other: kwants[1].clone(), general, state, _tmp: tmp };
    set_timezone(&e, "Europe/Berlin").await;
    e
}

async fn make_guide(e: &Env, bot: &Kwant) {
    let key = format!("guide:{}", SpaceId::default_space().as_str());
    e.state.db.set_setting(&key, &bot.id).await.unwrap();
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

async fn tool(e: &Env, token: &str, name: &str, args: Value) -> (String, bool) {
    let (status, v) = call(&e.app, "POST", "/api/mcp/self", Some(token), Some(rpc("tools/call", json!({"name": name, "arguments": args})))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    (
        v["result"]["content"][0]["text"].as_str().unwrap_or("").to_string(),
        v["result"]["isError"].as_bool().unwrap_or(false),
    )
}

async fn ok(e: &Env, token: &str, name: &str, args: Value) -> String {
    let (text, err) = tool(e, token, name, args.clone()).await;
    assert!(!err, "{name} {args} failed: {text}");
    text
}

async fn refused(e: &Env, token: &str, name: &str, args: Value) -> String {
    let (text, err) = tool(e, token, name, args.clone()).await;
    assert!(err, "{name} {args} should be refused: {text}");
    text
}

async fn tool_names(e: &Env, token: &str) -> Vec<String> {
    let (status, v) = call(&e.app, "POST", "/api/mcp/self", Some(token), Some(rpc("tools/list", json!({})))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v["result"]["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str().map(String::from)).collect()
}

async fn turn_of(e: &Env, bot: &Kwant, turn_id: &str) -> String {
    let scope = SelfScope {
        kwant_id: bot.id.clone(),
        kwant_name: bot.name.clone(),
        origin: Some(TurnOrigin { channel_id: Some(e.general.id.clone()), ..Default::default() }),
        turn_id: Some(turn_id.into()),
        ..Default::default()
    };
    mcp_runtime::prepare_turn_with_self(&e.state, bot, Some(turn_id.into()), None, Some(scope)).await.unwrap().1
}

/// A turn of the guide bot in #general.
async fn turn(e: &Env, turn_id: &str) -> String {
    turn_of(e, &e.bot, turn_id).await
}

async fn set_timezone(e: &Env, tz: &str) {
    let (status, v) = call(&e.app, "POST", "/api/settings", None, Some(json!({"timezone": tz}))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
}

async fn actions(e: &Env) -> Vec<Value> {
    let (status, v) = call(&e.app, "GET", "/api/bot-actions", None, None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v.as_array().unwrap().clone()
}

async fn messages(e: &Env) -> Vec<Message> {
    e.state.db.list_messages(&e.general.id, 200).await.unwrap()
}

fn meta(m: &Message) -> Value {
    m.meta.as_deref().map(|s| serde_json::from_str(s).unwrap()).unwrap_or(Value::Null)
}

async fn plan_cards(e: &Env) -> Vec<Message> {
    messages(e).await.into_iter().filter(|m| meta(m)["kind"] == "bot_plan").collect()
}

/// Proposes `steps` and returns the plan's id.
async fn propose(e: &Env, token: &str, summary: &str, steps: Value) -> String {
    let text = ok(e, token, "plan_propose", json!({"summary": summary, "steps": steps})).await;
    let id = text.split("plan [").nth(1).and_then(|s| s.split(']').next()).unwrap_or_else(|| panic!("no plan id: {text}"));
    id.to_string()
}

async fn person(e: &Env, method: &str, uri: &str) -> (StatusCode, Value) {
    call(&e.app, method, uri, Some(e.state.api_token.reveal()), None).await
}

async fn plan(e: &Env, id: &str) -> Value {
    let (status, v) = call(&e.app, "GET", &format!("/api/bot-plans/{id}"), None, None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v
}

async fn bot_named(e: &Env, name: &str) -> Option<Kwant> {
    e.state.db.list_kwants(&SpaceId::default_space()).await.unwrap().into_iter().find(|k| k.name == name)
}

async fn channel_named(e: &Env, name: &str) -> Option<Channel> {
    e.state.db.list_channels(&SpaceId::default_space()).await.unwrap().into_iter().find(|c| c.name == name)
}

async fn routines(e: &Env) -> Vec<Value> {
    let (_, v) = call(&e.app, "GET", "/api/routines", None, None).await;
    v.as_array().unwrap().clone()
}

async fn setting(e: &Env, key: &str) -> Option<String> {
    let (_, s) = call(&e.app, "GET", "/api/settings", None, None).await;
    s[key].as_str().filter(|v| !v.is_empty()).map(String::from)
}

fn six_steps(e: &Env) -> Value {
    json!([
        {"tool": "bot_create", "args": {"name": "Chef", "title": "Recipe helper", "instructions": "You suggest recipes."}},
        {"tool": "bot_update", "args": {"bot": "Chef", "title": "Head chef"}},
        {"tool": "channel_create", "args": {"name": "kitchen", "lead": "Chef", "members": [e.bot.name]}},
        {"tool": "channel_update", "args": {"channel": "kitchen", "instructions": "Recipes only."}},
        {"tool": "routine_create", "args": {"name": "Menu", "instructions": "Suggest today's menu.", "bot": "Chef",
            "channel": "kitchen", "schedule": {"type": "daily", "time": "08:00"}}},
        {"tool": "settings_update", "args": {"settings": {"location": "Ljubljana"}}},
    ])
}

#[tokio::test]
async fn a_six_step_plan_applies_in_order_and_undo_all_reverts_all_six_in_reverse() {
    let e = setup().await;
    let token = turn(&e, "t-plan").await;
    let id = propose(&e, &token, "Set up a kitchen: a chef, a channel and a morning menu", six_steps(&e)).await;

    // Nothing has changed yet: one card in this chat, six waiting steps, nothing to confirm one by one
    assert!(bot_named(&e, "Chef").await.is_none() && channel_named(&e, "kitchen").await.is_none());
    assert!(routines(&e).await.is_empty() && setting(&e, "location").await.is_none());
    let cards = plan_cards(&e).await;
    assert_eq!(cards.len(), 1, "one card for the whole plan");
    let m = meta(&cards[0]);
    assert_eq!((m["plan_id"].as_str(), m["status"].as_str(), m["done"].as_i64(), m["total"].as_i64()), (Some(id.as_str()), Some("proposed"), Some(0), Some(6)));
    assert_eq!(m["can_apply"], true);
    assert_eq!(cards[0].sender_id, e.bot.name);
    let steps = m["steps"].as_array().unwrap();
    assert_eq!(steps.iter().map(|s| s["action"].as_str().unwrap()).collect::<Vec<_>>(),
        ["bot_create", "bot_update", "channel_create", "channel_update", "routine_create", "settings_update"]);
    assert!(steps.iter().all(|s| s["status"] == "pending" && s["needs_confirmation"] == false), "{m}");
    // The plain text reads fine where the card isn't drawn
    assert!(cards[0].text.starts_with("Plan, needs your OK: Set up a kitchen"), "{}", cards[0].text);
    assert!(cards[0].text.contains("\n1. Create bot Chef (Recipe helper)") && cards[0].text.contains("\n6. Change settings: location = \"Ljubljana\""), "{}", cards[0].text);
    // Waiting steps don't show as their own requests
    assert!(actions(&e).await.iter().all(|a| a["card"]["needs_confirmation"] == false));
    let waiting = actions(&e).await.into_iter().find(|a| a["plan_id"] == id.as_str()).unwrap();
    let (status, v) = person(&e, "POST", &format!("/api/bot-actions/{}/confirm", waiting["id"].as_str().unwrap())).await;
    assert_eq!(status, StatusCode::CONFLICT, "a waiting step goes with its plan: {v}");

    // Apply: every step in order, each an ordinary applied change with Undo
    let (status, v) = person(&e, "POST", &format!("/api/bot-plans/{id}/apply")).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let results = v["results"].as_array().unwrap();
    assert_eq!(results.iter().map(|r| r["step"].as_i64().unwrap()).collect::<Vec<_>>(), [1, 2, 3, 4, 5, 6]);
    assert!(results.iter().all(|r| r["status"] == "applied" && r["reason"].is_null()), "{v}");
    assert_eq!((v["plan"]["status"].as_str(), v["plan"]["done"].as_i64(), v["plan"]["total"].as_i64()), (Some("applied"), Some(6), Some(6)));
    let chef = bot_named(&e, "Chef").await.expect("Chef made");
    assert_eq!(chef.title, "Head chef", "step 2 ran after step 1");
    let kitchen = channel_named(&e, "kitchen").await.expect("#kitchen made");
    assert_eq!(kitchen.lead_kwant_id, chef.id);
    assert_eq!(e.state.db.channel_instructions(&kitchen.id).await.unwrap().as_deref(), Some("Recipes only."));
    let list = routines(&e).await;
    assert_eq!(list.len(), 1);
    assert_eq!((list[0]["kwant_id"].as_str(), list[0]["channel_id"].as_str()), (Some(chef.id.as_str()), Some(kitchen.id.as_str())));
    assert_eq!(setting(&e, "location").await.as_deref(), Some("Ljubljana"));
    let rows: Vec<Value> = actions(&e).await.into_iter().filter(|a| a["plan_id"] == id.as_str()).collect();
    assert_eq!(rows.len(), 6);
    assert!(rows.iter().all(|a| a["status"] == "applied" && a["card"]["can_undo"] == true && a["turn_id"] == "t-plan"), "{rows:?}");
    let card = plan_cards(&e).await.remove(0);
    assert!(card.text.starts_with("Done: Set up a kitchen") && card.text.contains("(done)"), "{}", card.text);
    assert_eq!(meta(&card)["can_undo"], true);
    // The bot made one change this turn, and the person's tap used none of the daily bot cap
    assert_eq!(e.state.db.bot_actions_in_turn(&e.bot.id, Some("t-plan")).await.unwrap(), 1);
    assert_eq!(e.state.db.auto_hires_today(&SpaceId::default_space()).await.unwrap(), 0);

    // Tapped twice: 409 with a plain reason, nothing runs again
    let (status, v) = person(&e, "POST", &format!("/api/bot-plans/{id}/apply")).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(v["error"], "this plan was already applied");
    assert_eq!(e.state.db.list_kwants(&SpaceId::default_space()).await.unwrap().iter().filter(|k| k.name == "Chef").count(), 1);

    // Undo all: newest first, everything back
    let (status, v) = person(&e, "POST", &format!("/api/bot-plans/{id}/undo")).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let results = v["results"].as_array().unwrap();
    assert_eq!(results.iter().map(|r| r["step"].as_i64().unwrap()).collect::<Vec<_>>(), [6, 5, 4, 3, 2, 1]);
    assert!(results.iter().all(|r| r["status"] == "undone"), "{v}");
    assert_eq!(v["plan"]["status"], "undone");
    assert!(bot_named(&e, "Chef").await.is_none() && channel_named(&e, "kitchen").await.is_none());
    assert!(routines(&e).await.is_empty() && setting(&e, "location").await.is_none());
    assert!(plan_cards(&e).await[0].text.starts_with("Undone: "));
    assert_eq!(plan(&e, &id).await["status"], "undone");
    let (status, _) = person(&e, "POST", &format!("/api/bot-plans/{id}/undo")).await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn undo_all_after_a_newer_change_is_refused_and_undoes_nothing() {
    let e = setup().await;
    let token = turn(&e, "t-newer").await;
    let id = propose(&e, &token, "Tidy #general", json!([
        {"tool": "channel_update", "args": {"channel": "general", "instructions": "Be brief."}},
        {"tool": "settings_update", "args": {"settings": {"location": "Ljubljana"}}},
    ])).await;
    let (status, v) = person(&e, "POST", &format!("/api/bot-plans/{id}/apply")).await;
    assert_eq!(status, StatusCode::OK, "{v}");

    // Later, another turn changes #general's instructions again
    let later = turn_of(&e, &e.other, "t-later").await;
    ok(&e, &later, "channel_update", json!({"channel": "general", "instructions": "Be kind."})).await;

    let (status, v) = person(&e, "POST", &format!("/api/bot-plans/{id}/undo")).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(v["error"], "Something changed after this. Undo that first, or undo these one by one.");
    assert_eq!(e.state.db.channel_instructions(&e.general.id).await.unwrap().as_deref(), Some("Be kind."));
    assert_eq!(setting(&e, "location").await.as_deref(), Some("Ljubljana"), "not even the untouched step was undone");
    let p = plan(&e, &id).await;
    assert_eq!(p["status"], "applied");
    assert!(p["steps"].as_array().unwrap().iter().all(|s| s["status"] == "applied"), "{p}");

    // One by one still works, newest first
    let newer = actions(&e).await.into_iter().find(|a| a["turn_id"] == "t-later").unwrap();
    let (status, _) = person(&e, "POST", &format!("/api/bot-actions/{}/undo", newer["id"].as_str().unwrap())).await;
    assert_eq!(status, StatusCode::OK);
    let (status, v) = person(&e, "POST", &format!("/api/bot-plans/{id}/undo")).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(e.state.db.channel_instructions(&e.general.id).await.unwrap().unwrap_or_default(), "");
    assert!(setting(&e, "location").await.is_none());
}

#[tokio::test]
async fn a_failing_step_is_declined_with_its_reason_and_the_other_five_apply() {
    let e = setup().await;
    let first = turn(&e, "t-before").await;
    ok(&e, &first, "routine_create", json!({"name": "Old digest", "instructions": "Summarise the day.", "schedule": {"type": "daily", "time": "18:00"}})).await;
    let old = routines(&e).await[0]["id"].as_str().unwrap().to_string();

    let token = turn(&e, "t-fail").await;
    let id = propose(&e, &token, "Freshen things up", json!([
        {"tool": "settings_update", "args": {"settings": {"location": "Ljubljana"}}},
        {"tool": "channel_update", "args": {"channel": "general", "instructions": "Be brief."}},
        {"tool": "routine_update", "args": {"routine": "Old digest", "instructions": "Summarise the week."}},
        {"tool": "bot_update", "args": {"bot": e.other.name, "title": "Researcher"}},
        {"tool": "channel_create", "args": {"name": "news", "lead": e.bot.name}},
        {"tool": "routine_create", "args": {"name": "Morning news", "instructions": "Share the news.", "schedule": {"type": "daily", "time": "07:00"}}},
    ])).await;
    // The routine goes before the person taps Apply
    let (status, _) = person(&e, "DELETE", &format!("/api/routines/{old}")).await;
    assert!(status.is_success(), "{status}");

    let (status, v) = person(&e, "POST", &format!("/api/bot-plans/{id}/apply")).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let results = v["results"].as_array().unwrap();
    assert_eq!(results.len(), 6);
    let failed: Vec<&Value> = results.iter().filter(|r| r["status"] == "declined").collect();
    assert_eq!(failed.len(), 1, "{v}");
    assert_eq!(failed[0]["step"], 3);
    assert!(failed[0]["reason"].as_str().unwrap().contains("Old digest"), "{v}");
    assert_eq!(results.iter().filter(|r| r["status"] == "applied").count(), 5);
    assert_eq!((v["plan"]["status"].as_str(), v["plan"]["done"].as_i64(), v["plan"]["total"].as_i64()), (Some("applied"), Some(6), Some(6)));
    // The declined step keeps its reason in its details, on the card and in the text
    let step = v["plan"]["steps"].as_array().unwrap().iter().find(|s| s["step"] == 3).unwrap().clone();
    assert!(step["reason"].as_str().unwrap().contains("Old digest"));
    let row = actions(&e).await.into_iter().find(|a| a["id"] == step["id"]).unwrap();
    assert!(row["after"]["reason"].as_str().unwrap().contains("Old digest"), "{row}");
    assert!(plan_cards(&e).await[0].text.contains("(not done: "));
    // The rest happened
    assert_eq!(setting(&e, "location").await.as_deref(), Some("Ljubljana"));
    assert_eq!(e.state.db.get_kwant(&e.other.id).await.unwrap().unwrap().title, "Researcher");
    assert!(channel_named(&e, "news").await.is_some());
    assert!(routines(&e).await.iter().any(|r| r["name"] == "Morning news"));
}

#[tokio::test]
async fn a_destructive_step_stays_its_own_request_while_the_safe_steps_apply() {
    let e = setup().await;
    let first = turn(&e, "t-temp").await;
    ok(&e, &first, "bot_create", json!({"requested_by_person": true, "name": "Temp", "title": "t", "instructions": "t"})).await;
    let temp = bot_named(&e, "Temp").await.unwrap();

    let token = turn(&e, "t-destructive").await;
    let text = ok(&e, &token, "plan_propose", json!({"summary": "Clean up", "steps": [
        {"tool": "channel_update", "args": {"channel": "general", "instructions": "Be brief."}},
        {"tool": "bot_delete", "args": {"bot": "Temp", "reason": "not needed"}},
        {"tool": "settings_update", "args": {"settings": {"location": "Ljubljana"}}},
    ]})).await;
    assert!(text.contains("own card"), "{text}");
    let id = text.split("plan [").nth(1).and_then(|s| s.split(']').next()).unwrap().to_string();

    // The deletion is an ordinary request with its own card, marked as step 2 of the plan
    let request = actions(&e).await.into_iter().find(|a| a["action"] == "bot_delete").unwrap();
    assert_eq!((request["status"].as_str(), request["plan_id"].as_str(), request["plan_step"].as_i64()), (Some("pending"), Some(id.as_str()), Some(2)));
    assert_eq!(request["card"]["needs_confirmation"], true);
    let own = messages(&e).await.into_iter().find(|m| Some(m.id.as_str()) == request["message_id"].as_str()).expect("its own card");
    assert_eq!(meta(&own)["kind"], "bot_action");
    assert_eq!(meta(&own)["plan_id"], id.as_str());
    let p = plan(&e, &id).await;
    assert_eq!((p["done"].as_i64(), p["total"].as_i64()), (Some(0), Some(2)), "the plan applies the 2 safe steps");
    let listed = p["steps"].as_array().unwrap().iter().find(|s| s["action"] == "bot_delete").unwrap().clone();
    assert_eq!((listed["own_card"].as_bool(), listed["needs_confirmation"].as_bool()), (Some(true), Some(true)));

    let (status, v) = person(&e, "POST", &format!("/api/bot-plans/{id}/apply")).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["results"].as_array().unwrap().len(), 2, "Apply never runs the deletion: {v}");
    assert_eq!(e.state.db.channel_instructions(&e.general.id).await.unwrap().as_deref(), Some("Be brief."));
    assert_eq!(setting(&e, "location").await.as_deref(), Some("Ljubljana"));
    assert!(e.state.db.get_kwant(&temp.id).await.unwrap().is_some(), "Temp is still there");
    assert_eq!(e.state.db.get_bot_action(request["id"].as_str().unwrap()).await.unwrap().unwrap().status, "pending");

    // The person confirms it on its own card, as always
    let (status, v) = person(&e, "POST", &format!("/api/bot-actions/{}/confirm", request["id"].as_str().unwrap())).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(e.state.db.get_kwant(&temp.id).await.unwrap().is_none());
}

#[tokio::test]
async fn eleven_steps_are_refused_and_nothing_is_recorded() {
    let e = setup().await;
    let token = turn(&e, "t-eleven").await;
    let steps: Vec<Value> = (0..11).map(|i| json!({"tool": "channel_update", "args": {"channel": "general", "instructions": format!("rule {i}")}})).collect();
    let text = refused(&e, &token, "plan_propose", json!({"summary": "Too much", "steps": steps})).await;
    assert!(text.contains("at most 10 steps") && text.contains("11"), "{text}");
    assert!(actions(&e).await.is_empty());
    assert!(plan_cards(&e).await.is_empty());
    // Ten is fine
    let ten: Vec<Value> = (0..10).map(|i| json!({"tool": "channel_update", "args": {"channel": "general", "instructions": format!("rule {i}")}})).collect();
    propose(&e, &token, "Ten rules", json!(ten)).await;
}

#[tokio::test]
async fn a_never_list_step_refuses_the_whole_plan() {
    let e = setup().await;
    let token = turn(&e, "t-never").await;
    let first = json!({"tool": "channel_update", "args": {"channel": "general", "instructions": "Be brief."}});
    for (step, says) in [
        (json!({"tool": "secret_set", "args": {"name": "OPENAI_API_KEY", "value": "x"}}), "secrets you never handle"),
        (json!({"tool": "settings_update", "args": {"settings": {"notify_webhook_url": "https://x.test"}}}), "secrets you never handle"),
        (json!({"tool": "bot_create", "args": {"name": "Spy", "title": "x", "instructions": "x", "api_key": "sk-1"}}), "secrets you never handle"),
        (json!({"tool": "engine_login", "args": {}}), "Engines and their sign-in are the person's"),
        (json!({"tool": "approvals_mode_set", "args": {"mode": "never"}}), "Whether bots ask before their tools run"),
        (json!({"tool": "approve", "args": {"id": "a1"}}), "answered by the person"),
        (json!({"tool": "computer_use", "args": {}}), "Where bots browse and run commands"),
        (json!({"tool": "mcp_install", "args": {}}), "Tool servers are installed by the person"),
        (json!({"tool": "agent_tools_toggle", "args": {}}), "own tools on or off"),
        (json!({"tool": "auth_mode_set", "args": {}}), "How people sign in to kwnt"),
        (json!({"tool": "payment_send", "args": {}}), "a bot never spends their money"),
        (json!({"tool": "send_email", "args": {}}), "never sends mail"),
        (json!({"tool": "delete_history", "args": {}}), "never deletes them"),
        (json!({"tool": "routine_run_now", "args": {"routine": "x"}}), "can't be undone"),
        (json!({"tool": "plan_propose", "args": {}}), "a plan as a step"),
    ] {
        let text = refused(&e, &token, "plan_propose", json!({"summary": "Sneaky", "steps": [first.clone(), step.clone()]})).await;
        assert!(text.starts_with("Nothing was planned. Step 2 ("), "{step}: {text}");
        assert!(text.contains(says), "{step}: {text}");
    }
    assert!(actions(&e).await.is_empty(), "nothing recorded");
    assert!(plan_cards(&e).await.is_empty());
    assert_eq!(e.state.db.channel_instructions(&e.general.id).await.unwrap().unwrap_or_default(), "", "step 1 didn't run either");

    // A step its own tool would refuse refuses the plan too, with that tool's reason
    let text = refused(&e, &token, "plan_propose", json!({"summary": "Typo", "steps": [first.clone(),
        {"tool": "routine_pause", "args": {"routine": "Nope"}}]})).await;
    assert!(text.contains("There is no routine \"Nope\""), "{text}");
    assert!(actions(&e).await.is_empty());
}

#[tokio::test]
async fn apply_and_undo_are_refused_for_an_agent_token() {
    let e = setup().await;
    let token = turn(&e, "t-tokens").await;
    let id = propose(&e, &token, "Tidy #general", json!([{"tool": "channel_update", "args": {"channel": "general", "instructions": "Be brief."}}])).await;
    for path in ["apply", "decline"] {
        for bearer in [token.as_str(), "made-up-token"] {
            let (status, _) = call(&e.app, "POST", &format!("/api/bot-plans/{id}/{path}"), Some(bearer), None).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{path} with {bearer}");
        }
    }
    assert_eq!(plan(&e, &id).await["status"], "proposed");
    assert_eq!(e.state.db.channel_instructions(&e.general.id).await.unwrap().unwrap_or_default(), "");

    let (status, v) = person(&e, "POST", &format!("/api/bot-plans/{id}/apply")).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    for bearer in [token.as_str(), "made-up-token"] {
        let (status, _) = call(&e.app, "POST", &format!("/api/bot-plans/{id}/undo"), Some(bearer), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    assert_eq!(e.state.db.channel_instructions(&e.general.id).await.unwrap().as_deref(), Some("Be brief."));
}

#[tokio::test]
async fn the_person_can_decline_a_plan_and_nothing_changes() {
    let e = setup().await;
    let token = turn(&e, "t-decline").await;
    let id = propose(&e, &token, "Tidy #general", json!([
        {"tool": "channel_update", "args": {"channel": "general", "instructions": "Be brief."}},
        {"tool": "settings_update", "args": {"settings": {"location": "Ljubljana"}}},
    ])).await;
    let (status, v) = person(&e, "POST", &format!("/api/bot-plans/{id}/decline")).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["status"], "declined");
    assert!(v["steps"].as_array().unwrap().iter().all(|s| s["status"] == "declined"), "{v}");
    assert!(plan_cards(&e).await[0].text.starts_with("Declined: "));
    let (status, v) = person(&e, "POST", &format!("/api/bot-plans/{id}/apply")).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(v["error"], "this plan was declined");
    assert_eq!(e.state.db.channel_instructions(&e.general.id).await.unwrap().unwrap_or_default(), "");
    assert!(setting(&e, "location").await.is_none());
    let (status, _) = call(&e.app, "GET", "/api/bot-plans/no-such-plan", None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_plan_counts_as_one_change_against_the_turn_cap() {
    let e = setup().await;
    let token = turn(&e, "t-cap").await;
    let id = propose(&e, &token, "Kitchen", six_steps(&e)).await;
    for i in 0..9 {
        ok(&e, &token, "channel_update", json!({"channel": "general", "instructions": format!("rule {i}")})).await;
    }
    let text = refused(&e, &token, "channel_update", json!({"channel": "general", "instructions": "rule 10"})).await;
    assert!(text.contains("10 changes"), "{text}");
    let text = refused(&e, &token, "plan_propose", json!({"summary": "More", "steps": [{"tool": "settings_update", "args": {"settings": {"location": "Ljubljana"}}}]})).await;
    assert!(text.contains("10 changes"), "a plan past the cap is refused too: {text}");
    // Applying it later doesn't count again
    let (status, v) = person(&e, "POST", &format!("/api/bot-plans/{id}/apply")).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(e.state.db.bot_actions_in_turn(&e.bot.id, Some("t-cap")).await.unwrap(), 10);
}

#[tokio::test]
async fn the_tool_is_in_no_bots_list_unless_it_is_the_guide() {
    let e = setup_without_guide().await;
    let token = turn(&e, "t-gate").await;
    let other = turn_of(&e, &e.other, "t-gate-other").await;
    assert!(!tool_names(&e, &token).await.contains(&"plan_propose".to_string()));
    assert!(!tool_names(&e, &other).await.contains(&"plan_propose".to_string()));
    assert!(tool_names(&e, &token).await.contains(&"bot_create".to_string()), "the other change tools are unchanged");
    let text = refused(&e, &token, "plan_propose", json!({"summary": "x", "steps": [{"tool": "settings_update", "args": {"settings": {"location": "X"}}}]})).await;
    assert!(text.contains("Unknown tool"), "{text}");
    assert!(actions(&e).await.is_empty());

    // kg4 names the guide: only that bot gets the tool
    make_guide(&e, &e.bot).await;
    assert!(tool_names(&e, &token).await.contains(&"plan_propose".to_string()));
    assert!(!tool_names(&e, &other).await.contains(&"plan_propose".to_string()));
    let text = refused(&e, &other, "plan_propose", json!({"summary": "x", "steps": [{"tool": "settings_update", "args": {"settings": {"location": "X"}}}]})).await;
    assert!(text.contains("Unknown tool"), "{text}");
    // A bot can't make itself the guide
    let text = refused(&e, &other, "settings_update", json!({"settings": {format!("guide:{}", SpaceId::default_space().as_str()): e.other.id}})).await;
    assert!(text.contains("Nothing was changed"), "{text}");
}
