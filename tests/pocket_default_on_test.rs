//! pocket-default-on (0.10.0, release-0100/plan.md item 1): Pocket apps are on for an install that
//! never stored `pocket_apps`, new or upgraded; a stored `off` or kit list is kept as it is. The
//! guest port listens only while a pocket exists, so a default install has no idle open port, and
//! it opens the moment a pocket is made. "Make your own" (`pocket_make`) stays off by default.

mod quizmaster_support;

use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::Database,
    pocket::{self, kits, listener, Switch},
    router::LayaRouter,
    server::AppState,
    tools::ToolRunner,
};
use quizmaster_support::{setup, setup_default, tool_names, turn, Env};
use serde_json::{json, Value};
use std::net::SocketAddr;
use tower::ServiceExt;

/// The person on this computer, on the main port.
async fn person(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri).header("host", "127.0.0.1:8799").header("content-type", "application/json");
    let mut req = req.body(body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty)).unwrap();
    req.extensions_mut().insert(ConnectInfo("127.0.0.1:50000".parse::<SocketAddr>().unwrap()));
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn stored(e: &Env) -> Option<String> {
    e.state.db.get_setting(pocket::SETTING).await.unwrap()
}

async fn offered(e: &Env, turn_id: &str) -> Vec<String> {
    tool_names(e, &turn(e, &e.bot, turn_id).await).await
}

/// Mira's copy check (b) B1: the off refusal says where the switch is.
const ALL_OFF: &str = "Pocket apps are off. Turn them on in Settings › All spaces › Bots on their own.";

/// The red proof: with the old default (a missing setting is off) this is the test that fails.
#[tokio::test]
async fn a_kwant_that_never_set_pocket_apps_has_them_on() {
    let e = setup_default().await;
    assert_eq!(stored(&e).await, None, "nothing stored");
    assert_eq!(pocket::switch(&e.state.db).await, Switch::All { make: false }, "missing is on, without made");
    assert!(pocket::enabled(&e.state.db).await);
    for k in kits::plain_kit_ids() {
        assert!(pocket::enabled_for(&e.state.db, k).await, "{k}");
    }
    assert!(!pocket::enabled_for(&e.state.db, kits::MADE_ID).await, "Make your own stays off");

    let (s, b) = person(&e.app, "GET", "/api/settings", None).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!((&b["pocket_apps"], &b["pocket_make"]), (&json!("on"), &json!("off")), "{b}");
    let (s, b) = person(&e.app, "GET", "/api/pockets", None).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!((&b["enabled"], &b["make"]), (&json!(true), &json!(false)), "{b}");
    assert_eq!(b["kits"], json!(kits::plain_kit_ids()), "{b}");
    assert_eq!(stored(&e).await, None, "reading writes nothing, so a later default change still reaches this install");

    let names = offered(&e, "t-default-on").await;
    for t in ["santa_create", "pocket_create"] {
        assert!(names.iter().any(|n| n == t), "{t} offered by default: {names:?}");
    }
    assert!(!names.iter().any(|n| n == kwnt::server::pocket_make_tool::TOOL), "pocket_make isn't offered: {names:?}");
}

