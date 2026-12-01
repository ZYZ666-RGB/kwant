//! The secret scan and redaction for made pockets (pa12 L7; security-review.md T11, rigel-cases.md
//! SE2 and SE3). Pure functions, no I/O.
//!
//! - [`secrets_in`] finds the spec's secrets in a text: each secret text and `accept` spelling whose
//!   folded form ([`fold`]) has 3 or more characters, written plain, reversed or in rot13 (searched
//!   in the folded text), or as base64 (standard and URL-safe, no padding, at each of the 3 byte
//!   offsets) or hex (searched in the raw text). A [`Leak`] names the item (`secrets.answers[0]`,
//!   `secrets.answers[0].accept[1]`) and never carries its value.
//! - [`spec_for_builder`] is the spec the screen-writing model may see: every secret becomes
//!   `‹secret N›` and every spelling `‹secret N, spelling M›`, with the group names, the item
//!   counts and the `{text, accept}` shape kept.
//! - [`spec_leaks`] runs the scan over every public string of the spec (everything outside
//!   `secrets`, object keys included), for `actions::check_spec` (SE2).
//!
//! Secrets shorter than 3 folded characters are not scanned here (too many false hits); they are
//! still redacted, and K3's render-time scan looks for them as whole words. The static scan is a
//! first pass only: a script can build a secret at run time (`"Call "+"me"`), which K3 catches.

use super::super::toolkit::normalise;
use base64::engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use base64::Engine;
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashMap};

/// The shortest folded secret the scan looks for.
pub const MIN_SCAN: usize = 3;
/// The shortest base64 piece that is searched for (a 3-byte secret at offset 0 gives 4).
const MIN_ENCODED: usize = 4;
/// Needles are found by their first bytes, then checked in full.
const PREFIX: usize = 3;

/// How a secret was written where it was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Form {
    Plain,
    Reversed,
    Rot13,
    Base64,
    Hex,
}

impl Form {
    pub fn as_str(self) -> &'static str {
        match self {
            Form::Plain => "plain",
            Form::Reversed => "reversed",
            Form::Rot13 => "rot13",
            Form::Base64 => "base64",
            Form::Hex => "hex",
        }
    }
}

/// A secret found in a text: which item (`secrets.answers[0]` or `secrets.answers[0].accept[1]`)
/// and how it was written. It never holds the value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leak {
    pub item: String,
    pub form: Form,
}

/// The fold answers are matched with (toolkit `normalise`: NFKD, no accents, lower case, `&` as
/// "and", one leading article dropped), then everything that isn't a letter or a digit dropped:
/// "Call me, Ishmael" is `callmeishmael`.
pub fn fold(s: &str) -> String {
    normalise(s).chars().filter(|c| c.is_alphanumeric()).collect()
}

/// [`fold`] for the text being searched: the same, but a leading "the", "a" or "an" is kept, so
/// "An other" still holds "another" (only the secret's own fold drops it, which only shortens it).
fn fold_text(s: &str) -> String {
    // "x" is never an article, so `normalise` keeps every word after it
    let f = fold(&format!("x {s}"));
    f.strip_prefix('x').unwrap_or(&f).to_string()
}

/// One secret text or spelling, with the name it is reported under.
struct Spelling {
    name: String,
    text: String,
}

/// Every secret text and `accept` spelling, in the order `secrets` is read, named by its place in
/// the spec. A group that is one item has no index (`secrets.word`); a list does
/// (`secrets.answers[2]`). Anything that isn't a text is skipped, keeping the indices.
fn spellings(spec: &Value) -> Vec<Spelling> {
    let mut out = Vec::new();
    let Some(groups) = spec.get("secrets").and_then(Value::as_object) else { return out };
    for (group, g) in groups {
        let mut item = |base: String, v: &Value| match v {
            Value::String(s) => out.push(Spelling { name: base, text: s.clone() }),
            Value::Object(o) => {
                if let Some(t) = o.get("text").and_then(Value::as_str) {
                    out.push(Spelling { name: base.clone(), text: t.to_string() });
                }
                for (j, a) in o.get("accept").and_then(Value::as_array).map_or(&[][..], Vec::as_slice).iter().enumerate() {
                    if let Some(a) = a.as_str() {
                        out.push(Spelling { name: format!("{base}.accept[{j}]"), text: a.to_string() });
                    }
                }
            }
            _ => {}
        };
        match g {
            Value::Array(a) => {
                for (i, v) in a.iter().enumerate() {
                    item(format!("secrets.{group}[{i}]"), v);
                }
            }
            v => item(format!("secrets.{group}"), v),
        }
    }
    out
}

