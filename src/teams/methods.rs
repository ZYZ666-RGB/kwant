//! Frameworks (Dev mode frameworks, df2): how a coding team builds, as a method pack.
//!
//! ```text
//! packs/methods/<id>/method.json      the Framework: roles (hats), stages, tracks, source
//! packs/methods/<id>/stages/*.md      each stage's short instructions (at most 6 KB each)
//! packs/methods/<id>/README.md        what it is, for people (optional)
//! ```
//!
//! A Framework never makes a team (packs do that); it layers onto one. Roles are hats the team's
//! existing bots wear ([`hats`]), so nothing here creates a bot. kwant default is method #1 and
//! is the Coding pack's own wording: choosing it changes nothing. Nothing runs the stages yet
//! (the stage engine is df3), and nothing in a prompt reads them.
//!
//! [`check_files`] refuses what a Framework may not be: a stage worn by an unknown role, stage
//! text over 6 KB, a track naming an unknown stage, a gate other than auto/lead/person, a source
//! without its license or attribution, a name starting with "BMad" on kwant's own method, or a
//! telemetry switch that isn't set to off. The built-ins (`packs/methods/`, embedded by
//! build.rs) and `kwnt pack check` both go through it.

use super::templates::PackFiles;
use super::{packs, presets};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;

include!(concat!(env!("OUT_DIR"), "/builtin_methods.rs"));

/// The file that makes a folder a Framework.
pub const METHOD_FILE: &str = "method.json";
/// The method format this build reads.
pub const SCHEMA_VERSION: u64 = 1;
/// One stage's instructions, in bytes (plan decision 7: the stage-text slot is 6 KB).
pub const MAX_STAGE_TEXT_BYTES: usize = 6 * 1024;
pub const MAX_ROLES: usize = 12;
pub const MAX_STAGES: usize = 20;
pub const MAX_NAME_CHARS: usize = 40;
/// Who lets a stage's work go on: nobody (`auto`), the team's lead, or the person.
pub const GATES: [&str; 3] = ["auto", "lead", "person"];
/// How often a team stops for the person: at every `person` gate, only before building, never.
pub const STOP_MODES: [&str; 3] = ["every", "before_build", "never"];
pub const DEFAULT_STOP_MODE: &str = "before_build";
/// kwant default: every team has it until the person picks another.
pub const DEFAULT_ID: &str = "kwant";
/// A role hint that means "the team's lead", not a preset.
pub const LEAD_HINT: &str = "lead";

/// Which bots wear a role: a preset id (`"qa"`), several (`["frontend", "backend"]`), or `"lead"`.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(untagged)]
pub enum PresetHint {
    One(String),
    Any(Vec<String>),
}

