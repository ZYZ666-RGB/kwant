//! The ready-made teams (spec T1/T2): the built-in business packs in `packs/` (Helpers, Inbox,
//! Sales, Coding, Home, Local services, Real estate, Recruiting, Online shop, Agency / freelancer and Content creator), embedded at build time by `build.rs` and read through
//! the same check as `kwnt pack check` (`teams::packs`). Nothing is read from disk for them at run
//! time. Helpers (0.9.8, first-screen design B) is also what a fresh install's default space is
//! seeded with (`db::starter_template`). The first five reproduce 0.9's `templates.json` byte for
//! byte (`tests/fixtures/team-templates-0.9.json`, checked in `teams::packs` tests).

use super::packs::{self, Ask};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

include!(concat!(env!("OUT_DIR"), "/builtin_packs.rs"));

/// One ready-made team: a checked pack.
#[derive(Debug, Clone, Serialize)]
pub struct Template {
    pub id: String,
    /// The pack's own version (`1.0.0`) and business field (`Sales`). Not served.
    #[serde(skip_serializing)]
    pub version: String,
    #[serde(skip_serializing)]
    pub field: String,
    pub label: String,
    pub icon: String,
    pub handle: String,
    pub card_line: String,
    pub mission: String,
    /// The team's pinned instructions. Written at create, not served in the catalogue.
    #[serde(skip_serializing)]
    pub instructions: String,
    /// What the create may ask the person; text uses each as `{{id}}` (`answers` on create).
    pub asks: Vec<Ask>,
    pub needs: Vec<Need>,
    pub never: Vec<String>,
    /// The first of `routines`, as 0.9 served it.
    pub routine: Option<Routine>,
    /// Every routine, each made paused.
    #[serde(skip_serializing)]
    pub routines: Vec<Routine>,
    pub first_prompts: Vec<String>,
    pub bots: Vec<TemplateBot>,
    pub skills: Vec<TemplateSkill>,
    /// The pack's README.md. Not served yet.
    #[serde(skip_serializing)]
    pub readme: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Need {
    pub id: String,
    pub label: String,
    pub why: String,
    pub required: bool,
    pub opens: String,
    pub done_when: String,
    /// For a `composer_prompt` need: the line the person's answer starts with ("What we sell:").
    /// With it, the need is done only when a message of theirs has that line with real text after
    /// it ([`answers`]); without it, any message of theirs in the team chat counts (32q).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer_prefix: Option<String>,
}

/// Whether `text` answers a need whose answer starts with `prefix`: some line, after leading
/// spaces, starts with `prefix` (ASCII case aside) and has more than spaces after it on that line.
/// So the Sales starter as the composer fills it ("What we sell: \n…") is not an answer yet (32q).
pub fn answers(prefix: &str, text: &str) -> bool {
    let prefix = prefix.trim();
    !prefix.is_empty()
        && text.lines().any(|line| {
            let line = line.trim_start();
            line.get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix)) && !line[prefix.len()..].trim().is_empty()
        })
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Routine {
    pub name: String,
    pub when: String,
    #[serde(skip_serializing)]
    pub cron: String,
    /// The slot of the bot that runs it.
    pub bot: String,
    pub enabled: bool,
    #[serde(skip_serializing)]
    pub prompt: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateBot {
    pub preset: String,
    pub lead: bool,
    /// The template's own name for this bot; it is also the slot key in `names` (api.md §1).
    pub name: String,
    pub title: String,
    pub avatar_sprite: String,
    pub line: String,
    #[serde(skip_serializing)]
    pub persona: String,
    #[serde(skip_serializing)]
    pub soul: String,
    pub good_for: Vec<String>,
    pub not_for: Vec<String>,
}

impl TemplateBot {
    pub fn slot(&self) -> &str {
        &self.name
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateSkill {
    /// The slot of the bot that owns it.
    pub owner: String,
    pub name: String,
    pub description: String,
    pub body: String,
}

pub fn all() -> &'static [Template] {
    static ALL: OnceLock<Vec<Template>> = OnceLock::new();
    ALL.get_or_init(|| {
        BUILTIN_PACKS
            .iter()
            .map(|(id, files)| {
                let files: BTreeMap<String, Vec<u8>> = files.iter().map(|(p, b)| (p.to_string(), b.to_vec())).collect();
                let t = packs::check_files(&files).unwrap_or_else(|problems| panic!("built-in pack {id} fails its check:\n{}", problems.join("\n")));
                assert_eq!(t.id, *id, "packs/{id}/pack.json has another id");
                t
            })
            .collect()
    })
}

pub fn get(id: &str) -> Option<&'static Template> {
    all().iter().find(|t| t.id == id)
}

/// One catalogue entry as served by `GET /api/team-templates` (api.md §1).
#[derive(Serialize)]
pub struct CatalogueEntry<'a> {
    #[serde(flatten)]
    pub template: CatalogueTemplate<'a>,
    pub used_in_space: bool,
}