fn rot13(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'a'..='m' | 'A'..='M' => (c as u8 + 13) as char,
            'n'..='z' | 'N'..='Z' => (c as u8 - 13) as char,
            _ => c,
        })
        .collect()
}

/// The base64 of `bytes` as it appears inside a longer base64 text that starts `k` bytes before
/// it (k = 0, 1, 2): only the characters made from the secret's bytes alone, in both alphabets.
fn base64_pieces(bytes: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    for k in 0..3usize {
        let mut padded = vec![0u8; k];
        padded.extend_from_slice(bytes);
        // characters wholly inside the secret's bits: from ceil(8k/6) up to floor(8(k+n)/6)
        let (start, end) = ((8 * k).div_ceil(6), 8 * (k + bytes.len()) / 6);
        if end < start + MIN_ENCODED {
            continue;
        }
        for engine in [&STANDARD_NO_PAD, &URL_SAFE_NO_PAD] {
            let enc = engine.encode(&padded);
            out.push(enc[start..end].to_string());
        }
    }
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A set of needles searched for in one kind of text, found by their first [`PREFIX`] bytes.
#[derive(Default)]
struct Needles {
    hits: HashMap<String, BTreeSet<(usize, Form)>>,
    by_prefix: HashMap<Vec<u8>, Vec<String>>,
}

impl Needles {
    fn add(&mut self, needle: String, who: usize, form: Form) {
        if needle.len() < PREFIX {
            return;
        }
        self.hits.entry(needle).or_default().insert((who, form));
    }

    fn index(&mut self) {
        for n in self.hits.keys() {
            self.by_prefix.entry(n.as_bytes()[..PREFIX].to_vec()).or_default().push(n.clone());
        }
    }

    fn find(&self, hay: &str, found: &mut BTreeSet<(usize, Form)>) {
        let h = hay.as_bytes();
        if self.by_prefix.is_empty() || h.len() < PREFIX {
            return;
        }
        for i in 0..=h.len() - PREFIX {
            if let Some(cands) = self.by_prefix.get(&h[i..i + PREFIX]) {
                for n in cands {
                    if h[i..].starts_with(n.as_bytes()) {
                        found.extend(self.hits[n].iter().copied());
                    }
                }
            }
        }
    }
}

/// The spec's secrets, ready to be searched for in many texts.
struct Scanner {
    names: Vec<String>,
    folded: Needles,
    raw: Needles,
    hex: Needles,
}

impl Scanner {
    fn new(spec: &Value) -> Scanner {
        let mut s = Scanner { names: vec![], folded: Needles::default(), raw: Needles::default(), hex: Needles::default() };
        for (who, sp) in spellings(spec).into_iter().enumerate() {
            s.names.push(sp.name);
            let f = fold(&sp.text);
            if f.chars().count() < MIN_SCAN {
                continue;
            }
            s.folded.add(f.chars().rev().collect(), who, Form::Reversed);
            s.folded.add(rot13(&f), who, Form::Rot13);
            s.folded.add(f.clone(), who, Form::Plain);
            // The encodings are of the bytes as written, and of the usual ways a page lowers them
            let mut variants: Vec<String> = vec![sp.text.trim().to_string(), sp.text.trim().to_lowercase(), normalise(&sp.text), f];
            variants.sort();
            variants.dedup();
            for v in variants.iter().filter(|v| fold(v).chars().count() >= MIN_SCAN) {
                for piece in base64_pieces(v.as_bytes()) {
                    s.raw.add(piece, who, Form::Base64);
                }
                s.hex.add(hex(v.as_bytes()), who, Form::Hex);
            }
        }
        s.folded.index();
        s.raw.index();
        s.hex.index();
        s
    }

    fn is_empty(&self) -> bool {
        self.folded.hits.is_empty()
    }

    fn scan(&self, text: &str) -> Vec<Leak> {
        let mut found = BTreeSet::new();
        if self.is_empty() {
            return vec![];
        }
        self.folded.find(&fold_text(text), &mut found);
        self.raw.find(text, &mut found);
        self.hex.find(&text.to_ascii_lowercase(), &mut found);
        found.into_iter().map(|(who, form)| Leak { item: self.names[who].clone(), form }).collect()
    }
}

/// The spec's secrets found in `text`, one [`Leak`] per item and form, in spec order. Empty when
/// nothing is found or the spec has no secret of 3 or more folded characters.
pub fn secrets_in(text: &str, spec: &Value) -> Vec<Leak> {
    Scanner::new(spec).scan(text)
}

/// A copy of the spec for the model that writes the screens: each secret item is `‹secret N›`
/// (N counted from 1 across the groups, in the order `secrets` is read) and each of its spellings
/// `‹secret N, spelling M›`. Group names, item counts and the `{text, accept}` shape stay; nothing
/// else inside `secrets` does.
pub fn spec_for_builder(spec: &Value) -> Value {
    let mut out = spec.clone();
    let Some(o) = out.as_object_mut() else { return out };
    let Some(secrets) = o.get("secrets").filter(|v| !v.is_null()) else { return out };
    let mut n = 0usize;
    let mut item = |v: &Value| -> Value {
        n += 1;
        let text = json!(format!("‹secret {n}›"));
        match v.as_object() {
            Some(it) => {
                let mut m = Map::new();
                m.insert("text".into(), text);
                if let Some(a) = it.get("accept") {
                    let len = a.as_array().map_or(1, Vec::len);
                    m.insert("accept".into(), Value::Array((1..=len).map(|j| json!(format!("‹secret {n}, spelling {j}›"))).collect()));
                }
                Value::Object(m)
            }
            None => text,
        }
    };
    let redacted = match secrets.as_object() {
        Some(groups) => Value::Object(
            groups
                .iter()
                .map(|(name, g)| {
                    let g = match g {
                        Value::Array(a) => Value::Array(a.iter().map(&mut item).collect()),
                        v => item(v),
                    };
                    (name.clone(), g)
                })
                .collect(),
        ),
        // The validator refuses this; the builder still never sees it
        None => json!({}),
    };
    o.insert("secrets".into(), redacted);
    out
}

/// Keys whose values come from a fixed list (a read rule, a field type, a block type...): they
/// aren't the bot's own words, so a short secret inside one (`one` in `guest_one`) isn't a leak.
const LIST_KEYS: &[&str] = &["format", "retention", "read", "write", "type", "match", "count", "tally", "order"];
const LIST_VALUES: &[&str] = &[
    "made/1", "after_end", "at_end", "after_date", "mine", "host", "everyone", "after_reveal", "guest_one", "guest_many", "server", "text",
    "int", "choice", "bool", "time", "row", "one_pick", "ranked", "live", "join", "shuffled", "form", "list", "board", "timer", "scores",
    "turn", "reveal", "say",
];
/// Maps whose keys the bot chooses (word, collection and field names): those keys are always
/// scanned as names and their values never count as fixed-list values, whatever they are called.
const NAMED_MAPS: &[&str] = &["words", "collections", "fields"];
/// Field names the format requires (`answer` needs `text` and `q`).
const FIELD_NAMES: &[&str] = &["text", "q"];
/// Keys `made/1` itself names (spec.rs, actions.rs, plan section 1's screens): not the bot's words
/// either (`ten` in `retention`). The `text` and `q` fields are the names `answer` requires.
const SPEC_KEYS: &[&str] = &[
    "format", "title", "retention", "reveal_at", "max_players", "collections", "secrets", "actions", "steps", "screens", "words", "read",
    "write", "max_per_guest", "fields", "type", "max", "min", "of", "answer", "vote", "draw", "timer", "turns", "reveal", "collection",
    "against", "match", "points", "count", "tally", "apart", "seconds", "order", "say", "open", "lock", "phone", "screen", "blocks",
    "custom", "html", "js", "css", "text", "accept", "q",
];

fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_string()
    } else {
        format!("{path}.{key}")
    }
}

