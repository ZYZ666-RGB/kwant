//! pa12-V2 (autonomy/pocket-apps/pa12/V2/brief.md): "Make your own", builder path (b). When no kit
//! fits, the bot makes a custom app from kwant's ready-made blocks with `pocket_make`:
//! `draft {spec}` (the made/1 validator, then a draft version; a mistake is one plain sentence and
//! makes nothing), `check {code, version}` (the validator again, then the server's dry run with
//! pretend guests through `act`) and `publish {code, version}` (go live, only after a passed check,
//! with the guest link). The fake model here is the test calling the bot's own tools endpoint.

mod quizmaster_support;

use chrono::Utc;
use kwnt::pocket::kits::{Viewer, MADE_ID};
use kwnt::pocket::made::{spec as made_spec, versions};
use kwnt::pocket::{JoinRequest, MAKE_SETTING};
use kwnt::server::{pocket_make_tool, quizmaster_tools};
use quizmaster_support::{setup, tool, tool_names, turn, Env};
use serde_json::{json, Value};

const MAKE: &str = pocket_make_tool::TOOL;

async fn switches(e: &Env, apps: &str, make: &str) {
    e.state.db.set_setting(quizmaster_tools::SETTING, apps).await.unwrap();
    e.state.db.set_setting(MAKE_SETTING, make).await.unwrap();
}

/// "A shelf where everyone adds a book and votes for the next read", as a made/1 spec.
fn shelf() -> Value {
    json!({
        "format": "made/1",
        "title": "Book swap shelf",
        "collections": {"shelf": {"read": "everyone", "write": "guest_many", "max_per_guest": 3,
            "fields": {"title": {"type": "text", "max": 80}}}},
        "actions": {"vote": {"collection": "shelf"}},
        "screens": {
            "phone": {"blocks": [
                {"type": "say", "text": "Add a book you'd swap, then vote for the next read."},
                {"type": "form", "into": "shelf", "fields": [{"name": "title", "type": "text", "label": "Book title"}],
                 "submit": "Add to the shelf", "noun": ["book", "books"]},
                {"type": "board", "from": "shelf", "show": "title", "vote": "shelf", "label": "Vote for the next read"},
                {"type": "list", "from": "shelf", "show": ["title"], "label": "On the shelf", "take_back": true}
            ]},
            "screen": {"blocks": [{"type": "board", "from": "shelf", "show": "title", "vote": "shelf", "label": "Next read"}]}
        }
    })
}

/// (code, version) from draft's answer: "Draft saved: version N of the custom app CODE. ..."
fn drafted(text: &str) -> (String, i64) {
    let rest = text.strip_prefix("Draft saved: version ").unwrap_or_else(|| panic!("a draft: {text}"));
    let (v, rest) = rest.split_once(" of the custom app ").unwrap();
    let code = rest.split('.').next().unwrap().to_string();
    (code, v.parse().unwrap())
}

async fn draft(e: &Env, token: &str, spec: Value) -> (String, i64) {
    let (text, err) = tool(e, token, MAKE, json!({"action": "draft", "spec": spec})).await;
    assert!(!err, "{text}");
    drafted(&text)
}

async fn made_pockets(e: &Env) -> Vec<String> {
    e.state.db.pocket_list().await.unwrap().into_iter().filter(|p| p.kit == MADE_ID).map(|p| p.code).collect()
}

/// Each version's state, and the live one.
async fn states(e: &Env, code: &str) -> (Vec<String>, Option<i64>) {
    let (list, live) = versions::list(&e.state, code).await.unwrap();
    (list.into_iter().map(|v| v.state).collect(), live)
}

fn args(action: &str, code: &str, version: i64) -> Value {
    json!({"action": action, "code": code, "version": version})
}

