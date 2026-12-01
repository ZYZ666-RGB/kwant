use super::*;
use serde_json::json;

/// A small valid Framework, as files, for the refusal tests to break one rule at a time.
fn good() -> (Value, BTreeMap<String, Vec<u8>>) {
    let method = json!({
        "schema_version": 1,
        "id": "sample",
        "name": "Sample",
        "best_for": "Testing.",
        "roles": [
            { "role_id": "lead", "label": "Lead", "preset_hint": "lead" },
            { "role_id": "dev", "label": "Developer", "preset_hint": ["frontend", "backend"] },
            { "role_id": "qa", "label": "QA", "preset_hint": "qa" }
        ],
        "stages": [
            { "id": "plan", "label": "Plan", "role_id": "lead", "artifact_path": "docs/plan.md", "text_file": "stages/plan.md", "reads": ["templates/plan.md"], "gate": "person" },
            { "id": "build", "label": "Build", "role_id": "dev", "artifact_path": null, "text_file": "stages/build.md", "reads": [], "gate": "auto" },
            { "id": "review", "label": "Review", "role_id": "qa", "artifact_path": null, "text_file": "stages/review.md", "reads": [], "gate": "lead" }
        ],
        "tracks": { "all": ["plan", "build", "review"], "fewer": ["build"] },
        "detect": ["docs/"],
        "files_line": "Writes docs/plan.md.",
        "source": {
            "repo": "https://example.com/sample",
            "version": "v1.0.0",
            "commit": "0123456789abcdef",
            "license": "MIT",
            "attribution": "Sample Co",
            "trademark_note": "",
            "telemetry_off_env": { "DO_NOT_TRACK": "1", "SAMPLE_TELEMETRY": "0" }
        },
        "cost_line": null,
        "available": true
    });
    let mut files = BTreeMap::new();
    files.insert("stages/plan.md".into(), b"Write a short plan.".to_vec());
    files.insert("stages/build.md".into(), b"Build it.".to_vec());
    files.insert("stages/review.md".into(), b"Review it.".to_vec());
    files.insert("templates/plan.md".into(), b"# Plan".to_vec());
    (method, files)
}

fn check(method: &Value, files: &BTreeMap<String, Vec<u8>>) -> Result<Method, Vec<String>> {
    let mut files = files.clone();
    files.insert(METHOD_FILE.into(), serde_json::to_vec_pretty(method).unwrap());
    check_files(&files)
}

/// Breaks the good Framework with `edit` and asserts it is refused with a line containing `says`.
fn refused(edit: impl FnOnce(&mut Value, &mut BTreeMap<String, Vec<u8>>), says: &str) -> Vec<String> {
    let (mut m, mut f) = good();
    edit(&mut m, &mut f);
    let problems = check(&m, &f).expect_err("the Framework should be refused");
    assert!(problems.iter().any(|p| p.contains(says)), "expected a problem saying {says:?}, got {problems:?}");
    problems
}

#[test]
fn the_sample_passes() {
    let (m, f) = good();
    let method = check(&m, &f).unwrap();
    assert_eq!(method.stages[0].text, "Write a short plan.");
    assert_eq!(method.source_line(), "Compatible with Sample v1.0.0 · by Sample Co · MIT · kwant is not affiliated");
}

// One test per refusal the brief names (df2 item 3).

#[test]
fn refuses_a_stage_worn_by_an_unknown_role() {
    refused(|m, _| m["stages"][1]["role_id"] = json!("architect"), "stage build: role \"architect\" isn't one of this Framework's roles");
}

#[test]
fn refuses_stage_text_over_6_kb() {
    refused(|_, f| drop(f.insert("stages/build.md".into(), vec![b'a'; MAX_STAGE_TEXT_BYTES + 1])), "a stage's text is at most 6 KB");
    // Exactly 6 KB is fine
    let (m, mut f) = good();
    f.insert("stages/build.md".into(), vec![b'a'; MAX_STAGE_TEXT_BYTES]);
    check(&m, &f).unwrap();
}

#[test]
fn refuses_a_track_naming_an_unknown_stage() {
    refused(|m, _| m["tracks"]["all"] = json!(["plan", "ship"]), "track all names \"ship\", which isn't a stage");
    refused(|m, _| m["tracks"]["fewer"] = json!(["deploy"]), "track fewer names \"deploy\", which isn't a stage");
}