#[derive(Serialize)]
pub struct CatalogueTemplate<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub icon: &'a str,
    pub handle: &'a str,
    pub card_line: &'a str,
    pub mission: &'a str,
    pub bots: Vec<CatalogueBot<'a>>,
    pub needs: &'a [Need],
    pub never: &'a [String],
    pub skills: &'a [TemplateSkill],
    pub routine: Option<&'a Routine>,
    /// Only for a pack with more than one routine; `routine` is the first.
    #[serde(skip_serializing_if = "one_or_none")]
    pub routines: &'a [Routine],
    /// Only for a pack that asks something (the create's `answers`).
    #[serde(skip_serializing_if = "no_asks")]
    pub asks: &'a [Ask],
    pub first_prompts: &'a [String],
}

fn one_or_none(r: &&[Routine]) -> bool {
    r.len() < 2
}

fn no_asks(a: &&[Ask]) -> bool {
    a.is_empty()
}

#[derive(Serialize)]
pub struct CatalogueBot<'a> {
    pub slot: &'a str,
    #[serde(flatten)]
    pub bot: &'a TemplateBot,
}

impl Template {
    pub fn catalogue(&self) -> CatalogueTemplate<'_> {
        CatalogueTemplate {
            id: &self.id,
            label: &self.label,
            icon: &self.icon,
            handle: &self.handle,
            card_line: &self.card_line,
            mission: &self.mission,
            bots: self.bots.iter().map(|b| CatalogueBot { slot: b.slot(), bot: b }).collect(),
            needs: &self.needs,
            never: &self.never,
            skills: &self.skills,
            routine: self.routine.as_ref(),
            routines: &self.routines,
            asks: &self.asks,
            first_prompts: &self.first_prompts,
        }
    }

    pub fn lead(&self) -> &TemplateBot {
        self.bots.iter().find(|b| b.lead).expect("every template has a lead")
    }

    pub fn bot(&self, slot: &str) -> Option<&TemplateBot> {
        self.bots.iter().find(|b| b.slot() == slot)
    }
}

