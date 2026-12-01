//! pa10b gather kit server (Sign-up, RSVP, Vote): the secret ballot on every route, the
//! host-only RSVP data, the waiting list, the Chaser's 48-hour limit, the timers and retention
//! on a fake clock, and the PIN. Brief:
//! /home/maus/shared/ship-software-safely/autonomy/pocket-apps/pa10b/server-brief.md.
//! The count's own cases (the design's sample, exhausted ballots, ties) are unit tests in
//! `src/pocket/gather.rs`.

use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::{HeaderMap, Request, StatusCode},
    Router,
};
use chrono::{DateTime, Datelike, Duration, FixedOffset, NaiveDate, Utc};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::Database,
    pocket::{self, guest, listener},
    router::LayaRouter,
    server::{
        auth::{ApiToken, Require},
        create_router, AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

const TOKEN: &str = "test-api-token-0123456789";
const LOCAL: &str = "127.0.0.1:50000";
const REMOTE: &str = "203.0.113.9:50000";
const GHOST: &str = "pocket.example.net";
const PIN: &str = "4821";

struct T {
    main: Router,
    guest: Router,
    state: AppState,
    _tmp: TempDir,
}

async fn setup() -> T {
    let tmp = tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    let config = Config { data_dir: data.clone(), pocket_port: Some(0), browser_cdp_url: Some("http://127.0.0.1:9".into()), ..Config::default() };
    let mut state = AppState::new(config.clone(), db, ToolRunner::new(data.join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    state.api_token = Arc::new(ApiToken::for_tests(TOKEN, Require::Auto, config.port));
    state.db.set_setting(pocket::SETTING, "on").await.unwrap();
    listener::reconcile(&state).await;
    T { main: create_router(state.clone()), guest: guest::router(state.clone()), state, _tmp: tmp }
}

struct Res {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

impl Res {
    fn cookie(&self, name: &str) -> Option<String> {
        self.headers.get_all("set-cookie").iter().filter_map(|v| v.to_str().ok()).find_map(|c| {
            let first = c.split(';').next()?;
            let (k, v) = first.split_once('=')?;
            (k == name).then(|| v.to_string())
        })
    }
}

#[derive(Default, Clone)]
struct Req<'a> {
    cookies: Vec<(String, String)>,
    bearer: Option<&'a str>,
    ip: Option<String>,
    peer: Option<&'a str>,
}

async fn send(app: &Router, method: &str, uri: &str, body: Option<Value>, r: &Req<'_>) -> Res {
    let host = match r.peer {
        Some(LOCAL) => "127.0.0.1:8799",
        Some(_) => "kwnt.example.com",
        None => GHOST,
    };
    let mut req = Request::builder().method(method).uri(uri).header("host", host).header("content-type", "application/json");
    if !r.cookies.is_empty() {
        req = req.header("cookie", r.cookies.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; "));
    }
    if let Some(b) = r.bearer {
        req = req.header("authorization", format!("Bearer {b}"));
    }
    if let Some(ip) = &r.ip {
        req = req.header("x-forwarded-for", ip.as_str());
    }
    let mut req = req.body(body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty)).unwrap();
    if let Some(p) = r.peer {
        req.extensions_mut().insert(ConnectInfo(p.parse::<SocketAddr>().unwrap()));
    }
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    Res { status, headers, body: serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())) }
}

static NEXT_IP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

fn fresh_ip() -> String {
    let n = NEXT_IP.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    format!("198.51.{}.{}", (n >> 8) & 255, n & 255)
}

fn person() -> Req<'static> {
    Req { peer: Some(LOCAL), ..Default::default() }
}

fn guest_req(code: &str, key: &str) -> Req<'static> {
    Req { cookies: vec![(guest::guest_cookie(code), key.to_string())], ..Default::default() }
}

fn host_req(key: &str) -> Req<'_> {
    Req { bearer: Some(key), ..Default::default() }
}

/// A response with the parts that change on every save (the version) taken out, also from a
/// page's boot JSON.
fn steady(mut v: Value) -> Value {
    fn strip(v: &mut Value) {
        match v {
            Value::Object(m) => {
                m.remove("version");
                m.values_mut().for_each(strip);
            }
            Value::Array(a) => a.iter_mut().for_each(strip),
            Value::String(s) if s.contains("\"version\":") => {
                let mut out = String::new();
                let mut rest = s.as_str();
                while let Some(i) = rest.find("\"version\":") {
                    let (head, tail) = rest.split_at(i + 10);
                    out.push_str(head);
                    rest = tail.trim_start_matches(|c: char| c.is_ascii_digit());
                }
                out.push_str(rest);
                *s = out;
            }
            _ => {}
        }
    }
    strip(&mut v);
    v
}

/// A gather spec closing in 5 days, the event in 7; `extra` adds or replaces fields.
fn spec(now: DateTime<Utc>, face: &str, extra: Value) -> Value {
    let mut s = json!({
        "face": face,
        "title": "Club dinner",
        // The event's own weekday: the kit refuses a `when` naming another day (when-weekday-checked).
        "when": format!("{}, 7:30 PM", (now + Duration::days(7)).format("%a")),
        "place": "The Old Mill",
        "host_name": "Oleks",
        "closes_at": (now + Duration::days(5)).to_rfc3339(),
        "event_at": (now + Duration::days(7)).to_rfc3339(),
    });
    match face {
        "signup" => s["slots"] = json!([{ "name": "Desserts", "cap": 1 }, { "name": "Drinks", "cap": 2 }]),
        "vote" => s["ballot"] = json!({ "kind": "ranked", "options": ["The Old Mill", "Casa Lupa", "Golden Lotus", "Pizza Uno"] }),
        _ => {}
    }
    for (k, v) in extra.as_object().unwrap() {
        s[k] = v.clone();
    }
    s
}

/// Makes a gather pocket through the person's API: (code, host key).
async fn make(t: &T, spec: Value) -> (String, String) {
    let r = send(&t.main, "POST", "/api/pockets", Some(json!({ "kit": "gather", "spec": spec })), &person()).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    (r.body["pocket"]["code"].as_str().unwrap().to_string(), r.body["host_key"].as_str().unwrap().to_string())
}

async fn join(t: &T, code: &str, name: &str) -> Res {
    send(&t.guest, "POST", &format!("/api/pocket/{code}/join"), Some(json!({ "name": name, "pin": PIN })), &Req { ip: Some(fresh_ip()), ..Default::default() }).await
}

/// Joins and returns (player id, guest key).
async fn joined(t: &T, code: &str, name: &str) -> (String, String) {
    let r = join(t, code, name).await;
    assert_eq!(r.status, StatusCode::CREATED, "{name}: {}", r.body);
    (r.body["me"]["id"].as_str().unwrap().to_string(), r.cookie(&guest::guest_cookie(code)).unwrap())
}

async fn act(t: &T, code: &str, key: &str, name: &str, mut body: Value) -> Res {
    // secret-ballot-open-phase: a phone sends its ballot token with every vote; a test that
    // means otherwise names "token" itself (null for none)
    if name == "vote" && body.get("token").is_none() {
        body["token"] = json!(phone_token(key));
    }
    // Under the 10-a-second action limit, so that limit isn't what's tested
    tokio::time::sleep(std::time::Duration::from_millis(110)).await;
    send(&t.guest, "POST", &format!("/api/pocket/{code}/action"), Some(json!({ "name": name, "body": body })), &guest_req(code, key)).await
}

async fn ok(t: &T, code: &str, key: &str, name: &str, body: Value) {
    let r = act(t, code, key, name, body).await;
    assert_eq!(r.status, StatusCode::OK, "{name}: {}", r.body);
}

/// A host action from the person's card on the main port.
async fn host_act(t: &T, code: &str, name: &str, body: Value) -> Res {
    send(&t.main, "POST", &format!("/api/pockets/{code}/action"), Some(json!({ "name": name, "body": body })), &person()).await
}

async fn view_of(t: &T, code: &str, key: &str) -> Value {
    let r = send(&t.guest, "GET", &format!("/api/pocket/{code}/state"), None, &guest_req(code, key)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    r.body["view"].clone()
}

async fn host_view(t: &T, code: &str) -> Value {
    let r = send(&t.main, "GET", &format!("/api/pockets/{code}"), None, &person()).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    r.body["host_view"].clone()
}

async fn kit_state(t: &T, code: &str) -> Value {
    serde_json::from_str(&t.state.db.pocket_get(code).await.unwrap().unwrap().kit_state).unwrap()
}

async fn save_kit_state(t: &T, code: &str, st: &Value, any_player: &str) {
    t.state.db.pocket_save_state(code, &st.to_string(), &[], Utc::now()).await.unwrap();
    pocket::notices_seen(&t.state, code, any_player).await.unwrap();
}

/// Where a player's ballot is stored: the same salted key the kit uses.
fn ballot_key(salt: &str, player_id: &str) -> String {
    let d = ring::digest::digest(&ring::digest::SHA256, format!("{salt}:{player_id}").as_bytes());
    d.as_ref()[..12].iter().map(|x| format!("{x:02x}")).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// secret-ballot-open-phase: the ballot token a guest's phone makes and keeps (32 lowercase hex
/// characters); here one per guest key, so each test phone has its own.
fn phone_token(guest_key: &str) -> String {
    hex(&ring::digest::digest(&ring::digest::SHA256, format!("phone:{guest_key}").as_bytes()).as_ref()[..16])
}

/// Where a token's ballot is stored: `sha256(token)`, 12 bytes in hex.
fn token_key(token: &str) -> String {
    hex(&ring::digest::digest(&ring::digest::SHA256, token.as_bytes()).as_ref()[..12])
}

/// Makes an open vote look like one an older version opened (a salt beside the ballots, before
/// anyone voted) and returns that salt.
async fn old_vote(t: &T, code: &str, any_player: &str) -> String {
    let mut st = kit_state(t, code).await;
    assert_eq!((st["ballot_salt"].as_str(), st["ballots"].clone()), (Some(""), json!({})), "a new vote has no salt: {st}");
    let salt = hex(&ring::digest::digest(&ring::digest::SHA256, code.as_bytes()).as_ref()[..16]);
    st["ballot_salt"] = json!(salt);
    save_kit_state(t, code, &st, any_player).await;
    salt
}

/// One call in `every_route`: who, which port, method, path, body, request.
type Call<'a> = (&'a str, &'a Router, &'a str, String, Option<Value>, Req<'a>);

/// Every route the person, the host remote, guest A or a stranger can call on a gather pocket,
/// with what each answered (status and steady body). Calls that would change the pocket are
/// ones that are refused, so two runs over the same state answer the same.
async fn every_route(t: &T, code: &str, host_key: &str, a_key: &str) -> Vec<(String, StatusCode, Value)> {
    let mut out = Vec::new();
    let g = |p: &str| format!("/api/pocket/{code}{p}");
    let m = |p: &str| format!("/api/pockets/{code}{p}");
    let stranger = || Req { ip: Some(fresh_ip()), ..Default::default() };
    let calls: Vec<Call> = vec![
        // The person, on the main port
        ("person", &t.main, "GET", "/api/pockets".into(), None, person()),
        ("person", &t.main, "GET", m(""), None, person()),
        ("person", &t.main, "POST", m("/action"), Some(json!({ "name": "copied", "body": { "to": "Nobody" } })), person()),
        ("person", &t.main, "POST", m("/action"), Some(json!({ "name": "pick", "body": { "option": 0 } })), person()),
        ("person", &t.main, "POST", m("/remove"), Some(json!({ "player_id": "pl_none" })), person()),
        // The host remote, on the guest port
        ("host", &t.guest, "POST", g("/host/signin"), Some(json!({ "key": host_key })), Req { ip: Some(fresh_ip()), ..Default::default() }),
        ("host", &t.guest, "GET", g("/host/state"), None, host_req(host_key)),
        ("host", &t.guest, "GET", g("/host/state?view=screen"), None, host_req(host_key)),
        ("host", &t.guest, "POST", g("/host/action"), Some(json!({ "name": "copied", "body": { "to": "Nobody" } })), host_req(host_key)),
        // Guest A
        ("guest A", &t.guest, "GET", g("/state"), None, guest_req(code, a_key)),
        ("guest A", &t.guest, "GET", g("/info"), None, guest_req(code, a_key)),
        ("guest A", &t.guest, "GET", format!("/p/{code}"), None, guest_req(code, a_key)),
        ("guest A", &t.guest, "POST", g("/join"), Some(json!({ "name": "Ana", "pin": PIN })), guest_req(code, a_key)),
        ("guest A", &t.guest, "POST", g("/action"), Some(json!({ "name": "seen" })), guest_req(code, a_key)),
        ("guest A", &t.guest, "POST", g("/action"), Some(json!({ "name": "pick", "body": { "option": 0 } })), guest_req(code, a_key)),
        ("guest A", &t.guest, "GET", g("/host/state"), None, guest_req(code, a_key)),
        ("guest A as host", &t.guest, "GET", g("/host/state"), None, host_req(a_key)),
        // A stranger with the link
        ("stranger", &t.guest, "GET", g("/info"), None, stranger()),
        ("stranger", &t.guest, "GET", format!("/p/{code}"), None, stranger()),
        ("stranger", &t.guest, "GET", g("/state"), None, stranger()),
        ("stranger", &t.guest, "POST", g("/action"), Some(json!({ "name": "vote", "body": { "ranking": [0] } })), stranger()),
        ("stranger", &t.guest, "POST", g("/join"), Some(json!({ "name": "Eve" })), stranger()),
        ("stranger", &t.guest, "POST", g("/rejoin"), Some(json!({ "name": "Nobody", "pin": "0000" })), stranger()),
        ("stranger", &t.guest, "GET", g("/host/state"), None, stranger()),
        ("stranger", &t.main, "GET", m(""), None, Req { peer: Some(REMOTE), ..Default::default() }),
        ("stranger", &t.main, "GET", "/api/pockets".into(), None, Req { peer: Some(REMOTE), ..Default::default() }),
    ];
    for (who, app, method, path, body, req) in calls {
        let r = send(app, method, &path, body, &req).await;
        out.push((format!("{who} {method} {path}"), r.status, steady(r.body)));
    }
    out
}

/// Swaps two stored ballots that differ, whatever their keys (after the close no key leads to
/// a person), and reloads the pocket.
async fn swap_any_two(t: &T, code: &str, any_player: &str) {
    let mut st = kit_state(t, code).await;
    let b = st["ballots"].as_object().unwrap().clone();
    let (kx, bx) = b.iter().next().unwrap();
    let (ky, by) = b.iter().find(|(_, v)| *v != bx).unwrap();
    st["ballots"][kx] = by.clone();
    st["ballots"][ky] = bx.clone();
    save_kit_state(t, code, &st, any_player).await;
}

/// The stored ballots as a sorted list of orders (who cast them can't matter).
fn orders(st: &Value) -> Vec<Value> {
    let mut v: Vec<Value> = st["ballots"].as_object().unwrap().values().cloned().collect();
    v.sort_by_key(|x| x.to_string());
    v
}

/// Proves a stored state can't be paired with names: no ballot key is the salted hash of any
/// player id under any salt that was ever stored (or none), and no salt is left.
/// The database files (`kwnt.db` and its write-ahead log) that still hold `needle` anywhere,
/// in a live row or in an old row version's leftover bytes.
fn files_holding(t: &T, needle: &str) -> Vec<&'static str> {
    let dir = t.state.config.data_dir.clone();
    ["kwnt.db", "kwnt.db-wal"]
        .into_iter()
        .filter(|f| std::fs::read(dir.join(f)).map(|b| b.windows(needle.len()).any(|w| w == needle.as_bytes())).unwrap_or(false))
        .collect()
}

/// F3: what an older version, which ran without `secure_delete`, left in the file's free space:
/// rows holding `marker`, written and dropped, one per page over enough pages that the few
/// saves a sweep makes can't reuse them all.
async fn leave_freed_copies(t: &T, marker: &str) {
    use sqlx::Connection;
    let url = format!("sqlite://{}", t.state.config.data_dir.join("kwnt.db").display());
    let mut c = sqlx::SqliteConnection::connect(&url).await.unwrap();
    sqlx::query("PRAGMA secure_delete = OFF").execute(&mut c).await.unwrap();
    sqlx::query("CREATE TABLE sbu_old (x TEXT)").execute(&mut c).await.unwrap();
    for _ in 0..40 {
        sqlx::query("INSERT INTO sbu_old (x) VALUES (?)").bind(format!("{marker}{}", " ".repeat(3000))).execute(&mut c).await.unwrap();
    }
    sqlx::query("DROP TABLE sbu_old").execute(&mut c).await.unwrap();
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)").execute(&mut c).await.unwrap();
    c.close().await.unwrap();
    assert_eq!(files_holding(t, marker), vec!["kwnt.db"], "the old copies sit in the file's free space");
}

