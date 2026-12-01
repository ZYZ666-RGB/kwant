//! pa12-V2 (autonomy/pocket-apps/pa12/V2/brief.md): the server's dry run for a `made/1` version,
//! the part of `pocket_make check` that needs no browser. (The browser dry run, which loads the
//! page itself, is Kit's K3, later.)
//!
//! It makes a throwaway check pocket from the version's spec (retention `at_end`, no owner, no
//! chat to post to; its code is never shown), joins pretend guests and sends one of each action
//! the spec can use through the normal [`crate::pocket::act`] path, as the guests and the host
//! would. The check pocket is deleted when the run ends, whatever happened.
//!
//! In order:
//! 1. Two guests join (three when the spec has a draw, so the draw can run), at most max_players.
//! 2. Each guest writable collection gets a row from both guests, and each host collection one
//!    from the host, filled with sample values; a collection whose `row` field points at another
//!    waits until that one has rows.
//! 3. `answer` (if configured), `vote` from both guests (if configured), and one `take_back`.
//! 4. Before anything is revealed, no viewer's view, and no text the screens or steps show, holds
//!    a secret.
//! 5. The host: `lock`/`unlock`, `timer_start`/`timer_stop` (if configured), `turn_next`/
//!    `turn_skip` (if configured), `adjust`, `draw` (if configured), `reveal`, then every step.
//!
//! A guest action must work. A host action may answer "not now" (409: the names are drawn
//! already, that step was the last); any other refusal fails the run. The answer is the list of
//! actions that ran, or one plain sentence saying which action failed and why.

use super::super::kits::{Viewer, MADE_ID};
use super::super::{act, create, delete, join, snapshot, view_json, CreateRequest, JoinRequest, PocketError};
use super::{actions, blocks, collections};
use crate::server::AppState;
use chrono::{Duration, Utc};
use serde_json::{json, Map, Value};
use unicode_normalization::UnicodeNormalization;

/// The pretend guests' names (a draw's `apart` pairs are names, so these are unlikely to match).
const GUESTS: [&str; 3] = ["Checker A", "Checker B", "Checker C"];
/// A secret this short could match by chance (an "a" in any title), so the leak test skips it.
/// Counted in letters and digits, after spelling is evened out (see [`squash`]).
const SECRET_MIN_CHARS: usize = 4;
/// What the dry run itself writes into rows and answers (sample texts are cut to a field's max,
/// so a start of one of these is the run's own too).
const OWN_TEXTS: [&str; 4] = ["Check 1", "Check 2", "Check 3", "check guess"];

/// Runs the dry run on a throwaway pocket made from `spec`, then deletes it.
pub async fn run(state: &AppState, spec: &Value) -> Result<Vec<String>, String> {
    let mut spec = spec.clone();
    // Deleted at the end anyway; at_end also keeps the sweeper from keeping it for days
    spec["retention"] = json!("at_end");
    let req = CreateRequest { kit: MADE_ID.into(), spec: spec.clone(), owner_kwant_id: None, opens_at: None, closes_at: None, origin: None };
    let code = match create(state, req).await {
        Ok((snap, _host_key)) => snap.row.code.clone(),
        Err(e) => return Err(format!("The check couldn't make its test pocket: {}", e.message)),
    };
    let mut guard = Cleanup { state: state.clone(), code: Some(code.clone()) };
    let out = steps(state, &code, &spec).await;
    guard.code = None;
    if let Err(e) = delete(state, &code).await {
        tracing::warn!("pocket_make check: deleting the check pocket failed: {}", e.message);
    }
    out
}

/// Deletes the check pocket if the run never reached its own delete: a panic in an action, or
/// the chat call being dropped (cancelled) while it awaited.
struct Cleanup {
    state: AppState,
    code: Option<String>,
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        let Some(code) = self.code.take() else { return };
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            tracing::warn!("pocket_make check: the run stopped early and its check pocket {code} is left for the sweeper");
            return;
        };
        let state = self.state.clone();
        rt.spawn(async move {
            if let Err(e) = delete(&state, &code).await {
                tracing::warn!("pocket_make check: deleting the check pocket after an early stop failed: {}", e.message);
            }
        });
    }
}