fn found(s: &Scanner, text: &str) -> Option<String> {
    s.scan(text).into_iter().next().map(|l| l.item)
}

fn name_leak(place: &str, item: &str) -> String {
    format!("A name in {place} gives away {item}, and names can end up on screen. Pick one without that secret, in any form.")
}

/// The first leak in `v` (at `path`, held under `key`), as the refusal sentence. `named` is true
/// when the bot chose `key` (a word, collection or field name), so it isn't one of the format's.
/// A key that leaks is reported by where it sits, never by the key itself.
fn walk(s: &Scanner, v: &Value, path: &str, key: &str, named: bool) -> Option<String> {
    match v {
        Value::String(t) => {
            if (!named && LIST_KEYS.contains(&key) && LIST_VALUES.contains(&t.as_str())) || path == "reveal_at" {
                return None;
            }
            // `against` names a group as "secrets.<group>"; the prefix is the format's
            let t = if !named && key == "against" { t.strip_prefix("secrets.").unwrap_or(t) } else { t };
            found(s, t).map(|item| format!("{path} gives away {item}, and guests can see it. Leave that secret out, in any form, even inside another word."))
        }
        Value::Array(a) => a.iter().enumerate().find_map(|(i, x)| walk(s, x, &format!("{path}[{i}]"), key, named)),
        Value::Object(o) => {
            // The keys of this object are the bot's own when it is a word, collection or field map
            let names = !named && NAMED_MAPS.contains(&key);
            o.iter().find_map(|(k, x)| {
                let in_secrets = path.is_empty() && k == "secrets";
                let format_key = if names { key == "fields" && FIELD_NAMES.contains(&k.as_str()) } else { SPEC_KEYS.contains(&k.as_str()) };
                if !format_key {
                    if let Some(item) = found(s, k) {
                        return Some(name_leak(if path.is_empty() { "the spec" } else { path }, &item));
                    }
                }
                if in_secrets {
                    // Only the group names: the builder sees them, and views name the revealed groups
                    return x.as_object().and_then(|g| g.keys().find_map(|name| found(s, name).map(|item| name_leak("secrets", &item))));
                }
                walk(s, x, &join(path, k), k, names)
            })
        }
        _ => None,
    }
}

