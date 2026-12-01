//! pa12-V2 (autonomy/pocket-apps/pa12/V2/brief.md): the `screens` part of a `made/1` spec, built
//! only from kwant's ready-made blocks (the contract is pa12/P2/blocks.md, drawn by
//! `frontend/guest/src/made/view.ts`). [`check`] runs from [`super::spec::validate`], so a spec
//! with a broken block is refused wherever a spec comes in, with one plain sentence.
//!
//! The page drops any block it can't read, so this is stricter than the page: an unknown block,
//! an unknown key, a name that isn't in the spec, or a form the server would refuse is an error
//! here, not a block that silently goes missing.
//!
//! `screens` is `{ "phone": {"blocks": [..]}, "screen": {..}, "remote": {..} }`, each surface
//! optional, at most [`MAX_BLOCKS`] blocks. Every text a guest reads is cleaned like the title
//! (no links, no invisible characters, the word filter).

use super::super::words;
use super::spec::valid_name;
use serde_json::{Map, Value};
use unicode_normalization::UnicodeNormalization;

pub const SURFACES: &[&str] = &["phone", "screen", "remote"];
pub const BLOCK_TYPES: &[&str] = &["form", "list", "board", "timer", "scores", "turn", "reveal", "say"];
/// The page's own cap (`MAX_BLOCKS` in view.ts).
pub const MAX_BLOCKS: usize = 12;
/// The page draws at most 6 fields in a form and 3 in a list.
pub const MAX_FORM_FIELDS: usize = 6;
pub const MAX_LIST_SHOW: usize = 3;
pub const SAY_MAX: usize = 280;
pub const LABEL_MAX: usize = 60;
pub const NOUN_MAX: usize = 30;
pub const SUBMIT_MAX: usize = 30;
pub const LINE_MAX: usize = 120;
pub const SCORES_TOP_MAX: u64 = 60;
/// The field types a form can fill (a time or a row has no form input).
pub const FORM_TYPES: &[&str] = &["text", "int", "choice", "bool"];

fn keys_of(ty: &str) -> &'static [&'static str] {
    match ty {
        "say" => &["type", "text", "from", "size"],
        "form" => &["type", "into", "label", "noun", "action", "fields", "submit", "done"],
        "list" => &["type", "from", "label", "show", "empty", "noun", "take_back"],
        "board" => &["type", "from", "label", "noun", "show", "vote", "empty"],
        "timer" => &["type", "label"],
        "scores" => &["type", "top"],
        "turn" => &["type"],
        "reveal" => &["type", "secret", "show", "label", "hidden"],
        _ => &[],
    }
}

fn short(s: &str) -> String {
    s.chars().take(40).collect()
}

/// Checks `spec.screens`. `Err` is one plain sentence naming the surface and the block.
pub fn check(spec: &Value) -> Result<(), String> {
    let Some(screens) = spec.get("screens").filter(|v| !v.is_null()) else { return Ok(()) };
    let screens = screens.as_object().ok_or("screens must be an object.")?;
    if let Some(k) = screens.keys().find(|k| !SURFACES.contains(&k.as_str())) {
        return Err(format!("screens has {:?}, which isn't a surface. Surfaces: {}.", short(k), SURFACES.join(", ")));
    }
    for (surface, s) in screens {
        let what = format!("screens.{surface}");
        let o = s.as_object().ok_or_else(|| format!("{what} must be an object with blocks."))?;
        if let Some(k) = o.keys().find(|k| k.as_str() != "blocks") {
            return Err(format!("{what} takes only blocks, not {:?}.", short(k)));
        }
        let blocks = o.get("blocks").and_then(Value::as_array).ok_or_else(|| format!("{what} needs blocks: a list of 1 to {MAX_BLOCKS} blocks."))?;
        if blocks.is_empty() || blocks.len() > MAX_BLOCKS {
            return Err(format!("{what} has {} blocks; it needs 1 to {MAX_BLOCKS}.", blocks.len()));
        }
        for (i, b) in blocks.iter().enumerate() {
            block(spec, surface, b).map_err(|m| format!("{what}, block {} {m}", i + 1))?;
        }
    }
    Ok(())
}

