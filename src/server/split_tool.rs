//! trip-split-kit (autonomy/trip-split-kit/design.md §3): the bot's Split costs tool,
//! `split_create`, offered beside `gather_create` and behind the same switch (`pocket_apps`, on or
//! naming `split`). Before it, "split costs for our Lisbon trip" ended with a bot hand-making an
//! HTML page and saying pocket apps were quiz-only.
//!
//! - With no trip in the arguments (no `title`) it answers with the fields and rules ([`RULES`]).
//! - With one it passes the five fields it knows to the kit ([`build_spec`]) and makes the pocket
//!   with `pocket::create`, the same call `POST /api/pockets` uses: kit `split`, owned by the calling
//!   bot, with the turn's own chat as its origin (never one named in the arguments). The kit's own
//!   `validate_spec` has the last word and its refusals are the design's sentences
//!   ("people: 2 to 30 different first names").
//! - Its answer starts with [`CARD_TEXT_HEAD`] and the pocket's code, the way `queue_create`'s
//!   does, so the chat card can find it.
//!
//! Each bot reaches only the trips it made. kwant never moves money: the rules tell the bot to say so.

use super::continuity::SelfScope;
use super::quizmaster_tools::PocketOrigin;
use super::AppState;
use crate::pocket::schedule;
use crate::pocket::{split, CreateRequest};
use serde_json::{json, Map, Value};

type ToolResult = (String, bool);

pub const TOOL: &str = "split_create";
/// What a made trip's answer starts with, then its code and `]`.
pub const CARD_TEXT_HEAD: &str = "Pocket app · Split costs [";
/// The largest set of arguments a bot may hand in (up to 30 names).
const MAX_ARGS_BYTES: usize = 32 * 1024;
/// The fields `split_create` passes on to the kit; anything else in the arguments is dropped.
const FIELDS: [&str; 5] = ["title", "people", "host_name", "currency", "open_list"];

pub fn handles(name: &str) -> bool {
    name == TOOL
}

/// Whether Split costs is on: the switch is `on` or names `split`.
pub async fn enabled(state: &AppState) -> bool {
    crate::pocket::enabled_for(&state.db, split::ID).await
}

pub fn tool() -> Value {
    let codes: Vec<&str> = split::CURRENCIES.iter().map(|c| c.0).collect();
    json!({
        "name": TOOL,
        "description": "Pocket app: Split costs. Share the costs of a trip, a holiday house, a flat or a group dinner: everyone on \
            the list opens one link on their phone, picks their name and adds what they paid; kwant splits each cost equally and \
            keeps a short settle-up list of who pays whom. kwant only does the maths: nobody pays through kwant, and it stores no \
            bank details. Use it instead of writing your own page or spreadsheet. Call it first with no arguments to get the fields \
            and rules, then with the whole trip. Ask the person at most one question.",
        "inputSchema": {"type": "object", "properties": {
            "title": {"type": "string", "description": "What everyone sees, like \"Lisbon trip\" (up to 80 characters)"},
            "people": {"type": "array", "items": {"type": "string"},
                "description": "2 to 30 different first names (up to 20 characters each), in the order the person gave them; include the person themselves"},
            "host_name": {"type": "string", "description": "The person's own first name, exactly as in people. Leave it out if the person isn't on the trip"},
            "currency": {"type": "string", "enum": codes, "description": "One currency for the whole trip (default EUR)"},
            "open_list": {"type": "boolean", "description": "Whether people not on the list may join by typing their own name (default false)"}
        }},
    })
}

/// What a call with no trip answers: the fields and rules, and a sample.
pub const RULES: &str = "Split costs: the fields and rules.

kwant runs the trip's costs: everyone on the list opens its link on their phone, picks their name, chooses a creature and a \
4-digit PIN, and adds what they paid and who it was for. kwant splits each cost equally (to the cent) and keeps a short \
settle-up list of who pays whom. kwant only does the maths: nobody pays through kwant, and it never asks for bank details or \
payment links. People pay each other their usual way, then tap Mark as paid. The person locks the trip when it's over; once \
every payment is marked paid, it ends by itself and the summary is posted in this chat. The trip's names and costs are kept \
while it is on and for 30 days after it ends. The summary card posted in this chat also shows them, and it stays as long as the \
chat does.