#[test]
fn refuses_a_gate_that_isnt_one_of_the_three() {
    refused(|m, _| m["stages"][0]["gate"] = json!("manager"), "gate \"manager\" must be \"auto\", \"lead\" or \"person\"");
}

#[test]
fn refuses_a_source_without_license_or_attribution() {
    refused(|m, _| m["source"]["license"] = json!(""), "source has no license");
    refused(|m, _| m["source"]["attribution"] = json!("  "), "source has no attribution");
    // Leaving the field out is refused too (it is required)
    refused(|m, _| drop(m["source"].as_object_mut().unwrap().remove("license")), "missing field `license`");
}

#[test]
fn refuses_a_bmad_name_without_a_source() {
    refused(
        |m, _| {
            m["name"] = json!("BMad-style planning");
            m["source"] = Value::Null;
        },
        "starts with BMad, but source is null",
    );
    refused(
        |m, _| {
            m["name"] = json!("bmad method");
            m["source"] = Value::Null;
        },
        "starts with BMad",
    );
    // With a source saying where it comes from, the name is allowed
    let (mut m, f) = good();
    m["name"] = json!("BMad Method");
    let method = check(&m, &f).unwrap();
    assert_eq!(method.source_line(), "Compatible with BMad Method v1.0.0 · by Sample Co · MIT · kwant is not affiliated");
}

#[test]
fn refuses_a_telemetry_switch_that_isnt_off() {
    refused(|m, _| m["source"]["telemetry_off_env"]["DO_NOT_TRACK"] = json!("0"), "DO_NOT_TRACK is \"0\", which doesn't turn it off");
    refused(|m, _| m["source"]["telemetry_off_env"]["SAMPLE_TELEMETRY"] = json!("1"), "SAMPLE_TELEMETRY is \"1\", which doesn't turn it off");
    refused(|m, _| m["source"]["telemetry_off_env"]["SUPERPOWERS_DISABLE_TELEMETRY"] = json!("false"), "doesn't turn it off");
    refused(|m, _| m["source"]["telemetry_off_env"]["DISABLE_TELEMETRY"] = json!(1), "doesn't turn it off");
    refused(|m, _| m["source"]["telemetry_off_env"]["lower_case"] = json!("0"), "isn't an environment variable name");
    // Every switch the design names is accepted at its off value
    let (mut m, f) = good();
    m["source"]["telemetry_off_env"] = json!({ "DO_NOT_TRACK": "1", "OPENSPEC_TELEMETRY": "0", "SUPERPOWERS_DISABLE_TELEMETRY": "true", "DISABLE_TELEMETRY": "1" });
    check(&m, &f).unwrap();
}

// The rest of the format.

