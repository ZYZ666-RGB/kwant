//! search-notes-and-files (server half): `GET /api/search/extra` finds Memory notes of every bot in
//! the space and files by name (space documents, chat attachments), only in the caller's space and
//! only chats the caller may see. Sam's day-7 searches from Mira's UX pass ("a bot that remembers
//! you", fix #4): "supplier" must find the note, "price list" the PDF and the CSV.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        attachments::NewAttachment,
        models::{Kwant, NewChannel, NewKwant, NewMessage},
        spaces::{NewSpace, SpaceId},
        Database,
    },
    router::LayaRouter,
    server::{continuity::SelfScope, create_router, AppState},
    tools::ToolRunner,
};
use serde_json::Value;
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

struct Env {
    app: Router,
    state: AppState,
    tmp: TempDir,
    /// Default space's first two bots.
    k1: Kwant,
    k2: Kwant,
    /// A bot of a second space B.
    kb: Kwant,
    space_b: SpaceId,
    general: String,
}

async fn setup() -> Env {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    db.set_setting("mission_board", "false").await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), ..Config::default() };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    let a = SpaceId::default_space();
    let kwants = state.db.list_kwants(&a).await.unwrap();
    let (k1, k2) = (kwants[0].clone(), kwants[1].clone());
    let general = state.db.list_channels(&a).await.unwrap().into_iter().find(|c| c.name == "general").unwrap().id;
    let space_b = SpaceId::new(
        state
            .db
            .create_space(&NewSpace { name: "Other shop".into(), icon: "🧪".into(), color: None, this_machine_enabled: false })
            .await
            .unwrap()
            .id,
    );
    let kb = state
        .db
        .create_kwant(
            &space_b,
            &NewKwant {
                name: "Bea".into(),
                title: "Bea the tester".into(),
                persona_prompt: "Test persona".into(),
                soul: String::new(),
                avatar_sprite: "s".into(),
                driver_type: "api".into(),
                preferred_model: "claude".into(),
            },
        )
        .await
        .unwrap();
    Env { app: create_router(state.clone()), state, tmp, k1, k2, kb, space_b, general }
}