/// The end of a sentence that starts `screens.phone, block 2 `.
fn block(spec: &Value, surface: &str, b: &Value) -> Result<(), String> {
    let o = b.as_object().ok_or("must be an object with a type.")?;
    let ty = o.get("type").and_then(Value::as_str).filter(|t| BLOCK_TYPES.contains(t)).ok_or_else(|| format!("needs a type: one of {}.", BLOCK_TYPES.join(", ")))?;
    let keys = keys_of(ty);
    if let Some(k) = o.keys().find(|k| !keys.contains(&k.as_str())) {
        return Err(format!("({ty}) doesn't take {:?}. It takes {}.", short(k), keys[1..].join(", ")));
    }
    let r = match ty {
        "say" => say(o),
        "form" => form(spec, surface, o),
        "list" => list(spec, o),
        "board" => board(spec, o),
        "timer" => text(o, "label", LABEL_MAX),
        "scores" => match o.get("top") {
            None | Some(Value::Null) => Ok(()),
            Some(v) if v.as_u64().is_some_and(|n| (1..=SCORES_TOP_MAX).contains(&n)) => Ok(()),
            Some(_) => Err(format!("top must be a whole number from 1 to {SCORES_TOP_MAX}.")),
        },
        "turn" => Ok(()),
        _ => reveal(spec, o),
    };
    r.map_err(|m| format!("({ty}): {m}"))
}

/// One text a guest reads, checked like the title; a link is refused rather than cut out, so the
/// bot hears why.
/// The page shows the text as written, so the link check reads it the way a guest will (hidden
/// characters dropped), and text with hidden characters is refused: what was checked is what shows.
fn clean(s: &str, key: &str, max: usize) -> Result<(), String> {
    let flat = words::flatten(s);
    if flat.split(' ').any(words::is_link) {
        return Err(format!("{key} has a link; a block can't carry links."));
    }
    if flat != s.nfc().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ") {
        return Err(format!("{key} has hidden characters; write plain text."));
    }
    match words::clean_text(s, max) {
        Ok(_) => Ok(()),
        Err(words::TextError::Empty) => Err(format!("{key} is empty.")),
        Err(words::TextError::TooLong(_)) => Err(format!("{key} is at most {max} characters.")),
        Err(words::TextError::NotAllowed) => Err(format!("{key} needs other words.")),
    }
}

/// An optional text a guest reads.
fn text(o: &Map<String, Value>, key: &str, max: usize) -> Result<(), String> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(()),
        Some(Value::String(s)) => clean(s, key, max),
        Some(_) => Err(format!("{key} must be a text.")),
    }
}

/// `noun: ["book", "books"]`, for counts like "3 books in".
fn noun(o: &Map<String, Value>) -> Result<(), String> {
    match o.get("noun") {
        None | Some(Value::Null) => Ok(()),
        Some(Value::Array(a)) if a.len() == 2 => {
            for n in a {
                let s = n.as_str().ok_or("noun is two texts, like [\"book\", \"books\"].")?;
                clean(s, "noun", NOUN_MAX)?;
            }
            Ok(())
        }
        Some(_) => Err("noun is two texts, like [\"book\", \"books\"].".into()),
    }
}

fn collection<'a>(spec: &'a Value, o: &Map<String, Value>, key: &str) -> Result<(&'a str, &'a Map<String, Value>), String> {
    let name = o.get(key).and_then(Value::as_str).ok_or_else(|| format!("needs {key}: a collection name."))?;
    let (name, def) = spec["collections"].as_object().and_then(|c| c.get_key_value(name)).ok_or_else(|| format!("there's no collection called {:?}.", short(name)))?;
    Ok((name.as_str(), def.as_object().ok_or("a collection must be an object.")?))
}