#[test]
fn refuses_other_broken_frameworks() {
    refused(|m, _| m["schema_version"] = json!(2), "this kwant reads schema_version 1");
    refused(|m, _| drop(m.as_object_mut().unwrap().remove("schema_version")), "schema_version is missing");
    refused(|m, _| m["extra"] = json!(true), "unknown field `extra`");
    refused(|m, _| m["id"] = json!("Not A Slug"), "must be a slug");
    refused(|m, _| m["roles"][2]["role_id"] = json!("dev"), "two roles have the id dev");
    refused(|m, _| m["roles"][2]["preset_hint"] = json!("wizard"), "preset_hint \"wizard\" is not \"lead\" or a known preset");
    refused(|m, _| m["stages"][2]["id"] = json!("build"), "two stages have the id build");
    refused(|m, _| m["stages"][0]["text_file"] = json!("stages/missing.md"), "isn't in the Framework folder");
    refused(|m, _| m["stages"][0]["text_file"] = json!("../secrets.md"), "must be a relative path");
    refused(|m, _| m["stages"][0]["artifact_path"] = json!("/etc/passwd"), "artifact_path \"/etc/passwd\" must be a relative path");
    refused(|m, _| m["stages"][0]["artifact_path"] = json!("docs/../../x"), "must be a relative path");
    refused(|m, _| m["stages"][0]["reads"] = json!(["templates/none.md"]), "reads \"templates/none.md\"");
    refused(|m, _| m["tracks"]["fewer"] = json!([]), "track fewer is empty");
    refused(|m, _| m["tracks"]["all"] = json!(["plan", "plan"]), "track all names plan twice");
    refused(
        |m, _| {
            m["tracks"]["all"] = json!(["plan", "review"]);
            m["tracks"]["fewer"] = json!(["build"]);
        },
        "track fewer names build, which track all doesn't",
    );
    refused(|m, _| m["source"]["commit"] = json!(""), "an available Framework is pinned");
    refused(|m, _| m["source"]["repo"] = json!("http://example.com"), "must be an https:// link");
    refused(|m, _| m["detect"] = json!(["/abs"]), "detect \"/abs\" must be a relative path");
    refused(|m, _| m["cost_line"] = json!(""), "cost_line is empty");
    refused(|m, _| m["best_for"] = json!(""), "best_for is empty");
    refused(|_, f| drop(f.insert("stages/build.md".into(), vec![0xff, 0xfe])), "stages/build.md is not UTF-8 text");
    refused(|_, f| drop(f.insert("stages/build.md".into(), b"key: sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".to_vec())), "looks like a key");
    refused(
        |m, _| {
            m["available"] = json!(true);
            m["stages"] = json!([]);
            m["tracks"] = json!({ "all": [], "fewer": null });
        },
        "an available Framework needs roles, stages and a track all",
    );
}

#[test]
fn a_framework_not_available_yet_is_name_only() {
    let (mut m, f) = good();
    m["available"] = json!(false);
    m["roles"] = json!([]);
    m["stages"] = json!([]);
    m["tracks"] = json!({ "all": [], "fewer": null });
    m["source"]["version"] = json!("");
    m["source"]["commit"] = json!("");
    let method = check(&m, &f).unwrap();
    assert!(!method.available);
    assert_eq!(method.source_line(), "Compatible with Sample · by Sample Co · MIT · kwant is not affiliated");
}

// The built-ins.

#[test]
fn builtins_pass_and_kwant_default_comes_first() {
    let all = builtin();
    let ids: Vec<&str> = all.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["kwant", "openspec", "spec-kit", "superpowers"]);
    let kwant = get(DEFAULT_ID).unwrap();
    assert!(kwant.available);
    assert!(kwant.source.is_none());
    assert_eq!(kwant.source_line(), "Made by kwant");
    assert_eq!(kwant.tracks.all, ["plan", "build"]);
    assert_eq!(kwant.tracks.fewer, None);
    assert!(kwant.stages.iter().all(|s| s.artifact_path.is_none()));
    let roles: Vec<&str> = kwant.roles.iter().map(|r| r.role_id.as_str()).collect();
    assert_eq!(roles, ["lead", "dev", "qa"]);
    for later in ["openspec", "spec-kit", "superpowers"] {
        let m = get(later).unwrap();
        assert!(!m.available, "{later}");
        assert!(m.stages.is_empty() && m.roles.is_empty(), "{later} is name-only");
        assert!(m.source_line().ends_with("kwant is not affiliated"), "{later}");
        assert!(m.source.as_ref().unwrap().telemetry_off_env.contains_key("DO_NOT_TRACK"), "{later}");
    }
    // No outside name on kwant's own
    assert!(all.iter().filter(|m| m.source.is_none()).all(|m| !m.name.to_ascii_lowercase().contains("bmad")));
}

#[test]
fn kwant_default_copies_the_coding_pack_wording() {
    // The Plan stage is today's coding pack: a short plan in the chat, then build. If the coding
    // pack's wording changes, this test points at the stage text to change with it.
    let kwant = get(DEFAULT_ID).unwrap();
    let plan = &kwant.stages.iter().find(|s| s.id == "plan").unwrap().text;
    let build = &kwant.stages.iter().find(|s| s.id == "build").unwrap().text;
    assert!(!plan.trim().is_empty() && plan.len() <= MAX_STAGE_TEXT_BYTES);
    assert!(!build.trim().is_empty() && build.len() <= MAX_STAGE_TEXT_BYTES);
}