struct Run<'a> {
    state: &'a AppState,
    code: &'a str,
    spec: &'a Value,
    guests: Vec<String>,
    done: Vec<String>,
}

impl Run<'_> {
    async fn kit_state(&self) -> Value {
        snapshot(self.state, self.code).await.ok().flatten().map(|s| s.kit_state.clone()).unwrap_or(Value::Null)
    }

    /// A guest action, which must work.
    async fn guest(&mut self, who: usize, name: &str, body: Value) -> Result<(), String> {
        let actor = Viewer::Guest(self.guests[who].clone());
        act(self.state, self.code, &actor, name, &body).await.map_err(|e| refused("a guest's", name, &body, &e))?;
        self.note(name);
        Ok(())
    }

    /// A host action: "not now" is fine (the state already moved on), anything else fails.
    async fn host(&mut self, name: &str, body: Value) -> Result<(), String> {
        match act(self.state, self.code, &Viewer::Host, name, &body).await {
            Ok(()) => {
                self.note(name);
                Ok(())
            }
            Err(e) if e.code == "not_now" => Ok(()),
            Err(e) => Err(refused("the host's", name, &body, &e)),
        }
    }

    fn note(&mut self, name: &str) {
        if !self.done.iter().any(|d| d == name) {
            self.done.push(name.to_string());
        }
    }
}

fn refused(who: &str, name: &str, body: &Value, e: &PocketError) -> String {
    let what = match body.get("collection").and_then(Value::as_str) {
        Some(c) => format!("{name} into \"{c}\""),
        None => name.to_string(),
    };
    format!("Dry run: {who} {what} was refused: {}", sentence(&e.message))
}

/// A refusal ends with a full stop, so the report reads as sentences.
fn sentence(m: &str) -> String {
    let m = m.trim();
    if m.ends_with(['.', '!', '?']) {
        m.to_string()
    } else {
        format!("{m}.")
    }
}

fn config<'a>(spec: &'a Value, name: &str) -> Option<&'a Value> {
    spec["actions"].get(name).filter(|v| v.is_object())
}

async fn steps(state: &AppState, code: &str, spec: &Value) -> Result<Vec<String>, String> {
    let max = spec["max_players"].as_u64().unwrap_or(GUESTS.len() as u64) as usize;
    let want = if config(spec, "draw").is_some() { 3 } else { 2 };
    let mut run = Run { state, code, spec, guests: Vec::new(), done: Vec::new() };
    for name in GUESTS.iter().take(want.min(max).max(1)) {
        let req = JoinRequest { name: (*name).into(), avatar: None, team: None, pin: None };
        let (player, _key) = join(state, code, req).await.map_err(|e| format!("Dry run: a pretend guest couldn't join: {}", sentence(&e.message)))?;
        run.guests.push(player.id);
    }
    run.note("join");
    fill(&mut run).await?;
    if let Some(a) = config(spec, "answer") {
        let mut body = json!({ "text": "check guess" });
        if a["collection"].as_str().and_then(|c| spec["collections"][c]["fields"].get("q")).is_some() {
            body["q"] = json!(0);
        }
        run.guest(0, "answer", body).await?;
    }
    if let Some(v) = config(spec, "vote") {
        let coll = v["collection"].as_str().unwrap_or("");
        let st = run.kit_state().await;
        let ids: Vec<String> = collections::rows(&st, coll).iter().filter_map(|r| r["id"].as_str().map(str::to_string)).collect();
        if ids.is_empty() {
            return Err(format!("Dry run: there's nothing to vote on, because nobody could put a row into \"{coll}\"."));
        }
        let ranked = v["count"].as_str() == Some("ranked");
        for who in 0..run.guests.len() {
            let body = if ranked { json!({ "ranking": ids }) } else { json!({ "pick": ids[who % ids.len()] }) };
            run.guest(who, "vote", body).await?;
        }
    }
    take_back_one(&mut run).await?;
    leak_check(&run).await?;
    host_actions(&mut run).await?;
    // Every viewer's view still builds after everything ran
    if let Ok(Some(s)) = snapshot(state, code).await {
        let now = Utc::now();
        for v in run.guests.iter().map(|g| Viewer::Guest(g.clone())).chain([Viewer::Host, Viewer::BigScreen]) {
            let _ = view_json(&s, &v, now);
        }
    }
    Ok(run.done)
}