/// An install that stored `off` (or a list, or an empty value) keeps it: the new default reads
/// only a missing setting.
#[tokio::test]
async fn a_stored_off_or_kit_list_is_kept() {
    let e = setup(false).await;
    assert_eq!(stored(&e).await.as_deref(), Some("off"));
    assert_eq!(pocket::switch(&e.state.db).await, Switch::Off);
    let (_, b) = person(&e.app, "GET", "/api/settings", None).await;
    assert_eq!(b["pocket_apps"], json!("off"), "{b}");
    let (s, b) = person(&e.app, "POST", "/api/pockets", Some(json!({ "kit": "santa", "spec": {} }))).await;
    assert_eq!((s, b["error"].as_str()), (StatusCode::NOT_FOUND, Some("pocket_apps_off")), "{b}");
    assert_eq!(b["message"], json!(ALL_OFF), "says where the switch is: {b}");
    let (s, b) = person(&e.app, "GET", "/api/quiz-drafts/qd_none", None).await;
    assert_eq!((s, &b["error"], &b["message"]), (StatusCode::NOT_FOUND, &json!("pocket_apps_off"), &json!(ALL_OFF)), "{b}");
    let names = offered(&e, "t-stored-off").await;
    assert!(!names.iter().any(|n| n == "santa_create" || n == "pocket_create"), "{names:?}");
    assert_eq!(stored(&e).await.as_deref(), Some("off"), "still off after reads");

    // An empty stored value is a stored off too, not "missing"
    e.state.db.set_setting(pocket::SETTING, "").await.unwrap();
    assert_eq!(pocket::switch(&e.state.db).await, Switch::Off);

    // A kit list stays exactly that list
    e.state.db.set_setting(pocket::SETTING, "santa").await.unwrap();
    assert_eq!(pocket::switch(&e.state.db).await, Switch::Kits(vec!["santa"]));
    assert!(!pocket::enabled_for(&e.state.db, "quiz").await);
    let (_, b) = person(&e.app, "GET", "/api/settings", None).await;
    assert_eq!(b["pocket_apps"], json!("santa"), "{b}");
    // Copy check B2: a kit the list leaves out keeps the code; quiz drafts name the quiz, the
    // host route (no kit names on the server) keeps the all-off sentence
    let (s, b) = person(&e.app, "GET", "/api/quiz-drafts/qd_none", None).await;
    assert_eq!((s, &b["error"]), (StatusCode::NOT_FOUND, &json!("pocket_apps_off")), "{b}");
    assert_eq!(b["message"], json!("Quiz is off. Turn on all pocket apps in Settings › All spaces › Bots on their own."), "{b}");
    let (s, b) = person(&e.app, "POST", "/api/pockets", Some(json!({ "kit": "quiz", "spec": {} }))).await;
    assert_eq!((s, &b["error"], &b["message"]), (StatusCode::NOT_FOUND, &json!("pocket_apps_off"), &json!(ALL_OFF)), "{b}");
}

/// No pocket, no port: the default install (switch on) binds nothing. Making a pocket opens the
/// guest port at once (no 5 s wait), and it closes again when the last pocket is gone.
#[tokio::test]
async fn the_guest_port_is_closed_with_no_pocket_and_opens_on_create() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    let config = Config { data_dir: data.clone(), pocket_port: Some(0), browser_cdp_url: Some("http://127.0.0.1:9".into()), ..Config::default() };
    let state = AppState::new(config.clone(), db, ToolRunner::new(data.join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    let app = kwnt::server::create_router(state.clone());

    assert!(listener::reconcile(&state).await, "the switch is on by default");
    assert!(state.pocket.listener.addr().is_none(), "zero pockets: the guest port is closed");
    assert!(listener::reconcile(&state).await);
    assert!(state.pocket.listener.addr().is_none(), "and stays closed on the next check");

    let (s, b) = person(&app, "POST", "/api/pockets", Some(json!({ "kit": "test", "spec": { "title": "Quiz night" } }))).await;
    assert_eq!(s, StatusCode::CREATED, "{b}");
    let code = b["pocket"]["code"].as_str().unwrap().to_string();
    let addr = state.pocket.listener.addr().expect("the guest port opened on create, before the next check");
    let http = reqwest::Client::new();
    assert_eq!(http.get(format!("http://{addr}/p/{code}")).send().await.unwrap().status(), 200);
    assert!(listener::reconcile(&state).await);
    assert_eq!(state.pocket.listener.addr(), Some(addr), "a live pocket keeps it open");

    // The last pocket gone: the next check closes the port
    pocket::delete(&state, &code).await.unwrap();
    assert!(listener::reconcile(&state).await, "the switch is still on");
    assert!(state.pocket.listener.addr().is_none(), "no pocket left: closed");
    let mut refused = false;
    for _ in 0..50 {
        if http.get(format!("http://{addr}/p/{code}")).send().await.is_err() {
            refused = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(refused, "the port closes");
}

/// pocket-off-page-name (Rigel's 0.10.0 F2): the page the off refusals send the person to is a
/// real page under Settings › All spaces, not the "Bots" tab under This space.
#[test]
fn the_off_refusals_name_a_page_that_exists() {
    let page = pocket::SWITCH_PAGE.strip_prefix("Settings › All spaces › ").expect("an All spaces page");
    let tsx = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/frontend/src/components/SpaceSettings.tsx")).unwrap();
    let start = tsx.find("export const APP_PAGES").expect("APP_PAGES");
    let pages = &tsx[start..start + tsx[start..].find("];").expect("end of APP_PAGES")];
    assert!(pages.contains(&format!("label: '{page}'")), "{page:?} is not an All spaces page:\n{pages}");
    assert_eq!(ALL_OFF, format!("Pocket apps are off. Turn them on in {}.", pocket::SWITCH_PAGE));
}
