//! Frameworks over HTTP (df2): the picker's list, a team's Framework and stop choice, a space's
//! default for new teams, and who wears which hat. Setting any of them is the person's: a bot's
//! turn token gets a 403, an unknown or not-yet-available Framework a 400 with a plain message.

use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        models::{Kwant, NewKwant},
        spaces::SpaceId,
        Database,
    },
    router::LayaRouter,
    server::{
        auth::{ApiToken, Require},
        continuity::{SelfScope, TurnOrigin},
        create_router, mcp_runtime, AppState,
    },
    teams::presets,
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

const TOKEN: &str = "frameworks-test-token-0123456789abcdef";

async fn setup() -> (Router, AppState, TempDir) {
    let tmp = tempdir().unwrap();
    let data = tmp.path().to_path_buf();
    let db = Database::init(&data).await.unwrap();
    db.set_setting("keep_going_turns", "0").await.unwrap();
    let config = Config { data_dir: data.clone(), ..Config::default() };
    let mut state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(data.join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    state.api_token = Arc::new(ApiToken::for_tests(TOKEN, Require::Auto, config.port));
    (create_router(state.clone()), state, tmp)
}

/// `method` `uri` from this machine, with an optional JSON body and bearer.
async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>, bearer: Option<&str>) -> (StatusCode, Value) {
    let peer: SocketAddr = "127.0.0.1:40000".parse().unwrap();
    let mut b = Request::builder().method(method).uri(uri).header("host", "127.0.0.1:8799");
    if body.is_some() {
        b = b.header("content-type", "application/json");
    }
    if let Some(t) = bearer {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    let mut req = b.body(body.map_or_else(Body::empty, |v| Body::from(v.to_string()))).unwrap();
    req.extensions_mut().insert(ConnectInfo(peer));
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// A live turn token for `bot`, as its own tools get it.
async fn turn_token(state: &AppState, bot: &Kwant) -> String {
    let turn = format!("turn-{}", bot.id);
    let scope = SelfScope {
        kwant_id: bot.id.clone(),
        kwant_name: bot.name.clone(),
        origin: Some(TurnOrigin { direct_kwant_id: Some(bot.id.clone()), ..Default::default() }),
        cancel: Some(tokio_util::sync::CancellationToken::new()),
        turn_id: Some(turn.clone()),
        sandbox_target: Some(bot.id.clone()),
        ..Default::default()
    };
    mcp_runtime::prepare_turn_with_self(state, bot, Some(turn), None, Some(scope)).await.unwrap().1
}

async fn bot(state: &AppState, name: &str, title: &str) -> Kwant {
    let new = NewKwant {
        name: name.into(),
        title: title.into(),
        persona_prompt: "Works.".into(),
        soul: String::new(),
        avatar_sprite: "ben".into(),
        driver_type: "api".into(),
        preferred_model: "auto".into(),
    };
    state.db.create_kwant(&SpaceId::default_space(), &new).await.unwrap()
}

fn title(preset: &str) -> String {
    presets::get(preset).unwrap().title.clone()
}

/// A coding team through the API: a lead, a frontend developer and (`with_qa`) a QA bot.
async fn coding_team(app: &Router, state: &AppState, name: &str, with_qa: bool) -> (Value, Vec<Kwant>) {
    let mut bots = vec![bot(state, &format!("{name} Lead"), "Tech Lead").await, bot(state, &format!("{name} Fe"), &title("frontend")).await];
    if with_qa {
        bots.push(bot(state, &format!("{name} Qa"), &title("qa")).await);
    }
    let body = json!({
        "name": name,
        "description": null,
        "icon": null,
        "lead_kwant_id": bots[0].id,
        "member_kwants": bots.iter().map(|b| b.id.clone()).collect::<Vec<_>>(),
    });
    let (s, v) = call(app, "POST", "/api/teams", Some(body), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    (v, bots)
}

#[tokio::test]
async fn the_list_has_kwant_default_first_and_the_later_ones_name_only() {
    let (app, state, _tmp) = setup().await;
    // Open to bots too: reading the list changes nothing
    let reader = state.db.list_kwants(&SpaceId::default_space()).await.unwrap()[0].clone();
    let token = turn_token(&state, &reader).await;
    for bearer in [None, Some(token.as_str())] {
        let (s, v) = call(&app, "GET", "/api/frameworks", None, bearer).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let list = v.as_array().unwrap();
        let ids: Vec<&str> = list.iter().map(|f| f["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["kwant", "openspec", "spec-kit", "superpowers"]);
        assert_eq!(
            list[0],
            json!({
                "id": "kwant",
                "name": "kwant default",
                "available": true,
                "best_for": "Quick changes and small teams. A short plan, then build.",
                "steps": [
                    { "id": "plan", "label": "Plan", "role_id": "lead", "asks_person": true },
                    { "id": "build", "label": "Build", "role_id": "dev", "asks_person": false }
                ],
                "short_steps": null,
                "roles": [
                    { "role_id": "lead", "label": "Lead" },
                    { "role_id": "dev", "label": "Developer" },
                    { "role_id": "qa", "label": "QA" }
                ],
                "files_line": "Writes no extra files. The plan stays in the chat.",
                "source_line": "Made by kwant",
                "cost_line": "the baseline"
            })
        );
        // "Coming later: OpenSpec · Spec Kit · Superpowers"
        let later: Vec<&str> = list.iter().filter(|f| f["available"] == false).map(|f| f["name"].as_str().unwrap()).collect();
        assert_eq!(later.join(" · "), "OpenSpec · Spec Kit · Superpowers");
        for f in &list[1..] {
            assert_eq!(f["steps"], json!([]), "{f}");
            assert_eq!(f["roles"], json!([]), "{f}");
            assert_eq!(f["cost_line"], Value::Null, "{f}");
            assert!(f["source_line"].as_str().unwrap().ends_with(" · MIT · kwant is not affiliated"), "{f}");
        }
    }
}

#[tokio::test]
async fn a_team_payload_carries_its_framework_stop_choice_and_hats() {
    let (app, state, _tmp) = setup().await;
    let (team, bots) = coding_team(&app, &state, "Web", false).await;
    let (lead, fe) = (&bots[0].id, &bots[1].id);
    assert_eq!(team["framework_id"], "kwant");
    assert_eq!(team["stop_mode"], "before_build");
    assert_eq!(team["hats"], json!([{ "bot_id": lead, "role_ids": ["lead", "qa"] }, { "bot_id": fe, "role_ids": ["dev"] }]));
    assert_eq!(team["missing_roles"], json!([{ "role_id": "qa", "label": "QA", "covered_by_bot_id": lead }]));
    // The team's own fields are still there, at the top level
    assert_eq!(team["name"], "Web");
    assert_eq!(team["lead_kwant_id"], json!(lead));

    // The same on GET one and GET all
    let id = team["id"].as_str().unwrap();
    let (s, one) = call(&app, "GET", &format!("/api/teams/{id}"), None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!((&one["framework_id"], &one["hats"], &one["missing_roles"]), (&team["framework_id"], &team["hats"], &team["missing_roles"]));
    let (s, all) = call(&app, "GET", "/api/teams", None, None).await;
    assert_eq!(s, StatusCode::OK);
    let listed = all.as_array().unwrap().iter().find(|t| t["id"] == id).unwrap();
    assert_eq!(listed["missing_roles"], team["missing_roles"]);

    // A team with a QA bot misses nothing
    let (full, bots) = coding_team(&app, &state, "Full", true).await;
    assert_eq!(full["missing_roles"], json!([]));
    assert_eq!(full["hats"][2], json!({ "bot_id": bots[2].id, "role_ids": ["qa"] }));
}

#[tokio::test]
async fn the_person_sets_a_teams_framework_and_bad_values_get_a_plain_400() {
    let (app, state, _tmp) = setup().await;
    let (team, bots) = coding_team(&app, &state, "Core", true).await;
    let id = team["id"].as_str().unwrap();
    let uri = format!("/api/teams/{id}/framework");

    // The person (this machine, or the API token): 200, with what it replaced for Undo
    let (s, v) = call(&app, "PUT", &uri, Some(json!({ "stop_mode": "every" })), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!((v["framework_id"].as_str(), v["stop_mode"].as_str()), (Some("kwant"), Some("every")));
    assert_eq!(v["previous"], json!({ "framework_id": "kwant", "stop_mode": "before_build" }));
    assert_eq!(v["hats"][0]["bot_id"], json!(bots[0].id));
    let (s, v) = call(&app, "PUT", &uri, Some(json!({ "framework_id": "kwant", "stop_mode": "never" })), Some(TOKEN)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["previous"]["stop_mode"], "every");
    assert_eq!(v["stop_mode"], "never");

    // 400s, each in words, and nothing changes
    let cases = [
        (json!({ "framework_id": "bmad" }), "There's no Framework called \"bmad\". Pick one of: kwant (kwant default)."),
        (json!({ "framework_id": "openspec" }), "OpenSpec isn't available yet. Pick one of: kwant (kwant default)."),
        (json!({ "stop_mode": "sometimes" }), "stop_mode \"sometimes\" must be \"every\", \"before_build\" or \"never\"."),
        (json!({}), "Send a framework_id, a stop_mode, or both."),
    ];
    for (body, says) in cases {
        let (s, v) = call(&app, "PUT", &uri, Some(body.clone()), None).await;
        assert_eq!((s, v["error"].as_str()), (StatusCode::BAD_REQUEST, Some(says)), "{body}");
    }
    let (s, v) = call(&app, "PUT", &uri, Some(json!({ "framework": "kwant" })), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "an unknown field is refused: {v}");
    assert!(v["error"].as_str().unwrap().starts_with("Send {\"framework_id\": \"kwant\"}"), "{v}");
    // A valid Framework with a bad stop choice changes neither
    let (s, _) = call(&app, "PUT", &uri, Some(json!({ "framework_id": "kwant", "stop_mode": "always" })), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (_, now) = call(&app, "GET", &format!("/api/teams/{id}"), None, None).await;
    assert_eq!((now["framework_id"].as_str(), now["stop_mode"].as_str()), (Some("kwant"), Some("never")));

    // A team that isn't there: 404
    let (s, _) = call(&app, "PUT", "/api/teams/missing/framework", Some(json!({ "stop_mode": "every" })), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_bot_cannot_set_a_teams_or_a_spaces_framework() {
    let (app, state, _tmp) = setup().await;
    let (team, bots) = coding_team(&app, &state, "Core", true).await;
    let id = team["id"].as_str().unwrap();
    // The team's own lead, mid-turn: 403 person_only, and nothing changes
    let token = turn_token(&state, &bots[0]).await;
    let (s, v) = call(&app, "PUT", &format!("/api/teams/{id}/framework"), Some(json!({ "stop_mode": "never" })), Some(&token)).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::FORBIDDEN, Some("person_only")), "{v}");
    let (s, v) = call(&app, "PUT", "/api/spaces/spc_default/framework", Some(json!({ "default_framework_id": "kwant" })), Some(&token)).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::FORBIDDEN, Some("person_only")), "{v}");
    let (_, now) = call(&app, "GET", &format!("/api/teams/{id}"), None, None).await;
    assert_eq!(now["stop_mode"], "before_build");
    // A bearer that is no token at all is refused too
    let (s, _) = call(&app, "PUT", &format!("/api/teams/{id}/framework"), Some(json!({ "stop_mode": "never" })), Some("made-up")).await;
    assert!(matches!(s, StatusCode::FORBIDDEN | StatusCode::UNAUTHORIZED), "{s}");
    // Reading stays open to the bot
    let (s, v) = call(&app, "GET", "/api/spaces/spc_default/framework", None, Some(&token)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

#[tokio::test]
async fn a_spaces_default_is_what_new_teams_start_on() {
    let (app, state, _tmp) = setup().await;
    let uri = "/api/spaces/spc_default/framework";
    let (s, v) = call(&app, "GET", uri, None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v, json!({ "space_id": "spc_default", "default_framework_id": "kwant" }));

    let (s, v) = call(&app, "PUT", uri, Some(json!({ "default_framework_id": "superpowers" })), None).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::BAD_REQUEST, Some("Superpowers isn't available yet. Pick one of: kwant (kwant default).")));
    let (s, v) = call(&app, "PUT", uri, Some(json!({ "default_framework_id": "nope" })), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    let (s, v) = call(&app, "PUT", uri, Some(json!({ "default_framework_id": " kwant " })), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["default_framework_id"], "kwant");

    // A space that isn't there: 404 both ways
    let (s, _) = call(&app, "GET", "/api/spaces/spc_nope/framework", None, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call(&app, "PUT", "/api/spaces/spc_nope/framework", Some(json!({ "default_framework_id": "kwant" })), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Only kwant default is available today, so a stored default stands in for a later one: a new
    // team takes the space's default, teams already made keep theirs
    let (old, _) = coding_team(&app, &state, "Old", false).await;
    let space = SpaceId::default_space();
    state.db.set_space_default_framework(&space, "future").await.unwrap();
    let (new, _) = coding_team(&app, &state, "New", false).await;
    assert_eq!(new["framework_id"], "future");
    // A Framework this build doesn't have: the setting shows as stored, with no hats
    assert_eq!((&new["hats"], &new["missing_roles"]), (&json!([]), &json!([])));
    let (_, old_now) = call(&app, "GET", &format!("/api/teams/{}", old["id"].as_str().unwrap()), None, None).await;
    assert_eq!(old_now["framework_id"], "kwant");
}