/// Who puts into a collection: both guests, the host, or nobody (`server`: only answer writes it).
fn writers(write: &str) -> Option<bool> {
    match write {
        "guest_one" | "guest_many" => Some(true),
        "host" => Some(false),
        _ => None,
    }
}

/// The collections a `row` field of `c` points at.
fn row_targets(c: &collections::Coll) -> Vec<String> {
    c.fields.map(|f| f.values().filter(|d| d["type"] == "row").filter_map(|d| d["of"].as_str().map(str::to_string)).collect()).unwrap_or_default()
}

/// One row into every collection someone may write, a row field's target first.
async fn fill(run: &mut Run<'_>) -> Result<(), String> {
    let spec = run.spec;
    let mut todo: Vec<collections::Coll> = collections::all(spec).into_iter().filter(|c| writers(c.write).is_some()).collect();
    while !todo.is_empty() {
        let st = run.kit_state().await;
        let ready = todo.iter().position(|c| row_targets(c).iter().all(|t| !collections::rows(&st, t).is_empty()));
        let Some(i) = ready else {
            let c = &todo[0];
            let t = row_targets(c).into_iter().find(|t| collections::rows(&st, t).is_empty()).unwrap_or_default();
            return Err(format!("Dry run: \"{}\" points at \"{t}\", but nobody could put a row into \"{t}\" first.", c.name));
        };
        let c = todo.remove(i);
        let actors: Vec<Option<usize>> = if writers(c.write) == Some(true) { (0..run.guests.len()).map(Some).collect() } else { vec![None] };
        for (n, who) in actors.into_iter().enumerate() {
            let st = run.kit_state().await;
            let viewer = who.map_or(Viewer::Host, |w| Viewer::Guest(run.guests[w].clone()));
            let values = sample(spec, &c, &st, &viewer, n)?;
            let body = json!({ "collection": c.name, "values": values });
            match who {
                Some(w) => run.guest(w, "put", body).await?,
                None => {
                    act(run.state, run.code, &Viewer::Host, "put", &body).await.map_err(|e| refused("the host's", "put", &body, &e))?;
                    run.note("put");
                }
            }
        }
    }
    Ok(())
}

/// Sample values for every field of `c`, as `viewer` would send them.
fn sample(spec: &Value, c: &collections::Coll, st: &Value, viewer: &Viewer, n: usize) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    let now = Utc::now();
    for (f, def) in c.fields.into_iter().flatten() {
        let v = match def["type"].as_str().unwrap_or("") {
            "text" => {
                let max = def["max"].as_u64().unwrap_or(1) as usize;
                json!(format!("Check {}", n + 1).chars().take(max).collect::<String>())
            }
            "int" => {
                let (min, max) = (def["min"].as_i64().unwrap_or(0), def["max"].as_i64().unwrap_or(0));
                json!(0i64.clamp(min, max))
            }
            "choice" => def["of"].get(n % def["of"].as_array().map_or(1, |a| a.len().max(1))).cloned().unwrap_or(Value::Null),
            "bool" => json!(n.is_multiple_of(2)),
            "time" => json!((now + Duration::days(1)).format("%Y-%m-%d").to_string()),
            "row" => {
                let target = def["of"].as_str().and_then(|t| collections::find(spec, t));
                let seen = target.and_then(|t| match collections::part(&t, st, viewer, collections::revealed(spec, st, now)) {
                    collections::Part::Rows { rows, .. } => rows.first().and_then(|r| r["id"].as_str().map(str::to_string)),
                    _ => None,
                });
                match seen {
                    Some(id) => json!(id),
                    None => {
                        let t = def["of"].as_str().unwrap_or("");
                        return Err(format!("Dry run: field \"{f}\" of \"{}\" points at \"{t}\", but whoever writes \"{}\" can't see any row of \"{t}\".", c.name, c.name));
                    }
                }
            }
            _ => Value::Null,
        };
        out.insert(f.clone(), v);
    }
    Ok(out)
}