#[tokio::test]
async fn shelf_draft_check_publish_then_a_guest_puts_and_votes() {
    let e = setup(false).await;
    switches(&e, "on", "on").await;
    let token = turn(&e, &e.bot, "t-shelf").await;

    // Draft: the spec as an object, or as JSON text (some models send that)
    let (code, v) = draft(&e, &token, shelf()).await;
    assert_eq!(v, 1);
    assert_eq!(made_pockets(&e).await, std::slice::from_ref(&code), "one pocket, owned by the bot");
    assert_eq!(states(&e, &code).await, (vec![versions::DRAFT.to_string()], None));
    let snap = kwnt::pocket::snapshot(&e.state, &code).await.unwrap().unwrap();
    assert_eq!(snap.row.owner_kwant_id.as_deref(), Some(e.bot.id.as_str()));
    let (text, err) = tool(&e, &token, MAKE, json!({"action": "draft", "code": code, "spec": shelf().to_string()})).await;
    assert!(!err, "{text}");
    assert_eq!(drafted(&text), (code.clone(), 2), "a later draft is the next version of the same app");
    assert_eq!(made_pockets(&e).await, std::slice::from_ref(&code), "still one pocket");

    // Check: the dry run passes, and its throwaway pocket is gone
    let (text, err) = tool(&e, &token, MAKE, args("check", &code, 2)).await;
    assert!(!err, "{text}");
    assert!(text.starts_with("Check passed for version 2:") && text.contains("put") && text.contains("vote"), "{text}");
    assert!(text.contains(&format!("{{\"action\": \"publish\", \"code\": \"{code}\", \"version\": 2}}")), "{text}");
    assert_eq!(made_pockets(&e).await, std::slice::from_ref(&code), "the dry run's pocket was deleted");
    let row = e.state.db.pocket_app_version(&code, 2).await.unwrap().unwrap();
    assert_eq!(row.state, versions::PASSED);
    assert!(row.report.as_deref().is_some_and(|r| r.starts_with("Dry run passed:")), "{:?}", row.report);
    // Checking it again changes nothing
    let (text, err) = tool(&e, &token, MAKE, args("check", &code, 2)).await;
    assert!(!err && text.starts_with("Version 2 passed its check already."), "{text}");

    // Publish: live, with the guest link line
    let (text, err) = tool(&e, &token, MAKE, args("publish", &code, 2)).await;
    assert!(!err, "{text}");
    assert!(text.starts_with(&format!("Published: \"Book swap shelf\" (custom app {code}, version 2) is live.")), "{text}");
    // The test kwant has no guest address, so this is the no-link answer (Mira F3); guests join below through the normal path
    assert!(text.contains("Guest link: ") || text.contains("No guest link works on this kwant yet"), "{text}");
    assert_eq!(states(&e, &code).await.1, Some(2));

    // A guest puts a book and votes, through the normal path
    let mut guests = Vec::new();
    for name in ["Ann", "Ben"] {
        let req = JoinRequest { name: name.into(), avatar: None, team: None, pin: None };
        let (p, _key) = kwnt::pocket::join(&e.state, &code, req).await.unwrap();
        guests.push(Viewer::Guest(p.id));
    }
    for (g, title) in [(0, "Middlemarch"), (1, "Piranesi")] {
        kwnt::pocket::act(&e.state, &code, &guests[g], "put", &json!({"collection": "shelf", "values": {"title": title}})).await.unwrap();
    }
    let s = kwnt::pocket::snapshot(&e.state, &code).await.unwrap().unwrap();
    let rows = kwnt::pocket::view_json(&s, &guests[0], Utc::now())["view"]["collections"]["shelf"]["rows"].clone();
    let ids: Vec<String> = rows.as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(ids.len(), 2, "{rows}");
    kwnt::pocket::act(&e.state, &code, &guests[0], "vote", &json!({"pick": ids[1]})).await.unwrap();
    let s = kwnt::pocket::snapshot(&e.state, &code).await.unwrap().unwrap();
    let vote = kwnt::pocket::view_json(&s, &guests[0], Utc::now())["view"]["vote"].clone();
    assert_eq!(vote["mine"], json!([ids[1]]), "{vote}");
}