fn unpairable(st: &Value, salts: &[&str], ids: &[String]) {
    assert_eq!(st["ballot_salt"], "", "the salt is cleared: {st}");
    let keys: Vec<&String> = st["ballots"].as_object().unwrap().keys().collect();
    for salt in salts.iter().copied().chain([""]) {
        for id in ids {
            let k = ballot_key(salt, id);
            assert!(!keys.contains(&&k), "{id}'s ballot is still under its salted key {k}");
        }
    }
}

/// Swaps the ballots stored under two keys (everything else kept) and reloads the pocket.
async fn swap_ballots(t: &T, code: &str, kx: &str, ky: &str, any_player: &str) {
    let mut st = kit_state(t, code).await;
    let (bx, by) = (st["ballots"][kx].clone(), st["ballots"][ky].clone());
    assert!(bx.is_array() && by.is_array() && bx != by, "{bx} {by}");
    st["ballots"][kx] = by;
    st["ballots"][ky] = bx;
    save_kit_state(t, code, &st, any_player).await;
}

fn same(before: &[(String, StatusCode, Value)], after: &[(String, StatusCode, Value)], when: &str) {
    assert_eq!(before.len(), after.len());
    for ((route, s1, b1), (_, s2, b2)) in before.iter().zip(after.iter()) {
        assert_eq!(s1, s2, "{when}: {route}");
        assert_eq!(b1, b2, "{when}: {route} changed when only other people's ballots did");
    }
}

// ---- Secret ballot ----

/// Nobody (not the host, not another voter, not a stranger) can tell who voted for what, on any
/// route, while voting is open and after the count. Shown by swapping two other voters'
/// ballots in the stored state: every answer to the person, the host remote, guest A and a
/// stranger stays byte-identical, so none of them pairs a person with a ballot. A's own ballot
/// reaches A only. The event log has no vote rows and names nobody.
#[tokio::test]
async fn no_route_pairs_a_person_with_a_ballot() {
    let t = setup().await;
    let now = Utc::now();
    let (code, host_key) = make(&t, spec(now, "vote", json!({ "members": ["Ana", "Ben", "Cleo", "Dev", "Eli", "Fay"] }))).await;
    let names = ["Ana", "Ben", "Cleo", "Dev", "Eli"];
    let mut p = Vec::new();
    for n in names {
        p.push(joined(&t, &code, n).await);
    }
    // Distinct orders; Ben and Cleo differ in their 1st choice, so a leak of either shows
    let ballots = [json!([2, 0, 1]), json!([0, 1]), json!([1, 0, 3]), json!([0, 2]), json!([3, 1])];
    for ((_, k), b) in p.iter().zip(ballots.iter()) {
        ok(&t, &code, k, "vote", json!({ "ranking": b })).await;
    }
    let a_key = p[0].1.clone();
    // A's order is on A's phone only (secret-ballot-open-phase), and no count while voting is open
    let a = view_of(&t, &code, &a_key).await;
    assert_eq!(a["me"], json!({ "voted": true, "ballot": null, "can_vote": true }));
    assert_eq!(kit_state(&t, &code).await["ballot_salt"], "", "nothing beside the ballots leads to a person");
    assert_eq!(a["live"], Value::Null);
    // The host: who voted (to nudge), totals, never an order
    let h = host_view(&t, &code).await;
    assert_eq!(h["voters"].as_array().unwrap().len(), 5);
    assert_eq!(h["not_answered"], json!(["Fay"]));
    for row in h["voters"].as_array().unwrap() {
        let keys: Vec<&String> = row.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["at", "avatar", "id", "name"], "{row}");
    }

    // Open: swap Ben's and Cleo's ballots
    let before = every_route(&t, &code, &host_key, &a_key).await;
    for (route, status, body) in &before {
        let text = body.to_string();
        assert!(!text.contains("ballot_salt") && !text.contains("\"ballots\""), "{route} ({status}): {text}");
        assert!(!text.contains("[2,0,1]"), "{route} ({status}) shows A's ballot: {text}");
    }
    let (kb, kc) = (token_key(&phone_token(&p[1].1)), token_key(&phone_token(&p[2].1)));
    swap_ballots(&t, &code, &kb, &kc, &p[0].0).await;
    same(&before, &every_route(&t, &code, &host_key, &a_key).await, "open");

    // Closed and counted: the same, with the result and its rounds on every view
    let r = host_act(&t, &code, "close_now", json!({})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let result = view_of(&t, &code, &a_key).await["result"].clone();
    assert_eq!(result["outcome"], "winner", "{result}");
    assert!(!result["rounds"].as_array().unwrap().is_empty());
    assert_eq!(result["ballots_counted"], 5, "a count, named so no view carries a \"ballots\" key");
    // Closed: A no longer gets an order back either (nothing links A to one now)
    assert_eq!(view_of(&t, &code, &a_key).await["me"], json!({ "voted": true, "ballot": null, "can_vote": true }));
    let before = every_route(&t, &code, &host_key, &a_key).await;
    for (route, status, body) in &before {
        let text = body.to_string();
        assert!(!text.contains("ballot_salt") && !text.contains("\"ballots\""), "{route} ({status}): {text}");
    }
    swap_any_two(&t, &code, &p[0].0).await;
    same(&before, &every_route(&t, &code, &host_key, &a_key).await, "closed");

    // The event log: no row per vote, and no row names a person
    let events = t.state.db.pocket_events(&code).await.unwrap();
    assert!(events.iter().all(|(_, kind, _)| !kind.contains("vote")), "{events:?}");
    for (player, kind, payload) in &events {
        assert!(player.is_none(), "{kind} names a player");
        for n in names {
            assert!(!payload.contains(n), "{kind} {payload}");
        }
        for (id, _) in &p {
            assert!(!payload.contains(id.as_str()), "{kind} {payload}");
        }
    }
}