/// Limits a skill must meet to be inserted (the same as `POST /api/skills`).
pub const MAX_SKILL_BODY_CHARS: usize = 8000;
pub const MAX_SKILL_NAME_CHARS: usize = 48;
pub const MAX_SKILL_DESCRIPTION_CHARS: usize = 200;
/// `good_for` / `not_for` caps (the `kwant_scope` editor's limits).
pub const MAX_SCOPE_ITEMS: usize = 20;
pub const MAX_SCOPE_CHARS: usize = 60;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::teams::{names, presets};
    use std::collections::HashSet;

    #[test]
    fn eleven_templates_in_order() {
        let ids: Vec<_> = all().iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["helpers", "inbox", "sales", "coding", "home", "local-services", "real-estate", "recruiting", "online-shop", "agency", "content-creator"]);
        assert!(get("coding").unwrap().routine.is_none());
        // Lights out ships off: House turns lights off only once the person turns the routine on
        assert!(get("home").unwrap().routine.as_ref().is_some_and(|r| !r.enabled));
        assert!(get("nope").is_none());
    }

    #[test]
    fn every_bot_is_valid_and_has_a_known_preset() {
        let mut handles = HashSet::new();
        for t in all() {
            assert!(names::valid_handle(&t.handle), "{}", t.handle);
            assert!(handles.insert(&t.handle), "duplicate handle {}", t.handle);
            assert_eq!(t.bots.iter().filter(|b| b.lead).count(), 1, "{} needs one lead", t.id);
            assert!(t.bots.len() <= 6);
            let mut slots = HashSet::new();
            for b in &t.bots {
                assert!(presets::get(&b.preset).is_some(), "{}: unknown preset {}", t.id, b.preset);
                assert!(names::valid_name(&b.name), "{}: bad name {:?}", t.id, b.name);
                assert!(slots.insert(b.name.to_lowercase()), "{}: duplicate slot {}", t.id, b.name);
                assert!(!b.persona.trim().is_empty() && !b.soul.trim().is_empty());
                for list in [&b.good_for, &b.not_for] {
                    assert!(list.len() <= MAX_SCOPE_ITEMS);
                    assert!(list.iter().all(|s| !s.trim().is_empty() && s.chars().count() <= MAX_SCOPE_CHARS), "{}: {list:?}", b.name);
                }
            }
            // Helpers needs nothing and has nothing to promise it won't do (design.md B); Local
            // services names the four moments a small business keeps for itself (34l); Real estate
            // the six an agency keeps (real-estate-pack), Recruiting the six a hiring desk keeps
            // (recruiting-pack), Online shop the six a shop's customer desk keeps (online-shop-pack),
            // Agency / freelancer the six an agency's back office keeps (agency-pack), Content creator
            // the five a creator keeps (content-creator-pack); every other template names exactly three
            let nevers = match t.id.as_str() {
                "helpers" => 0,
                "local-services" => 4,
                "real-estate" => 6,
                "recruiting" => 6,
                "online-shop" => 6,
                "agency" => 6,
                "content-creator" => 5,
                _ => 3,
            };
            assert_eq!(t.never.len(), nevers, "{}", t.id);
        }
    }

    #[test]
    fn helpers_is_the_everyday_starter_team() {
        // first-screen design.md B: the seeded starter team, as the template Get started offers
        let h = get("helpers").unwrap();
        assert_eq!((h.label.as_str(), h.icon.as_str(), h.handle.as_str()), ("Helpers", "users", "helpers"));
        assert_eq!(h.card_line, "Everyday help: plans, looks things up and writes.");
        assert!(h.needs.is_empty() && h.never.is_empty() && h.routine.is_none() && h.skills.is_empty());
        assert_eq!(h.first_prompts, ["Plan my week", "Research my top 3 competitors", "Outline a blog post"]);
        let bots: Vec<_> = h
            .bots
            .iter()
            .map(|b| (b.name.as_str(), b.lead, b.title.as_str(), b.preset.as_str(), b.avatar_sprite.as_str(), b.line.as_str()))
            .collect();
        assert_eq!(
            bots,
            [
                ("Assistant", true, "Personal Assistant", "assistant", "product", "Plans what to do and hands out the work."),
                ("Researcher", false, "Research Analyst", "research", "research", "Looks things up and checks the facts."),
                ("Writer", false, "Writer & Editor", "copywriter", "writer", "Drafts emails, posts and documents."),
            ]
        );
        assert_eq!(h.lead().name, "Assistant");
        // The titles are what suggestedPrompts.ts ROLES matches for the three "For example" asks
        for (b, word) in h.bots.iter().zip(["assistant", "research", "writer"]) {
            assert!(b.title.to_lowercase().contains(word), "{}", b.title);
        }
        // The new preset exists on both sides (agentPresets.ts → presets.json)
        let p = presets::get("assistant").unwrap();
        assert_eq!((p.name.as_str(), p.title.as_str(), p.avatar_sprite.as_str()), ("Assistant", "Personal Assistant", "product"));
        assert_eq!(p.soul, "You turn loose asks into a short plan, do the simple parts yourself and hand research or writing to the right teammate. You say what you need from the person in one line.");
        assert!(!h.instructions.trim().is_empty() && !h.mission.trim().is_empty());
    }

    #[test]
    fn sales_requires_what_you_sell_and_it_is_the_only_composer_need() {
        // A5 (decisions.md): copy from design/templates-copy.md, Sales "Needs (T5)"
        let sales = get("sales").unwrap();
        let n = sales.needs.iter().find(|n| n.id == "what_you_sell").expect("Sales has what_you_sell");
        assert_eq!(n.label, "Tell the team what you sell");
        assert_eq!(n.why, "Three short answers in this chat. Leads are only as good as this.");
        assert!(n.required);
        assert_eq!(n.opens, "composer_prompt");
        assert_eq!(n.done_when, "The person has said what they sell");
        assert_eq!(n.answer_prefix.as_deref(), Some("What we sell:"));
        // Only this need has an answer prefix; the others keep their own rules
        let prefixed: Vec<_> = all().iter().flat_map(|t| t.needs.iter().filter(|n| n.answer_prefix.is_some()).map(move |n| (t.id.as_str(), n.id.as_str()))).collect();
        assert_eq!(prefixed, [("sales", "what_you_sell")]);
        let composer: Vec<_> = all().iter().flat_map(|t| t.needs.iter().filter(|n| n.opens == "composer_prompt").map(move |n| (t.id.as_str(), n.id.as_str()))).collect();
        assert_eq!(composer, [("sales", "what_you_sell")]);
    }

    /// 32q: the composer starter the Tell the team button fills in (frontend SELL_STARTER) and the
    /// server's answer prefix are one string, and the starter as filled in is not an answer yet.
    #[test]
    fn sell_starter_shares_the_answer_prefix() {
        let ts = include_str!("../../frontend/src/teams/teamTemplates.ts");
        let line = ts.lines().find(|l| l.starts_with("export const SELL_STARTER = '")).expect("teamTemplates.ts has SELL_STARTER");
        let starter = line.trim_start_matches("export const SELL_STARTER = '").trim_end_matches("';").replace("\\n", "\n");
        let prefix = get("sales").unwrap().needs.iter().find(|n| n.id == "what_you_sell").unwrap().answer_prefix.clone().unwrap();
        assert!(starter.starts_with(&prefix), "SELL_STARTER {starter:?} must start with {prefix:?}");
        assert!(!answers(&prefix, &starter), "the empty starter is not an answer");
        assert!(answers(&prefix, &starter.replacen(&prefix, &format!("{prefix} bookkeeping for dentists"), 1)));
    }

    #[test]
    fn answers_needs_text_after_the_prefix_on_that_line() {
        let p = "What we sell:";
        for (text, want) in [
            ("Find 10 companies like our best customer", false),
            ("What we sell:", false),
            ("What we sell:   \t", false),
            ("What we sell: \nbookkeeping for dentists", false),
            ("I'll tell you What we sell: later", false),
            ("What we sell: bookkeeping for dentists", true),
            ("Hi!\n  What we sell: bookkeeping for dentists\nWho our best customer is: ", true),
            ("what we sell: bookkeeping", true),
            ("What we sell:x", true),
        ] {
            assert_eq!(answers(p, text), want, "{text:?}");
        }
        assert!(!answers("", "anything"), "an empty prefix never matches");
    }

    #[test]
    fn skills_fit_and_have_owners() {
        for t in all() {
            for s in &t.skills {
                assert!(t.bot(&s.owner).is_some(), "{}: skill owner {}", t.id, s.owner);
                assert!(s.body.chars().count() <= MAX_SKILL_BODY_CHARS, "{}", s.name);
                assert!((1..=MAX_SKILL_NAME_CHARS).contains(&s.name.chars().count()), "{}", s.name);
                assert!(s.description.chars().count() <= MAX_SKILL_DESCRIPTION_CHARS, "{}", s.name);
            }
        }
    }

    #[test]
    fn routines_are_off_owned_and_valid_cron() {
        for t in all() {
            assert_eq!(t.routine.as_ref().map(|r| &r.name), t.routines.first().map(|r| &r.name), "{}: routine is the first of routines", t.id);
            for r in &t.routines {
                assert!(!r.enabled, "{}: routine must ship paused", t.id);
                assert!(t.bot(&r.bot).is_some(), "{}: routine bot {}", t.id, r.bot);
                assert!(!r.prompt.trim().is_empty());
                let s = crate::routines::Schedule::Cron { expression: r.cron.clone(), tz: "UTC".into() };
                s.validate().unwrap_or_else(|e| panic!("{}: {} {e}", t.id, r.cron));
            }
        }
    }

    /// 27e house-says-what-ran: House reads the whole home first, answers only from what Home
    /// Assistant returned, and makes the call when the person confirms (the lock card asks).
    #[test]
    fn house_reads_the_whole_home_and_makes_the_call() {
        let home = get("home").unwrap();
        let house = home.bot("House").unwrap();
        let skill = &home.skills.iter().find(|s| s.name == "Check the house").unwrap().body;
        for text in [&home.instructions, &house.persona, skill] {
            assert!(text.contains("GetLiveContext and no arguments"), "{text}");
            assert!(text.contains("say the check failed and why"), "{text}");
        }
        for text in [&home.instructions, &house.persona] {
            assert!(text.contains("outside weather"), "{text}");
            assert!(text.contains("card"), "{text}");
            // A confirmation is a call, never a wait on a card the bot didn't ask for
            assert!(!text.contains("on your own. Those always ask") && !text.contains("on your own: those always ask"), "{text}");
        }
        let model = home.needs.iter().find(|n| n.id == "local_model").unwrap();
        assert!(model.why.contains("A 7B model handles named devices") && model.why.contains("a larger or cloud model is more reliable"));
        assert_eq!(home.first_prompts, ["Is anything left on?", "How warm is it inside?", "Turn off all the lights"]);
    }

    #[test]
    fn catalogue_hides_persona_soul_and_instructions() {
        let v = serde_json::to_value(get("inbox").unwrap().catalogue()).unwrap();
        let text = v.to_string();
        assert!(v["bots"][0]["slot"] == "InboxManager");
        for hidden in ["\"persona\"", "\"soul\"", "\"instructions\"", "\"cron\"", "\"prompt\""] {
            assert!(!text.contains(hidden), "{hidden} leaked");
        }
        assert!(v["skills"][0]["body"].as_str().is_some_and(|b| !b.is_empty()));
    }
}