#[tokio::test]
async fn one_mistake_is_one_sentence_and_nothing_goes_live() {
    let e = setup(false).await;
    switches(&e, "on", "on").await;
    let token = turn(&e, &e.bot, "t-mistake").await;
    let mut bad = shelf();
    bad["screens"]["phone"]["blocks"][2]["from"] = json!("shelves");
    let sentence = made_spec::validate(&bad).unwrap_err();
    assert!(sentence.ends_with('.') && !sentence.trim_end_matches('.').contains(". "), "one sentence: {sentence}");
    let (text, err) = tool(&e, &token, MAKE, json!({"action": "draft", "spec": bad})).await;
    assert!(err, "{text}");
    assert_eq!(text, format!("Nothing was made: {sentence} Fix that one thing and call pocket_make draft again."));
    assert!(made_pockets(&e).await.is_empty(), "a refused first draft makes no pocket");

    // On an app that exists: the same one sentence, no new version, nothing live
    let (code, _) = draft(&e, &token, shelf()).await;
    let (text, err) = tool(&e, &token, MAKE, json!({"action": "draft", "code": code, "spec": bad})).await;
    assert!(err, "{text}");
    // The code isn't echoed before it's proven the bot's own (Mira F6)
    assert_eq!(text, format!("Nothing was made: {sentence} Fix that one thing and call pocket_make draft again with the same code."));
    assert_eq!(states(&e, &code).await, (vec![versions::DRAFT.to_string()], None));

    // A block that carries a link is refused, not cleaned
    let mut link = shelf();
    link["screens"]["phone"]["blocks"][0]["text"] = json!("Vote at https://evil.example/now");
    let (text, err) = tool(&e, &token, MAKE, json!({"action": "draft", "spec": link})).await;
    assert!(err && text.contains("a block can't carry links"), "{text}");
    assert_eq!(made_pockets(&e).await, [code]);
}

#[tokio::test]
async fn publish_before_a_passed_check_is_refused() {
    let e = setup(false).await;
    switches(&e, "on", "on").await;
    let token = turn(&e, &e.bot, "t-early").await;
    let (code, v) = draft(&e, &token, shelf()).await;
    let (text, err) = tool(&e, &token, MAKE, args("publish", &code, v)).await;
    assert!(err, "{text}");
    assert!(text.starts_with("Nothing was published: version 1 hasn't passed its check."), "{text}");
    assert_eq!(states(&e, &code).await, (vec![versions::DRAFT.to_string()], None), "nothing live");
    let (text, err) = tool(&e, &token, MAKE, args("publish", &code, 7)).await;
    assert!(err && text.contains("has no version 7"), "{text}");

    // A secret written in the words is refused at draft time now (pa12 L7), so no version is made
    let mut leaky = shelf();
    // (Not "Moby Dick": the word filter refuses one of its words, which is right for guest-facing words)
    leaky["secrets"] = json!({"pick": ["Jane Eyre"]});
    leaky["words"] = json!({"hint": "The host's pick is Jane Eyre"});
    let (text, err) = tool(&e, &token, MAKE, json!({"action": "draft", "code": code, "spec": leaky})).await;
    assert!(err && text.starts_with("Nothing was made: words.hint gives away secrets.pick[0]"), "{text}");
    assert_eq!(states(&e, &code).await, (vec![versions::DRAFT.to_string()], None), "no new version");

    // A failed check can't be published either: guests pick a row of "pool", but only the host
    // puts into it and each guest sees only their own rows, so the dry run's guest finds none.
    // The draft-time checks pass it; only the dry run finds it.
    let mut blind = shelf();
    blind["collections"]["pool"] = json!({"read": "mine", "write": "host", "fields": {"name": {"type": "text", "max": 40}}});
    blind["collections"]["picks"] = json!({"read": "mine", "write": "guest_one", "fields": {"pick": {"type": "row", "of": "pool"}}});
    let (text, err) = tool(&e, &token, MAKE, json!({"action": "draft", "code": code, "spec": blind})).await;
    assert!(!err, "{text}");
    let (_, v2) = drafted(&text);
    let (text, err) = tool(&e, &token, MAKE, args("check", &code, v2)).await;
    assert!(err, "{text}");
    assert!(
        text.starts_with(&format!("Check failed for version {v2}: Dry run: field \"pick\" of \"picks\" points at \"pool\""))
            && text.contains("Nothing is live."),
        "{text}"
    );
    assert_eq!(e.state.db.pocket_app_version(&code, v2).await.unwrap().unwrap().state, versions::FAILED);
    let (text, err) = tool(&e, &token, MAKE, args("publish", &code, v2)).await;
    assert!(err && text.contains("hasn't passed its check"), "{text}");
    let (text, err) = tool(&e, &token, MAKE, args("check", &code, v2)).await;
    assert!(err && text.starts_with(&format!("Version {v2} can't be checked again:")), "{text}");
    assert_eq!(states(&e, &code).await.1, None, "nothing live");
    assert_eq!(made_pockets(&e).await, [code], "the dry runs left nothing behind");
}