fn field_def<'a>(def: &'a Map<String, Value>, field: &str) -> Option<&'a Value> {
    def.get("fields").and_then(|f| f.get(field))
}

fn say(o: &Map<String, Value>) -> Result<(), String> {
    match (o.get("text"), o.get("from")) {
        (Some(_), Some(_)) => return Err("give text or from \"step\", not both.".into()),
        (None, None) => return Err("needs text, or from \"step\" for the current step's line.".into()),
        (None, Some(f)) if f != "step" => return Err("from is \"step\" (the current step's line).".into()),
        _ => {}
    }
    if !matches!(o.get("size"), None | Some(Value::Null)) && o["size"] != "big" {
        return Err("size is \"big\" or left out.".into());
    }
    text(o, "text", SAY_MAX)
}

fn form(spec: &Value, surface: &str, o: &Map<String, Value>) -> Result<(), String> {
    let (into, def) = collection(spec, o, "into")?;
    let action = match o.get("action") {
        None | Some(Value::Null) => "put",
        Some(Value::String(a)) if a == "put" || a == "answer" => a.as_str(),
        Some(_) => return Err("action is put or answer.".into()),
    };
    let write = def.get("write").and_then(Value::as_str).unwrap_or("");
    if action == "answer" {
        if surface != "phone" {
            return Err("an answer form goes on the phone: only a guest answers.".into());
        }
        if spec["actions"]["answer"]["collection"].as_str() != Some(into) {
            return Err(format!("an answer form fills the collection actions.answer names, not {into:?}."));
        }
    } else {
        match (write, surface) {
            ("server", _) => return Err(format!("{into:?} has write \"server\", so no form can put into it (use action answer for guesses).")),
            ("host", "phone") => return Err(format!("{into:?} has write \"host\", so a guest's phone can't put into it.")),
            (_, "screen") => return Err("the big screen can't put anything: put the form on the phone or the remote.".into()),
            _ => {}
        }
    }
    let fields = o.get("fields").and_then(Value::as_array).filter(|f| !f.is_empty() && f.len() <= MAX_FORM_FIELDS).ok_or_else(|| format!("needs fields: a list of 1 to {MAX_FORM_FIELDS} fields."))?;
    let mut named: Vec<&str> = Vec::new();
    for f in fields {
        let fo = f.as_object().ok_or("each field is an object with name, type and label.")?;
        if let Some(k) = fo.keys().find(|k| !["name", "type", "label", "max", "min", "of"].contains(&k.as_str())) {
            return Err(format!("a field doesn't take {:?}. It takes name, type, label, max, min, of.", short(k)));
        }
        let name = fo.get("name").and_then(Value::as_str).ok_or("each field needs a name.")?;
        let d = field_def(def, name).ok_or_else(|| format!("{:?} isn't a field of {into:?}.", short(name)))?;
        let ty = d["type"].as_str().unwrap_or("");
        if !FORM_TYPES.contains(&ty) {
            return Err(format!("field {name:?} is a {ty}, which a form can't fill. A form fills {}.", FORM_TYPES.join(", ")));
        }
        if fo.get("type").is_some_and(|t| t.as_str() != Some(ty)) {
            return Err(format!("field {name:?} is a {ty} in {into:?}, so its type here is {ty} too."));
        }
        // The page shows the options it is given; they must be the collection's, or the box refuses the put
        if let Some(of) = fo.get("of").filter(|v| !v.is_null()) {
            if ty != "choice" || of != &d["of"] {
                return Err(format!("field {name:?}: leave out of, or copy it from {into:?} exactly."));
            }
        }
        // QA F8: max and min ride along in the stored spec, so they are the collection's or left out
        for k in ["max", "min"] {
            if fo.get(k).is_some_and(|v| !v.is_null() && v != &d[k]) {
                return Err(format!("field {name:?}: leave out {k}, or copy it from {into:?} exactly."));
            }
        }
        if ty == "choice" && d["of"].as_array().is_none_or(|a| a.len() < 2) {
            return Err(format!("field {name:?} needs at least 2 options in {into:?} for the page to show it."));
        }
        text(fo, "label", LABEL_MAX).map_err(|m| format!("field {name:?}: {m}"))?;
        if named.contains(&name) {
            return Err(format!("field {name:?} is in the form twice."));
        }
        named.push(name);
    }
    // put needs every field, and so does answer (text, and q when the collection has one: without
    // it every guess would go to item 1, since the box reads a missing q as 0)
    let needed: Vec<&str> = def.get("fields").and_then(Value::as_object).map(|f| f.keys().map(String::as_str).collect()).unwrap_or_default();
    if let Some(missing) = needed.iter().find(|f| !named.contains(f)) {
        if action == "answer" && *missing == "q" {
            return Err(format!("leaves out field \"q\" of {into:?}; an answer form needs it so a guest can pick which item they answer."));
        }
        return Err(format!("leaves out field {missing:?} of {into:?}; a guest must fill every field."));
    }
    noun(o)?;
    text(o, "label", LABEL_MAX)?;
    text(o, "submit", SUBMIT_MAX)?;
    text(o, "done", LINE_MAX)
}