/// SE2: refuses a spec whose public strings (the title, `words`, steps, choice lists, screens,
/// names...) hold one of its own secrets. `Err` is one plain sentence naming the item and the
/// place, never the value.
pub fn spec_leaks(spec: &Value) -> Result<(), String> {
    let s = Scanner::new(spec);
    if s.is_empty() {
        return Ok(());
    }
    walk(&s, spec, "", "", false).map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = "Call me, Ishmael";

    fn spec() -> Value {
        json!({
            "format": "made/1",
            "title": "Opening lines",
            "words": { "intro": "Guess the first line." },
            "collections": {
                "guesses": { "read": "mine", "write": "server", "fields": { "text": { "type": "text", "max": 100 }, "q": { "type": "int", "min": 0, "max": 2 } } }
            },
            "secrets": {
                "answers": [ { "text": ANSWER, "accept": ["Ishmael-only", "Whale chaser"] }, "Moby", "7" ],
                "word": "Pequod"
            },
            "actions": { "answer": { "collection": "guesses", "against": "secrets.answers" } }
        })
    }

    fn items(leaks: &[Leak]) -> Vec<(String, Form)> {
        leaks.iter().map(|l| (l.item.clone(), l.form)).collect()
    }

    fn has(text: &str, item: &str, form: Form) -> bool {
        items(&secrets_in(text, &spec())).contains(&(item.to_string(), form))
    }

    fn b64(engine: &base64::engine::GeneralPurpose, bytes: &[u8]) -> String {
        engine.encode(bytes)
    }

    #[test]
    fn the_answer_is_caught_plain_in_any_case_and_punctuation() {
        for text in [
            "<p>Call me, Ishmael</p>",
            "<p>CALL ME ISHMAEL</p>",
            "var a = 'call-me-ishmael';",
            "c.a.l.l m.e i.s.h.m.a.e.l",
            "x=\"Cal\"+\"l me Ish\"; // callme_ishmael",
            "Çall mé Ishmaël",
        ] {
            assert!(has(text, "secrets.answers[0]", Form::Plain), "{text}");
        }
        assert!(secrets_in("<p>Call me later</p>", &spec()).is_empty());
    }

    #[test]
    fn the_answer_is_caught_reversed_and_in_rot13() {
        let rev: String = "callmeishmael".chars().rev().collect();
        assert!(has(&format!("s = '{rev}'"), "secrets.answers[0]", Form::Reversed));
        assert!(has("s = 'LEAMHSI EM LLAC'", "secrets.answers[0]", Form::Reversed));
        assert!(has("s = 'Pnyy zr Vfuznry'", "secrets.answers[0]", Form::Rot13));
        assert!(has("s = 'crdhbq'", "secrets.word", Form::Rot13));
    }

    #[test]
    fn the_answer_is_caught_in_base64_at_each_offset_and_in_both_alphabets() {
        let a = ANSWER.as_bytes();
        for prefix in [&b""[..], b"x", b"xy", b"xyz"] {
            let mut bytes = prefix.to_vec();
            bytes.extend_from_slice(a);
            bytes.extend_from_slice(b"!?");
            for engine in [&base64::engine::general_purpose::STANDARD, &base64::engine::general_purpose::URL_SAFE, &STANDARD_NO_PAD] {
                let text = format!("var k = atob('{}');", b64(engine, &bytes));
                assert!(has(&text, "secrets.answers[0]", Form::Base64), "{prefix:?} {text}");
            }
        }
        // The URL-safe alphabet differs from the standard one: "?>?" encodes with / and _
        let odd = json!({ "secrets": { "s": "xyz?>?abc" } });
        let std = b64(&STANDARD_NO_PAD, b"xyz?>?abc");
        let url = b64(&URL_SAFE_NO_PAD, b"xyz?>?abc");
        assert_ne!(std, url);
        for t in [std, url] {
            assert_eq!(items(&secrets_in(&t, &odd)), vec![("secrets.s".to_string(), Form::Base64)], "{t}");
        }
        // lower-cased by the page before encoding
        assert!(has(&b64(&STANDARD_NO_PAD, b"pequod"), "secrets.word", Form::Base64));
    }

    #[test]
    fn the_answer_is_caught_in_hex() {
        assert!(has(&format!("k='{}'", hex(ANSWER.as_bytes())), "secrets.answers[0]", Form::Hex));
        assert!(has(&format!("k='{}'", hex(b"Pequod").to_uppercase()), "secrets.word", Form::Hex));
        assert!(has(&format!("k='{}'", hex(b"callmeishmael")), "secrets.answers[0]", Form::Hex));
    }

    #[test]
    fn an_accept_spelling_is_caught_and_named_by_its_place() {
        assert_eq!(items(&secrets_in("Whale-chaser!", &spec())), vec![("secrets.answers[0].accept[1]".to_string(), Form::Plain)]);
        assert!(has("ishmael only", "secrets.answers[0].accept[0]", Form::Plain));
    }

    #[test]
    fn a_short_secret_is_not_scanned_but_is_redacted() {
        assert!(secrets_in("7 7 7 seven 37", &spec()).is_empty());
        let red = spec_for_builder(&spec()).to_string();
        assert_eq!(spec_for_builder(&spec())["secrets"]["answers"][2], "‹secret 3›");
        assert!(!red.contains("\"7\""), "{red}");
    }

    #[test]
    fn two_secrets_that_fold_the_same_both_report() {
        let s = json!({ "secrets": { "a": ["Moby Dick"], "b": { "text": "moby-dick", "accept": ["MOBY DICK!"] } } });
        assert_eq!(
            items(&secrets_in("mobydick", &s)),
            vec![
                ("secrets.a[0]".to_string(), Form::Plain),
                ("secrets.b".to_string(), Form::Plain),
                ("secrets.b.accept[0]".to_string(), Form::Plain)
            ]
        );
    }

    #[test]
    fn a_leak_and_every_sentence_hold_no_secret_value() {
        let secret_values = ["Call me", "Ishmael", "ishmael", "Whale", "Moby", "Pequod", "pequod"];
        let text = format!("Call me Ishmael, Moby, {}", hex(b"Pequod"));
        let leaks = secrets_in(&text, &spec());
        assert!(leaks.len() >= 3);
        let mut out: Vec<String> = leaks.iter().map(|l| format!("{l:?} {}", l.item)).collect();
        let mut leaky = spec();
        leaky["title"] = json!("Call me Ishmael night");
        out.push(spec_leaks(&leaky).unwrap_err());
        leaky = spec();
        leaky["collections"]["moby_guesses"] = leaky["collections"]["guesses"].clone();
        out.push(spec_leaks(&leaky).unwrap_err());
        for s in out {
            for v in secret_values {
                assert!(!s.contains(v), "{s:?} holds {v:?}");
            }
        }
    }

    #[test]
    fn the_builder_spec_holds_no_secret_and_keeps_the_counts() {
        let red = spec_for_builder(&spec());
        let text = red.to_string();
        for v in [ANSWER, "Ishmael", "Whale chaser", "Moby", "Pequod"] {
            assert!(!text.contains(v), "{v} in {text}");
        }
        assert!(secrets_in(&text, &spec()).is_empty(), "{text}");
        assert_eq!(
            red["secrets"],
            json!({
                "answers": [
                    { "text": "‹secret 1›", "accept": ["‹secret 1, spelling 1›", "‹secret 1, spelling 2›"] },
                    "‹secret 2›",
                    "‹secret 3›"
                ],
                "word": "‹secret 4›"
            })
        );
        let mut rest = red.clone();
        rest.as_object_mut().unwrap().remove("secrets");
        let mut orig = spec();
        orig.as_object_mut().unwrap().remove("secrets");
        assert_eq!(rest, orig, "only secrets changes");
        // Odd shapes still give nothing away
        let odd = json!({ "secrets": { "a": [ { "text": "Paris", "accept": "Lutetia", "note": "Capital" }, 42 ] } });
        let t = spec_for_builder(&odd).to_string();
        for v in ["Paris", "Lutetia", "Capital", "42"] {
            assert!(!t.contains(v), "{t}");
        }
        assert_eq!(spec_for_builder(&json!({ "secrets": "Paris" }))["secrets"], json!({}));
    }

    #[test]
    fn a_spec_whose_public_strings_hold_a_secret_is_refused() {
        let base = spec();
        assert_eq!(spec_leaks(&base), Ok(()));
        let cases: Vec<(Value, &str)> = vec![
            (json!({ "title": "Call me Ishmael night" }), "title gives away secrets.answers[0],"),
            (json!({ "words": { "intro": "Hint: ishmael-only" } }), "words.intro gives away secrets.answers[0].accept[0],"),
            (json!({ "steps": [ { "say": "Round 1" }, { "say": "It's the Pequod!" } ] }), "steps[1].say gives away secrets.word,"),
            (
                json!({ "collections": { "pick": { "read": "everyone", "write": "guest_one", "fields": { "c": { "type": "choice", "of": ["Nemo", "Moby"] } } } } }),
                "collections.pick.fields.c.of[1] gives away secrets.answers[1],",
            ),
            (json!({ "screens": { "phone": { "blocks": [ { "type": "say", "label": "yboM" } ] } } }), "screens.phone.blocks[0].label gives away secrets.answers[1],"),
            (json!({ "collections": { "moby_votes": { "read": "everyone", "write": "guest_one", "fields": { "n": { "type": "int", "min": 0, "max": 1 } } } } }), "A name in collections gives away secrets.answers[1],"),
            (json!({ "actions": { "draw": { "apart": [["Pequod", "Ben"]] } } }), "actions.draw.apart[0][0] gives away secrets.word,"),
            (json!({ "secrets": { "pequod_hint": ["Nemo"] } }), "A name in secrets gives away secrets.word,"),
        ];
        for (patch, want) in cases {
            let mut s = base.clone();
            for (k, v) in patch.as_object().unwrap() {
                match (s.get_mut(k), v) {
                    (Some(Value::Object(dst)), Value::Object(src)) => dst.extend(src.clone()),
                    _ => s[k] = v.clone(),
                }
            }
            let got = spec_leaks(&s).expect_err(want);
            assert!(got.starts_with(want), "want {want:?}, got {got:?}");
            assert!(got.ends_with('.') && !got.contains('\n'));
        }
        let mut t = base.clone();
        t["title"] = json!("Call me Ishmael night");
        assert_eq!(
            spec_leaks(&t),
            Err("title gives away secrets.answers[0], and guests can see it. Leave that secret out, in any form, even inside another word.".into())
        );
        let mut n = base.clone();
        n["secrets"]["pequod_hint"] = json!(["Nemo"]);
        assert_eq!(
            spec_leaks(&n),
            Err("A name in secrets gives away secrets.word, and names can end up on screen. Pick one without that secret, in any form.".into())
        );
    }

    #[test]
    fn a_leading_article_in_the_text_does_not_hide_a_secret() {
        let s = json!({ "secrets": { "a": "Another", "b": "Anna", "c": "Theory", "d": "The Pequod" } });
        for (text, item) in [("An other", "secrets.a"), ("A nna", "secrets.b"), ("The ory", "secrets.c"), ("x The ory", "secrets.c"), ("the pequod", "secrets.d"), ("Pequod", "secrets.d")] {
            assert!(secrets_in(text, &s).iter().any(|l| l.item == item && l.form == Form::Plain), "{text:?} should give away {item}");
        }
        assert_eq!(fold_text("The ory"), "theory");
        assert_eq!(fold_text(""), "");
        assert_eq!(fold_text("x-ray"), "xray");
    }

    #[test]
    fn a_name_the_bot_chose_is_scanned_even_when_it_is_a_format_word() {
        let base = |extra: Value, secret: &str| {
            let mut s = json!({ "format": "made/1", "title": "Quiz", "secrets": { "g": secret } });
            for (k, v) in extra.as_object().unwrap() {
                s[k] = v.clone();
            }
            s
        };
        // A word, collection or field named like a format key, and a fixed-list value under a word
        let cases = [
            (json!({ "words": { "type": "host" } }), "host", "words.type gives away secrets.g,"),
            (json!({ "words": { "draw": "Pick a card" } }), "Draw", "A name in words gives away secrets.g,"),
            (json!({ "collections": { "timer": { "read": "everyone", "write": "guest_one", "fields": { "n": { "type": "int", "min": 0, "max": 1 } } } } }), "Timer", "A name in collections gives away secrets.g,"),
            (json!({ "collections": { "c": { "read": "everyone", "write": "guest_one", "fields": { "board": { "type": "int", "min": 0, "max": 1 } } } } }), "board", "A name in collections.c.fields gives away secrets.g,"),
        ];
        for (extra, secret, want) in cases {
            let got = spec_leaks(&base(extra, secret)).expect_err(want);
            assert!(got.starts_with(want), "want {want:?}, got {got:?}");
            assert!(!got.to_lowercase().contains(&secret.to_lowercase()), "the sentence never holds the secret: {got}");
        }
        // The format's own keys and values inside a bot-named collection stay unscanned
        let ok = base(json!({ "collections": { "words": { "read": "everyone", "write": "guest_one", "fields": { "text": { "type": "text", "max": 9 }, "q": { "type": "int", "min": 0, "max": 2 } } } } }), "one");
        assert_eq!(spec_leaks(&ok), Ok(()));
    }

    #[test]
    fn list_values_and_short_secrets_are_not_leaks() {
        // "one" sits in guest_one and everyone; "text" is a field type; "made" is in made/1;
        // "ten" in retention, "act" in actions, "sec" in seconds and secrets
        let s = json!({
            "format": "made/1", "title": "Quiz", "retention": "after_end",
            "collections": { "c": { "read": "everyone", "write": "guest_one", "fields": { "t": { "type": "text", "max": 9 } } } },
            "actions": { "timer": { "seconds": 30 }, "reveal": { "secrets": ["a"] } },
            "secrets": { "a": ["one", "text", "made", "ten", "act", "sec", "No", "B"] }
        });
        assert_eq!(spec_leaks(&s), Ok(()));
        assert!(secrets_in("guest_one", &s).len() == 1, "a free text is still scanned");
    }

    #[test]
    fn a_spec_with_no_scannable_secret_passes_quickly() {
        for s in [json!({}), json!({ "secrets": {} }), json!({ "secrets": { "a": ["7", ""] } }), json!(null), json!({ "secrets": 3 })] {
            assert_eq!(spec_leaks(&s), Ok(()));
            assert!(secrets_in("anything at all 7", &s).is_empty());
        }
    }
}