Fields (all at the top level of the call):
- title (required, up to 80 characters): what everyone sees, like \"Lisbon trip\".
- people (required, 2 to 30 different first names, up to 20 characters each): everyone sharing the costs, in the order the \
person gave them. Include the person themselves when they're on the trip (\"me\" means them: use their name).
- host_name (optional): the person's own first name, exactly as in people. It's their own place on the trip: they open it from \
this chat, not with the link. Leave it out if the person isn't sharing the costs.
- currency (optional, default EUR): one of EUR, USD, GBP, CHF, PLN, UAH, CZK, SEK, NOK, DKK, HUF, JPY, CAD, AUD. One currency \
for the whole trip.
- open_list (optional, true or false, default false): whether people not on the list may join by typing their own name. \
Leave it false unless the person asks.

Rules:
- Ask the person at most one question. If they named no currency and gave no hint (€, \"euros\", \"pounds\", \"$\"), ask once, \
like \"Which currency: euros, pounds, dollars…?\" Never guess one from a city or a country.
- If the person gave no names, ask for them once. Never invent people.
- Never say \"host_name\" or \"open_list\" to the person. Pick a short title from their words.
- Never say kwant sends, holds or requests money, and never promise a payment link, a bank transfer or a reminder. Say it \
plainly, like \"kwant only does the maths; nobody pays through it.\"
- Never say the settle-up list is \"the fewest possible\" payments; say how many there are.
- Never write your own page, spreadsheet or table for this: this tool is the ready-made version.

Sample (its facts are samples; use the person's own):
{\"title\": \"Lisbon trip\", \"people\": [\"Oleks\", \"Ana\", \"Ben\", \"Kai\", \"Zoe\"], \"host_name\": \"Oleks\", \"currency\": \"EUR\"}

Call split_create again with the whole trip.";

fn fail(msg: impl Into<String>) -> ToolResult {
    (msg.into(), true)
}

/// The trip the arguments hold: the arguments themselves, or a `spec` object (or a string holding
/// one) when the bot wrapped them. `None` when it holds no trip yet (no `title`): then the call
/// asks for the rules.
pub(crate) fn split_arg(args: &Value) -> Result<Option<Value>, String> {
    let v = match args.get("spec") {
        None | Some(Value::Null) => args.clone(),
        Some(Value::String(s)) => serde_json::from_str::<Value>(s).map_err(|e| format!("`spec` isn't valid JSON ({e})."))?,
        Some(v) => v.clone(),
    };
    if !v.is_object() {
        return Err("The trip must be a JSON object.".into());
    }
    if v.to_string().len() > MAX_ARGS_BYTES {
        return Err(format!("The trip is bigger than {} KB.", MAX_ARGS_BYTES / 1024));
    }
    let has_title = v.get("title").and_then(Value::as_str).is_some_and(|t| !t.trim().is_empty());
    Ok(has_title.then_some(v))
}

/// Whether a call's arguments hold a trip (what a made-this-turn card looks for).
pub(crate) fn holds_split(args: Option<&Value>) -> bool {
    args.is_some_and(|a| matches!(split_arg(a), Ok(Some(_))))
}

/// The spec `split_create` hands the kit: the known fields only. `Err` is the bot's answer, in the
/// kit's own words.
pub(crate) fn build_spec(t: &Value) -> Result<Value, String> {
    let mut spec = Map::new();
    for f in FIELDS {
        if let Some(v) = t.get(f).filter(|v| !v.is_null()) {
            spec.insert(f.into(), v.clone());
        }
    }
    let spec = Value::Object(spec);
    split::clean_spec(&spec)?;
    Ok(spec)
}

pub async fn call(state: &AppState, scope: &SelfScope, args: &Value) -> ToolResult {
    if !enabled(state).await {
        return fail(format!("Pocket apps are off on this kwant. The person can turn them on in {}.", crate::pocket::SWITCH_PAGE));
    }
    let t = match split_arg(args) {
        Ok(Some(t)) => t,
        Ok(None) => return (RULES.to_string(), false),
        Err(e) => return fail(format!("Nothing was made: {e} Call split_create again with the trip.")),
    };
    if state.db.get_kwant(&scope.kwant_id).await.ok().flatten().is_none() {
        return fail("Could not find your space.");
    }
    let spec = match build_spec(&t) {
        Ok(s) => s,
        Err(e) => return fail(format!("Nothing was made: {e}. Fix it from what the person said and call split_create again. If something is missing, ask the person; never fill it in yourself.")),
    };
    let o = PocketOrigin::of(scope);
    let req = CreateRequest {
        kit: split::ID.into(),
        spec,
        owner_kwant_id: Some(o.kwant_id.clone()),
        opens_at: None,
        closes_at: None,
        origin: Some(schedule::Origin { kwant_id: o.kwant_id, channel_id: o.channel_id, thread_id: o.thread_id }),
    };
    let (snap, _host_key) = match crate::pocket::create(state, req).await {
        Ok(s) => s,
        Err(e) => return fail(format!(
            "Nothing was made: {} Fix it from what the person said and call split_create again. If something is missing, ask the \
             person; never fill it in yourself.",
            e.message
        )),
    };
    let join = super::santa_tool::santa_join(&crate::pocket::address::join(state, &snap).await);
    super::santa_tool::remember_join(&snap.row.code, join.clone());
    let people = snap.kit_state["members"].as_array().map_or(0, Vec::len);
    (made_text(&snap.row.code, &snap.row.title, people, join.as_ref()), false)
}

/// The answer to a call that made one: the head the chat card is found by, then what the bot
/// tells the person.
fn made_text(code: &str, title: &str, people: usize, join: Option<&Value>) -> String {
    let link = join.and_then(|j| j["anywhere_url"].as_str().or(j["wifi_url"].as_str()));
    let link_line = match (link, join.map(|j| j["mode"].as_str() == Some("wifi"))) {
        (Some(u), Some(true)) => format!("Trip link: {u}\nIt works only on the same Wi-Fi as this computer."),
        (Some(u), _) => format!("Trip link: {u}"),
        (None, _) => "No trip link works yet: this kwant answers only this computer, so phones can't reach the trip. Tell the person that plainly, and don't write a link yourself.".into(),
    };
    format!(
        "{CARD_TEXT_HEAD}{code}] \"{title}\" is made for {people} people. It's open now: anyone on the list can add a cost, even \
         before everyone has joined.\n\
         The person's chat already shows its card (who has joined, the costs, Copy invite, Lock trip), so don't repeat what's on it.\n\
         {link_line}\n\
         Keep your reply to two or three lines, like \"Your trip is open. Send the link to the group chat: everyone picks their name \
         and adds what they paid, and I work out who pays whom. kwant only does the maths; nobody pays through it.\"\n\
         Never say kwant sends or holds money, and never promise a payment link or a reminder."
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pocket::kits::Kit;

    fn lisbon() -> Value {
        json!({"title": "Lisbon trip", "people": ["Oleks", "Ana", "Ben", "Kai", "Zoe"], "host_name": "Oleks", "currency": "EUR"})
    }

    #[test]
    fn the_description_starts_pocket_app() {
        let d = tool()["description"].as_str().unwrap().to_string();
        assert!(d.starts_with("Pocket app:"), "{d}");
        for w in ["trip", "settle-up", "nobody pays through kwant", "instead of writing your own page", "at most one question"] {
            assert!(d.contains(w), "{w} in {d}");
        }
        let props = tool()["inputSchema"]["properties"].as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(props.len(), 5, "{props:?}");
        assert_eq!(tool()["inputSchema"]["properties"]["currency"]["enum"].as_array().unwrap().len(), 14);
    }

    #[test]
    fn the_spec_takes_only_the_known_fields() {
        let mut args = lisbon();
        args["open_list"] = json!(true);
        args["owner_kwant_id"] = json!("k_other");
        args["members"] = json!([{"id": "m1"}]);
        let spec = build_spec(&args).unwrap();
        let mut want = lisbon();
        want["open_list"] = json!(true);
        assert_eq!(spec, want);
        assert_eq!(split::Split.validate_spec(&spec), Ok(()));
        assert_eq!(build_spec(&json!({"title": "T", "people": ["A", "B"], "currency": null})).unwrap(), json!({"title": "T", "people": ["A", "B"]}));
    }

    #[test]
    fn a_bad_trip_is_refused_in_the_design_words() {
        let with = |f: &str, v: Value| {
            let mut a = lisbon();
            a[f] = v;
            build_spec(&a)
        };
        assert_eq!(with("people", json!(["Oleks"])), Err("people: 2 to 30 different first names".into()));
        assert_eq!(with("people", json!(["Ana", "ANA"])), Err("people: 2 to 30 different first names".into()));
        assert_eq!(with("host_name", json!("Mia")), Err("host_name must be one of people".into()));
        assert_eq!(with("title", json!("x".repeat(81))), Err("title: 1 to 80 characters".into()));
        let e = with("currency", json!("BTC")).unwrap_err();
        assert_eq!(e, "currency: one of EUR, USD, GBP, CHF, PLN, UAH, CZK, SEK, NOK, DKK, HUF, JPY, CAD, AUD");
    }

    #[test]
    fn no_title_asks_for_the_rules_and_a_wrapped_spec_is_read() {
        assert_eq!(split_arg(&json!({})), Ok(None));
        assert_eq!(split_arg(&json!({"people": ["A", "B"]})), Ok(None));
        assert_eq!(split_arg(&json!({"title": "  "})), Ok(None));
        assert_eq!(split_arg(&json!({"spec": {"title": "T"}})), Ok(Some(json!({"title": "T"}))));
        assert_eq!(split_arg(&json!({"spec": "{\"title\": \"T\"}"})), Ok(Some(json!({"title": "T"}))));
        assert!(split_arg(&json!({"spec": "not json"})).is_err());
        assert!(split_arg(&json!({"spec": [1]})).is_err());
        assert!(split_arg(&json!({"title": "T", "people": ["x".repeat(33 * 1024)]})).is_err(), "32 KB cap");
        assert!(holds_split(Some(&lisbon())));
        assert!(!holds_split(Some(&json!({}))));
        assert!(!holds_split(None));
    }

    #[test]
    fn the_made_answer_starts_with_the_head_and_never_promises_money_moves() {
        let t = made_text("PS7XK2", "Lisbon trip", 5, None);
        assert!(t.starts_with("Pocket app · Split costs [PS7XK2] \"Lisbon trip\" is made for 5 people."), "{t}");
        assert!(t.contains("No trip link works yet") && t.contains("don't write a link yourself."), "{t}");
        assert!(t.contains("kwant only does the maths; nobody pays through it."), "{t}");
        let t = made_text("PS7XK2", "T", 2, Some(&json!({"mode": "anywhere", "anywhere_url": "https://t.example/j/PS7XK2"})));
        assert!(t.contains("Trip link: https://t.example/j/PS7XK2"), "{t}");
        let t = made_text("PS7XK2", "T", 2, Some(&json!({"mode": "wifi", "wifi_url": "http://192.168.1.5:8787/j/PS7XK2"})));
        assert!(t.contains("only on the same Wi-Fi"), "{t}");
    }

    #[test]
    fn the_rules_name_every_field_and_the_sample_is_a_spec_the_kit_takes() {
        for f in FIELDS {
            assert!(RULES.contains(&format!("- {f} (")), "{f}");
        }
        for w in ["at most one question", "Never guess one from a city", "Never invent people", "nobody pays through kwant", "Never say the settle-up list is \"the fewest possible\"", "Never write your own page"] {
            assert!(RULES.contains(w), "{w}");
        }
        let codes: Vec<&str> = split::CURRENCIES.iter().map(|c| c.0).collect();
        assert!(RULES.contains(&codes.join(", ")), "every currency, in table order");
        let start = RULES.find("{\"title\"").unwrap();
        let end = start + RULES[start..].find('}').unwrap() + 1;
        let sample: Value = serde_json::from_str(&RULES[start..end]).unwrap();
        assert_eq!(sample, lisbon());
        assert_eq!(split::Split.validate_spec(&build_spec(&sample).unwrap()), Ok(()));
    }
}