#[tokio::test]
async fn a_ranked_vote_counts_in_rounds_and_a_tie_waits_for_the_host() {
    let t = setup().await;
    let now = Utc::now();
    let (code, _) = make(&t, spec(now, "vote", json!({ "show_live_count": false }))).await;
    // The design's sample: 6/5/3/1 → 6/6/3 → The Old Mill 8 to 7
    let groups: [(&[usize], usize); 5] = [(&[0, 1], 6), (&[1, 0], 5), (&[2, 0], 2), (&[2, 1], 1), (&[3, 1], 1)];
    let mut keys = Vec::new();
    for (ranking, n) in groups {
        for _ in 0..n {
            let (_, k) = joined(&t, &code, &format!("Voter {}", keys.len() + 1)).await;
            ok(&t, &code, &k, "vote", json!({ "ranking": ranking })).await;
            keys.push(k);
        }
    }
    assert_eq!(view_of(&t, &code, &keys[0]).await["live"], Value::Null, "show_live_count off");
    // A wrong ballot is refused in plain words
    assert_eq!(act(&t, &code, &keys[0], "vote", json!({ "ranking": [0, 0] })).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(act(&t, &code, &keys[0], "vote", json!({ "ranking": [9] })).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(act(&t, &code, &keys[0], "answer", json!({ "answer": "yes" })).await.status, StatusCode::BAD_REQUEST, "the wrong face");
    // Answers close on time though nobody watches
    pocket::sweep(&t.state, now + Duration::days(5) + Duration::minutes(1)).await;
    let v = view_of(&t, &code, &keys[0]).await;
    assert_eq!(v["phase"], "closed");
    let r = &v["result"];
    assert_eq!((r["outcome"].as_str(), r["winner"]["name"].as_str(), r["winner"]["votes"].as_u64()), (Some("winner"), Some("The Old Mill"), Some(8)));
    let rounds: Vec<Vec<u64>> = r["rounds"].as_array().unwrap().iter().map(|x| x["counts"].as_array().unwrap().iter().map(|c| c["votes"].as_u64().unwrap()).collect()).collect();
    assert_eq!(rounds, vec![vec![6, 5, 3, 1], vec![6, 6, 3], vec![8, 7]]);
    assert_eq!(r["rounds"][0]["dropped"][0]["name"], "Pizza Uno");
    assert_eq!(act(&t, &code, &keys[0], "vote", json!({ "ranking": [1] })).await.status, StatusCode::CONFLICT, "closed");
    assert_eq!(kit_state(&t, &code).await["done"], true, "the core ends a decided vote and posts the result");
    let s = send(&t.main, "GET", &format!("/api/pockets/{code}"), None, &person()).await.body;
    assert_eq!(s["summary"]["summary"], "The Old Mill wins, 8 to 7 in the last round");

    // A 2-2 one-pick vote: a final tie the host picks from (only a tied option)
    let (code, _) = make(&t, spec(now, "vote", json!({ "ballot": { "kind": "one_pick", "options": ["Fri", "Sat", "Sun"] } }))).await;
    let mut ids = Vec::new();
    for (n, pick) in [("Ana", 0), ("Ben", 0), ("Cleo", 1), ("Dev", 1)] {
        let (id, k) = joined(&t, &code, n).await;
        assert_eq!(act(&t, &code, &k, "vote", json!({ "ranking": [pick, 2] })).await.status, StatusCode::BAD_REQUEST, "one pick");
        ok(&t, &code, &k, "vote", json!({ "ranking": [pick] })).await;
        ids.push((id, k));
    }
    assert_eq!(host_act(&t, &code, "close_now", json!({})).await.status, StatusCode::OK);
    let h = host_view(&t, &code).await;
    assert_eq!((h["phase"].as_str(), h["needs_you"].as_bool()), (Some("tie"), Some(true)));
    assert_eq!(h["result"]["tied"].as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap()).collect::<Vec<_>>(), ["Fri", "Sat"]);
    assert_eq!(kit_state(&t, &code).await["done"], false, "a tie isn't final");
    // Vote again for 24 h among the tied: ballots cleared, only Fri and Sat in play
    assert_eq!(host_act(&t, &code, "revote_24h", json!({})).await.status, StatusCode::OK);
    let v = view_of(&t, &code, &ids[0].1).await;
    assert_eq!((v["phase"].as_str(), v["me"]["voted"].as_bool(), v["ballot"]["in_play"].clone()), (Some("open"), Some(false), json!([0, 1])));
    assert_eq!(act(&t, &code, &ids[0].1, "vote", json!({ "ranking": [2] })).await.status, StatusCode::BAD_REQUEST, "Sun is out");
    assert_eq!(v["ballot"]["revotes"], 1, "a phone knows its order from round 1 is old");
    for (i, (_, k)) in ids.iter().enumerate() {
        ok(&t, &code, k, "vote", json!({ "ranking": [i % 2] })).await;
    }
    pocket::sweep(&t.state, Utc::now() + Duration::hours(24) + Duration::minutes(1)).await;
    assert_eq!(host_view(&t, &code).await["phase"], "tie");
    assert_eq!(host_act(&t, &code, "pick", json!({ "option": 2 })).await.status, StatusCode::BAD_REQUEST, "not a tied option");
    assert_eq!(host_act(&t, &code, "pick", json!({ "option": 1 })).await.status, StatusCode::OK);
    let h = host_view(&t, &code).await;
    assert_eq!((h["phase"].as_str(), h["result"]["outcome"].as_str(), h["result"]["winner"]["name"].as_str()), (Some("closed"), Some("picked"), Some("Sat")));
    assert_eq!(kit_state(&t, &code).await["done"], true);
}

// ---- secret-ballot-unlinkable (part A) ----

/// What is stored after the close can't be paired with names, for a winner and for a tie: the
/// salt is gone and every ballot sits under a new random key, so recomputing
/// `sha256(salt:player_id)` with the salt stored before the close (or none) finds nothing. The
/// orders and the count are the same, and a tie's "vote again" and "pick" still work.
#[tokio::test]
async fn a_closed_vote_keeps_nothing_that_pairs_a_ballot_with_a_name() {
    let t = setup().await;
    let now = Utc::now();
    let (code, _) = make(&t, spec(now, "vote", json!({}))).await;
    let mut ids = Vec::new();
    for n in ["Ana", "Ben", "Cleo", "Dev", "Eli"] {
        ids.push(joined(&t, &code, n).await);
    }
    // A vote an older version opened (part B gives new votes phone tokens instead of a salt)
    let salt = old_vote(&t, &code, &ids[0].0).await;
    for ((_, k), b) in ids.iter().zip([json!([2, 0, 1]), json!([0, 1]), json!([1, 0, 3]), json!([0, 2]), json!([3, 1])]) {
        ok(&t, &code, k, "vote", json!({ "ranking": b })).await;
    }
    let open = kit_state(&t, &code).await;
    let pid: Vec<String> = ids.iter().map(|x| x.0.clone()).collect();
    // While open the salted key is how a voter finds their own ballot
    assert!(pid.iter().all(|id| open["ballots"].get(ballot_key(&salt, id)).is_some()));
    assert_eq!(host_act(&t, &code, "close_now", json!({})).await.status, StatusCode::OK);
    let closed = kit_state(&t, &code).await;
    unpairable(&closed, &[&salt], &pid);
    let old_keys: Vec<&String> = open["ballots"].as_object().unwrap().keys().collect();
    assert!(closed["ballots"].as_object().unwrap().keys().all(|k| !old_keys.contains(&k)), "no key survives the close");
    assert_eq!(orders(&closed), orders(&open), "the same ballots, only re-keyed");
    assert_eq!(closed["voted"].as_object().unwrap().len(), 5, "who voted stays (for the card), apart");
    let r = &host_view(&t, &code).await["result"];
    assert_eq!((r["outcome"].as_str(), r["ballots_counted"].as_u64()), (Some("winner"), Some(5)), "{r}");
    for (_, k) in &ids {
        assert_eq!(view_of(&t, &code, k).await["me"], json!({ "voted": true, "ballot": null, "can_vote": true }));
    }

    // A tie unlinks too; "vote again" starts under phone tokens (no salt), and the next close
    // re-keys again
    let (code, _) = make(&t, spec(now, "vote", json!({ "ballot": { "kind": "one_pick", "options": ["Fri", "Sat", "Sun"] } }))).await;
    let mut ids = Vec::new();
    for n in ["Ana", "Ben", "Cleo", "Dev"] {
        ids.push(joined(&t, &code, n).await);
    }
    let salt1 = old_vote(&t, &code, &ids[0].0).await;
    for ((_, k), pick) in ids.iter().zip([0, 0, 1, 1]) {
        ok(&t, &code, k, "vote", json!({ "ranking": [pick] })).await;
    }
    let pid: Vec<String> = ids.iter().map(|x| x.0.clone()).collect();
    assert_eq!(host_act(&t, &code, "close_now", json!({})).await.status, StatusCode::OK);
    let tie = kit_state(&t, &code).await;
    assert_eq!(tie["phase"], "tie");
    unpairable(&tie, &[&salt1], &pid);
    assert_eq!(host_act(&t, &code, "revote_24h", json!({})).await.status, StatusCode::OK);
    let again = kit_state(&t, &code).await;
    assert!(again["ballot_salt"] == "" && again["ballots"] == json!({}) && again["revotes"] == 1, "{again}");
    for (i, (_, k)) in ids.iter().enumerate() {
        ok(&t, &code, k, "vote", json!({ "ranking": [i % 2] })).await;
    }
    let tokens: Vec<String> = ids.iter().map(|(_, k)| token_key(&phone_token(k))).collect();
    pocket::sweep(&t.state, Utc::now() + Duration::hours(24) + Duration::minutes(1)).await;
    let tie2 = kit_state(&t, &code).await;
    assert_eq!(tie2["phase"], "tie");
    unpairable(&tie2, &[&salt1], &pid);
    assert!(tokens.iter().all(|k| tie2["ballots"].get(k).is_none()), "no phone's token finds its ballot after the close: {tie2}");
    assert_eq!(host_act(&t, &code, "pick", json!({ "option": 1 })).await.status, StatusCode::OK);
    assert_eq!(host_view(&t, &code).await["result"]["winner"]["name"], "Sat");
}

/// No count while a vote is open, for the host or a guest, whatever `show_live_count` says: two
/// host reads around Ben's vote show Ben in `voters` and no tally either time, and Ben (the
/// 2nd voter, with the live count on) can't learn Ana's pick. At the close the totals are the
/// same as before the change.
#[tokio::test]
async fn nobody_sees_a_count_while_a_vote_is_open() {
    let t = setup().await;
    let now = Utc::now();
    let (code, _) = make(&t, spec(now, "vote", json!({ "show_live_count": true, "ballot": { "kind": "one_pick", "options": ["Winter wonderland", "80s disco", "Casino"] } }))).await;
    let (_, ana) = joined(&t, &code, "Ana").await;
    let (_, ben) = joined(&t, &code, "Ben").await;
    ok(&t, &code, &ana, "vote", json!({ "ranking": [0] })).await;
    let h1 = host_view(&t, &code).await;
    ok(&t, &code, &ben, "vote", json!({ "ranking": [1] })).await;
    let h2 = host_view(&t, &code).await;
    let names = |h: &Value| h["voters"].as_array().unwrap().iter().map(|v| v["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!((names(&h1), names(&h2)), (vec!["Ana".to_string()], vec!["Ana".to_string(), "Ben".to_string()]), "who voted stays, to nudge");
    assert_eq!((h1["live"].clone(), h2["live"].clone()), (Value::Null, Value::Null));
    assert_eq!((h1["result"].clone(), h2["result"].clone()), (Value::Null, Value::Null));
    for k in [&ana, &ben] {
        let v = view_of(&t, &code, k).await;
        assert_eq!(v["show_live_count"], true, "the flag is still accepted and shown");
        assert_eq!((v["live"].clone(), v["result"].clone()), (Value::Null, Value::Null), "{v}");
    }
    // A 3rd vote, then the close: totals for everyone, as before
    let (_, cleo) = joined(&t, &code, "Cleo").await;
    ok(&t, &code, &cleo, "vote", json!({ "ranking": [1] })).await;
    assert_eq!(host_act(&t, &code, "close_now", json!({})).await.status, StatusCode::OK);
    for r in [host_view(&t, &code).await["result"].clone(), view_of(&t, &code, &ana).await["result"].clone()] {
        assert_eq!((r["outcome"].as_str(), r["winner"]["name"].as_str(), r["winner"]["votes"].as_u64()), (Some("winner"), Some("80s disco"), Some(2)), "{r}");
        // A round lists the options most votes first (then option order), as before the change
        let counts: Vec<(&str, u64)> = r["rounds"][0]["counts"].as_array().unwrap().iter().map(|c| (c["name"].as_str().unwrap(), c["votes"].as_u64().unwrap())).collect();
        assert_eq!(counts, vec![("80s disco", 2), ("Winter wonderland", 1), ("Casino", 0)]);
    }
}

/// vote-ties-and-members (m10): with a members list, only the people on it vote. Anyone else
/// with the link is refused with the host's name, and nothing is stored: no ballot, no `voted`
/// row, the count unchanged. The name match is the never-answered one (case, spaces).
#[tokio::test]
async fn a_vote_with_members_refuses_names_outside_the_list() {
    let t = setup().await;
    let now = Utc::now();
    let (code, _) = make(&t, spec(now, "vote", json!({ "host_name": "Nina", "members": ["Ana", "Ben"] }))).await;
    let (_, ana) = joined(&t, &code, "Ana").await;
    // Typed differently from the list: still Ben
    let (_, ben) = joined(&t, &code, "  bEN ").await;
    let (_, zed) = joined(&t, &code, "Zed").await;
    ok(&t, &code, &ana, "vote", json!({ "ranking": [1, 0] })).await;
    ok(&t, &code, &ben, "vote", json!({ "ranking": [0] })).await;
    let before = kit_state(&t, &code).await;
    let r = act(&t, &code, &zed, "vote", json!({ "ranking": [2] })).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    assert_eq!(r.body["message"], "Only the people Nina listed can vote. Ask Nina to add you.", "{}", r.body);
    let after = kit_state(&t, &code).await;
    assert_eq!(after, before, "a refused vote stores nothing");
    assert_eq!(after["ballots"].as_object().unwrap().len(), 2);
    let h = host_view(&t, &code).await;
    assert_eq!(h["voted"], 2, "{h}");
    let voters: Vec<&str> = h["voters"].as_array().unwrap().iter().map(|v| v["name"].as_str().unwrap()).collect();
    assert!(!voters.contains(&"Zed"), "{voters:?}");
    // The page can say it before they rank
    assert_eq!(view_of(&t, &code, &zed).await["me"]["can_vote"], false);
    assert_eq!(view_of(&t, &code, &ana).await["me"]["can_vote"], true);
    assert_eq!(view_of(&t, &code, &ben).await["me"]["can_vote"], true);
    // Refused whatever the ranking says (the gate comes first), and the close counts only members
    assert_eq!(act(&t, &code, &zed, "vote", json!({ "ranking": [] })).await.body["message"], "Only the people Nina listed can vote. Ask Nina to add you.");
    assert_eq!(host_act(&t, &code, "close_now", json!({})).await.status, StatusCode::OK);
    let res = host_view(&t, &code).await["result"].clone();
    assert_eq!(res["ballots_counted"], 2, "{res}");
}

/// Without a host name the line names "the host"; a vote without `members` (every pocket made
/// before the change) still lets anyone with the link vote.
#[tokio::test]
async fn a_vote_without_members_lets_anyone_vote_and_the_line_falls_back_to_the_host() {
    let t = setup().await;
    let now = Utc::now();
    let (open_code, _) = make(&t, spec(now, "vote", json!({}))).await;
    for n in ["Ana", "Zed"] {
        let (_, k) = joined(&t, &open_code, n).await;
        ok(&t, &open_code, &k, "vote", json!({ "ranking": [0] })).await;
        assert_eq!(view_of(&t, &open_code, &k).await["me"]["can_vote"], true);
    }
    assert_eq!(host_view(&t, &open_code).await["voted"], 2);
    let mut s = spec(now, "vote", json!({ "members": ["Ana"] }));
    s.as_object_mut().unwrap().remove("host_name");
    let (code, _) = make(&t, s).await;
    let (_, zed) = joined(&t, &code, "Zed").await;
    let r = act(&t, &code, &zed, "vote", json!({ "ranking": [0] })).await;
    assert_eq!((r.status, r.body["message"].as_str()), (StatusCode::BAD_REQUEST, Some("Only the people the host listed can vote. Ask the host to add you.")), "{}", r.body);
}

/// A vote closed by an older version (salt still beside the ballots) is unlinked by the next
/// sweep period, also after the pocket ended and while the switch is off (Rigel's F1: the
/// supervisor's period, not only `pocket::sweep`). An open vote keeps its salt
/// (a voter still changes their own ballot), and an RSVP's unused salt goes too.
#[tokio::test]
async fn a_vote_closed_before_the_fix_is_unlinked_on_the_next_sweep() {
    let t = setup().await;
    let now = Utc::now();
    let (code, _) = make(&t, spec(now, "vote", json!({}))).await;
    let mut ids = Vec::new();
    let mut keys = Vec::new();
    for n in ["Ana", "Ben", "Cleo"] {
        let (id, k) = joined(&t, &code, n).await;
        ids.push(id);
        keys.push(k);
    }
    // A decided vote (The Old Mill, 2 of 3 first choices): a tie waits for the host and never
    // ends by itself. An older version opened it, with a salt
    let salt = old_vote(&t, &code, &ids[0]).await;
    for (k, b) in keys.iter().zip([json!([2, 0]), json!([0, 1]), json!([0, 1, 3])]) {
        ok(&t, &code, k, "vote", json!({ "ranking": b })).await;
    }
    let open = kit_state(&t, &code).await;
    assert_eq!(host_act(&t, &code, "close_now", json!({})).await.status, StatusCode::OK);
    pocket::schedule::run_once(&t.state, Utc::now()).await;
    assert_eq!(before_state(&t, &code).await, "ended");
    let result = host_view(&t, &code).await["result"].clone();
    // What an older version stored at the close: the salted keys and the salt
    let mut old = kit_state(&t, &code).await;
    old["ballots"] = open["ballots"].clone();
    old["ballot_salt"] = json!(salt);
    save_kit_state(&t, &code, &old, &ids[0]).await;
    assert!(ids.iter().all(|id| old["ballots"].get(ballot_key(&salt, id)).is_some()), "pairable before the sweep");
    // An open vote and a closed RSVP next to it
    let (open_code, _) = make(&t, spec(now, "vote", json!({}))).await;
    let (dev, k) = joined(&t, &open_code, "Dev").await;
    old_vote(&t, &open_code, &dev).await;
    ok(&t, &open_code, &k, "vote", json!({ "ranking": [0] })).await;
    let open_before = kit_state(&t, &open_code).await;
    let (rsvp, _) = make(&t, spec(now, "rsvp", json!({}))).await;
    let (eve, _) = joined(&t, &rsvp, "Eve").await;
    assert_eq!(host_act(&t, &rsvp, "close_now", json!({})).await.status, StatusCode::OK);
    let mut r = kit_state(&t, &rsvp).await;
    // An older version gave every face a salt. Saved the way the other old states are, so the
    // sweep reads it as an upgraded server would (a raw write would leave the cached copy, which
    // has no salt since secret-ballot-open-phase, and the sweep would never see this one)
    assert_eq!(r["ballot_salt"], "", "a new RSVP has no salt");
    r["ballot_salt"] = json!("0123456789abcdef");
    save_kit_state(&t, &rsvp, &r, &eve).await;

    // F3: the older version also left copies in freed space, which it never zeroed
    leave_freed_copies(&t, "sbu-old-vote-row").await;

    // Through the supervisor's own sweep period, with the switch read the way it reads it
    t.state.db.set_setting(pocket::SETTING, "off").await.unwrap();
    assert!(!pocket::listener::reconcile(&t.state).await);
    pocket::listener::sweep_once(&t.state, Utc::now()).await;
    let st = kit_state(&t, &code).await;
    unpairable(&st, &[&salt], &ids);
    assert_eq!(files_holding(&t, &salt), Vec::<&str>::new(), "the sweep wiped the old copies too (F2)");
    assert_eq!(files_holding(&t, "sbu-old-vote-row"), Vec::<&str>::new(), "the one rewrite took the older version's freed copies (F3)");
    assert_eq!(t.state.db.get_setting(pocket::REWRITE_DUE).await.unwrap().as_deref(), Some(""), "the rewrite is done, not due again");
    assert_eq!(orders(&st), orders(&open));
    assert_eq!(kit_state(&t, &rsvp).await["ballot_salt"], "", "an unused salt goes too");
    assert_eq!(kit_state(&t, &open_code).await, open_before, "an open vote is left as it is");
    t.state.db.set_setting(pocket::SETTING, "on").await.unwrap();
    assert_eq!(host_view(&t, &code).await["result"], result, "the same result");
    // Once is enough: a second sweep has nothing to change
    let v = t.state.db.pocket_get(&code).await.unwrap().unwrap().version;
    pocket::sweep(&t.state, Utc::now()).await;
    assert_eq!(t.state.db.pocket_get(&code).await.unwrap().unwrap().version, v);
}

#[tokio::test]
async fn a_closed_votes_salt_leaves_the_database_files_too() {
    // Rigel F2: the row said salt "", but the old row versions in the file and its log still
    // had it, so anyone reading the disk could pair people with ballots
    let t = setup().await;
    let now = Utc::now();
    let (code, _) = make(&t, spec(now, "vote", json!({}))).await;
    let mut ids = Vec::new();
    let mut keys = Vec::new();
    for n in ["Ana", "Ben", "Cleo"] {
        let (id, k) = joined(&t, &code, n).await;
        ids.push(id);
        keys.push(k);
    }
    // A vote an older version opened, with a salt
    let salt = old_vote(&t, &code, &ids[0]).await;
    for (k, b) in keys.iter().zip([json!([2, 0]), json!([0, 1]), json!([1, 0, 3])]) {
        ok(&t, &code, k, "vote", json!({ "ranking": [0] })).await;
        ok(&t, &code, k, "vote", json!({ "ranking": b })).await;
    }
    assert!(!files_holding(&t, &salt).is_empty(), "the open vote's salt is on disk");
    assert_eq!(host_act(&t, &code, "close_now", json!({})).await.status, StatusCode::OK);
    unpairable(&kit_state(&t, &code).await, &[&salt], &ids);
    // The close asked for the wipe; the next sweep waits for it (and would run it if the
    // background one had been held up). The sweep scrubs nothing here: the close unlinked it
    leave_freed_copies(&t, "sbu-unrelated-row").await;
    pocket::sweep(&t.state, Utc::now()).await;
    assert_eq!(files_holding(&t, &salt), Vec::<&str>::new(), "no old copy of the salt in the files");
    // F3's rewrite of the whole file is only for votes an older version stored
    assert_eq!(files_holding(&t, "sbu-unrelated-row"), vec!["kwnt.db"], "a database with no old vote isn't rewritten");
    assert_eq!(t.state.db.get_setting(pocket::REWRITE_DUE).await.unwrap(), None);
    // A save that forgets nothing doesn't wipe: the next vote's salt stays while it is open
    let (open_code, _) = make(&t, spec(now, "vote", json!({}))).await;
    let (dev, k) = joined(&t, &open_code, "Dev").await;
    let open_salt = old_vote(&t, &open_code, &dev).await;
    ok(&t, &open_code, &k, "vote", json!({ "ranking": [0] })).await;
    pocket::sweep(&t.state, Utc::now()).await;
    assert!(!files_holding(&t, &open_salt).is_empty(), "an open vote keeps its salt");
}

// ---- secret-ballot-open-phase (part B) ----

const UPDATE_THE_PAGE: &str = "Reload this page to vote.";
const VOTED_ON_ANOTHER_PHONE: &str = "You already voted on another phone. Your vote is secret, so only that phone can change it.";

/// A new vote has no salt: each ballot sits under `sha256(token)` of the token the voter's
/// phone made, so nothing the server keeps while voting is open leads from a person to an
/// order. Only that phone's token changes the ballot; a second phone, a missing or broken
/// token, or someone else's token is refused in plain words and changes nothing. The raw token
/// is never stored, echoed or logged.
#[tokio::test]
async fn an_open_vote_keys_each_ballot_by_the_phones_token_only() {
    let t = setup().await;
    let now = Utc::now();
    let (code, _) = make(&t, spec(now, "vote", json!({}))).await;
    let (ana, ana_k) = joined(&t, &code, "Ana").await;
    let (ben, ben_k) = joined(&t, &code, "Ben").await;
    let (cleo, cleo_k) = joined(&t, &code, "Cleo").await;
    assert_eq!(kit_state(&t, &code).await["ballot_salt"], "", "a new vote has no salt");
    ok(&t, &code, &ana_k, "vote", json!({ "ranking": [2, 0, 1] })).await;
    ok(&t, &code, &ben_k, "vote", json!({ "ranking": [0, 1] })).await;
    let (ka, kb) = (token_key(&phone_token(&ana_k)), token_key(&phone_token(&ben_k)));
    let st = kit_state(&t, &code).await;
    let mut keys: Vec<&String> = st["ballots"].as_object().unwrap().keys().collect();
    keys.sort();
    let mut want = vec![&ka, &kb];
    want.sort();
    assert_eq!(keys, want, "each ballot under its phone's token key, nothing else: {st}");
    for id in [&ana, &ben, &cleo] {
        assert!(st["ballots"].get(ballot_key("", id)).is_none(), "no key from a player id");
    }
    // The server never shows an order back while open, to the voter either
    assert_eq!(view_of(&t, &code, &ana_k).await["me"], json!({ "voted": true, "ballot": null, "can_vote": true }));

    // The same phone changes its own ballot: still one ballot, the new order
    ok(&t, &code, &ana_k, "vote", json!({ "ranking": [1, 0] })).await;
    let st = kit_state(&t, &code).await;
    assert_eq!((st["ballots"].as_object().unwrap().len(), st["ballots"][&ka].clone()), (2, json!([1, 0])), "{st}");

    // Refused, and nothing changes
    let other_phone = phone_token("another phone");
    let tries = [
        (&ana_k, json!(other_phone), VOTED_ON_ANOTHER_PHONE, "Ana on a second phone"),
        (&ana_k, Value::Null, UPDATE_THE_PAGE, "an old page sends no token"),
        (&ana_k, json!(""), UPDATE_THE_PAGE, "empty"),
        (&ana_k, json!(phone_token(&ana_k).to_uppercase()), UPDATE_THE_PAGE, "not lowercase"),
        (&ana_k, json!(&phone_token(&ana_k)[..31]), UPDATE_THE_PAGE, "too short"),
        (&ana_k, json!(format!("{}0", phone_token(&ana_k))), UPDATE_THE_PAGE, "too long"),
        (&ana_k, json!(42), UPDATE_THE_PAGE, "not a string"),
        (&cleo_k, json!(phone_token(&ben_k)), UPDATE_THE_PAGE, "Cleo with Ben's token can't replace Ben's ballot"),
    ];
    for (k, token, message, why) in tries {
        let r = act(&t, &code, k, "vote", json!({ "ranking": [0], "token": token })).await;
        assert_eq!((r.status, r.body["message"].as_str()), (StatusCode::BAD_REQUEST, Some(message)), "{why}: {}", r.body);
        let text = r.body.to_string();
        for raw in [phone_token(&ana_k), phone_token(&ben_k), other_phone.clone()] {
            assert!(!text.contains(&raw), "{why}: the refusal echoes a token");
        }
        assert_eq!(kit_state(&t, &code).await, st, "{why}: nothing stored");
    }
    assert_eq!(view_of(&t, &code, &cleo_k).await["me"]["voted"], false);

    // No raw token anywhere on disk, in a live row or an old row version; nor in the event log
    for raw in [phone_token(&ana_k), phone_token(&ben_k), other_phone] {
        assert_eq!(files_holding(&t, &raw), Vec::<&str>::new());
        for (_, kind, payload) in t.state.db.pocket_events(&code).await.unwrap() {
            assert!(!payload.contains(&raw), "{kind} {payload}");
        }
    }
}

/// A vote an older version opened (salted) keeps the salted path until it closes, next to a
/// new token vote: its voters still see and change their own order there. At the close both
/// are re-keyed so neither a salt nor a phone's token finds a ballot, and the close wipes the
/// old row versions that held the open keys.
#[tokio::test]
async fn an_old_salted_vote_keeps_working_next_to_a_token_vote() {
    let t = setup().await;
    let now = Utc::now();
    let (old_code, _) = make(&t, spec(now, "vote", json!({}))).await;
    let (new_code, _) = make(&t, spec(now, "vote", json!({}))).await;
    let (old_id, old_k) = joined(&t, &old_code, "Ana").await;
    let (old_ben, old_ben_k) = joined(&t, &old_code, "Ben").await;
    let (new_id, new_k) = joined(&t, &new_code, "Ana").await;
    let (_, new_ben_k) = joined(&t, &new_code, "Ben").await;
    let salt = old_vote(&t, &old_code, &old_id).await;

    // The old vote: salted keys, the voter sees and changes their order (token or not)
    ok(&t, &old_code, &old_k, "vote", json!({ "ranking": [2, 0] })).await;
    ok(&t, &old_code, &old_ben_k, "vote", json!({ "ranking": [1], "token": null })).await;
    assert_eq!(view_of(&t, &old_code, &old_k).await["me"], json!({ "voted": true, "ballot": [2, 0], "can_vote": true }));
    ok(&t, &old_code, &old_k, "vote", json!({ "ranking": [0, 2], "token": phone_token("another phone") })).await;
    assert_eq!(view_of(&t, &old_code, &old_k).await["me"], json!({ "voted": true, "ballot": [0, 2], "can_vote": true }));
    let st = kit_state(&t, &old_code).await;
    assert_eq!((st["ballot_salt"].as_str(), st["ballots"].as_object().unwrap().len()), (Some(salt.as_str()), 2));
    assert_eq!(st["ballots"][ballot_key(&salt, &old_id)], json!([0, 2]));
    assert_eq!(st["ballots"][ballot_key(&salt, &old_ben)], json!([1]));

    // The new vote, at the same time: token keys, no order back
    ok(&t, &new_code, &new_k, "vote", json!({ "ranking": [1, 2] })).await;
    ok(&t, &new_code, &new_ben_k, "vote", json!({ "ranking": [3] })).await;
    assert_eq!(view_of(&t, &new_code, &new_k).await["me"], json!({ "voted": true, "ballot": null, "can_vote": true }));
    let tokens = [token_key(&phone_token(&new_k)), token_key(&phone_token(&new_ben_k))];
    let new_open = kit_state(&t, &new_code).await;
    assert!(tokens.iter().all(|k| new_open["ballots"].get(k).is_some()), "{new_open}");
    assert!(tokens.iter().all(|k| !files_holding(&t, k).is_empty()), "an open vote's keys are on disk");

    // Both close: unlinked, the same orders, and the token keys leave the files too
    for code in [&old_code, &new_code] {
        assert_eq!(host_act(&t, code, "close_now", json!({})).await.status, StatusCode::OK);
    }
    pocket::sweep(&t.state, Utc::now()).await;
    let old_closed = kit_state(&t, &old_code).await;
    unpairable(&old_closed, &[&salt], &[old_id, old_ben]);
    assert_eq!(files_holding(&t, &salt), Vec::<&str>::new());
    let new_closed = kit_state(&t, &new_code).await;
    unpairable(&new_closed, &[], &[new_id]);
    assert_eq!(orders(&new_closed), orders(&new_open), "the same ballots, only re-keyed");
    for k in &tokens {
        assert!(new_closed["ballots"].get(k).is_none(), "a phone's token no longer finds its ballot");
        assert_eq!(files_holding(&t, k), Vec::<&str>::new(), "the close wiped the open keys' old copies");
    }
    for code in [&old_code, &new_code] {
        assert_eq!(host_view(&t, code).await["result"]["ballots_counted"], 2);
    }
}

/// Removing someone who voted under a phone token takes them off the list of who voted, but
/// their ballot stays counted: nothing links the person to it. (In an old salted vote the
/// removal still takes the ballot out, as before.)
#[tokio::test]
async fn removing_a_token_voter_keeps_their_ballot_counted() {
    let t = setup().await;
    let now = Utc::now();
    let (code, _) = make(&t, spec(now, "vote", json!({ "ballot": { "kind": "one_pick", "options": ["Fri", "Sat", "Sun"] } }))).await;
    let mut p = Vec::new();
    for (n, pick) in [("Ana", 0), ("Ben", 1), ("Cleo", 1)] {
        let (id, k) = joined(&t, &code, n).await;
        ok(&t, &code, &k, "vote", json!({ "ranking": [pick] })).await;
        p.push((id, k));
    }
    let before = kit_state(&t, &code).await;
    let r = send(&t.main, "POST", &format!("/api/pockets/{code}/remove"), Some(json!({ "player_id": p[1].0 })), &person()).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let st = kit_state(&t, &code).await;
    assert_eq!(st["voted"].as_object().unwrap().len(), 2, "Ben is off the list of who voted");
    assert_eq!(st["ballots"], before["ballots"], "Ben's ballot stays, unlinked");
    assert_eq!(host_view(&t, &code).await["voters"].as_array().unwrap().len(), 2);
    assert_eq!(host_act(&t, &code, "close_now", json!({})).await.status, StatusCode::OK);
    let r = &host_view(&t, &code).await["result"];
    assert_eq!((r["winner"]["name"].as_str(), r["ballots_counted"].as_u64()), (Some("Sat"), Some(3)), "{r}");

    // An old salted vote: the removal takes the ballot out, as before
    let (code, _) = make(&t, spec(now, "vote", json!({}))).await;
    let (ana, ana_k) = joined(&t, &code, "Ana").await;
    let (ben, ben_k) = joined(&t, &code, "Ben").await;
    let salt = old_vote(&t, &code, &ana).await;
    ok(&t, &code, &ana_k, "vote", json!({ "ranking": [0] })).await;
    ok(&t, &code, &ben_k, "vote", json!({ "ranking": [1] })).await;
    let r = send(&t.main, "POST", &format!("/api/pockets/{code}/remove"), Some(json!({ "player_id": ben })), &person()).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let st = kit_state(&t, &code).await;
    assert_eq!(st["ballots"], json!({ (ballot_key(&salt, &ana)): [0] }), "{st}");
}

// ---- RSVP ----

#[tokio::test]
async fn paid_ticks_food_and_plus_ones_are_the_hosts_and_show_names_off_leaves_counts() {
    let t = setup().await;
    let now = Utc::now();
    let extra = json!({ "fields": ["plus_ones", "food_needs"], "price": "€35", "members": ["Ana", "Ben", "Cleo", "Dev"] });
    let (code, host_key) = make(&t, spec(now, "rsvp", extra.clone())).await;
    let (ana, ana_k) = joined(&t, &code, "Ana").await;
    let (ben, ben_k) = joined(&t, &code, "Ben").await;
    let (_, cleo_k) = joined(&t, &code, "Cleo").await;
    ok(&t, &code, &ana_k, "answer", json!({ "answer": "yes", "plus_ones": 2, "food": ["vegan"], "food_other": "CANARYFOOD no mushrooms" })).await;
    ok(&t, &code, &ben_k, "answer", json!({ "answer": "yes" })).await;
    ok(&t, &code, &cleo_k, "answer", json!({ "answer": "maybe" })).await;
    assert_eq!(act(&t, &code, &cleo_k, "answer", json!({ "answer": "yes", "plus_ones": 9 })).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(act(&t, &code, &cleo_k, "answer", json!({ "answer": "yes", "food": ["steak"] })).await.status, StatusCode::BAD_REQUEST);
    // The host ticks Ana paid; Cleo (a Maybe) can't be ticked
    assert_eq!(host_act(&t, &code, "set_paid", json!({ "player_id": ana })).await.status, StatusCode::OK);
    let cleo = kit_state(&t, &code).await["answers"].as_object().unwrap().iter().find(|(_, a)| a["answer"] == "maybe").map(|(id, _)| id.clone()).unwrap();
    assert_eq!(host_act(&t, &code, "set_paid", json!({ "player_id": cleo })).await.status, StatusCode::CONFLICT);
    assert_eq!(act(&t, &code, &ben_k, "set_paid", json!({ "player_id": ben })).await.status, StatusCode::BAD_REQUEST, "a host action from a guest");

    let h = host_view(&t, &code).await;
    assert_eq!(h["counts"], json!({ "yes": 2, "maybe": 1, "no": 0, "plus_ones": 2, "coming": 4 }));
    assert_eq!(h["paid"]["ticked"], 1);
    assert_eq!(h["paid"]["not_yet"], json!(["Ben"]));
    assert_eq!(h["food"]["counts"]["vegan"], 1);
    assert_eq!(h["food"]["other"], json!(["CANARYFOOD no mushrooms"]));
    assert_eq!(h["not_answered"], json!(["Dev"]));
    let kinds: Vec<(&str, &str)> = h["drafts"].as_array().unwrap().iter().map(|d| (d["to"].as_str().unwrap(), d["kind"].as_str().unwrap())).collect();
    assert_eq!(kinds, [("Ben", "not_paid"), ("Cleo", "maybe"), ("Dev", "not_answered")]);
    let ana_row = h["people"].as_array().unwrap().iter().find(|p| p["name"] == "Ana").unwrap().clone();
    assert_eq!((ana_row["plus_ones"].as_u64(), ana_row["paid_at"].is_string()), (Some(2), true));

    // Guests: names and Yes/Maybe/No, counts, their own record; nobody else's food, plus-ones or tick
    let b = view_of(&t, &code, &ben_k).await;
    let text = b.to_string();
    assert!(!text.contains("CANARYFOOD") && !text.contains("[\"vegan\"]") && !text.contains("paid_at") && !text.contains("plus_ones\":2"), "{text}");
    assert_eq!(b["me"]["paid"], Value::Null, "Ben isn't ticked, so his page says nothing about paying");
    assert_eq!(b["counts"], json!({ "yes": 2, "maybe": 1, "no": 0, "coming": 4 }));
    let people: Vec<(&str, &str)> = b["people"].as_array().unwrap().iter().map(|p| (p["name"].as_str().unwrap(), p["answer"].as_str().unwrap())).collect();
    assert_eq!(people, [("Ana", "yes"), ("Ben", "yes"), ("Cleo", "maybe")]);
    for row in b["people"].as_array().unwrap() {
        let keys: Vec<&String> = row.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["answer", "avatar", "id", "name"], "{row}");
    }
    let a = view_of(&t, &code, &ana_k).await;
    assert_eq!(a["me"]["food_other"], "CANARYFOOD no mushrooms");
    assert!(a["me"]["paid"]["at"].is_string(), "Ana sees her own tick");
    // Strangers and the lobby: no names, no answers
    for path in [format!("/api/pocket/{code}/info"), format!("/p/{code}")] {
        let r = send(&t.guest, "GET", &path, None, &Req { ip: Some(fresh_ip()), ..Default::default() }).await;
        let text = r.body.to_string();
        assert!(!text.contains("CANARYFOOD") && !text.contains("Ana") && !text.contains("[\"vegan\"]"), "{path}: {text}");
    }
    let r = send(&t.guest, "GET", &format!("/api/pocket/{code}/host/state"), None, &host_req(&host_key)).await;
    assert!(r.body.to_string().contains("CANARYFOOD"), "the host remote has it");

    // show_names off: guests get counts only
    let mut extra = extra;
    extra["show_names"] = json!(false);
    let (code, _) = make(&t, spec(now, "rsvp", extra)).await;
    let (_, a) = joined(&t, &code, "Ana").await;
    let (_, b) = joined(&t, &code, "Ben").await;
    ok(&t, &code, &a, "answer", json!({ "answer": "no" })).await;
    ok(&t, &code, &b, "answer", json!({ "answer": "yes" })).await;
    let v = view_of(&t, &code, &b).await;
    assert_eq!(v["people"], Value::Null);
    assert_eq!(v["counts"]["no"], 1);
    assert!(!v.to_string().contains("Ana"), "{v}");
}

// ---- rsvp-names-switch: the host turns names on or off after people answered ----

/// The names a guest's RSVP view lists (None: names are off).
fn rsvp_names(v: &Value) -> Option<Vec<String>> {
    v["people"].as_array().map(|a| a.iter().map(|p| p["name"].as_str().unwrap().to_string()).collect())
}

/// The names a guest's sign-up view lists in slot `i`: (holding it, waiting for it).
fn slot_names(v: &Value, i: usize) -> (Vec<String>, Vec<String>) {
    let names = |k: &str| v["slots"][i][k].as_array().map(|a| a.iter().map(|p| p["name"].as_str().unwrap().to_string()).collect()).unwrap_or_default();
    (names("people"), names("waiting_people"))
}

#[tokio::test]
async fn names_turned_on_later_keep_earlier_rsvps_counted_but_unnamed_until_they_show_them() {
    let t = setup().await;
    let now = Utc::now();
    let (code, host_key) = make(&t, spec(now, "rsvp", json!({ "show_names": false }))).await;
    let (_, ana) = joined(&t, &code, "Ana").await;
    let (_, ben) = joined(&t, &code, "Ben").await;
    let (_, cleo) = joined(&t, &code, "Cleo").await;
    let (_, dev) = joined(&t, &code, "Dev").await;
    ok(&t, &code, &ana, "answer", json!({ "answer": "yes" })).await;
    ok(&t, &code, &ben, "answer", json!({ "answer": "no" })).await;
    ok(&t, &code, &cleo, "answer", json!({ "answer": "maybe" })).await;
    let v = view_of(&t, &code, &ben).await;
    assert_eq!((v["show_names"].as_bool(), rsvp_names(&v), v["names_notice"].as_bool()), (Some(false), None, Some(false)));
    let h = host_view(&t, &code).await;
    assert_eq!((h["show_names"].as_bool(), h["names_hidden"].as_u64(), h["names_on_at"].clone()), (Some(false), Some(0), Value::Null));

    // Only the host can switch, and the body says which way
    assert_eq!(act(&t, &code, &ana, "set_show_names", json!({ "on": true })).await.status, StatusCode::BAD_REQUEST, "a host action from a guest");
    let r = host_act(&t, &code, "set_show_names", json!({}));
    assert_eq!(r.await.status, StatusCode::BAD_REQUEST);

    // Names on: the three who answered while names were hidden stay counted but unnamed
    assert_eq!(host_act(&t, &code, "set_show_names", json!({ "on": true })).await.status, StatusCode::OK);
    let h = host_view(&t, &code).await;
    assert_eq!((h["show_names"].as_bool(), h["names_hidden"].as_u64(), h["names_on_at"].is_string()), (Some(true), Some(3), true));
    assert_eq!(h["people"].as_array().unwrap().iter().filter(|p| p["answer"].is_string()).count(), 3, "the host still sees everyone");
    let v = view_of(&t, &code, &ben).await;
    assert_eq!((v["show_names"].as_bool(), rsvp_names(&v), v["names_notice"].as_bool()), (Some(true), Some(vec![]), Some(true)));
    assert_eq!(v["counts"], json!({ "yes": 1, "maybe": 1, "no": 1, "coming": 1 }), "counts are unchanged");
    let text = v.to_string();
    assert!(!text.contains("Ana") && !text.contains("Cleo"), "{text}");
    // The host remote says the same
    let r = send(&t.guest, "GET", &format!("/api/pocket/{code}/host/state"), None, &host_req(&host_key)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(r.body.to_string().contains("\"names_hidden\":3"), "{}", r.body);

    // Lin S1: a page painted while names were hidden (no "names": true) keeps even a first answer unnamed
    ok(&t, &code, &dev, "answer", json!({ "answer": "yes" })).await;
    let v = view_of(&t, &code, &dev).await;
    assert_eq!((rsvp_names(&v), v["names_notice"].as_bool()), (Some(vec![]), Some(true)));
    assert_eq!(host_view(&t, &code).await["names_hidden"], 4);
    // Answering from a page that shows names on lists them as usual, with no notice
    ok(&t, &code, &dev, "answer", json!({ "answer": "yes", "names": true })).await;
    let v = view_of(&t, &code, &dev).await;
    assert_eq!((rsvp_names(&v), v["names_notice"].as_bool()), (Some(vec!["Dev".to_string()]), Some(false)));

    // "Show my name" opts Ben in; Ana answering again does too
    ok(&t, &code, &ben, "show_my_name", json!({})).await;
    ok(&t, &code, &ben, "show_my_name", json!({})).await;
    let v = view_of(&t, &code, &ben).await;
    assert_eq!((rsvp_names(&v), v["names_notice"].as_bool()), (Some(vec!["Ben".into(), "Dev".into()]), Some(false)));
    ok(&t, &code, &ana, "answer", json!({ "answer": "maybe", "names": true })).await;
    // Cleo changes her answer from a page still showing names off: she stays unnamed
    ok(&t, &code, &cleo, "answer", json!({ "answer": "maybe", "names": false })).await;
    let v = view_of(&t, &code, &cleo).await;
    assert_eq!((rsvp_names(&v), v["names_notice"].as_bool()), (Some(vec!["Ana".into(), "Ben".into(), "Dev".into()]), Some(true)));
    assert!(!v["people"].to_string().contains("Cleo"), "Cleo hasn't seen the change yet");
    assert_eq!(host_view(&t, &code).await["names_hidden"], 1);

    // Names off: everyone's name goes at once, and nobody is waiting to be shown
    assert_eq!(host_act(&t, &code, "set_show_names", json!({ "on": false })).await.status, StatusCode::OK);
    for k in [&ana, &ben, &cleo, &dev] {
        let v = view_of(&t, &code, k).await;
        assert_eq!((v["show_names"].as_bool(), rsvp_names(&v), v["names_notice"].as_bool()), (Some(false), None, Some(false)));
        assert!(!v.to_string().contains("Ana\""), "{v}");
    }
    let h = host_view(&t, &code).await;
    assert_eq!((h["show_names"].as_bool(), h["names_hidden"].as_u64(), h["names_on_at"].clone()), (Some(false), Some(0), Value::Null));
    let st = kit_state(&t, &code).await;
    assert_eq!((st["names"].clone(), st.get("names_on_at"), st.get("unnamed")), (json!(false), None, None), "{st}");
    let r = act(&t, &code, &cleo, "show_my_name", json!({})).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert_eq!(r.body["message"], "Names are hidden now, so only the host sees who answered.");

    // On again: everyone answered while names were hidden, so nobody is named until they've seen it
    assert_eq!(host_act(&t, &code, "set_show_names", json!({ "on": true })).await.status, StatusCode::OK);
    assert_eq!(host_view(&t, &code).await["names_hidden"], 4);
    assert_eq!(rsvp_names(&view_of(&t, &code, &dev).await), Some(vec![]));
    // On while already on changes nobody
    assert_eq!(host_act(&t, &code, "set_show_names", json!({ "on": true })).await.status, StatusCode::OK);
    ok(&t, &code, &dev, "show_my_name", json!({})).await;
    assert_eq!(host_act(&t, &code, "set_show_names", json!({ "on": true })).await.status, StatusCode::OK);
    assert_eq!(rsvp_names(&view_of(&t, &code, &ana).await), Some(vec!["Dev".to_string()]));

    // "Show my name" still works once answers close; the switch does too
    assert_eq!(host_act(&t, &code, "close_now", json!({})).await.status, StatusCode::OK);
    ok(&t, &code, &cleo, "show_my_name", json!({})).await;
    assert_eq!(rsvp_names(&view_of(&t, &code, &ana).await), Some(vec!["Cleo".to_string(), "Dev".to_string()]));
    assert_eq!(host_act(&t, &code, "set_show_names", json!({ "on": false })).await.status, StatusCode::OK);
    assert_eq!(rsvp_names(&view_of(&t, &code, &ana).await), None);
}

#[tokio::test]
async fn a_sign_up_switched_to_names_lists_only_people_who_saw_it() {
    let t = setup().await;
    let now = Utc::now();
    let (code, _) = make(&t, spec(now, "signup", json!({ "show_names": false, "fields": ["slot_note"] }))).await;
    let (_, ana) = joined(&t, &code, "Ana").await;
    let (_, ben) = joined(&t, &code, "Ben").await;
    let (_, cleo) = joined(&t, &code, "Cleo").await;
    let (_, dev) = joined(&t, &code, "Dev").await;
    ok(&t, &code, &ana, "take", json!({ "slot": 0 })).await;
    ok(&t, &code, &ben, "take", json!({ "slot": 0 })).await; // full: Ben waits
    ok(&t, &code, &cleo, "take", json!({ "slot": 1, "note": "Lemonade" })).await;
    assert_eq!(host_act(&t, &code, "set_show_names", json!({ "on": true })).await.status, StatusCode::OK);
    assert_eq!(host_view(&t, &code).await["names_hidden"], 3);
    ok(&t, &code, &dev, "take", json!({ "slot": 1, "names": true })).await;

    let v = view_of(&t, &code, &cleo).await;
    assert_eq!(v["names_notice"], true);
    assert_eq!(slot_names(&v, 0), (vec![], vec![]));
    assert_eq!(slot_names(&v, 1), (vec!["Dev".to_string()], vec![]));
    let counts: Vec<(u64, u64)> = (0..2).map(|i| (v["slots"][i]["filled"].as_u64().unwrap(), v["slots"][i]["waiting"].as_u64().unwrap())).collect();
    assert_eq!(counts, [(1, 1), (2, 0)], "counts are unchanged");
    assert!(!v["slots"].to_string().contains("Lemonade"), "an unnamed person's note isn't listed either");
    assert_eq!(view_of(&t, &code, &dev).await["names_notice"], false);

    // Ana lets go: Ben moves up and stays unnamed; Ana has nothing listed, so no notice
    ok(&t, &code, &ana, "let_go", json!({})).await;
    assert_eq!(view_of(&t, &code, &ana).await["names_notice"], false);
    let v = view_of(&t, &code, &dev).await;
    assert_eq!((v["slots"][0]["filled"].as_u64(), slot_names(&v, 0)), (Some(1), (vec![], vec![])));
    assert_eq!(view_of(&t, &code, &ben).await["names_notice"], true);
    assert_eq!(host_view(&t, &code).await["names_hidden"], 2);

    // Cleo shows her name; Ben sending his slot again from a page showing names is answering again
    ok(&t, &code, &cleo, "show_my_name", json!({})).await;
    ok(&t, &code, &ben, "take", json!({ "slot": 0, "note": "Pie" })).await;
    assert_eq!(view_of(&t, &code, &ben).await["names_notice"], true, "a page without names on doesn't opt in");
    ok(&t, &code, &ben, "take", json!({ "slot": 0, "note": "Pie", "names": true })).await;
    let v = view_of(&t, &code, &ana).await;
    assert_eq!(slot_names(&v, 0), (vec!["Ben".to_string()], vec![]));
    assert_eq!(slot_names(&v, 1), (vec!["Cleo".to_string(), "Dev".to_string()], vec![]));
    assert_eq!(host_view(&t, &code).await["names_hidden"], 0);

    // Off hides every slot's names at once
    assert_eq!(host_act(&t, &code, "set_show_names", json!({ "on": false })).await.status, StatusCode::OK);
    let v = view_of(&t, &code, &ana).await;
    assert_eq!((v["slots"][0]["people"].clone(), v["slots"][1]["people"].clone(), v["slots"][1]["waiting_people"].clone()), (Value::Null, Value::Null, Value::Null));
}

#[tokio::test]
async fn a_vote_refuses_the_names_switch() {
    let t = setup().await;
    let now = Utc::now();
    let (code, _) = make(&t, spec(now, "vote", json!({}))).await;
    let (_, a) = joined(&t, &code, "Ana").await;
    ok(&t, &code, &a, "vote", json!({ "ranking": [0] })).await;
    let r = host_act(&t, &code, "set_show_names", json!({ "on": true })).await;
    assert_eq!((r.status, r.body["message"].as_str()), (StatusCode::BAD_REQUEST, Some("A vote never shows who picked what.")));
    let r = act(&t, &code, &a, "show_my_name", json!({})).await;
    assert_eq!((r.status, r.body["message"].as_str()), (StatusCode::BAD_REQUEST, Some("A vote never shows who picked what.")));
    let st = kit_state(&t, &code).await;
    assert!(st.get("names").is_none() && st.get("unnamed").is_none(), "{st}");
    let (h, v) = (host_view(&t, &code).await, view_of(&t, &code, &a).await);
    assert!(h.get("names_hidden").is_none() && v.get("names_notice").is_none(), "{h} {v}");
}

#[tokio::test]
async fn a_pocket_from_an_older_build_shows_names_as_its_spec_says() {
    let t = setup().await;
    let now = Utc::now();
    for (show, listed) in [(json!(false), None), (json!(true), Some(vec!["Ana".to_string(), "Ben".to_string()]))] {
        let (code, _) = make(&t, spec(now, "rsvp", json!({ "show_names": show }))).await;
        let (ana_id, ana) = joined(&t, &code, "Ana").await;
        let (_, ben) = joined(&t, &code, "Ben").await;
        ok(&t, &code, &ana, "answer", json!({ "answer": "yes" })).await;
        ok(&t, &code, &ben, "answer", json!({ "answer": "no" })).await;
        // Stored exactly as before the switch existed, and read back from that shape
        let st = kit_state(&t, &code).await;
        assert!(["names", "names_on_at", "unnamed"].iter().all(|k| st.get(k).is_none()), "{st}");
        save_kit_state(&t, &code, &st, &ana_id).await;
        let v = view_of(&t, &code, &ben).await;
        assert_eq!((v["show_names"].clone(), rsvp_names(&v)), (show.clone(), listed.clone()));
        assert_ne!(v["names_notice"], true);
        ok(&t, &code, &ben, "answer", json!({ "answer": "yes" })).await;
        assert_eq!(rsvp_names(&view_of(&t, &code, &ana).await), listed);
    }
}

// ---- Sign-up ----

#[tokio::test]
async fn a_full_slot_keeps_a_waiting_list_and_the_first_moves_in_at_once() {
    let t = setup().await;
    let now = Utc::now();
    let (code, _) = make(&t, spec(now, "signup", json!({ "fields": ["slot_note"] }))).await;
    let (_, ana) = joined(&t, &code, "Ana").await;
    let (ben_id, ben) = joined(&t, &code, "Ben").await;
    let (_, cleo) = joined(&t, &code, "Cleo").await;
    ok(&t, &code, &ana, "take", json!({ "slot": 0, "note": "Tiramisu" })).await;
    ok(&t, &code, &ben, "take", json!({ "slot": 0 })).await;
    ok(&t, &code, &cleo, "take", json!({ "slot": 0 })).await;
    let v = view_of(&t, &code, &cleo).await;
    assert_eq!(v["me"]["waiting"], json!({ "slot": 0, "position": 2 }));
    assert_eq!((v["slots"][0]["filled"].as_u64(), v["slots"][0]["waiting"].as_u64()), (Some(1), Some(2)), "the cap is never passed");
    assert_eq!(v["slots"][0]["people"][0]["note"], "Tiramisu");
    // Ana lets go: Ben (first in line) moves in at once, Cleo moves up the line
    ok(&t, &code, &ana, "let_go", json!({})).await;
    let b = view_of(&t, &code, &ben).await;
    assert_eq!((b["me"]["slot"].as_u64(), b["me"]["moved_up"]["slot"].as_u64(), b["me"]["moved_up"]["new"].as_bool()), (Some(0), Some(0), Some(true)));
    assert_eq!(view_of(&t, &code, &cleo).await["me"]["waiting"]["position"], 1);
    let h = host_view(&t, &code).await;
    assert_eq!(h["slots"][0]["people"][0]["id"], json!(ben_id));
    let d = &h["drafts"][0];
    assert_eq!((d["to"].as_str(), d["kind"].as_str()), (Some("Ben"), Some("moved_up")));
    assert!(d["text"].as_str().unwrap().contains("Desserts") && d["text"].as_str().unwrap().contains("{link}"), "{d}");
    ok(&t, &code, &ben, "seen", json!({})).await;
    assert_eq!(view_of(&t, &code, &ben).await["me"]["moved_up"]["new"], false);
    // Moving to another slot frees this one too
    ok(&t, &code, &ben, "take", json!({ "slot": 1 })).await;
    assert_eq!(view_of(&t, &code, &cleo).await["me"]["slot"], 0);
    let events = t.state.db.pocket_events(&code).await.unwrap();
    assert!(events.iter().filter(|(_, k, _)| k == "moved_up").all(|(p, _, payload)| p.is_none() && !payload.contains("pl_")), "{events:?}");

    // Without a waiting list a full slot says so
    let (code, _) = make(&t, spec(now, "signup", json!({ "waiting_list": false }))).await;
    let (_, a) = joined(&t, &code, "Ana").await;
    let (_, b) = joined(&t, &code, "Ben").await;
    ok(&t, &code, &a, "take", json!({ "slot": 0 })).await;
    let r = act(&t, &code, &b, "take", json!({ "slot": 0 })).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert_eq!(r.body["message"], "Desserts is full.");
    assert_eq!(act(&t, &code, &b, "take", json!({ "slot": 0, "note": "x" })).await.status, StatusCode::BAD_REQUEST, "no notes on this sign-up");
}

/// signup-waiting-note (Mira's office-party pass, fix #4): Leo types "cookies" while joining the
/// full Desserts line; when Hal lets go, Leo moves up with his note, so the food plan is right.
#[tokio::test]
async fn a_waiting_guests_note_moves_up_with_them() {
    let t = setup().await;
    let now = Utc::now();
    let (code, _) = make(&t, spec(now, "signup", json!({ "fields": ["slot_note"] }))).await;
    let (_, hal) = joined(&t, &code, "Hal").await;
    let (leo_id, leo) = joined(&t, &code, "Leo").await;
    let (_, nina) = joined(&t, &code, "Nina").await;
    ok(&t, &code, &hal, "take", json!({ "slot": 0, "note": "Brownies" })).await;
    ok(&t, &code, &leo, "take", json!({ "slot": 0, "note": "cookies" })).await;
    assert_eq!(view_of(&t, &code, &leo).await["me"]["waiting"], json!({ "slot": 0, "position": 1 }));
    // Kept, but shown to nobody while he waits
    assert_eq!(kit_state(&t, &code).await["slots"][0]["notes"][&leo_id], "cookies");
    let h = host_view(&t, &code).await;
    assert_eq!(h["slots"][0]["waiting_people"][0]["id"], json!(leo_id));
    assert!(h["slots"][0]["waiting_people"][0].get("note").is_none(), "{h}");
    assert!(!h.to_string().contains("cookies"), "{h}");
    assert!(!view_of(&t, &code, &nina).await.to_string().contains("cookies"));
    // Hal lets go: Leo moves in with his note
    ok(&t, &code, &hal, "let_go", json!({})).await;
    let h = host_view(&t, &code).await;
    assert_eq!((h["slots"][0]["people"][0]["id"].clone(), h["slots"][0]["people"][0]["note"].clone()), (json!(leo_id), json!("cookies")), "{h}");
    assert_eq!(view_of(&t, &code, &nina).await["slots"][0]["people"][0]["note"], "cookies");
    let me = view_of(&t, &code, &leo).await["me"].clone();
    assert_eq!((me["slot"].as_u64(), me["note"].as_str(), me["moved_up"]["slot"].as_u64()), (Some(0), Some("cookies"), Some(0)), "{me}");
    let st = kit_state(&t, &code).await;
    assert!(st["slots"][0].get("notes").is_none(), "the line's note moved, none left behind: {st}");
    // The moved-up nudge and event still fill, the event without who or the note
    let d = &h["drafts"][0];
    assert_eq!((d["to"].as_str(), d["kind"].as_str()), (Some("Leo"), Some("moved_up")));
    assert!(d["text"].as_str().unwrap().contains("Desserts"), "{d}");
    let events = t.state.db.pocket_events(&code).await.unwrap();
    let moved: Vec<_> = events.iter().filter(|(_, k, _)| k == "moved_up").collect();
    assert_eq!(moved.len(), 1, "{events:?}");
    assert!(moved.iter().all(|(p, _, payload)| p.is_none() && !payload.contains("pl_") && !payload.contains("cookies")), "{events:?}");
}

#[tokio::test]
async fn a_note_in_line_can_change_or_go_and_goes_with_the_person() {
    let t = setup().await;
    let now = Utc::now();
    let (code, _) = make(&t, spec(now, "signup", json!({ "fields": ["slot_note"] }))).await;
    let (_, hal) = joined(&t, &code, "Hal").await;
    let (leo_id, leo) = joined(&t, &code, "Leo").await;
    let (max_id, max) = joined(&t, &code, "Max").await;
    let (ivy_id, ivy) = joined(&t, &code, "Ivy").await;
    let (zoe_id, zoe) = joined(&t, &code, "Zoe").await;
    let notes = |st: &Value| st["slots"][0].get("notes").cloned().unwrap_or(json!({}));
    ok(&t, &code, &hal, "take", json!({ "slot": 0, "note": "Brownies" })).await;
    ok(&t, &code, &leo, "take", json!({ "slot": 0, "note": "cookies" })).await;
    // A new note replaces it, the same slot with no note clears it
    ok(&t, &code, &leo, "take", json!({ "slot": 0, "note": "carrot cake" })).await;
    assert_eq!(notes(&kit_state(&t, &code).await), json!({ leo_id.clone(): "carrot cake" }));
    ok(&t, &code, &leo, "take", json!({ "slot": 0 })).await;
    let st = kit_state(&t, &code).await;
    assert_eq!((st["slots"][0]["waiting"].clone(), st["slots"][0].get("notes")), (json!([leo_id]), None), "still in line, no note: {st}");
    // Leaving the line takes the note with it
    ok(&t, &code, &leo, "take", json!({ "slot": 0, "note": "carrot cake" })).await;
    ok(&t, &code, &leo, "let_go", json!({})).await;
    let st = kit_state(&t, &code).await;
    assert_eq!((st["slots"][0]["waiting"].clone(), notes(&st)), (json!([]), json!({})), "{st}");
    // So does moving from the line to a free slot (that slot gets the note sent with it)
    ok(&t, &code, &leo, "take", json!({ "slot": 0, "note": "carrot cake" })).await;
    ok(&t, &code, &leo, "take", json!({ "slot": 1, "note": "Lemonade" })).await;
    let st = kit_state(&t, &code).await;
    assert_eq!((st["slots"][0]["waiting"].clone(), notes(&st)), (json!([]), json!({})), "{st}");
    assert_eq!(st["slots"][1]["taken"][0]["note"], "Lemonade");
    // A player removed while answers are open: their note goes with them
    ok(&t, &code, &max, "take", json!({ "slot": 0, "note": "apple pie" })).await;
    ok(&t, &code, &ivy, "take", json!({ "slot": 0, "note": "caramel flan" })).await;
    ok(&t, &code, &zoe, "take", json!({ "slot": 0, "note": "lemon tart" })).await;
    assert_eq!(send(&t.main, "POST", &format!("/api/pockets/{code}/remove"), Some(json!({ "player_id": max_id })), &person()).await.status, StatusCode::OK);
    assert_eq!(notes(&kit_state(&t, &code).await), json!({ ivy_id.clone(): "caramel flan", zoe_id.clone(): "lemon tart" }));
    // And after the close
    assert_eq!(host_act(&t, &code, "close_now", json!({})).await.status, StatusCode::OK);
    assert_eq!(send(&t.main, "POST", &format!("/api/pockets/{code}/remove"), Some(json!({ "player_id": ivy_id })), &person()).await.status, StatusCode::OK);
    let st = kit_state(&t, &code).await;
    assert_eq!((st["slots"][0]["waiting"].clone(), notes(&st)), (json!([zoe_id]), json!({ zoe_id.clone(): "lemon tart" })), "{st}");
    // Deleting the answers forgets the line's notes too
    let r = host_act(&t, &code, "delete_answers", json!({})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(kit_state(&t, &code).await["slots"].as_array().unwrap().iter().all(|s| s.get("notes").is_none()));
    let all = t.state.db.pocket_get(&code).await.unwrap().unwrap().kit_state;
    for w in ["cookies", "carrot cake", "apple pie", "caramel flan", "lemon tart"] {
        assert!(!all.contains(w), "{w:?} is still kept: {all}");
    }
}

/// A waiting list stored by an older build (plain ids, no `notes`) reads unchanged and moves up
/// with no note; a line with no notes stores exactly what an older build stored.
#[tokio::test]
async fn a_waiting_list_from_an_older_build_still_moves_up() {
    let t = setup().await;
    let now = Utc::now();
    let (code, _) = make(&t, spec(now, "signup", json!({ "fields": ["slot_note"] }))).await;
    let (_, hal) = joined(&t, &code, "Hal").await;
    let (leo_id, leo) = joined(&t, &code, "Leo").await;
    ok(&t, &code, &hal, "take", json!({ "slot": 0 })).await;
    ok(&t, &code, &leo, "take", json!({ "slot": 0, "note": "cookies" })).await;
    let mut st = kit_state(&t, &code).await;
    st["slots"][0].as_object_mut().unwrap().remove("notes");
    assert_eq!(st["slots"][0], json!({ "taken": st["slots"][0]["taken"].clone(), "waiting": [leo_id.clone()] }), "the older shape");
    save_kit_state(&t, &code, &st, &leo_id).await;
    ok(&t, &code, &hal, "let_go", json!({})).await;
    let st = kit_state(&t, &code).await;
    assert_eq!((st["slots"][0]["taken"][0]["id"].clone(), st["slots"][0]["taken"][0]["note"].clone()), (json!(leo_id), Value::Null), "{st}");
    assert_eq!(st["slots"][0].as_object().unwrap().keys().collect::<Vec<_>>(), vec!["taken", "waiting"], "{st}");
}

// ---- The Chaser ----

#[tokio::test]
async fn one_nudge_per_person_every_48_hours_and_nothing_is_sent() {
    let t = setup().await;
    let now = Utc::now();
    let (code, _) = make(&t, spec(now, "rsvp", json!({ "members": ["Ana", "Ben"], "templates": { "not_answered": "Hey {name}, {title} at {place}? {link}" } }))).await;
    let (_, a) = joined(&t, &code, "Ana").await;
    ok(&t, &code, &a, "answer", json!({ "answer": "maybe" })).await;
    let h = host_view(&t, &code).await;
    let ben = h["drafts"].as_array().unwrap().iter().find(|d| d["to"] == "Ben").unwrap().clone();
    assert_eq!(ben["text"], "Hey Ben, Club dinner at The Old Mill? {link}");
    assert_eq!((ben["can_copy"].as_bool(), ben["player_id"].clone()), (Some(true), Value::Null), "Ben hasn't joined");
    assert_eq!(host_act(&t, &code, "copied", json!({ "to": "ben" })).await.status, StatusCode::OK, "name keys match");
    let r = host_act(&t, &code, "copied", json!({ "to": "Ben" })).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert!(r.body["message"].as_str().unwrap().contains("48 hours"), "{}", r.body);
    let ben = host_view(&t, &code).await["drafts"].as_array().unwrap().iter().find(|d| d["to"] == "Ben").unwrap().clone();
    assert_eq!(ben["can_copy"], false);
    let next = DateTime::parse_from_rfc3339(ben["next_copy_at"].as_str().unwrap()).unwrap().with_timezone(&Utc);
    assert!(next > now + Duration::hours(47) && next < Utc::now() + Duration::hours(48) + Duration::seconds(1), "{next}");
    // Another person isn't held up
    assert_eq!(host_act(&t, &code, "copied", json!({ "to": "Ana" })).await.status, StatusCode::OK);
    // 48 hours later Ben's draft can be copied again
    let mut st = kit_state(&t, &code).await;
    st["copied"]["ben"] = json!((Utc::now() - Duration::hours(48) - Duration::minutes(1)).to_rfc3339());
    save_kit_state(&t, &code, &st, &kit_state(&t, &code).await["answers"].as_object().unwrap().keys().next().unwrap().clone()).await;
    assert_eq!(host_act(&t, &code, "copied", json!({ "to": "Ben" })).await.status, StatusCode::OK);
    // No note for someone with nothing to nudge
    assert_eq!(host_act(&t, &code, "copied", json!({ "to": "Zed" })).await.status, StatusCode::CONFLICT);
    // Nothing went out: no outbox, only counts in the event log
    for (p, kind, payload) in t.state.db.pocket_events(&code).await.unwrap() {
        assert!(p.is_none() && !payload.contains("Ben") && !payload.contains("Hey"), "{kind} {payload}");
    }
}

/// signup-waiting-note m3: the not-paid nudge names the price; a template's "({price})" goes
/// cleanly when there's no price.
#[tokio::test]
async fn the_not_paid_nudge_names_the_price() {
    let t = setup().await;
    let now = Utc::now();
    let (code, _) = make(&t, spec(now, "rsvp", json!({ "price": "EUR 15" }))).await;
    let (_, ana) = joined(&t, &code, "Ana").await;
    ok(&t, &code, &ana, "answer", json!({ "answer": "yes" })).await;
    let d = host_view(&t, &code).await["drafts"][0].clone();
    assert_eq!((d["kind"].as_str(), d["text"].as_str()), (Some("not_paid"), Some("Hi Ana, a quick one: your share for Club dinner (EUR 15) is still open. Pay Oleks whenever suits you before the day. Thanks!")));
    let (code, _) = make(&t, spec(now, "rsvp", json!({ "templates": { "maybe": "Hi {name}, still a maybe for {title} ({price})? {link}" } }))).await;
    let (_, ana) = joined(&t, &code, "Ana").await;
    ok(&t, &code, &ana, "answer", json!({ "answer": "maybe" })).await;
    assert_eq!(host_view(&t, &code).await["drafts"][0]["text"], "Hi Ana, still a maybe for Club dinner? {link}");
}

/// signup-waiting-note m4: a second copy within 48 hours is refused with "Sun 1:37 AM" in the
/// host's own zone (the offset on `event_at`), never RFC 3339 or "UTC".
#[tokio::test]
async fn the_48_hour_refusal_says_the_time_in_the_hosts_zone() {
    let t = setup().await;
    let now = Utc::now();
    for hours in [-8, 1] {
        let zone = FixedOffset::east_opt(hours * 3600).unwrap();
        // `when` names the event's weekday in its own zone: at -8 it can be the day before UTC's (when-weekday-checked).
        let event = (now + Duration::days(7)).with_timezone(&zone);
        let when = format!("{}, 7:30 PM", event.format("%a"));
        let (code, _) = make(&t, spec(now, "rsvp", json!({ "members": ["Cleo"], "when": when, "event_at": event.to_rfc3339() }))).await;
        assert_eq!(host_act(&t, &code, "copied", json!({ "to": "Cleo" })).await.status, StatusCode::OK);
        let r = host_act(&t, &code, "copied", json!({ "to": "Cleo" })).await;
        assert_eq!(r.status, StatusCode::CONFLICT);
        let d = host_view(&t, &code).await["drafts"].as_array().unwrap().iter().find(|d| d["to"] == "Cleo").unwrap().clone();
        let next = DateTime::parse_from_rfc3339(d["next_copy_at"].as_str().unwrap()).unwrap();
        let shown = next.with_timezone(&zone).format("%a %-I:%M %p").to_string();
        let msg = r.body["message"].as_str().unwrap();
        assert_eq!(msg, format!("One nudge per person every 48 hours. The next one for Cleo is from {shown}."), "at {hours:+}");
        assert!(!msg.contains("UTC") && !msg.contains(&next.format("%Y").to_string()) && !msg.contains('+'), "{msg}");
    }
}

// ---- Times and retention ----

#[tokio::test]
async fn answers_close_unwatched_and_everything_goes_7_days_after_the_event() {
    let t = setup().await;
    let now = Utc::now();
    let s = spec(now, "rsvp", json!({}));
    let event: DateTime<Utc> = DateTime::parse_from_rfc3339(s["event_at"].as_str().unwrap()).unwrap().with_timezone(&Utc);
    let close = event - Duration::days(2);
    let (code, _) = make(&t, s).await;
    let r = send(&t.main, "GET", &format!("/api/pockets/{code}"), None, &person()).await;
    let expires = r.body["pocket"]["expires_at"].as_str().map(|s| DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc));
    assert_eq!(expires.map(|e| (e - (event + Duration::days(7))).num_seconds().abs() < 2), Some(true), "{}", r.body["pocket"]);
    host_view_matches_pocket(&r.body);
    let (_, a) = joined(&t, &code, "Ana").await;
    ok(&t, &code, &a, "answer", json!({ "answer": "yes" })).await;
    pocket::sweep(&t.state, close - Duration::minutes(1)).await;
    assert_eq!(kit_state(&t, &code).await["phase"], "open");
    pocket::sweep(&t.state, close + Duration::minutes(1)).await;
    let st = kit_state(&t, &code).await;
    assert_eq!((st["phase"].as_str(), st["done"].as_bool()), (Some("closed"), Some(false)), "paid ticks still work until the day");
    // Closed: no new joins, but Ana opens her page again with her name and PIN
    assert_eq!(join(&t, &code, "Ben").await.status, StatusCode::CONFLICT);
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/rejoin"), Some(json!({ "name": "Ana", "pin": PIN })), &Req { ip: Some(fresh_ip()), ..Default::default() }).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    pocket::sweep(&t.state, event + Duration::minutes(1)).await;
    assert_eq!(kit_state(&t, &code).await["done"], true, "final once the event has passed");
    assert!(t.state.db.pocket_row_counts(&code).await.unwrap().iter().any(|n| *n > 0));
    assert_eq!(pocket::sweep(&t.state, event + Duration::days(7) - Duration::minutes(1)).await.deleted, 0, "not at +6 days 23:59");
    assert_eq!(pocket::sweep(&t.state, event + Duration::days(7) + Duration::minutes(1)).await.deleted, 1);
    assert_eq!(t.state.db.pocket_row_counts(&code).await.unwrap(), [0, 0, 0, 0], "players, keys and events all gone");
    // Without event_at it goes 7 days after the close
    let mut s = spec(now, "vote", json!({}));
    s.as_object_mut().unwrap().remove("event_at");
    let (code2, _) = make(&t, s).await;
    let r = send(&t.main, "GET", &format!("/api/pockets/{code2}"), None, &person()).await;
    let expires = DateTime::parse_from_rfc3339(r.body["pocket"]["expires_at"].as_str().unwrap()).unwrap().with_timezone(&Utc);
    assert!((expires - (now + Duration::days(12))).num_seconds().abs() < 2);
    host_view_matches_pocket(&r.body);
}

/// The host view carries the pocket's title and deletion date, so the chat card copies it as is.
/// Checked on a live pocket's `GET /api/pockets/:code` body (a deleted one is a 404 with neither).
fn host_view_matches_pocket(body: &Value) {
    let (p, h) = (&body["pocket"], &body["host_view"]);
    assert!(p["title"].is_string(), "no live pocket: {body}");
    assert_eq!(h["title"], p["title"], "{h}");
    let at = |v: &Value| DateTime::parse_from_rfc3339(v.as_str().unwrap_or_else(|| panic!("{v}"))).unwrap();
    assert!((at(&h["expires_at"]) - at(&p["expires_at"])).num_seconds().abs() < 1, "{} vs {}", h["expires_at"], p["expires_at"]);
}

#[tokio::test]
async fn specs_the_kit_cant_run_are_refused_and_a_pin_is_required() {
    let t = setup().await;
    let now = Utc::now();
    for (extra, words) in [
        (json!({ "when": (now + Duration::days(7)).to_rfc3339() }), "event_at"),
        (json!({ "closes_at": (now - Duration::hours(1)).to_rfc3339() }), "already past"),
        (json!({ "event_at": (now + Duration::days(1)).to_rfc3339() }), "before closes_at"),
        (json!({ "face": "poll" }), "face must be"),
        (json!({ "price": "€5", "face": "vote", "ballot": { "kind": "ranked", "options": ["A", "B"] } }), "price is for an RSVP"),
    ] {
        let r = send(&t.main, "POST", "/api/pockets", Some(json!({ "kit": "gather", "spec": spec(now, "rsvp", extra.clone()) })), &person()).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{extra}: {}", r.body);
        assert!(r.body.to_string().contains(words), "{extra}: {}", r.body);
    }
    let (code, _) = make(&t, spec(now, "rsvp", json!({}))).await;
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/join"), Some(json!({ "name": "Ana" })), &Req { ip: Some(fresh_ip()), ..Default::default() }).await;
    assert_eq!(r.body["error"], "pin_required");
    let r = send(&t.guest, "GET", &format!("/api/pocket/{code}/info"), None, &Req { ip: Some(fresh_ip()), ..Default::default() }).await;
    assert_eq!(r.status, StatusCode::OK);
    let text = r.body.to_string();
    assert!(text.contains("\"after_date\"") && text.contains("\"days\":7"), "{text}");
}

// ---- when-weekday-checked (office party m6) ----
// Brief: /home/maus/shared/ship-software-safely/autonomy/when-weekday-checked/brief.md

/// The kit itself refuses a `when` naming another weekday than event_at's, so the host API (not
/// only the gather_create tool) can't make a "Fri, Dec 12" pocket for a Saturday.
#[tokio::test]
async fn the_pocket_route_refuses_a_when_naming_the_wrong_weekday() {
    let t = setup().await;
    let now = Utc::now();
    let d = (now + Duration::days(10)).date_naive();
    let event_at = format!("{d}T18:00:00+00:00");
    let wrong = d.weekday().succ();
    let day_name = |d: NaiveDate| d.format("%A").to_string();
    let wrong_name = day_name(d + Duration::days(1));
    let said = format!("{}, {}, 6 PM", (d + Duration::days(1)).format("%a"), d.format("%b %-d"));
    assert!(said.starts_with(&wrong_name[..3]), "{said} names {wrong:?}");
    let r = send(&t.main, "POST", "/api/pockets", Some(json!({ "kit": "gather", "spec": spec(now, "rsvp", json!({ "when": said, "event_at": event_at })) })), &person()).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
    assert_eq!(r.body["error"], "bad_spec", "{}", r.body);
    let sentence = format!(
        "when says {wrong_name}, but event_at is {actual}, {date}. Do you mean {actual}, {short}, or {other}?",
        actual = day_name(d),
        date = d.format("%b %-d, %Y"),
        short = d.format("%b %-d"),
        other = (d + Duration::days(1)).format("%A, %b %-d"),
    );
    assert!(r.body.to_string().contains(&sentence), "{sentence} / {}", r.body);
    assert!(!r.body.to_string().contains("Ask the person"), "the kit's words, not the tool's: {}", r.body);
    assert!(send(&t.main, "GET", "/api/pockets", None, &person()).await.body.to_string().find(&said).is_none(), "nothing was made");
    // The event's own weekday, no weekday, and "Fri to Sat" are all made.
    for when in [format!("{}, {}, 6 PM", d.format("%a"), d.format("%b %-d")), format!("{}, 6 PM", d.format("%b %-d")), "Fri to Sat".to_string()] {
        make(&t, spec(now, "rsvp", json!({ "when": when, "event_at": event_at }))).await;
    }
}

// ---- Delete answers now (pa10c) ----
// Brief: /home/maus/shared/ship-software-safely/autonomy/pocket-apps/pa10b/delete-now-brief.md

/// Every place a guest's name or answer could still be after "Delete answers now": the person's
/// list and card, the host remote (the same view the socket pushes), the stored kit state, every
/// player row (removed ones too) and the event log.
async fn everything_kept(t: &T, code: &str, host_key: &str) -> String {
    let mut out = String::new();
    for (app, path, req) in [
        (&t.main, "/api/pockets".to_string(), person()),
        (&t.main, format!("/api/pockets/{code}"), person()),
        (&t.guest, format!("/api/pocket/{code}/host/state"), host_req(host_key)),
        (&t.guest, format!("/api/pocket/{code}/info"), Req { ip: Some(fresh_ip()), ..Default::default() }),
    ] {
        let r = send(app, "GET", &path, None, &req).await;
        assert_eq!(r.status, StatusCode::OK, "{path}: {}", r.body);
        out.push_str(&r.body.to_string());
    }
    out.push_str(&t.state.db.pocket_get(code).await.unwrap().unwrap().kit_state);
    for (p, kind, payload) in t.state.db.pocket_events(code).await.unwrap() {
        out.push_str(&format!("{p:?} {kind} {payload}\n"));
    }
    out
}

/// After the wipe: no word of `gone` anywhere, no player rows, and each old guest key is refused.
async fn nothing_of(t: &T, code: &str, host_key: &str, gone: &[&str], keys: &[&str]) {
    let all = everything_kept(t, code, host_key).await;
    for w in gone {
        assert!(!all.contains(w), "{w:?} is still kept: {all}");
    }
    assert_eq!(t.state.db.pocket_row_counts(code).await.unwrap()[1], 0, "every player row goes, removed ones too");
    for k in keys {
        let r = send(&t.guest, "GET", &format!("/api/pocket/{code}/state"), None, &guest_req(code, k)).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "an old guest key: {}", r.body);
    }
}

#[tokio::test]
async fn delete_answers_now_keeps_only_the_rsvp_counts() {
    let t = setup().await;
    let now = Utc::now();
    let (code, host_key) = make(&t, spec(now, "rsvp", json!({ "fields": ["plus_ones", "food_needs"], "price": "€35", "members": ["Anneliese", "Zebulon"] }))).await;
    let mut people = Vec::new();
    for n in ["Anneliese", "Bartholomew", "Cordelia", "Dagobert"] {
        people.push(joined(&t, &code, n).await);
    }
    ok(&t, &code, &people[0].1, "answer", json!({ "answer": "yes", "plus_ones": 2, "food": ["nut_allergy"], "food_other": "Sesame-free please" })).await;
    ok(&t, &code, &people[1].1, "answer", json!({ "answer": "yes" })).await;
    ok(&t, &code, &people[2].1, "answer", json!({ "answer": "maybe" })).await;
    ok(&t, &code, &people[3].1, "answer", json!({ "answer": "no" })).await;
    assert_eq!(host_act(&t, &code, "set_paid", json!({ "player_id": people[0].0 })).await.status, StatusCode::OK);
    // A removed player's row keeps their name until now
    let (gone_id, gone_key) = joined(&t, &code, "Evangeline").await;
    assert_eq!(send(&t.main, "POST", &format!("/api/pockets/{code}/remove"), Some(json!({ "player_id": gone_id })), &person()).await.status, StatusCode::OK);
    assert_eq!(host_act(&t, &code, "copied", json!({ "to": "Zebulon" })).await.status, StatusCode::OK);

    // While answers are open: refused, nothing changes
    let before = kit_state(&t, &code).await;
    let r = host_act(&t, &code, "delete_answers", json!({})).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::CONFLICT, Some("not_now")), "{}", r.body);
    assert_eq!(r.body["message"], "Close answers first.");
    assert_eq!(kit_state(&t, &code).await, before);
    assert_eq!(host_view(&t, &code).await["answers_deleted_at"], Value::Null);

    assert_eq!(host_act(&t, &code, "close_now", json!({})).await.status, StatusCode::OK);
    let line = "4 coming · 1 maybe · 1 no";
    let h = host_view(&t, &code).await;
    assert_eq!(h["summary"], line);
    assert_eq!((h["not_answered"].clone(), h["not_answered_count"].clone()), (json!(["Zebulon"]), json!(1)), "{h}");
    let expiry = before_expiry(&t, &code).await;
    assert!(expiry.is_string(), "{expiry}");
    let r = host_act(&t, &code, "delete_answers", json!({})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let h = &r.body["host_view"];
    let at = h["answers_deleted_at"].as_str().unwrap_or_else(|| panic!("{h}")).to_string();
    assert!(DateTime::parse_from_rfc3339(&at).is_ok(), "{at}");
    assert_eq!(h["summary"], line, "the card's closed face");
    assert_eq!(h["counts"], json!({ "yes": 2, "maybe": 1, "no": 1, "plus_ones": 2, "coming": 4 }));
    assert_eq!((h["people"].clone(), h["not_answered"].clone(), h["drafts"].clone()), (json!([]), json!([]), json!([])));
    assert!(h["food"]["counts"].as_object().unwrap().values().all(|n| n == 0) && h["food"]["other"] == json!([]), "{}", h["food"]);
    assert_eq!(h["paid"]["not_yet"], json!([]));
    assert_eq!((r.body["summary"]["summary"].as_str(), r.body["summary"]["answers_deleted_at"].as_str()), (Some(line), Some(at.as_str())), "the Done row");
    assert_eq!(r.body["summary"]["counts"]["coming"], 4);
    // The card's "1 never answered" stays (pa10c QA F1): the count, not the name
    assert_eq!((r.body["summary"]["not_answered"].clone(), h["not_answered_count"].clone()), (json!(1), json!(1)));
    assert_eq!((r.body["summary"]["joined"].clone(), r.body["pocket"]["players"].clone()), (json!(4), json!(4)), "joined is kept");
    assert_eq!(r.body["pocket"]["expires_at"], expiry, "the deletion date doesn't move");
    let ids: Vec<String> = people.iter().map(|p| p.0.clone()).collect();
    let mut gone: Vec<&str> = vec!["Anneliese", "Bartholomew", "Cordelia", "Dagobert", "Evangeline", "Zebulon", "zebulon", "Sesame", "nut_allergy\":1", &gone_id];
    gone.extend(ids.iter().map(String::as_str));
    let keys: Vec<&str> = people.iter().map(|p| p.1.as_str()).chain([gone_key.as_str()]).collect();
    nothing_of(&t, &code, &host_key, &gone, &keys).await;
    // Nobody opens their page again; nobody joins
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/rejoin"), Some(json!({ "name": "Anneliese", "pin": PIN })), &Req { ip: Some(fresh_ip()), ..Default::default() }).await;
    assert_ne!(r.status, StatusCode::OK, "{}", r.body);
    assert_ne!(join(&t, &code, "Anneliese").await.status, StatusCode::CREATED);

    // A second call: 200, nothing left to wipe, the time stays
    let st = kit_state(&t, &code).await;
    let r = host_act(&t, &code, "delete_answers", json!({})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["host_view"]["answers_deleted_at"], json!(at));
    assert_eq!(kit_state(&t, &code).await, st);
}

/// The pocket's deletion date as the card shows it.
async fn before_expiry(t: &T, code: &str) -> Value {
    send(&t.main, "GET", &format!("/api/pockets/{code}"), None, &person()).await.body["pocket"]["expires_at"].clone()
}

#[tokio::test]
async fn delete_ballots_now_keeps_the_winner_and_the_rounds_even_after_the_end() {
    let t = setup().await;
    let now = Utc::now();
    let (code, host_key) = make(&t, spec(now, "vote", json!({}))).await;
    // The design's sample: 6/5/3/1 → 6/6/3 → The Old Mill 8 to 7
    let groups: [(&[usize], usize); 5] = [(&[0, 1], 6), (&[1, 0], 5), (&[2, 0], 2), (&[2, 1], 1), (&[3, 1], 1)];
    let mut people = Vec::new();
    for (ranking, n) in groups {
        for _ in 0..n {
            let p = joined(&t, &code, &format!("Voterina {}", people.len() + 1)).await;
            ok(&t, &code, &p.1, "vote", json!({ "ranking": ranking })).await;
            people.push(p);
        }
    }
    assert_eq!(host_act(&t, &code, "delete_answers", json!({})).await.status, StatusCode::CONFLICT, "open");
    assert_eq!(host_act(&t, &code, "close_now", json!({})).await.status, StatusCode::OK);
    let before = host_view(&t, &code).await;
    let line = "The Old Mill wins, 8 to 7 in the last round";
    assert_eq!(before["summary"], line);
    // A decided vote is final: the core ends it (and would post the result); its data stays
    // until the deletion date, and "Delete ballots now" still works
    pocket::schedule::run_once(&t.state, Utc::now()).await;
    assert_eq!(before_state(&t, &code).await, "ended");
    let r = host_act(&t, &code, "delete_answers", json!({})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let h = &r.body["host_view"];
    assert!(h["answers_deleted_at"].is_string(), "{h}");
    assert_eq!(h["summary"], line);
    assert_eq!(h["result"], before["result"], "winner, final counts and every round's counts are kept");
    assert_eq!(h["result"]["ballots_counted"], 15);
    assert_eq!((h["voted"].as_u64(), h["voters"].clone()), (Some(15), json!([])));
    assert_eq!(r.body["summary"]["summary"], line);
    let st = kit_state(&t, &code).await;
    assert_eq!((st["ballots"].clone(), st["voted"].clone()), (json!({}), json!({})), "{st}");
    let ids: Vec<String> = people.iter().map(|p| p.0.clone()).collect();
    let mut gone: Vec<&str> = vec!["Voterina"];
    gone.extend(ids.iter().map(String::as_str));
    let keys: Vec<&str> = people.iter().map(|p| p.1.as_str()).collect();
    nothing_of(&t, &code, &host_key, &gone, &keys).await;
    // Other host actions don't come back after the end
    assert_eq!(host_act(&t, &code, "close_now", json!({})).await.status, StatusCode::GONE);
    assert_eq!(host_act(&t, &code, "delete_answers", json!({})).await.status, StatusCode::OK, "idempotent");
}

async fn before_state(t: &T, code: &str) -> String {
    t.state.db.pocket_get(code).await.unwrap().unwrap().state
}

#[tokio::test]
async fn delete_answers_now_keeps_slot_counts_and_drops_names_and_waiting_lists() {
    let t = setup().await;
    let now = Utc::now();
    let (code, host_key) = make(&t, spec(now, "signup", json!({ "fields": ["slot_note"] }))).await;
    let ana = joined(&t, &code, "Anneliese").await;
    let ben = joined(&t, &code, "Bartholomew").await;
    let cleo = joined(&t, &code, "Cordelia").await;
    let dev = joined(&t, &code, "Dagobert").await;
    ok(&t, &code, &ana.1, "take", json!({ "slot": 0, "note": "Tiramisu" })).await;
    ok(&t, &code, &ben.1, "take", json!({ "slot": 0 })).await;
    ok(&t, &code, &cleo.1, "take", json!({ "slot": 1 })).await;
    ok(&t, &code, &dev.1, "take", json!({ "slot": 0 })).await;
    // Ana lets go: Ben moves up (a moved-up note), Dev stays waiting
    ok(&t, &code, &ana.1, "let_go", json!({})).await;
    ok(&t, &code, &ana.1, "take", json!({ "slot": 1, "note": "Lemonade" })).await;
    assert_eq!(host_act(&t, &code, "close_now", json!({})).await.status, StatusCode::OK);
    let line = "3 of 3 spots taken · 1 waiting";
    assert_eq!(host_view(&t, &code).await["summary"], line);
    let r = host_act(&t, &code, "delete_answers", json!({})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let h = &r.body["host_view"];
    assert!(h["answers_deleted_at"].is_string(), "{h}");
    assert_eq!(h["summary"], line);
    let slots: Vec<(u64, u64, Value, Value)> = h["slots"].as_array().unwrap().iter().map(|s| (s["filled"].as_u64().unwrap(), s["waiting"].as_u64().unwrap(), s["people"].clone(), s["waiting_people"].clone())).collect();
    assert_eq!(slots, vec![(1, 1, json!([]), json!([])), (2, 0, json!([]), json!([]))]);
    assert_eq!(h["moved_up"], json!([]));
    let st = kit_state(&t, &code).await;
    assert!(st["slots"].as_array().unwrap().iter().all(|s| s["taken"] == json!([]) && s["waiting"] == json!([])), "{st}");
    assert_eq!(st["moved"], json!({}));
    let ids = [ana.0.as_str(), ben.0.as_str(), cleo.0.as_str(), dev.0.as_str()];
    let mut gone = vec!["Anneliese", "Bartholomew", "Cordelia", "Dagobert", "Tiramisu", "Lemonade"];
    gone.extend(ids);
    nothing_of(&t, &code, &host_key, &gone, &[&ana.1, &ben.1, &cleo.1, &dev.1]).await;

    // Then the event passes and the pocket ends (pa10c QA F2): the end line counts who took
    // part from what was kept, not the forgotten players ("Nobody joined.")
    let mut rx = t.state.event_sender.subscribe();
    let later = now + Duration::days(7) + Duration::minutes(5);
    pocket::sweep(&t.state, later).await;
    pocket::schedule::run_once(&t.state, later).await;
    assert_eq!(before_state(&t, &code).await, "ended");
    let mut ends = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        match ev {
            kwnt::drivers::events::RuntimeEvent::Notify { title, body, .. } if title.ends_with("has ended") => ends.push((title, body)),
            _ => {}
        }
    }
    assert_eq!(ends, vec![("Club dinner has ended".to_string(), "4 people took part.".to_string())]);
    assert_eq!(send(&t.main, "GET", &format!("/api/pockets/{code}"), None, &person()).await.body["pocket"]["players"], 4);
}