async fn get(env: &Env, uri: &str, bearer: Option<&str>) -> (StatusCode, Value) {
    let mut b = Request::builder().method("GET").uri(uri);
    if let Some(t) = bearer {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    let resp = env.app.clone().oneshot(b.body(Body::empty()).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn msg(channel: Option<&str>, direct: Option<&str>, text: &str) -> NewMessage {
    NewMessage {
        channel_id: channel.map(Into::into),
        direct_kwant_id: direct.map(Into::into),
        sender_role: "user".into(),
        sender_id: "you".into(),
        text: text.into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 1,
    }
}

/// A file the person sent with a message in a channel (`channel`) or a bot's direct chat (`direct`).
async fn attach(env: &Env, name: &str, channel: Option<&str>, direct: Option<&str>) -> String {
    let db = &env.state.db;
    let a = db
        .insert_attachment(&NewAttachment {
            sha256: "0".repeat(64),
            name: name.into(),
            mime: "text/csv".into(),
            size: 42,
            source: "user".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    let m = db.insert_message(&msg(channel, direct, &format!("here is {name}"))).await.unwrap();
    let context = channel.or(direct).unwrap();
    db.link_attachments(std::slice::from_ref(&a.id), &m.id, context, channel, direct, None).await.unwrap();
    a.id
}

/// Sam's shop: the Memory note, a document and chat files in the Default space, look-alikes in B.
async fn seed(env: &Env) -> (String, String) {
    let db = &env.state.db;
    // The same note given to two bots is listed once: k1's, the newer copy
    db.add_memory(&env.k2.id, "Flour supplier is Mill & Co", "user").await.unwrap();
    db.add_memory_pinned(&env.k1.id, "Flour supplier is Mill & Co", "user", true).await.unwrap();
    db.add_memory(&env.k2.id, "Opening hours are 7 to 15", "agent").await.unwrap();
    db.add_memory(&env.kb.id, "Bea's supplier is Zed Mills", "user").await.unwrap();

    let docs = env.tmp.path().join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::write(docs.join("price-list.pdf"), b"%PDF-1.4 not really").unwrap();
    std::fs::write(docs.join("menu.md"), "# Menu\nprice list inside, but names only are searched").unwrap();
    let docs_b = kwnt::db::spaces::space_data_dir(env.tmp.path(), &env.space_b).join("docs");
    std::fs::create_dir_all(&docs_b).unwrap();
    std::fs::write(docs_b.join("price-list-b.pdf"), b"%PDF-1.4").unwrap();

    let in_general = attach(env, "price-list.csv", Some(&env.general), None).await;
    let in_k2_direct = attach(env, "Price List (k2).csv", None, Some(&env.k2.id)).await;
    // B's chat, and a file never sent with a message
    let b_channel = db
        .create_channel(
            &env.space_b,
            &NewChannel {
                name: "shop".into(),
                description: None,
                lead_kwant_id: env.kb.id.clone(),
                member_kwants: vec![env.kb.id.clone()],
                routing_mode: "auto".into(),
            },
        )
        .await
        .unwrap();
    attach(env, "price-list.csv", Some(&b_channel.id), None).await;
    db.insert_attachment(&NewAttachment {
        sha256: "1".repeat(64),
        name: "price-list-draft.csv".into(),
        mime: "text/csv".into(),
        size: 1,
        source: "user".into(),
        ..Default::default()
    })
    .await
    .unwrap();
    (in_general, in_k2_direct)
}

fn names(v: &Value, list: &str) -> Vec<String> {
    v[list].as_array().unwrap().iter().map(|x| x[if list == "notes" { "text" } else { "name" }].as_str().unwrap().to_string()).collect()
}

/// Writes a response for impl.md when `KWNT_SEARCH_EXTRA_SAMPLES` names a folder.
fn sample(file: &str, v: &Value) {
    if let Ok(dir) = std::env::var("KWNT_SEARCH_EXTRA_SAMPLES") {
        std::fs::write(std::path::Path::new(&dir).join(file), serde_json::to_string_pretty(v).unwrap()).unwrap();
    }
}

#[tokio::test]
async fn supplier_finds_the_memory_note_once_and_only_in_this_space() {
    let env = setup().await;
    seed(&env).await;

    let (s, v) = get(&env, "/api/search/extra?q=supplier", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    sample("supplier.json", &v);
    assert_eq!(names(&v, "notes"), ["Flour supplier is Mill & Co"], "once, and never B's note: {v}");
    let note = &v["notes"][0];
    assert_eq!(note["kwant_id"], env.k1.id.as_str(), "equal rank, so the newer copy (k1's pinned one) is kept: {v}");
    assert_eq!(note["kwant_name"], env.k1.name.as_str());
    assert_eq!(note["pinned"], true);
    assert!(note["snippet"].as_str().unwrap().contains("<mark>supplier</mark>"), "{v}");
    assert!(note["id"].is_string() && note["updated_at"].is_string(), "{v}");
    assert_eq!(v["files"], serde_json::json!([]));

    let (_, v) = get(&env, "/api/search/extra?q=mill", None).await;
    assert_eq!(names(&v, "notes"), ["Flour supplier is Mill & Co"], "{v}");

    // From B, only B's note
    let (_, v) = get(&env, &format!("/api/search/extra?q=supplier&space={}", env.space_b.as_str()), None).await;
    assert_eq!(names(&v, "notes"), ["Bea's supplier is Zed Mills"], "{v}");
    let (_, v) = get(&env, &format!("/api/search/extra?q=supplier&kwant_id={}", env.kb.id), None).await;
    assert_eq!(names(&v, "notes"), ["Bea's supplier is Zed Mills"], "kwant_id picks the space: {v}");
}

#[tokio::test]
async fn price_list_finds_the_document_and_the_chat_files_of_this_space() {
    let env = setup().await;
    let (in_general, in_k2_direct) = seed(&env).await;

    let (s, v) = get(&env, "/api/search/extra?q=price%20list", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    sample("price-list.json", &v);
    let mut got = names(&v, "files");
    got.sort();
    assert_eq!(got, ["Price List (k2).csv", "price-list.csv", "price-list.pdf"], "not B's, not the unsent draft, not menu.md by content: {v}");
    assert!(v["notes"].as_array().unwrap().is_empty(), "{v}");

    let files = v["files"].as_array().unwrap();
    let doc = files.iter().find(|f| f["kind"] == "doc").unwrap();
    assert_eq!(doc["name"], "price-list.pdf");
    assert_eq!(doc["url"], "kwant-doc://spc_default/price-list.pdf");
    assert_eq!(doc["mime"], "application/pdf");
    assert!(doc.get("id").is_none() && doc.get("channel_id").is_none(), "{doc}");
    let csv = files.iter().find(|f| f["id"] == in_general.as_str()).unwrap();
    assert_eq!(csv["kind"], "attachment");
    assert_eq!(csv["url"], format!("/api/attachments/{in_general}/content"));
    assert_eq!(csv["channel_id"], env.general.as_str());
    assert_eq!(csv["mime"], "text/csv");
    assert_eq!(csv["size"], 42);
    assert!(csv["message_id"].is_string() && csv["created_at"].is_string(), "{csv}");
    let direct = files.iter().find(|f| f["id"] == in_k2_direct.as_str()).unwrap();
    assert_eq!(direct["kwant_id"], env.k2.id.as_str(), "a direct chat's file names the chat's bot: {direct}");

    // Case is ignored, and the server's docs folder never shows
    let (_, v) = get(&env, "/api/search/extra?q=PRICE", None).await;
    assert!(names(&v, "files").contains(&"price-list.pdf".to_string()), "{v}");
    let folder = env.tmp.path().to_string_lossy().to_string();
    assert!(!v.to_string().contains(&folder), "no local path in {v}");

    // B sees its own document and chat file only
    let (_, v) = get(&env, &format!("/api/search/extra?q=price%20list&space={}", env.space_b.as_str()), None).await;
    let mut got = names(&v, "files");
    got.sort();
    assert_eq!(got, ["price-list-b.pdf", "price-list.csv"], "{v}");
    assert!(v["files"].as_array().unwrap().iter().all(|f| f["id"] != in_general.as_str()), "{v}");
}

#[tokio::test]
async fn a_bot_finds_only_chats_it_may_see_and_its_own_notes() {
    let env = setup().await;
    let (in_general, in_k2_direct) = seed(&env).await;
    let scope = SelfScope { kwant_id: env.k1.id.clone(), kwant_name: env.k1.name.clone(), ..Default::default() };
    env.state.self_tools.lock().await.insert("tok-k1".into(), scope);

    let (s, v) = get(&env, "/api/search/extra?q=price%20list", Some("tok-k1")).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let ids: Vec<&str> = v["files"].as_array().unwrap().iter().filter_map(|f| f["id"].as_str()).collect();
    assert!(ids.contains(&in_general.as_str()), "#general is k1's: {v}");
    assert!(!ids.contains(&in_k2_direct.as_str()), "k2's direct chat isn't k1's to see: {v}");

    // The person sees it
    let (_, v) = get(&env, "/api/search/extra?q=price%20list", None).await;
    assert!(v["files"].as_array().unwrap().iter().any(|f| f["id"] == in_k2_direct.as_str()), "{v}");

    // Notes: k1's own only, so k2's "Opening hours" isn't found by k1
    let (_, v) = get(&env, "/api/search/extra?q=opening", Some("tok-k1")).await;
    assert!(v["notes"].as_array().unwrap().is_empty(), "{v}");
    let (_, v) = get(&env, "/api/search/extra?q=opening", None).await;
    assert_eq!(names(&v, "notes"), ["Opening hours are 7 to 15"], "{v}");

    // A bot asking about another space finds nothing there
    let (_, v) = get(&env, &format!("/api/search/extra?q=supplier&space={}", env.space_b.as_str()), Some("tok-k1")).await;
    assert!(v["notes"].as_array().unwrap().is_empty() && v["files"].as_array().unwrap().is_empty(), "{v}");
}

#[tokio::test]
async fn a_query_with_no_words_is_400_and_the_limit_holds() {
    let env = setup().await;
    seed(&env).await;
    for q in ["", "%20--%20", "%22%22"] {
        let (s, v) = get(&env, &format!("/api/search/extra?q={q}"), None).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{q}: {v}");
        assert_eq!(v["error"], "q needs at least one word", "the same words as /api/search");
    }
    let (s, _) = get(&env, "/api/search/extra", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    for i in 0..7 {
        env.state.db.add_memory(&env.k2.id, &format!("supplier number {i}"), "user").await.unwrap();
        attach(&env, &format!("supplier-{i}.csv"), Some(&env.general), None).await;
    }
    let (_, v) = get(&env, "/api/search/extra?q=supplier", None).await;
    assert_eq!(v["notes"].as_array().unwrap().len(), 5, "default 5: {v}");
    assert_eq!(v["files"].as_array().unwrap().len(), 5, "default 5: {v}");
    let (_, v) = get(&env, "/api/search/extra?q=supplier&limit=2", None).await;
    assert_eq!(v["notes"].as_array().unwrap().len(), 2, "{v}");
    assert_eq!(v["files"].as_array().unwrap().len(), 2, "{v}");
    assert_eq!(names(&v, "files"), ["supplier-6.csv", "supplier-5.csv"], "newest first: {v}");
    let (s, v) = get(&env, "/api/search/extra?q=supplier&limit=500", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["notes"].as_array().unwrap().len(), 8, "all 8 distinct notes fit under the cap of 20: {v}");

    // /api/search is unchanged: still a bare list of chat lines
    let (s, v) = get(&env, "/api/search?q=supplier", None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(v.is_array(), "{v}");
}

// Rigel's QA finding 3 (Ada's review, Nov 30): the branches the first four tests didn't reach.

/// A turn token for `k`, as a live turn of that bot has.
async fn bot_token(env: &Env, k: &Kwant) -> String {
    let token = format!("tok-{}", k.id);
    let scope = SelfScope { kwant_id: k.id.clone(), kwant_name: k.name.clone(), ..Default::default() };
    env.state.self_tools.lock().await.insert(token.clone(), scope);
    token
}

/// An attachment row, not yet linked to any message: an upload never sent, or one about to be.
async fn upload(env: &Env, name: &str, source: &str, by: Option<&str>) -> String {
    env.state
        .db
        .insert_attachment(&NewAttachment {
            sha256: "2".repeat(64),
            name: name.into(),
            mime: "text/csv".into(),
            size: 7,
            source: source.into(),
            kwant_id: by.map(Into::into),
            ..Default::default()
        })
        .await
        .unwrap()
        .id
}

/// A file shared by bot `by` (`source = 'agent'`) with a message in `channel`.
async fn share(env: &Env, name: &str, by: &Kwant, channel: &str) -> String {
    let id = upload(env, name, "agent", Some(by.id.as_str())).await;
    let m = env.state.db.insert_message(&msg(Some(channel), None, &format!("{} shared {name}", by.name))).await.unwrap();
    env.state.db.link_attachments(std::slice::from_ref(&id), &m.id, channel, Some(channel), None, None).await.unwrap();
    id
}

/// A file the person sent in thread `thread`: thread files keep channel and direct chat empty.
async fn attach_in_thread(env: &Env, name: &str, thread: &str) -> String {
    let id = upload(env, name, "user", None).await;
    let message = format!("msg-in-{thread}-{name}");
    env.state.db.link_attachments(std::slice::from_ref(&id), &message, thread, None, None, Some(thread)).await.unwrap();
    id
}

fn file_ids(v: &Value) -> Vec<String> {
    v["files"].as_array().unwrap().iter().filter_map(|f| f["id"].as_str().map(str::to_string)).collect()
}

/// A channel only `lead` is in: other bots may not search it (not #general, not theirs).
async fn private_channel(env: &Env, name: &str, lead: &Kwant) -> String {
    env.state
        .db
        .create_channel(
            &SpaceId::default_space(),
            &NewChannel {
                name: name.into(),
                description: None,
                lead_kwant_id: lead.id.clone(),
                member_kwants: vec![lead.id.clone()],
                routing_mode: "auto".into(),
            },
        )
        .await
        .unwrap()
        .id
}

#[tokio::test]
async fn a_bot_finds_a_file_it_shared_itself_even_in_a_chat_it_cant_search() {
    let env = setup().await;
    let back_office = private_channel(&env, "back-office", &env.k2).await;
    let by_k1 = share(&env, "invoice-k1.csv", &env.k1, &back_office).await;
    let by_k2 = share(&env, "invoice-k2.csv", &env.k2, &back_office).await;
    let tok = bot_token(&env, &env.k1).await;

    let (s, v) = get(&env, "/api/search/extra?q=invoice", Some(&tok)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(file_ids(&v), std::slice::from_ref(&by_k1), "k1's own share only; back-office isn't a chat k1 may search: {v}");
    assert_eq!(v["files"][0]["channel_id"], back_office.as_str(), "{v}");

    // k2 leads back-office, so it finds both; the person sees both
    let tok2 = bot_token(&env, &env.k2).await;
    let (_, v) = get(&env, "/api/search/extra?q=invoice", Some(&tok2)).await;
    let mut ids = file_ids(&v);
    ids.sort();
    let mut both = vec![by_k1.clone(), by_k2.clone()];
    both.sort();
    assert_eq!(ids, both, "{v}");
    let (_, v) = get(&env, "/api/search/extra?q=invoice", None).await;
    let mut ids = file_ids(&v);
    ids.sort();
    assert_eq!(ids, both, "{v}");
}

#[tokio::test]
async fn a_thread_file_is_found_in_the_bots_own_thread_and_not_in_another_bots() {
    let env = setup().await;
    let t1 = env.state.db.create_thread(&env.k1.id, "Side quest", "chat", None, "user").await.unwrap();
    let t2 = env.state.db.create_thread(&env.k2.id, "Other quest", "chat", None, "user").await.unwrap();
    let in_t1 = attach_in_thread(&env, "receipt-t1.csv", &t1.id).await;
    let in_t2 = attach_in_thread(&env, "receipt-t2.csv", &t2.id).await;
    let tok = bot_token(&env, &env.k1).await;

    let (s, v) = get(&env, "/api/search/extra?q=receipt", Some(&tok)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(file_ids(&v), std::slice::from_ref(&in_t1), "k1's own thread only, never k2's: {v}");
    let hit = &v["files"][0];
    assert_eq!(hit["thread_id"], t1.id.as_str(), "{hit}");
    assert_eq!(hit["kwant_id"], env.k1.id.as_str(), "a thread file names the thread's bot: {hit}");
    assert!(hit.get("channel_id").is_none(), "{hit}");

    // The person sees both threads' files
    let (_, v) = get(&env, "/api/search/extra?q=receipt", None).await;
    let mut ids = file_ids(&v);
    ids.sort();
    let mut both = vec![in_t1, in_t2.clone()];
    both.sort();
    assert_eq!(ids, both, "{v}");
    let t2_hit = v["files"].as_array().unwrap().iter().find(|f| f["id"] == in_t2.as_str()).unwrap();
    assert_eq!(t2_hit["kwant_id"], env.k2.id.as_str(), "{t2_hit}");
}

#[tokio::test]
async fn a_bot_never_finds_an_unsent_upload_even_its_own() {
    let env = setup().await;
    seed(&env).await; // has the person's unsent "price-list-draft.csv"
    // Unsent: the person's upload into k1's direct chat, and k1's own agent upload
    env.state
        .db
        .insert_attachment(&NewAttachment {
            sha256: "3".repeat(64),
            name: "quote-draft.csv".into(),
            mime: "text/csv".into(),
            size: 7,
            source: "user".into(),
            context_id: Some(env.k1.id.clone()),
            direct_kwant_id: Some(env.k1.id.clone()),
            ..Default::default()
        })
        .await
        .unwrap();
    upload(&env, "quote-draft-by-k1.csv", "agent", Some(env.k1.id.as_str())).await;
    let tok = bot_token(&env, &env.k1).await;

    for q in ["quote%20draft", "price%20list%20draft"] {
        let (s, v) = get(&env, &format!("/api/search/extra?q={q}"), Some(&tok)).await;
        assert_eq!(s, StatusCode::OK, "{q}: {v}");
        assert_eq!(v["files"], serde_json::json!([]), "{q}: no message, so never listed: {v}");
        let (_, v) = get(&env, &format!("/api/search/extra?q={q}"), None).await;
        assert_eq!(v["files"], serde_json::json!([]), "{q}: not for the person either: {v}");
    }
}

#[tokio::test]
async fn a_non_ascii_name_is_found_in_any_case() {
    let env = setup().await;
    let oil = attach(&env, "Ölpreise.csv", Some(&env.general), None).await;
    attach(&env, "Brotpreise.csv", Some(&env.general), None).await;
    let docs = env.tmp.path().join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::write(docs.join("Öl-Liste.md"), "# Öl").unwrap();

    // "öl", "ÖL" and "Öl": SQL can't fold Ö, so these are matched after the read
    for q in ["%C3%B6l", "%C3%96L", "%C3%96l"] {
        let (s, v) = get(&env, &format!("/api/search/extra?q={q}"), None).await;
        assert_eq!(s, StatusCode::OK, "{q}: {v}");
        let mut got = names(&v, "files");
        got.sort();
        assert_eq!(got, ["Öl-Liste.md", "Ölpreise.csv"], "{q}: never Brotpreise.csv: {v}");
        assert!(file_ids(&v).contains(&oil), "{q}: {v}");
    }
    // A non-ASCII word with an ASCII one: both must be in the name
    let (_, v) = get(&env, "/api/search/extra?q=%C3%96L%20csv", None).await;
    assert_eq!(names(&v, "files"), ["Ölpreise.csv"], "{v}");
    let (_, v) = get(&env, "/api/search/extra?q=%C3%B6l%20pdf", None).await;
    assert_eq!(v["files"], serde_json::json!([]), "{v}");

    // A bot that may search #general finds it the same way
    let tok = bot_token(&env, &env.k1).await;
    let (_, v) = get(&env, "/api/search/extra?q=%C3%B6l%20csv", Some(&tok)).await;
    assert_eq!(file_ids(&v), [oil], "{v}");
}

#[tokio::test]
async fn a_query_of_more_than_16_words_answers_and_matches_on_the_first_16() {
    let env = setup().await;
    const FIRST_16: [&str; 16] = [
        "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliett", "kilo", "lima",
        "mike", "november", "oscar", "papa",
    ];
    let all_16 = attach(&env, &format!("{}.csv", FIRST_16.join("-")), Some(&env.general), None).await;
    // Missing the 16th word: must not match
    attach(&env, &format!("{}.csv", FIRST_16[..15].join("-")), Some(&env.general), None).await;
    env.state.db.add_memory(&env.k1.id, &FIRST_16.join(" "), "user").await.unwrap();

    // Words 17 and on ("quebec" … "zulu") are in neither name nor note, so they must be ignored
    let tail = ["quebec", "romeo", "sierra", "tango", "uniform", "victor", "whiskey", "xray", "yankee", "zulu"];
    let q = FIRST_16.iter().chain(tail.iter()).copied().collect::<Vec<_>>().join("%20");
    let (s, v) = get(&env, &format!("/api/search/extra?q={q}"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(file_ids(&v), [all_16], "the first 16 words decide: {v}");
    assert_eq!(names(&v, "notes"), [FIRST_16.join(" ")], "notes also read the first 16 words: {v}");

    // One word in front pushes "papa" past the cut, and "quebec" is in no name: nothing matches
    let reordered = tail.iter().take(1).chain(FIRST_16.iter()).copied().collect::<Vec<_>>().join("%20");
    let (s, v) = get(&env, &format!("/api/search/extra?q={reordered}"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["files"].as_array().unwrap().is_empty(), "{v}");
    assert!(v["notes"].as_array().unwrap().is_empty(), "{v}");
}