/// The first guest puts one more row into a guest collection (or replaces its one row) and takes it back.
async fn take_back_one(run: &mut Run<'_>) -> Result<(), String> {
    let vote_coll = config(run.spec, "vote").and_then(|v| v["collection"].as_str());
    let all = collections::all(run.spec);
    let mut guest_colls: Vec<&collections::Coll> = all.iter().filter(|c| writers(c.write) == Some(true)).collect();
    // Taking back an option guests voted for is allowed, but another collection says more
    guest_colls.sort_by_key(|c| Some(c.name) == vote_coll);
    let Some(c) = guest_colls.first() else { return Ok(()) };
    let me = run.guests[0].clone();
    let mine = |st: &Value| -> Option<String> {
        collections::rows(st, c.name).iter().rev().find(|r| r["owner"].as_str() == Some(me.as_str())).and_then(|r| r["id"].as_str().map(str::to_string))
    };
    let st = run.kit_state().await;
    let mine_before = collections::rows(&st, c.name).iter().filter(|r| r["owner"].as_str() == Some(me.as_str())).count();
    if c.write == "guest_one" || mine_before < c.max_per_guest {
        let values = sample(run.spec, c, &st, &Viewer::Guest(me.clone()), 2)?;
        run.guest(0, "put", json!({ "collection": c.name, "values": values })).await?;
    }
    let st = run.kit_state().await;
    let Some(id) = mine(&st) else { return Ok(()) };
    run.guest(0, "take_back", json!({ "collection": c.name, "id": id })).await?;
    if c.write == "guest_one" {
        // Put the one row back, so the host's steps still find something
        let st = run.kit_state().await;
        let values = sample(run.spec, c, &st, &Viewer::Guest(me.clone()), 0)?;
        run.guest(0, "put", json!({ "collection": c.name, "values": values })).await?;
    }
    Ok(())
}

/// A text with its spelling evened out for the leak test: NFKC, lower case, letters and digits
/// only, so "Moby-Dick", "moby  dick", "MOBY_DICK" and "Ｍoby Dick" are all "mobydick".
fn squash(s: &str) -> String {
    s.nfkc().flat_map(char::to_lowercase).filter(|c| c.is_alphanumeric()).collect()
}

/// Each secret item's texts (the text and the other spellings), squashed, long enough to test.
fn secret_texts(spec: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for g in spec["secrets"].as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default() {
        for item in actions::group(spec, &g) {
            for t in std::iter::once(item.text).chain(item.accept) {
                let t = squash(&t);
                if t.chars().count() >= SECRET_MIN_CHARS {
                    out.push((g.clone(), t));
                }
            }
        }
    }
    out
}

/// The texts the spec itself shows before any reveal: the title, words, step lines and the screens.
fn shown_texts(spec: &Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    if let Some(t) = spec["title"].as_str() {
        out.push(("the title".into(), t.to_string()));
    }
    for (k, w) in spec["words"].as_object().into_iter().flatten() {
        if let Some(w) = w.as_str() {
            out.push((format!("word \"{k}\""), w.to_string()));
        }
    }
    for (i, s) in spec["steps"].as_array().into_iter().flatten().enumerate() {
        if let Some(say) = s["say"].as_str() {
            out.push((format!("step {}", i + 1), say.to_string()));
        }
    }
    out.extend(blocks::texts(spec).into_iter().map(|t| ("the screens".to_string(), t)));
    out
}

/// No secret is in any viewer's view, or in a text the spec shows, before the reveal.
async fn leak_check(run: &Run<'_>) -> Result<(), String> {
    let secrets = secret_texts(run.spec);
    if secrets.is_empty() {
        return Ok(());
    }
    for (place, text) in shown_texts(run.spec) {
        let flat = squash(&text);
        if let Some((g, _)) = secrets.iter().find(|(_, s)| flat.contains(s.as_str())) {
            return Err(format!("A secret from \"{g}\" is written in {place}, so guests would see it before the reveal. Keep secrets only under secrets."));
        }
    }
    let Ok(Some(s)) = snapshot(run.state, run.code).await else { return Ok(()) };
    let now = Utc::now();
    let viewers = run.guests.iter().map(|g| ("a guest's phone", Viewer::Guest(g.clone()))).chain([("the host's remote", Viewer::Host), ("the big screen", Viewer::BigScreen)]);
    for (who, v) in viewers {
        if let Some(g) = leaked_in(&view_json(&s, &v, now), &secrets) {
            return Err(format!("Dry run: a secret from \"{g}\" shows on {who} before the reveal."));
        }
    }
    Ok(())
}