impl PresetHint {
    pub fn ids(&self) -> Vec<&str> {
        match self {
            PresetHint::One(s) => vec![s.as_str()],
            PresetHint::Any(v) => v.iter().map(String::as_str).collect(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Role {
    pub role_id: String,
    pub label: String,
    pub preset_hint: PresetHint,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Stage {
    pub id: String,
    pub label: String,
    pub role_id: String,
    /// Where the stage's file goes in the repo, in the Framework's own layout; `null` for none.
    pub artifact_path: Option<String>,
    /// The stage's instructions, a file in the method folder.
    pub text_file: String,
    /// Templates and checklists in the method folder the stage may read on demand.
    #[serde(default)]
    pub reads: Vec<String>,
    pub gate: String,
    /// `text_file`'s contents, read at check time.
    #[serde(skip_deserializing)]
    pub text: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Tracks {
    /// Every step, in order.
    pub all: Vec<String>,
    /// The short path for small changes; `null` when the Framework has one path.
    pub fewer: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub repo: String,
    /// The pinned release and commit. Empty only on a Framework that isn't available yet.
    pub version: String,
    pub commit: String,
    pub license: String,
    /// Who made it, as the source line says it ("BMad Code, LLC").
    pub attribution: String,
    #[serde(default)]
    pub trademark_note: String,
    /// Environment set on every run so the Framework's tools send nothing (df0 result 5).
    #[serde(default)]
    pub telemetry_off_env: BTreeMap<String, Value>,
}

/// `method.json` as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MethodFile {
    /// Checked on the raw JSON first, so a newer method gets a plain message.
    #[allow(dead_code)]
    schema_version: u64,
    id: String,
    name: String,
    best_for: String,
    roles: Vec<Role>,
    stages: Vec<Stage>,
    tracks: Tracks,
    #[serde(default)]
    detect: Vec<String>,
    files_line: String,
    source: Option<Source>,
    cost_line: Option<String>,
    available: bool,
}

/// A checked Framework.
#[derive(Debug, Clone, PartialEq)]
pub struct Method {
    pub id: String,
    pub name: String,
    pub best_for: String,
    pub roles: Vec<Role>,
    pub stages: Vec<Stage>,
    pub tracks: Tracks,
    pub detect: Vec<String>,
    pub files_line: String,
    pub source: Option<Source>,
    pub cost_line: Option<String>,
    pub available: bool,
    pub readme: String,
}

/// One Framework as `GET /api/frameworks` serves it (design item 3).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Card {
    pub id: String,
    pub name: String,
    pub available: bool,
    pub best_for: String,
    pub steps: Vec<Step>,
    /// The short path's step ids; `null` when there is one path.
    pub short_steps: Option<Vec<String>>,
    pub roles: Vec<RoleLabel>,
    pub files_line: String,
    pub source_line: Option<String>,
    /// `null` shows "Not measured yet".
    pub cost_line: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Step {
    pub id: String,
    pub label: String,
    pub role_id: String,
    /// The stage's gate is the person's.
    pub asks_person: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RoleLabel {
    pub role_id: String,
    pub label: String,
}

/// A bot of the team and the roles it wears (design item 1).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Hat {
    pub bot_id: String,
    pub role_ids: Vec<String>,
}

/// A role no bot of the team was made for; the lead covers it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MissingRole {
    pub role_id: String,
    pub label: String,
    pub covered_by_bot_id: String,
}

impl Method {
    pub fn card(&self) -> Card {
        let by_id = |id: &str| self.stages.iter().find(|s| s.id == id);
        Card {
            id: self.id.clone(),
            name: self.name.clone(),
            available: self.available,
            best_for: self.best_for.clone(),
            steps: self
                .tracks
                .all
                .iter()
                .filter_map(|id| by_id(id))
                .map(|s| Step { id: s.id.clone(), label: s.label.clone(), role_id: s.role_id.clone(), asks_person: s.gate == "person" })
                .collect(),
            short_steps: self.tracks.fewer.clone(),
            roles: self.roles.iter().map(|r| RoleLabel { role_id: r.role_id.clone(), label: r.label.clone() }).collect(),
            files_line: self.files_line.clone(),
            source_line: Some(self.source_line()),
            cost_line: self.cost_line.clone(),
        }
    }

    /// "Made by kwant" for kwant's own; otherwise what it is compatible with, who made it, its
    /// license, and that kwant is not affiliated (df0 result 4: no logos, never "official").
    pub fn source_line(&self) -> String {
        match &self.source {
            None => "Made by kwant".into(),
            Some(s) => {
                let version = if s.version.trim().is_empty() { String::new() } else { format!(" {}", s.version.trim()) };
                format!("Compatible with {}{version} · by {} · {} · kwant is not affiliated", self.name, s.attribution.trim(), s.license.trim())
            }
        }
    }
}

/// The built-in Frameworks, in picker order (kwant default first). Each passed [`check_files`];
/// a built-in that doesn't is a build bug, caught by the tests.
pub fn builtin() -> &'static [Method] {
    static ALL: OnceLock<Vec<Method>> = OnceLock::new();
    ALL.get_or_init(|| {
        BUILTIN_METHODS
            .iter()
            .map(|(id, files)| {
                let files: BTreeMap<String, Vec<u8>> = files.iter().map(|(p, b)| (p.to_string(), b.to_vec())).collect();
                let m = check_files(&files).unwrap_or_else(|p| panic!("built-in Framework {id} fails its check: {p:?}"));
                assert_eq!(m.id, *id, "packs/methods/{id}/method.json has id {}", m.id);
                m
            })
            .collect()
    })
}

pub fn get(id: &str) -> Option<&'static Method> {
    builtin().iter().find(|m| m.id == id)
}

/// Why `id` can't be a team's or a space's Framework, in words for the person; `None` when it can.
pub fn refuse_id(id: &str) -> Option<String> {
    let names = || builtin().iter().filter(|m| m.available).map(|m| format!("{} ({})", m.id, m.name)).collect::<Vec<_>>().join(", ");
    match get(id) {
        None => Some(format!("There's no Framework called {id:?}. Pick one of: {}.", names())),
        Some(m) if !m.available => Some(format!("{} isn't available yet. Pick one of: {}.", m.name, names())),
        Some(_) => None,
    }
}

/// Why `mode` can't be a team's stop choice; `None` when it can.
pub fn refuse_stop_mode(mode: &str) -> Option<String> {
    (!STOP_MODES.contains(&mode)).then(|| format!("stop_mode {mode:?} must be \"every\", \"before_build\" or \"never\"."))
}

/// Which roles each bot of a team wears under `method`, and the roles no bot was made for.
/// `members` are (bot id, title), the lead included. The lead wears `lead` roles; any other role
/// is worn by every member whose title is one of its presets' titles. A role nobody wears is
/// missing, and the lead covers it (plan decision 2: roles are hats, not new bots).
pub fn hats(method: &Method, lead_id: &str, members: &[(String, String)]) -> (Vec<Hat>, Vec<MissingRole>) {
    let mut order: Vec<&str> = vec![lead_id];
    for (id, _) in members {
        if !order.contains(&id.as_str()) {
            order.push(id);
        }
    }
    let title_of = |id: &str| members.iter().find(|(m, _)| m == id).map(|(_, t)| t.trim()).unwrap_or("");
    let mut worn: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let mut missing = Vec::new();
    for role in &method.roles {
        let hints = role.preset_hint.ids();
        let wearers: Vec<&str> = if hints.contains(&LEAD_HINT) {
            vec![lead_id]
        } else {
            let titles: Vec<&str> = hints.iter().filter_map(|h| presets::get(h)).map(|p| p.title.as_str()).collect();
            order.iter().copied().filter(|id| titles.iter().any(|t| t.eq_ignore_ascii_case(title_of(id)))).collect()
        };
        if wearers.is_empty() {
            missing.push(MissingRole { role_id: role.role_id.clone(), label: role.label.clone(), covered_by_bot_id: lead_id.to_string() });
            worn.entry(lead_id).or_default().push(role.role_id.clone());
        } else {
            for w in wearers {
                worn.entry(w).or_default().push(role.role_id.clone());
            }
        }
    }
    let hats = order.into_iter().map(|id| Hat { bot_id: id.to_string(), role_ids: worn.remove(id).unwrap_or_default() }).collect();
    (hats, missing)
}

/// Reads a Framework folder from disk and checks it (hidden entries skipped, links refused).
pub fn check_dir(dir: &Path) -> Result<Method, Vec<String>> {
    let mut files = BTreeMap::new();
    let mut problems = Vec::new();
    if !dir.is_dir() {
        return Err(vec![format!("{} is not a folder", dir.display())]);
    }
    packs::read_dir_into(dir, dir, &mut files, &mut problems);
    if !problems.is_empty() {
        return Err(problems.into_iter().map(|p| p.replace("in the pack", "in the Framework").replace("a pack holds", "a Framework holds")).collect());
    }
    check_files(&files)
}

/// What `kwnt pack check <dir>` prints for a Framework folder, and whether it passed.
pub fn check_report(dir: &Path) -> (Vec<String>, bool) {
    match check_dir(dir) {
        Ok(m) => {
            let line = if m.available {
                format!(
                    "ok: Framework {} ({}): {} role{}, {} stage{}, {}",
                    m.id,
                    m.name,
                    m.roles.len(),
                    if m.roles.len() == 1 { "" } else { "s" },
                    m.stages.len(),
                    if m.stages.len() == 1 { "" } else { "s" },
                    if m.tracks.fewer.is_some() { "two paths" } else { "one path" }
                )
            } else {
                format!("ok: Framework {} ({}): not available yet", m.id, m.name)
            };
            (vec![line], true)
        }
        Err(problems) => {
            let mut lines: Vec<String> = problems.into_iter().map(|p| format!("problem: {p}")).collect();
            lines.push(format!("{} problem{}; the Framework can't be used until they are fixed", lines.len(), if lines.len() == 1 { "" } else { "s" }));
            (lines, false)
        }
    }
}

/// A path inside the method folder or the repo: relative, `/`-separated, no `..`, no hidden part.
fn plain_relative(path: &str) -> bool {
    !path.trim().is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains(':')
        && path.split('/').filter(|s| !s.is_empty()).all(|s| s != ".." && s != ".")
}

/// Whether `value` turns `key` off. A switch that disables (`DO_NOT_TRACK`, `*DISABLE*`,
/// `*OPT_OUT`) is off at `1`/`true`; any other (`OPENSPEC_TELEMETRY`) at `0`/`false`/`off`.
fn telemetry_off(key: &str, value: &Value) -> bool {
    let Value::String(v) = value else { return false };
    let v = v.trim().to_ascii_lowercase();
    let k = key.to_ascii_uppercase();
    if k == "DO_NOT_TRACK" || k.contains("DISABLE") || k.ends_with("OPT_OUT") || k.ends_with("OPTOUT") {
        matches!(v.as_str(), "1" | "true")
    } else {
        matches!(v.as_str(), "0" | "false" | "off")
    }
}

fn env_name(key: &str) -> bool {
    let mut chars = key.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_uppercase()) && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// Checks a Framework given as its files (path in the folder -> bytes). Every problem is one plain
/// line; the Framework is refused if there is any.
pub fn check_files(files: &BTreeMap<String, Vec<u8>>) -> Result<Method, Vec<String>> {
    let mut p = Vec::new();
    let mut texts: BTreeMap<&str, &str> = BTreeMap::new();
    for (path, bytes) in files {
        if path.split('/').any(|seg| seg.starts_with('.')) {
            continue;
        }
        if bytes.len() > packs::MAX_FILE_BYTES {
            p.push(format!("{path} is over {} KB", packs::MAX_FILE_BYTES / 1024));
            continue;
        }
        let Ok(text) = std::str::from_utf8(bytes) else {
            p.push(format!("{path} is not UTF-8 text"));
            continue;
        };
        if path != METHOD_FILE && crate::import::scrub::scrub_text(text).1 > 0 {
            p.push(format!("{path} has what looks like a key, token or password; take it out"));
        }
        texts.insert(path.as_str(), text);
    }
    let Some(method_json) = texts.get(METHOD_FILE).copied() else {
        p.push(format!("{METHOD_FILE} is missing"));
        return Err(p);
    };
    let mut raw: Value = match serde_json::from_str(method_json) {
        Ok(v) => v,
        Err(e) => {
            p.push(format!("{METHOD_FILE} is not valid JSON: {e}"));
            return Err(p);
        }
    };
    if !raw.is_object() {
        p.push(format!("{METHOD_FILE} must be a JSON object"));
        return Err(p);
    }
    let mut shared = Vec::new();
    packs::strip_forbidden(&mut raw, "", &mut shared);
    packs::secrets_in(&raw, "", &mut shared);
    p.extend(shared.into_iter().map(|l| l.replace("pack.json:", "method.json:").replace("a pack can't", "a Framework can't")));
    match raw.get("schema_version") {
        Some(Value::Number(n)) if n.as_u64() == Some(SCHEMA_VERSION) => {}
        Some(v) => {
            p.push(format!("{METHOD_FILE}: schema_version is {v}; this kwant reads schema_version {SCHEMA_VERSION}"));
            return Err(p);
        }
        None => {
            p.push(format!("{METHOD_FILE}: schema_version is missing; set it to {SCHEMA_VERSION}"));
            return Err(p);
        }
    }
    let file: MethodFile = match serde_json::from_value(raw) {
        Ok(f) => f,
        Err(e) => {
            p.push(format!("{METHOD_FILE}: {e}"));
            return Err(p);
        }
    };

    // The Framework.
    if !packs::valid_id(&file.id) {
        p.push(format!("id {:?} must be a slug: a-z, 0-9 and -", file.id));
    }
    for (what, v) in [("name", &file.name), ("best_for", &file.best_for), ("files_line", &file.files_line)] {
        if v.trim().is_empty() {
            p.push(format!("{what} is empty"));
        }
    }
    if file.name.chars().count() > MAX_NAME_CHARS {
        p.push(format!("name is over {MAX_NAME_CHARS} characters"));
    }
    if file.cost_line.as_deref().is_some_and(|c| c.trim().is_empty()) {
        p.push("cost_line is empty; leave it null until there are real numbers".into());
    }
    // df0 result 4: kwant never names anything of its own "BMad…". Only a Framework that says
    // where it comes from may carry an outside name.
    if file.source.is_none() && file.name.trim().to_ascii_lowercase().replace(' ', "").starts_with("bmad") {
        p.push(format!("name {:?} starts with BMad, but source is null: a method of kwant's own can't use BMad's name; set source to the upstream repo, license and attribution", file.name));
    }

    // Roles.
    if file.roles.len() > MAX_ROLES {
        p.push(format!("more than {MAX_ROLES} roles"));
    }
    let mut role_ids = HashSet::new();
    for r in &file.roles {
        if !packs::valid_id(&r.role_id) {
            p.push(format!("role id {:?} must be a slug: a-z, 0-9 and -", r.role_id));
        }
        if !role_ids.insert(r.role_id.as_str()) {
            p.push(format!("two roles have the id {}", r.role_id));
        }
        if r.label.trim().is_empty() {
            p.push(format!("role {}: label is empty", r.role_id));
        }
        let hints = r.preset_hint.ids();
        if hints.is_empty() {
            p.push(format!("role {}: preset_hint names no preset", r.role_id));
        }
        for h in hints {
            if h != LEAD_HINT && presets::get(h).is_none() {
                p.push(format!("role {}: preset_hint {h:?} is not \"lead\" or a known preset", r.role_id));
            }
        }
    }

    // Stages.
    if file.stages.len() > MAX_STAGES {
        p.push(format!("more than {MAX_STAGES} stages"));
    }
    let mut stage_ids = HashSet::new();
    let mut stages = Vec::new();
    for s in &file.stages {
        if !packs::valid_id(&s.id) {
            p.push(format!("stage id {:?} must be a slug: a-z, 0-9 and -", s.id));
        }
        if !stage_ids.insert(s.id.as_str()) {
            p.push(format!("two stages have the id {}", s.id));
        }
        if s.label.trim().is_empty() {
            p.push(format!("stage {}: label is empty", s.id));
        }
        if !role_ids.contains(s.role_id.as_str()) {
            p.push(format!("stage {}: role {:?} isn't one of this Framework's roles", s.id, s.role_id));
        }
        if !GATES.contains(&s.gate.as_str()) {
            p.push(format!("stage {}: gate {:?} must be \"auto\", \"lead\" or \"person\"", s.id, s.gate));
        }
        if let Some(a) = &s.artifact_path {
            if !plain_relative(a) {
                p.push(format!("stage {}: artifact_path {a:?} must be a relative path in the repo, without ..", s.id));
            }
        }
        let mut text = String::new();
        if !plain_relative(&s.text_file) {
            p.push(format!("stage {}: text_file {:?} must be a relative path in the Framework folder", s.id, s.text_file));
        } else {
            match (texts.get(s.text_file.as_str()), files.get(&s.text_file)) {
                (Some(t), _) => {
                    if t.len() > MAX_STAGE_TEXT_BYTES {
                        p.push(format!("stage {}: {} is {} bytes; a stage's text is at most {} KB", s.id, s.text_file, t.len(), MAX_STAGE_TEXT_BYTES / 1024));
                    } else if t.trim().is_empty() {
                        p.push(format!("stage {}: {} is empty", s.id, s.text_file));
                    }
                    text = t.to_string();
                }
                // Over the file limit or not text: already said above
                (None, Some(_)) => {}
                (None, None) => p.push(format!("stage {}: text_file {} isn't in the Framework folder", s.id, s.text_file)),
            }
        }
        for r in &s.reads {
            if !plain_relative(r) || !files.contains_key(r) {
                p.push(format!("stage {}: reads {r:?}, which isn't in the Framework folder", s.id));
            }
        }
        stages.push(Stage { text, ..s.clone() });
    }

    // Tracks.
    for (name, list) in [("all", Some(&file.tracks.all)), ("fewer", file.tracks.fewer.as_ref())] {
        let Some(list) = list else { continue };
        let mut seen = HashSet::new();
        for id in list {
            if !stage_ids.contains(id.as_str()) {
                p.push(format!("track {name} names {id:?}, which isn't a stage"));
            } else if !seen.insert(id.as_str()) {
                p.push(format!("track {name} names {id} twice"));
            }
        }
    }
    if let Some(fewer) = &file.tracks.fewer {
        if fewer.is_empty() {
            p.push("track fewer is empty; set it to null for a Framework with one path".into());
        }
        for id in fewer {
            if stage_ids.contains(id.as_str()) && !file.tracks.all.contains(id) {
                p.push(format!("track fewer names {id}, which track all doesn't"));
            }
        }
    }
    if file.available && (file.roles.is_empty() || file.stages.is_empty() || file.tracks.all.is_empty()) {
        p.push("an available Framework needs roles, stages and a track all".into());
    }

    // Detect markers.
    for d in &file.detect {
        if !plain_relative(d) {
            p.push(format!("detect {d:?} must be a relative path in the repo, without .."));
        }
    }

    // Source.
    if let Some(src) = &file.source {
        if src.license.trim().is_empty() {
            p.push("source has no license; say which license the upstream Framework uses".into());
        }
        if src.attribution.trim().is_empty() {
            p.push("source has no attribution; say who made the upstream Framework".into());
        }
        if !src.repo.starts_with("https://") {
            p.push(format!("source repo {:?} must be an https:// link", src.repo));
        }
        if file.available && (src.version.trim().is_empty() || src.commit.trim().is_empty()) {
            p.push("an available Framework is pinned: set source version and commit".into());
        }
        for (k, v) in &src.telemetry_off_env {
            if !env_name(k) {
                p.push(format!("source telemetry_off_env {k:?} isn't an environment variable name (A-Z, 0-9 and _)"));
            } else if !telemetry_off(k, v) {
                p.push(format!("source telemetry_off_env {k} is {v}, which doesn't turn it off"));
            }
        }
    }

    if !p.is_empty() {
        return Err(p);
    }
    Ok(Method {
        id: file.id,
        name: file.name.trim().to_string(),
        best_for: file.best_for.trim().to_string(),
        roles: file.roles,
        stages,
        tracks: file.tracks,
        detect: file.detect,
        files_line: file.files_line.trim().to_string(),
        source: file.source,
        cost_line: file.cost_line,
        available: file.available,
        readme: texts.get("README.md").map(|t| t.to_string()).unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests;