#[tokio::test]
async fn with_the_switch_off_no_new_actions_are_offered() {
    let e = setup(false).await;
    for (apps, make) in [("on", "off"), ("santa", "on")] {
        switches(&e, apps, make).await;
        let token = turn(&e, &e.bot, &format!("t-off-{apps}-{make}")).await;
        assert!(!tool_names(&e, &token).await.iter().any(|n| n == MAKE), "{apps}/{make}");
        for a in [json!({"action": "draft", "spec": shelf()}), args("check", "ABCDEF", 1), args("publish", "ABCDEF", 1)] {
            let (text, err) = tool(&e, &token, MAKE, a.clone()).await;
            assert!(err && text.contains("is off on this kwant"), "{a}: {text}");
        }
    }
    assert!(made_pockets(&e).await.is_empty());
    // On: offered, with the three actions in its schema
    switches(&e, "on", "on").await;
    let token = turn(&e, &e.bot, "t-on").await;
    let v = quizmaster_support::rpc(&e, &token, "tools/list", json!({})).await;
    let t = v["result"]["tools"].as_array().unwrap().iter().find(|t| t["name"] == MAKE).unwrap().clone();
    assert_eq!(t["inputSchema"]["properties"]["action"]["enum"], json!(["remix", "draft", "check", "publish"]));
}

#[tokio::test]
async fn another_bots_app_is_not_yours() {
    let e = setup(false).await;
    switches(&e, "on", "on").await;
    let token = turn(&e, &e.bot, "t-mine").await;
    let (code, v) = draft(&e, &token, shelf()).await;
    let other = turn(&e, &e.other, "t-other").await;
    for a in [args("check", &code, v), args("publish", &code, v), json!({"action": "draft", "code": code, "spec": shelf()})] {
        let (text, err) = tool(&e, &other, MAKE, a.clone()).await;
        assert!(err, "{a}: {text}");
        assert_eq!(text, "There's no custom app of yours with that code. Nothing was changed.", "{a}");
    }
    assert_eq!(states(&e, &code).await, (vec![versions::DRAFT.to_string()], None));
}

#[tokio::test]
async fn a_link_hidden_by_invisible_characters_is_refused_and_makes_nothing() {
    // QA F1: the page shows block text as written, so these read as links to a guest
    let e = setup(false).await;
    switches(&e, "on", "on").await;
    let token = turn(&e, &e.bot, "t-hidden").await;
    for t in ["see evil\u{200b}.com now", "ev\u{00ad}il.com", "see\u{0001}evil.com", "evil.\u{2060}com/login", "ev\u{202e}il.com"] {
        let mut spec = shelf();
        spec["screens"]["phone"]["blocks"][0]["text"] = json!(t);
        let (text, err) = tool(&e, &token, MAKE, json!({"action": "draft", "spec": spec})).await;
        assert!(err && text.contains("block 1 (say): text has a link; a block can't carry links."), "{t:?}: {text}");
    }
    assert!(made_pockets(&e).await.is_empty(), "nothing was made");
}

#[tokio::test]
async fn a_bot_keeps_at_most_five_apps_it_never_published() {
    // QA F4: every first draft is a real pocket
    let e = setup(false).await;
    switches(&e, "on", "on").await;
    let token = turn(&e, &e.bot, "t-cap").await;
    let mut codes = Vec::new();
    for _ in 0..pocket_make_tool::MAX_UNPUBLISHED {
        codes.push(draft(&e, &token, shelf()).await.0);
    }
    let (text, err) = tool(&e, &token, MAKE, json!({"action": "draft", "spec": shelf()})).await;
    assert!(err && text.starts_with("Nothing was made: you have 5 custom apps that were never published ("), "{text}");
    assert!(codes.iter().all(|c| text.contains(c.as_str())), "names every code: {text}");
    assert_eq!(made_pockets(&e).await.len(), 5);
    // A later draft of one of them still works
    let (text, err) = tool(&e, &token, MAKE, json!({"action": "draft", "code": codes[0], "spec": shelf()})).await;
    assert!(!err, "{text}");
    // Publishing one frees a place
    let (text, err) = tool(&e, &token, MAKE, args("check", &codes[0], 2)).await;
    assert!(!err, "{text}");
    let (text, err) = tool(&e, &token, MAKE, args("publish", &codes[0], 2)).await;
    assert!(!err, "{text}");
    let (_, v) = draft(&e, &token, shelf()).await;
    assert_eq!(v, 1);
}