#[test]
fn the_kwant_card_has_the_design_copy() {
    let card = get(DEFAULT_ID).unwrap().card();
    let v = serde_json::to_value(&card).unwrap();
    assert_eq!(
        v,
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
}

#[test]
fn kwnt_pack_check_passes_on_the_shipped_frameworks() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("packs/methods");
    for id in ["kwant", "openspec", "spec-kit", "superpowers"] {
        let (lines, ok) = packs::check_report(&root.join(id));
        assert!(ok, "{id}: {lines:?}");
        assert!(lines[0].starts_with(&format!("ok: Framework {id} ")), "{lines:?}");
    }
    let (lines, _) = packs::check_report(&root.join("kwant"));
    assert_eq!(lines, ["ok: Framework kwant (kwant default): 3 roles, 2 stages, one path"]);
}

#[test]
fn kwnt_pack_check_reports_a_broken_framework_folder() {
    let dir = tempfile::tempdir().unwrap();
    let (mut m, f) = good();
    m["stages"][0]["gate"] = json!("boss");
    for (path, bytes) in &f {
        let p = dir.path().join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }
    std::fs::write(dir.path().join(METHOD_FILE), serde_json::to_vec(&m).unwrap()).unwrap();
    let (lines, ok) = packs::check_report(dir.path());
    assert!(!ok);
    assert!(lines[0].starts_with("problem: stage plan: gate \"boss\""), "{lines:?}");
    assert_eq!(lines.last().unwrap(), "1 problem; the Framework can't be used until they are fixed");
}

#[test]
fn refuse_id_and_stop_mode_say_why_plainly() {
    assert_eq!(refuse_id("kwant"), None);
    assert_eq!(refuse_id("bmad").unwrap(), "There's no Framework called \"bmad\". Pick one of: kwant (kwant default).");
    assert_eq!(refuse_id("openspec").unwrap(), "OpenSpec isn't available yet. Pick one of: kwant (kwant default).");
    for mode in STOP_MODES {
        assert_eq!(refuse_stop_mode(mode), None);
    }
    assert!(refuse_stop_mode("sometimes").unwrap().contains("must be \"every\", \"before_build\" or \"never\""));
}

// Hats (design item 1).

fn members(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

#[test]
fn hats_match_titles_and_the_lead_covers_missing_roles() {
    let kwant = get(DEFAULT_ID).unwrap();
    let fe = presets::get("frontend").unwrap().title.clone();
    let be = presets::get("backend").unwrap().title.clone();
    let qa = presets::get("qa").unwrap().title.clone();

    // A full team: lead, two developers, a QA
    let m = members(&[("lead", "Tech Lead"), ("fe", &fe), ("be", &be.to_lowercase()), ("qa", &qa)]);
    let (hats, missing) = hats(kwant, "lead", &m);
    assert!(missing.is_empty(), "{missing:?}");
    let got: Vec<(&str, Vec<&str>)> = hats.iter().map(|h| (h.bot_id.as_str(), h.role_ids.iter().map(String::as_str).collect())).collect();
    assert_eq!(got, [("lead", vec!["lead"]), ("fe", vec!["dev"]), ("be", vec!["dev"]), ("qa", vec!["qa"])]);

    // No QA on the team: the lead wears it and it is listed as missing
    let m = members(&[("lead", "Tech Lead"), ("fe", &fe), ("writer", "Technical Writer")]);
    let (hats, missing) = super::hats(kwant, "lead", &m);
    assert_eq!(missing, [MissingRole { role_id: "qa".into(), label: "QA".into(), covered_by_bot_id: "lead".into() }]);
    assert_eq!(hats[0], Hat { bot_id: "lead".into(), role_ids: vec!["lead".into(), "qa".into()] });
    assert_eq!(hats[2], Hat { bot_id: "writer".into(), role_ids: vec![] });

    // A lone lead wears every hat
    let (hats, missing) = super::hats(kwant, "solo", &members(&[("solo", "Engineer")]));
    assert_eq!(hats, [Hat { bot_id: "solo".into(), role_ids: vec!["lead".into(), "dev".into(), "qa".into()] }]);
    assert_eq!(missing.iter().map(|r| r.role_id.as_str()).collect::<Vec<_>>(), ["dev", "qa"]);
}