fn shown_field(def: &Map<String, Value>, coll: &str, v: Option<&Value>) -> Result<(), String> {
    let f = v.and_then(Value::as_str).ok_or("show names a field.")?;
    if field_def(def, f).is_none() {
        return Err(format!("{:?} isn't a field of {coll:?}.", short(f)));
    }
    Ok(())
}

fn list(spec: &Value, o: &Map<String, Value>) -> Result<(), String> {
    let (from, def) = collection(spec, o, "from")?;
    let show = o.get("show").and_then(Value::as_array).filter(|s| !s.is_empty() && s.len() <= MAX_LIST_SHOW).ok_or_else(|| format!("needs show: a list of 1 to {MAX_LIST_SHOW} field names."))?;
    for s in show {
        shown_field(def, from, Some(s))?;
    }
    match o.get("take_back") {
        None | Some(Value::Null | Value::Bool(false)) => {}
        Some(Value::Bool(true)) => {
            if !matches!(def.get("write").and_then(Value::as_str), Some("guest_one" | "guest_many")) {
                return Err(format!("take_back works only on a collection guests write ({from:?} isn't)."));
            }
        }
        Some(_) => return Err("take_back is true or false.".into()),
    }
    noun(o)?;
    text(o, "label", LABEL_MAX)?;
    text(o, "empty", LINE_MAX)
}

/// The board shows the options of the spec's vote (L4: `actions.vote.collection`) and its tally.
fn board(spec: &Value, o: &Map<String, Value>) -> Result<(), String> {
    let (from, def) = collection(spec, o, "from")?;
    let Some(vote) = spec["actions"]["vote"]["collection"].as_str() else {
        return Err("a board needs actions.vote: {\"collection\": <the options>}.".into());
    };
    if vote != from {
        return Err(format!("from is the collection actions.vote counts ({vote:?}), not {from:?}."));
    }
    shown_field(def, from, o.get("show"))?;
    match o.get("vote").and_then(Value::as_str) {
        Some(v) if valid_name(v) => {}
        _ => return Err(format!("needs vote: a short name for the vote, like {from:?}.")),
    }
    noun(o)?;
    text(o, "label", LABEL_MAX)?;
    text(o, "empty", LINE_MAX)
}

fn reveal(spec: &Value, o: &Map<String, Value>) -> Result<(), String> {
    let g = o.get("secret").and_then(Value::as_str).ok_or("needs secret: the secret group it shows after the reveal.")?;
    if spec["secrets"].get(g).is_none() {
        return Err(format!("there's no secret group called {:?}.", short(g)));
    }
    match o.get("show").and_then(Value::as_str) {
        Some(s) if valid_name(s) => {}
        _ => return Err("needs show: what to show of each item, like \"text\".".into()),
    }
    text(o, "label", LABEL_MAX)?;
    text(o, "hidden", LINE_MAX)
}

