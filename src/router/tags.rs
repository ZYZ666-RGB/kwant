use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TagMention {
    Kwant(String),
    Team(String),
}

impl TagMention {
    pub fn name(&self) -> &str {
        match self {
            TagMention::Kwant(name) => name,
            TagMention::Team(name) => name,
        }
    }

    pub fn is_team(&self) -> bool {
        matches!(self, TagMention::Team(_))
    }

    pub fn is_kwant(&self) -> bool {
        matches!(self, TagMention::Kwant(_))
    }
}

/// The word a bot called `name` is @mentioned by: its words joined, each word after the first
/// starting with a capital ("Shop helper" -> `ShopHelper`, "data  bot" -> `dataBot`). A name
/// without whitespace is its own handle, so every bot named before spaces were allowed keeps its
/// handle. Matching a handle stays case-insensitive (see [`answers_to`]).
pub fn mention_handle(name: &str) -> String {
    let mut words = name.split_whitespace();
    let mut out = words.next().unwrap_or_default().to_string();
    for w in words {
        let mut chars = w.chars();
        if let Some(c) = chars.next() {
            out.extend(c.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

/// `name` as a prompt shows it next to the handle a teammate writes: "Shop helper (@ShopHelper)",
/// or just the name when that is its handle.
pub fn name_with_handle(name: &str) -> String {
    let handle = mention_handle(name);
    if handle == name { handle } else { format!("{name} (@{handle})") }
}

/// Whether the bot called `name` answers to `tag` (with or without its `@`, any case): its
/// [`mention_handle`] or its whole name as typed, so a tool argument naming "Shop helper" finds
/// it as well as `@ShopHelper` does.
pub fn answers_to(name: &str, tag: &str) -> bool {
    let tag = tag.trim().trim_start_matches('@');
    !tag.is_empty() && (name.eq_ignore_ascii_case(tag) || mention_handle(name).eq_ignore_ascii_case(tag))
}

/// Parses @mentions in text and classifies them as Kwant or Team mentions.
/// Mentions follow the pattern `@([a-zA-Z0-9_-]+)`; a dotted handle or domain (`@mr.absurdia`) is skipped whole.
/// Mentions containing hyphens or matching team naming conventions (team, squad, group, engineering, etc.)
/// are classified as Team mentions, while other single-name tokens are classified as Kwants.
pub fn parse_mentions(text: &str) -> Vec<TagMention> {
    parse_mentions_with_lookup(text, |_| None)
}

/// Parses @mentions with an optional custom lookup function before falling back to heuristics.
pub fn parse_mentions_with_lookup(
    text: &str,
    lookup: impl Fn(&str) -> Option<bool>,
) -> Vec<TagMention> {
    let mut mentions = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    let mut i = 0;

    while i < len {
        if chars[i] == '@' {
            let is_boundary = i == 0
                || (!chars[i - 1].is_ascii_alphanumeric() && chars[i - 1] != '_' && chars[i - 1] != '-');

            if is_boundary && !in_link(&chars, i) {
                i += 1;
                let start = i;
                while i < len && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '-') {
                    i += 1;
                }
                // A handle or domain ("@mr.absurdia", "@acme.io") is one token, not "@mr" plus text,
                // and isn't a teammate: skip all of it. "@Growth." ending a sentence is still a mention.
                let dotted = |j: usize| {
                    j + 1 < len && chars[j] == '.' && (chars[j + 1].is_ascii_alphanumeric() || chars[j + 1] == '_')
                };
                if i > start && dotted(i) {
                    while i < len && (chars[i].is_ascii_alphanumeric() || "_-.".contains(chars[i])) {
                        i += 1;
                    }
                    continue;
                }
                if i > start {
                    let token: String = chars[start..i].iter().collect();
                    if let Some(is_team) = lookup(&token) {
                        if is_team {
                            mentions.push(TagMention::Team(token));
                        } else {
                            mentions.push(TagMention::Kwant(token));
                        }
                    } else if is_team_mention(&token) {
                        mentions.push(TagMention::Team(token));
                    } else {
                        mentions.push(TagMention::Kwant(token));
                    }
                    continue;
                }
            }
        }
        i += 1;
    }

    mentions
}

/// Whether the `@` at `at` is part of a link, where it names an account on that site, not a
/// teammate: a URL (`https://www.tiktok.com/@munichspots/video/…`, `tiktok.com/@munichspots`) or a
/// markdown link's text (`[@munichspots](https://…)`). `@Growth/@Security` is still two mentions.
fn in_link(chars: &[char], at: usize) -> bool {
    let start = chars[..at].iter().rposition(|c| c.is_whitespace()).map_or(0, |i| i + 1);
    let word: String = chars[start..at].iter().collect();
    let host = word.split('/').next().unwrap_or_default();
    if word.contains("://") || (word.contains('/') && host.contains('.')) {
        return true;
    }
    let open = chars[..at].iter().rposition(|&c| c == '[' || c == ']' || c == '\n');
    if open.is_none_or(|o| chars[o] != '[') {
        return false;
    }
    let close = chars[at..].iter().position(|&c| c == ']' || c == '[' || c == '\n').map(|j| at + j);
    close.is_some_and(|c| chars[c] == ']' && chars.get(c + 1) == Some(&'('))
}

/// Whether `text` links the account `@name` (`https://www.tiktok.com/@munichspots/…`,
/// `[@munichspots](…)`, see [`in_link`]). A reply that then names it as plain `@munichspots` means
/// that account, not a teammate.
pub fn links_handle(text: &str, name: &str) -> bool {
    let chars: Vec<char> = text.to_lowercase().chars().collect();
    let tag: Vec<char> = format!("@{}", mention_handle(name).to_lowercase()).chars().collect();
    (0..chars.len()).any(|at| {
        chars[at..].starts_with(&tag)
            && in_link(&chars, at)
            && !chars.get(at + tag.len()).is_some_and(|&c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    })
}

fn is_team_mention(token: &str) -> bool {
    if token.contains('-') {
        return true;
    }
    let lower = token.to_lowercase();
    lower.contains("team")
        || lower.contains("squad")
        || lower.contains("group")
        || lower.ends_with("engineering")
        || lower.ends_with("devops")
        || lower.ends_with("infra")
}

/// Teammates (as indices into `names`) that `text` hands the turn to with `@Name`,
/// in order of first mention. `@everyone` / `@all` selects every teammate.
/// See [`handoff_mentions`] for what counts.
pub fn handoff_targets(text: &str, names: &[&str]) -> Vec<usize> {
    handoff_mentions(text, names).targets
}

/// Words written after an `@` that address the person or the chat, not a bot.
const NOT_A_BOT: [&str; 7] = ["you", "user", "me", "here", "channel", "team", "person"];

/// What a reply's @mentions hand on, and the mentions that hand nothing on, so the caller can
/// say why instead of dropping them.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct HandoffMentions {
    /// Teammates handed the turn, as indices into `names`, in order of first mention.
    pub targets: Vec<usize>,
    /// Teammates mentioned only inside code: a ``` or ~~~ block, or inline code that is more
    /// than the name.
    pub in_code_block: Vec<usize>,
    /// `@Name`s in prose that match no teammate, as written, once each.
    pub unknown: Vec<String>,
}

/// Reads the @mentions in `text` against `names`. Prose mentions count, and so does inline
/// code that is just a teammate's name (`` `@Growth` ``: models often format names that way).
/// Other inline code, ``` and ~~~ code blocks and email addresses hand nothing on; a teammate
/// mentioned only there is listed in `in_code_block`, so the caller can say so.
pub fn handoff_mentions(text: &str, names: &[&str]) -> HandoffMentions {
    let is_name = |tag: &str| names.iter().position(|n| mention_handle(n).eq_ignore_ascii_case(tag));
    let chars: Vec<char> = text.chars().collect();
    let find = |from: usize, pat: &[char]| (from..=chars.len().saturating_sub(pat.len())).find(|&j| chars[j..].starts_with(pat));
    let fences = [['`', '`', '`'], ['~', '~', '~']];
    let mut prose = String::with_capacity(text.len());
    let mut fenced = String::new();
    let mut i = 0;
    while i < chars.len() {
        if let Some(fence) = fences.iter().find(|f| chars[i..].starts_with(&f[..])) {
            let end = find(i + 3, fence).unwrap_or(chars.len());
            fenced.extend(&chars[i + 3..end]);
            fenced.push('\n');
            prose.push(' ');
            i = (end + 3).min(chars.len());
        } else if chars[i] == '`' {
            // A span opens and closes with the same number of backticks (`` x `` like ` x `)
            let run = chars[i..].iter().take_while(|&&c| c == '`').count();
            let close = (i + run..chars.len()).find(|&j| {
                chars[j] == '`' && chars[j - 1] != '`' && chars[j..].iter().take_while(|&&c| c == '`').count() == run
            });
            match close {
                Some(end) => {
                    let span: String = chars[i + run..end].iter().collect();
                    // `@Growth.` is still just the name, and so is `` `@Growth` ``
                    let span = span.trim().trim_matches('`').trim_end_matches(['.', ',', ':', ';', '!', '?']);
                    match span.strip_prefix('@').filter(|tag| is_name(tag).is_some()) {
                        Some(tag) => prose.push_str(&format!(" @{tag} ")),
                        None => {
                            // `run @Growth now` is code, but the mention is said, not dropped
                            fenced.push_str(span);
                            fenced.push('\n');
                            prose.push(' ');
                        }
                    }
                    i = end + run;
                }
                // Unmatched backticks are just characters
                None => {
                    prose.push(' ');
                    i += run;
                }
            }
        } else {
            prose.push(chars[i]);
            i += 1;
        }
    }

    let mut out = HandoffMentions::default();
    for mention in parse_mentions_with_lookup(&prose, |_| Some(false)) {
        let tag = mention.name();
        if tag.eq_ignore_ascii_case("everyone") || tag.eq_ignore_ascii_case("all") {
            for i in 0..names.len() {
                if !out.targets.contains(&i) {
                    out.targets.push(i);
                }
            }
        } else if let Some(i) = is_name(tag) {
            if !out.targets.contains(&i) {
                out.targets.push(i);
            }
        } else if !NOT_A_BOT.iter().any(|w| w.eq_ignore_ascii_case(tag))
            && !out.unknown.iter().any(|u| u.eq_ignore_ascii_case(tag))
        {
            out.unknown.push(tag.to_string());
        }
    }
    for mention in parse_mentions_with_lookup(&fenced, |_| Some(false)) {
        if let Some(i) = is_name(mention.name()) {
            if !out.targets.contains(&i) && !out.in_code_block.contains(&i) {
                out.in_code_block.push(i);
            }
        }
    }
    out
}

/// Words right before an @mention that make it a credit ("as @Writer found", "thanks to @SEO").
const CREDIT_BEFORE: [&str; 8] = ["as", "per", "by", "from", "via", "thanks", "credit", "kudos"];
/// Past-tense words right after an @mention that report what the teammate did ("@SEO found …").
const CREDIT_AFTER: [&str; 14] = [
    "said", "noted", "found", "reported", "suggested", "wrote", "mentioned", "confirmed", "flagged", "pointed", "drafted",
    "shared", "delivered", "showed",
];

/// Whether every @mention of `name` in `text` only credits the teammate for what it did ("As @SEO
/// found, …", "thanks to @Writer", "@Social suggested …"), so the mention asks nothing new. A
/// mention without such words counts as an ask: this is deliberately narrow, and the exact-repeat
/// guard on hand-offs stops repeats it misses. `false` when `name` isn't mentioned at all.
pub fn only_credited(text: &str, name: &str) -> bool {
    let lower = text.to_lowercase();
    let tag = format!("@{}", mention_handle(name).to_lowercase());
    let word = |s: &str| s.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
    let mut seen = false;
    let mut from = 0;
    while let Some(at) = lower[from..].find(&tag).map(|i| i + from) {
        let end = at + tag.len();
        from = end;
        // `@Growthteam` isn't `@Growth`
        if lower[end..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        seen = true;
        let before: Vec<String> = lower[..at].split_whitespace().rev().take(2).map(word).collect();
        let after = lower[end..].split_whitespace().next().map(word).unwrap_or_default();
        let credit = before.first().is_some_and(|w| CREDIT_BEFORE.contains(&w.as_str()))
            || (before.first().is_some_and(|w| w == "to")
                && before.get(1).is_some_and(|w| ["thanks", "according", "credit", "kudos"].contains(&w.as_str())))
            || CREDIT_AFTER.contains(&after.as_str());
        if !credit {
            return false;
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;

    /// display-name-spaces: the handle rule, and the property that keeps every existing bot as it
    /// was: a name without whitespace is its own handle.
    #[test]
    fn a_handle_joins_the_words_of_a_name() {
        for name in ["Growth", "TechLead", "devops", "qa_bot", "Ann-Marie", "Zoë", "x"] {
            assert_eq!(mention_handle(name), name);
        }
        assert_eq!(mention_handle("Shop helper"), "ShopHelper");
        assert_eq!(mention_handle("data  bot"), "dataBot");
        assert_eq!(mention_handle(" Data Bot "), "DataBot");
        assert_eq!(mention_handle("my shop helper"), "myShopHelper");
        assert_eq!(mention_handle("Café über"), "CaféÜber");
        assert_eq!(mention_handle(""), "");

        assert!(answers_to("Shop helper", "ShopHelper"));
        assert!(answers_to("Shop helper", "@shophelper"));
        assert!(answers_to("Shop helper", "shop helper"));
        assert!(!answers_to("Shop helper", "Shop"));
        assert!(!answers_to("Shop helper", "@"));
        assert!(answers_to("Growth", "@growth"));
        assert_eq!(name_with_handle("Shop helper"), "Shop helper (@ShopHelper)");
        assert_eq!(name_with_handle("Growth"), "Growth");
    }

    #[test]
    fn a_bot_with_spaces_is_handed_the_turn_by_its_handle() {
        let names = ["Shop helper", "Growth"];
        assert_eq!(handoff_targets("@ShopHelper can you check stock?", &names), vec![0]);
        assert_eq!(handoff_targets("@shophelper and @Growth", &names), vec![0, 1]);
        assert_eq!(handoff_targets("`@ShopHelper`", &names), vec![0]);
        // "@Shop helper" is the mention @Shop, which names nobody
        let m = handoff_mentions("@Shop helper, hi", &names);
        assert_eq!((m.targets, m.unknown), (vec![], vec!["Shop".to_string()]));
        assert!(only_credited("As @ShopHelper found, it's in stock.", "Shop helper"));
        assert!(!only_credited("@ShopHelper check it", "Shop helper"));
    }

    #[test]
    fn test_handoff_targets() {
        let names = ["Architect", "TechLead", "DevOps"];
        assert_eq!(handoff_targets("@techlead and @DevOps, say hi!", &names), vec![1, 2]);
        assert_eq!(handoff_targets("@DevOps then @devops again", &names), vec![2]);
        assert_eq!(handoff_targets("hey @everyone", &names), vec![0, 1, 2]);
        assert_eq!(handoff_targets("email me@TechLead.com or run `npm @DevOps`", &names), Vec::<usize>::new());
        assert_eq!(handoff_targets("run `@DevOps`", &names), vec![2]);
        assert_eq!(handoff_targets("@Stranger please help", &names), Vec::<usize>::new());
        assert_eq!(handoff_targets("```\n@Architect\n``` ok @Architect", &names), vec![0]);
    }

    /// The reply Product wrote in team-Startup on 2026-10-21: the model put the name in inline
    /// code, and Growth was never asked.
    #[test]
    fn a_name_in_inline_code_hands_on() {
        let names = ["Product", "TechLead", "Designer", "Security", "Growth"];
        let reply = "Security's and Designer's results cover what was asked, so no corrections were needed.\n\n\
            **One thing I need from you:** where should we host it?\n\n\
            `@Growth`, v0 is close to ready for the first 30 users. Please draft the launch plan: where to find \
            people who journal or set goals, the invite message, and a list of 5 people to interview.";
        assert_eq!(handoff_targets(reply, &names), vec![4]);
        assert_eq!(handoff_targets("ask ` @growth ` please", &names), vec![4], "spaces and case inside the span");
        assert_eq!(handoff_targets("`@Growth`/`@Security`", &names), vec![4, 3]);
        // Inline code that is more than a name stays code; so do fences and emails
        assert_eq!(handoff_targets("run `deploy @Growth` then", &names), Vec::<usize>::new());
        assert_eq!(handoff_targets("mail growth@Growth.io", &names), Vec::<usize>::new());
        assert_eq!(handoff_targets("an odd ` tick then @Growth", &names), vec![4], "a lone backtick hides nothing");
    }

    #[test]
    fn mentions_that_hand_nothing_on_are_reported() {
        let names = ["Product", "Growth", "Security"];
        let m = handoff_mentions("@Growth and @Marketer, cc @you\n```\n@Security run\n```\n@marketer again", &names);
        assert_eq!(m.targets, vec![1]);
        assert_eq!(m.unknown, vec!["Marketer".to_string()]);
        assert_eq!(m.in_code_block, vec![2]);
        // A teammate also named in prose isn't reported as only in code
        let m = handoff_mentions("```\n@Growth\n``` ok @Growth", &names);
        assert_eq!((m.targets, m.in_code_block), (vec![1], vec![]));
    }

    /// Rigel's gaps: inline code with a trailing period is still the name, inline code that is
    /// more than the name is reported instead of dropped, and ~~~ blocks are code like ```.
    #[test]
    fn inline_code_mentions_hand_on_or_are_reported() {
        let names = ["Product", "Growth", "Dev"];
        assert_eq!(handoff_mentions("`@Growth.` please draft the plan", &names).targets, vec![1]);
        assert_eq!(handoff_mentions("over to `@Growth:`", &names).targets, vec![1]);
        let m = handoff_mentions("`run @Growth now`", &names);
        assert_eq!((m.targets, m.in_code_block), (vec![], vec![1]));
        let m = handoff_mentions("~~~\n@Dev deploy\n~~~\nthat's all", &names);
        assert_eq!((m.targets, m.in_code_block), (vec![], vec![2]));
        let m = handoff_mentions("~~~\n@Dev\n~~~ then @Dev", &names);
        assert_eq!((m.targets, m.in_code_block), (vec![2], vec![]));
        // double-backtick spans are inline code too
        let m = handoff_mentions("``run @Dev now`` then ``@Growth``", &names);
        assert_eq!((m.targets, m.in_code_block), (vec![1], vec![2]));
        assert_eq!(handoff_mentions("`` `@Growth` `` go", &names).targets, vec![1]);
        let m = handoff_mentions("`` a ` @Dev `` ok", &names);
        assert_eq!((m.targets, m.in_code_block), (vec![], vec![2]));
        // an unmatched run is plain text, and a later single span still pairs up
        assert_eq!(handoff_mentions("`` @Dev and `x`", &names).targets, vec![2]);
        // an email in inline code is still no mention at all
        assert_eq!(handoff_mentions("`a@Growth.com`", &names), HandoffMentions::default());
    }

    #[test]
    fn test_mention_methods() {
        let k = TagMention::Kwant("Architect".into());
        assert_eq!(k.name(), "Architect");
        assert!(k.is_kwant());
        assert!(!k.is_team());

        let t = TagMention::Team("core-engineering".into());
        assert_eq!(t.name(), "core-engineering");
        assert!(t.is_team());
        assert!(!t.is_kwant());
    }

    #[test]
    fn test_parse_mentions_edge_cases() {
        // Email addresses should not trigger mentions
        let mentions = parse_mentions("Send an email to user@example.com or @admin.");
        assert_eq!(mentions.len(), 1);
        assert_eq!(mentions[0].name(), "admin");
        assert!(mentions[0].is_kwant());

        // Trailing punctuation and parenthesis
        let mentions = parse_mentions("Ping (@lead-architect)! And @qa-team?");
        assert_eq!(mentions.len(), 2);
        assert!(mentions[0].is_team());
        assert_eq!(mentions[0].name(), "lead-architect");
        assert!(mentions[1].is_team());
        assert_eq!(mentions[1].name(), "qa-team");
    }

    #[test]
    fn test_parse_mentions_with_custom_lookup() {
        let input = "Hey @customteam and @special-kwant";
        let mentions = parse_mentions_with_lookup(input, |tag| match tag {
            "customteam" => Some(true),
            "special-kwant" => Some(false),
            _ => None,
        });
        assert_eq!(mentions.len(), 2);
        assert!(mentions[0].is_team());
        assert!(mentions[1].is_kwant());
    }

    /// The live kwant, 2026-10-25: "manage @mr.absurdia tiktok channel" posted "Not sent to mr".
    #[test]
    fn a_dotted_handle_is_not_a_mention() {
        let names = ["Community", "Analyst", "mr"];
        let m = handoff_mentions("manage @mr.absurdia tiktok channel", &names);
        assert_eq!(m, HandoffMentions::default(), "neither a target nor an unknown name to report");
        let m = handoff_mentions("@Analyst, look at @some.brand_2.official and @acme.io", &names);
        assert_eq!((m.targets, m.unknown), (vec![1], vec![]));
        // A mention ending a sentence still counts, and so does one before "..."
        assert_eq!(handoff_targets("Over to @Analyst. Thanks!", &names), vec![1]);
        assert_eq!(handoff_targets("Over to @Analyst.", &names), vec![1]);
        assert_eq!(handoff_targets("@Community... then @Analyst", &names), vec![0, 1]);
        assert!(parse_mentions("follow @mr.absurdia on TikTok").is_empty());
    }

    /// QA on 0.6.4 (2026-11-02): the Concierge linked a TikTok video and got "Not sent to
    /// munichspots: no teammate has that name here". A handle in a link names an account, not a bot.
    #[test]
    fn a_handle_in_a_link_is_not_a_mention() {
        let names = ["Community", "Analyst", "Growth", "Security"];
        let reply = "Try https://www.tiktok.com/@munichspots/video/7273068214848982304 and @Analyst, check it";
        let m = handoff_mentions(reply, &names);
        assert_eq!((m.targets, m.unknown), (vec![1], vec![]));
        let m = handoff_mentions("See tiktok.com/@munichspots, (https://medium.com/@awriter) and @Community", &names);
        assert_eq!((m.targets, m.unknown), (vec![0], vec![]));
        let m = handoff_mentions("[@munichspots](https://www.tiktok.com/@munichspots) for @Analyst", &names);
        assert_eq!((m.targets, m.unknown), (vec![1], vec![]));
        assert!(parse_mentions("https://www.tiktok.com/@munichspots/video/7273068214848982304").is_empty());
        // Mentions next to a slash, or in brackets that aren't a link, still count
        assert_eq!(handoff_targets("@Growth/@Security, please", &names), vec![2, 3]);
        assert_eq!(handoff_targets("[@Analyst] and/or @Community", &names), vec![1, 0]);
    }

    /// QA on 0.6.4 (M1-2): a reply named the account the person linked as plain "@munichspots".
    #[test]
    fn a_linked_account_is_found_by_its_handle() {
        let link = "Like https://www.tiktok.com/@munichspots/video/7273068214848982304?";
        assert!(links_handle(link, "munichspots") && links_handle(link, "MunichSpots"));
        assert!(links_handle("by [@munichspots](https://www.tiktok.com/@munichspots)", "munichspots"));
        assert!(!links_handle(link, "munich") && !links_handle(link, "munichspots2"));
        // Plain mentions don't link an account
        assert!(!links_handle("Ask @munichspots, or @Analyst", "munichspots"));
    }

    /// Oleks's screenshot (2026-10-24): "Handing off now: @Social revise …, @Writer draft Pillar 1 …"
    /// asks; "As @SEO found, …" only credits.
    #[test]
    fn credit_only_mentions_ask_nothing_new() {
        let handoff = "Handing off now: @Social revise the hooks, @Writer draft Pillar 1, @SEO write the brief.";
        for n in ["Social", "Writer", "SEO"] {
            assert!(!only_credited(handoff, n), "{n} is asked");
        }
        assert!(only_credited("As @SEO found, the keyword is taken. Thanks to @Writer the draft is done.", "SEO"));
        assert!(only_credited("As @SEO found, the keyword is taken. Thanks to @Writer the draft is done.", "Writer"));
        assert!(only_credited("@Social suggested three hooks; I picked the second.", "social"));
        // One real ask among credits is an ask
        assert!(!only_credited("As @SEO found, the keyword is taken. @SEO, pick another one.", "SEO"));
        assert!(!only_credited("@Writer, thanks! Now tighten Pillar 2.", "Writer"));
        assert!(!only_credited("no mention here", "Writer"));
        assert!(!only_credited("@Writers found it", "Writer"), "another name");
    }
}