/// The group of the first secret found in a view's texts. Only values are read (a key such as
/// "name" or "vote" is the page's, not something a guest reads), and the texts the dry run wrote
/// itself (its guests' names and sample rows) are skipped.
fn leaked_in<'a>(view: &Value, secrets: &'a [(String, String)]) -> Option<&'a str> {
    match view {
        Value::String(t) => {
            let own = !t.is_empty() && GUESTS.iter().chain(OWN_TEXTS.iter()).any(|o| o.starts_with(t.as_str()));
            if own {
                return None;
            }
            let flat = squash(t);
            secrets.iter().find(|(_, s)| flat.contains(s.as_str())).map(|(g, _)| g.as_str())
        }
        Value::Array(a) => a.iter().find_map(|v| leaked_in(v, secrets)),
        Value::Object(o) => o.values().find_map(|v| leaked_in(v, secrets)),
        _ => None,
    }
}

async fn host_actions(run: &mut Run<'_>) -> Result<(), String> {
    let spec = run.spec;
    let first = collections::all(spec).into_iter().find(|c| writers(c.write) == Some(true)).map(|c| c.name.to_string());
    if let Some(c) = &first {
        run.host("lock", json!({ "collection": c })).await?;
        run.host("unlock", json!({ "collection": c })).await?;
    }
    if config(spec, "vote").is_some() {
        run.host("lock", json!({ "vote": true })).await?;
        run.host("unlock", json!({ "vote": true })).await?;
    }
    if config(spec, "timer").is_some() {
        let target = match &first {
            Some(c) => json!({ "collection": c }),
            None => json!({ "vote": true }),
        };
        run.host("timer_start", target).await?;
        run.host("timer_stop", json!({})).await?;
    }
    if config(spec, "turns").is_some() {
        run.host("turn_next", json!({})).await?;
        run.host("turn_skip", json!({})).await?;
    }
    let player = run.guests[0].clone();
    run.host("adjust", json!({ "player": player, "points": 1 })).await?;
    if config(spec, "draw").is_some() {
        run.host("draw", json!({})).await?;
    }
    let after_reveal = collections::all(spec).iter().any(|c| c.read == "after_reveal");
    if config(spec, "reveal").is_some() || config(spec, "answer").is_some() || after_reveal || spec["secrets"].as_object().is_some_and(|s| !s.is_empty()) {
        run.host("reveal", json!({})).await?;
    }
    for _ in spec["steps"].as_array().into_iter().flatten() {
        run.host("step", json!({})).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secrets(texts: &[&str]) -> Vec<(String, String)> {
        texts.iter().map(|t| ("answers".to_string(), squash(t))).collect()
    }

    #[test]
    fn other_spellings_of_a_secret_are_the_same_secret() {
        for t in ["Moby-Dick", "moby  dick", "MOBY_DICK", "Ｍoby Dick", "moby.dick!"] {
            assert_eq!(squash(t), "mobydick", "{t:?}");
        }
        let view = json!({"rows": [{"values": {"title": "I think Moby-Dick"}}]});
        assert_eq!(leaked_in(&view, &secrets(&["Moby Dick"])), Some("answers"));
    }

    #[test]
    fn keys_and_the_runs_own_texts_are_not_leaks() {
        // QA F2: a secret that is also a key, a guest's name or a sample text
        let view = json!({
            "name": "Checker A", "vote": {"open": true}, "viewer": "guest",
            "rows": [{"values": {"title": "Check 1", "text": "check guess", "short": "Chec"}}]
        });
        for secret in ["name", "vote", "open", "rows", "check", "Checker", "guess", "check guess"] {
            assert_eq!(leaked_in(&view, &secrets(&[secret])), None, "{secret:?}");
        }
    }

    #[test]
    fn a_secret_in_any_value_is_found_at_any_depth() {
        let view = json!({"a": [{"b": {"c": ["x", "the answer is EMMA"]}}], "n": 4});
        assert_eq!(leaked_in(&view, &secrets(&["Emma"])), Some("answers"));
        assert_eq!(leaked_in(&view, &secrets(&["Persuasion"])), None);
    }
}