/// Every text in `screens` that a guest may read before the reveal, for the check's leak test.
pub fn texts(spec: &Value) -> Vec<String> {
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) => out.push(s.clone()),
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            Value::Object(o) => o.values().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(&spec["screens"], &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn shelf() -> Value {
        json!({
            "format": "made/1", "title": "Book shelf",
            "collections": {
                "shelf": {"read": "everyone", "write": "guest_many", "max_per_guest": 3,
                          "fields": {"title": {"type": "text", "max": 80}, "genre": {"type": "choice", "of": ["novel", "poetry", "other"]}}}
            },
            "actions": {"vote": {"collection": "shelf"}},
            "screens": {"phone": {"blocks": [
                {"type": "say", "text": "Add a book, then vote for the next read."},
                {"type": "form", "into": "shelf", "noun": ["book", "books"], "submit": "Add to the shelf", "done": "Last added:",
                 "fields": [{"name": "title", "type": "text", "label": "Book title", "max": 80}, {"name": "genre", "type": "choice", "label": "Kind of book"}]},
                {"type": "board", "from": "shelf", "show": "title", "vote": "shelf", "label": "Vote for the next read", "noun": ["book", "books"]},
                {"type": "list", "from": "shelf", "show": ["title"], "take_back": true}
            ]}}
        })
    }

    fn with(mut spec: Value, path: &[&str], v: Value) -> Value {
        let mut at = &mut spec;
        for p in &path[..path.len() - 1] {
            at = match p.parse::<usize>() {
                Ok(i) => &mut at[i],
                Err(_) => &mut at[*p],
            };
        }
        let last = path[path.len() - 1];
        match last.parse::<usize>() {
            Ok(i) => at[i] = v,
            Err(_) => at[last] = v,
        }
        spec
    }

    #[test]
    fn the_shelf_passes_and_no_screens_is_fine() {
        assert_eq!(check(&shelf()), Ok(()));
        assert_eq!(check(&json!({"format": "made/1"})), Ok(()));
        assert_eq!(check(&json!({"screens": null})), Ok(()));
    }

    #[test]
    fn every_mistake_is_one_sentence_naming_the_block() {
        fn at(i: &'static str, k: &'static str) -> Vec<&'static str> {
            vec!["screens", "phone", "blocks", i, k]
        }
        let cases: Vec<(Value, &str)> = vec![
            (with(shelf(), &["screens", "tv"], json!({"blocks": []})), "screens has \"tv\", which isn't a surface."),
            (with(shelf(), &["screens", "phone", "blocks"], json!([])), "screens.phone has 0 blocks; it needs 1 to 12."),
            (with(shelf(), &["screens", "phone", "blocks"], json!(vec![json!({"type": "turn"}); 13])), "has 13 blocks"),
            (with(shelf(), &["screens", "phone", "html"], json!("<b>")), "screens.phone takes only blocks, not \"html\"."),
            (with(shelf(), &at("0", "type"), json!("iframe")), "screens.phone, block 1 needs a type: one of form, list, board"),
            (with(shelf(), &at("0", "onclick"), json!("x")), "screens.phone, block 1 (say) doesn't take \"onclick\"."),
            (with(shelf(), &at("0", "text"), json!("see https://evil.example")), "screens.phone, block 1 (say): text has a link; a block can't carry links."),
            // QA F1: a link hidden by invisible or control characters is still a link
            (with(shelf(), &at("0", "text"), json!("see evil\u{200b}.com now")), "block 1 (say): text has a link; a block can't carry links."),
            (with(shelf(), &at("0", "text"), json!("ev\u{00ad}il.com")), "block 1 (say): text has a link; a block can't carry links."),
            (with(shelf(), &at("0", "text"), json!("see\u{0001}evil.com")), "block 1 (say): text has a link; a block can't carry links."),
            (with(shelf(), &at("0", "text"), json!("evil.\u{2060}com/login")), "block 1 (say): text has a link; a block can't carry links."),
            (with(shelf(), &at("0", "text"), json!("ev\u{202e}il.com")), "block 1 (say): text has a link; a block can't carry links."),
            (with(shelf(), &at("1", "submit"), json!("Pu\u{200b}t")), "block 2 (form): submit has hidden characters; write plain text."),
            (with(shelf(), &at("1", "label"), json!("Add\u{0007} a book")), "block 2 (form): label has hidden characters; write plain text."),
            (with(shelf(), &at("1", "into"), json!("books")), "screens.phone, block 2 (form): there's no collection called \"books\"."),
            (with(shelf(), &["screens", "phone", "blocks", "1", "fields", "0", "name"], json!("author")), "(form): \"author\" isn't a field of \"shelf\"."),
            (with(shelf(), &["screens", "phone", "blocks", "1", "fields"], json!([{"name": "title"}])), "(form): leaves out field \"genre\" of \"shelf\""),
            (with(shelf(), &["screens", "phone", "blocks", "1", "fields", "1", "of"], json!(["novel", "film"])), "leave out of, or copy it"),
            (with(shelf(), &["screens", "phone", "blocks", "1", "fields", "0", "type"], json!("int")), "is a text in \"shelf\""),
            (with(shelf(), &["screens", "phone", "blocks", "1", "fields", "0", "max"], json!("https://evil.example")), "field \"title\": leave out max, or copy it from \"shelf\" exactly."),
            (with(shelf(), &["screens", "phone", "blocks", "1", "fields", "0", "max"], json!(81)), "field \"title\": leave out max, or copy it from \"shelf\" exactly."),
            (with(shelf(), &["screens", "phone", "blocks", "1", "fields", "0", "min"], json!({"a": 1})), "field \"title\": leave out min, or copy it from \"shelf\" exactly."),
            (with(shelf(), &at("1", "action"), json!("answer")), "an answer form fills the collection actions.answer names"),
            (with(shelf(), &at("2", "from"), json!("other")), "there's no collection called \"other\""),
            (with(shelf(), &["actions"], json!({})), "block 3 (board): a board needs actions.vote"),
            (with(shelf(), &at("2", "show"), json!("author")), "(board): \"author\" isn't a field of \"shelf\"."),
            (with(shelf(), &at("3", "show"), json!([])), "(list): needs show"),
            (with(shelf(), &at("3", "take_back"), json!("yes")), "take_back is true or false."),
            (with(shelf(), &at("1", "submit"), json!("x".repeat(31))), "(form): submit is at most 30 characters."),
            (with(shelf(), &at("2", "noun"), json!(["book"])), "(board): noun is two texts"),
        ];
        for (spec, want) in cases {
            let e = check(&spec).expect_err(want);
            assert!(e.contains(want), "{want:?} in {e:?}");
            assert!(!e.contains('\n') && e.ends_with('.'), "one sentence: {e:?}");
        }
    }

    #[test]
    fn plain_text_with_line_breaks_or_accents_still_passes() {
        for ok in ["Add a book,\nthen vote.", "Tab\there", "Cafe\u{301} books", "Zoë's shelf"] {
            assert_eq!(check(&with(shelf(), &["screens", "phone", "blocks", "0", "text"], json!(ok))), Ok(()), "{ok:?}");
        }
    }

    #[test]
    fn forms_follow_the_write_rule_and_the_surface() {
        let host = with(shelf(), &["collections", "shelf", "write"], json!("host"));
        let host = with(host, &["collections", "shelf", "max_per_guest"], Value::Null);
        assert!(check(&host).unwrap_err().contains("write \"host\", so a guest's phone can't put into it"));
        let server = with(shelf(), &["collections", "shelf", "write"], json!("server"));
        assert!(check(&server).unwrap_err().contains("write \"server\", so no form can put into it"));
        let mut screen = shelf();
        screen["screens"] = json!({"screen": {"blocks": [screen["screens"]["phone"]["blocks"][1].clone()]}});
        assert!(check(&screen).unwrap_err().contains("the big screen can't put anything"));
        let mut remote = shelf();
        remote["screens"] = json!({"remote": {"blocks": [remote["screens"]["phone"]["blocks"][1].clone(), {"type": "timer"}, {"type": "scores", "top": 5}, {"type": "turn"}]}});
        assert_eq!(check(&remote), Ok(()));
    }

    #[test]
    fn answer_forms_and_reveals_name_the_answer_collection_and_a_secret() {
        let quiz = json!({
            "format": "made/1", "title": "Guess",
            "collections": {"guesses": {"read": "mine", "write": "server", "fields": {"text": {"type": "text", "max": 50}}}},
            "secrets": {"answers": "Moby Dick"},
            "actions": {"answer": {"collection": "guesses", "against": "secrets.answers"}},
            "screens": {"phone": {"blocks": [
                {"type": "form", "into": "guesses", "action": "answer", "fields": [{"name": "text", "type": "text", "label": "Your guess"}]},
                {"type": "reveal", "secret": "answers", "show": "text", "hidden": "The answer comes at the end."},
                {"type": "say", "from": "step", "size": "big"}
            ]}}
        });
        assert_eq!(check(&quiz), Ok(()));
        let put = with(quiz.clone(), &["screens", "phone", "blocks", "0", "action"], json!("put"));
        assert!(check(&put).unwrap_err().contains("no form can put into it"));
        let nope = with(quiz.clone(), &["screens", "phone", "blocks", "1", "secret"], json!("titles"));
        assert!(check(&nope).unwrap_err().contains("(reveal): there's no secret group called \"titles\"."));
        let both = with(quiz.clone(), &["screens", "phone", "blocks", "2", "text"], json!("Hi"));
        assert!(check(&both).unwrap_err().contains("give text or from \"step\", not both."));
        let mut remote = quiz.clone();
        remote["screens"] = json!({"remote": {"blocks": [quiz["screens"]["phone"]["blocks"][0].clone()]}});
        assert!(check(&remote).unwrap_err().contains("an answer form goes on the phone"));
    }

    #[test]
    fn an_answer_form_for_several_items_must_let_the_guest_pick_one() {
        let quiz = json!({
            "format": "made/1", "title": "Guess",
            "collections": {"guesses": {"read": "mine", "write": "server",
                "fields": {"text": {"type": "text", "max": 50}, "q": {"type": "int", "min": 0, "max": 1}}}},
            "secrets": {"answers": ["Moby Dick", "Emma"]},
            "actions": {"answer": {"collection": "guesses", "against": "secrets.answers"}},
            "screens": {"phone": {"blocks": [
                {"type": "form", "into": "guesses", "action": "answer", "fields": [{"name": "text", "type": "text", "label": "Your guess"}]}
            ]}}
        });
        let e = check(&quiz).unwrap_err();
        assert!(e.contains("leaves out field \"q\" of \"guesses\"; an answer form needs it so a guest can pick which item they answer."), "{e}");
        let both = with(quiz, &["screens", "phone", "blocks", "0", "fields"], json!([
            {"name": "text", "type": "text", "label": "Your guess"},
            {"name": "q", "type": "int", "label": "Which book"}
        ]));
        assert_eq!(check(&both), Ok(()));
    }

    #[test]
    fn texts_gathers_every_string_in_screens() {
        let t = texts(&shelf());
        assert!(t.iter().any(|s| s == "Add a book, then vote for the next read."));
        assert!(t.iter().any(|s| s == "Book title"));
        assert!(texts(&json!({})).is_empty());
    }
}
