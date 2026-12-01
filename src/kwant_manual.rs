//! The kwant manual (kwant-help, kg2): what kwant can do and where it is in the app, built into
//! the binary by build.rs (`build_manual.rs`) from the docs pages, the features registry
//! (`docs/manual/features.json`) and What's new. [`search`] answers a question from it with a
//! plain local score (word matches on title, keywords, path and text; no model, no network), and
//! says nothing was found below [`FOUND_AT`] rather than guess. `server::kwant_help` is the tool.
//!
//! Std only on purpose: it is the part with the rules, and it can be tested without the server.

/// One manual entry. `kind`: setting, howto, kit or tool (the registry), docs (a docs page or one
/// of its sections), whatsnew (one version) or whatsnew_item (one highlight).
#[derive(Debug)]
pub struct Entry {
    pub id: &'static str,
    pub kind: &'static str,
    pub title: &'static str,
    /// The docs page (or What's new version) a section belongs to; empty for the registry.
    pub page: &'static str,
    /// The answer: at most 50 words.
    pub summary: &'static str,
    /// More words to match on (a docs section's text); never returned.
    pub text: &'static str,
    /// The real UI labels to reach it, e.g. Settings › All spaces › Bots on their own › Pocket apps.
    pub path: &'static [&'static str],
    pub url: &'static str,
    /// The frontend's Settings address (`settings/app/bots`), for Show me.
    pub screen_id: Option<&'static str>,
    /// The row's id on that screen (`pocket-apps`), for Show me.
    pub control_id: Option<&'static str>,
    pub keywords: &'static [&'static str],
    /// The always-on tools this entry explains.
    pub tools: &'static [&'static str],
    /// The pocket kit this entry explains.
    pub kit: Option<&'static str>,
    /// For What's new: the version it is about.
    pub version: Option<&'static str>,
}

include!(concat!(env!("OUT_DIR"), "/kwant_manual.rs"));

/// The version of kwant this manual describes.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The lowest score an answer needs (see [`score`]): about every word of the question has to be
/// in the entry's title, keywords or path, or most of them plus the rest in its text.
pub const FOUND_AT: f32 = 0.75;
/// The most words of an answer.
pub const ANSWER_WORDS: usize = 50;

/// Words that say nothing about which part of kwant is meant.
const STOP: &[&str] = &[
    "a", "an", "the", "how", "do", "does", "did", "i", "i'm", "im", "can", "could", "would", "should", "will", "my", "me", "we", "our", "you",
    "your", "it", "its", "is", "are", "was", "be", "to", "of", "in", "for", "with", "from", "about", "at", "by", "this", "that", "these", "those",
    "what", "whats", "where", "which", "who", "when", "why", "there", "here", "please", "want", "need", "way", "get", "kwant", "kwnt", "and", "or",
    "into", "up", "some", "any", "just", "also", "so", "if", "then", "than", "one", "is", "am", "has", "have", "tell", "show", "help", "find",
    "possible", "s", "let", "able",
];

/// Lower-case words of `s` (a version like `0.10.1` stays one word), plural `s` dropped.
pub fn words(s: &str) -> Vec<String> {
    let lower = s.to_lowercase().replace(['’', '‘'], "'");
    lower
        .split(|c: char| !(c.is_alphanumeric() || c == '.' || c == '\''))
        .map(|w| w.trim_matches(|c| c == '.' || c == '\''))
        .map(|w| w.strip_suffix("'s").unwrap_or(w))
        .filter(|w| !w.is_empty())
        .map(stem)
        .collect()
}

fn stem(w: &str) -> String {
    if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") && !w.ends_with("us") && !w.chars().any(|c| c.is_ascii_digit()) {
        return w[..w.len() - 1].to_string();
    }
    w.to_string()
}

/// The words of a question that can pick an entry.
pub fn content_words(question: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in words(question) {
        if !STOP.contains(&w.as_str()) && !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

fn is_version(w: &str) -> bool {
    w.contains('.') && w.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

struct Index {
    strong: Vec<std::collections::HashSet<String>>,
    weak: Vec<std::collections::HashSet<String>>,
    phrases: Vec<Vec<Vec<String>>>,
}

fn index() -> &'static Index {
    static INDEX: std::sync::OnceLock<Index> = std::sync::OnceLock::new();
    INDEX.get_or_init(|| {
        let mut idx = Index { strong: Vec::new(), weak: Vec::new(), phrases: Vec::new() };
        for e in MANUAL {
            let mut strong: std::collections::HashSet<String> = words(e.title).into_iter().collect();
            for k in e.keywords.iter().chain(e.path.iter()) {
                strong.extend(words(k));
            }
            for t in e.tools {
                strong.extend(words(&t.replace('_', " ")));
            }
            if let Some(v) = e.version {
                strong.insert(v.to_string());
            }
            let mut weak: std::collections::HashSet<String> = words(e.summary).into_iter().collect();
            weak.extend(words(e.text));
            weak.extend(words(e.page));
            idx.strong.push(strong);
            idx.weak.push(weak);
            idx.phrases.push(e.keywords.iter().map(|k| content_words(k)).filter(|p| p.len() >= 2).collect());
        }
        idx
    })
}

/// How well entry `i` answers the question's content words `q`: each word counts 1 when it is in
/// the title, keywords, path or tool names, 0.4 when only in the summary or text, 0 otherwise,
/// averaged over the words; a keyword phrase whose every word is asked adds 0.25. A version in the
/// question must be the entry's own version or the entry doesn't count.
fn score(i: usize, q: &[String]) -> (f32, usize) {
    let idx = index();
    let e = &MANUAL[i];
    if q.is_empty() {
        return (0.0, 0);
    }
    let mut sum = 0.0;
    let mut strong = 0;
    for w in q {
        if is_version(w) && e.version.is_some_and(|v| v != w) {
            return (0.0, 0);
        }
        if idx.strong[i].contains(w) {
            sum += 1.0;
            strong += 1;
        } else if idx.weak[i].contains(w) {
            sum += 0.4;
        }
    }
    let mut s = sum / q.len() as f32;
    if idx.phrases[i].iter().any(|p| p.iter().all(|w| q.contains(w))) {
        s += 0.25;
    }
    (s, strong)
}

/// The registry first, then docs, then What's new: on a tie the entry made for answering wins.
fn rank(kind: &str) -> u8 {
    match kind {
        "setting" | "howto" | "kit" | "tool" => 0,
        "whatsnew" => 1,
        "docs" => 2,
        _ => 3,
    }
}

/// [`search`]'s answer: the best entry when it clears [`FOUND_AT`], else the closest one (if any
/// entry shares a word with the question).
#[derive(Debug)]
pub enum Hit {
    Found(&'static Entry),
    NotFound { closest: Option<&'static Entry> },
}

/// The best entry for `question`. "What's new" with no version means this build's version.
pub fn search(question: &str) -> Hit {
    search_where(question, |_| true)
}

/// [`search`] over only the entries `keep` allows: a skipped entry is neither the answer nor the
/// closest one (kwant_help skips a pocket kit this build doesn't register).
pub fn search_where(question: &str, keep: impl Fn(&Entry) -> bool) -> Hit {
    let mut q = content_words(question);
    let lower = question.to_lowercase().replace('’', "'");
    if (lower.contains("what's new") || lower.contains("whats new")) && !q.iter().any(|w| is_version(w)) {
        let this = if MANUAL.iter().any(|e| e.version == Some(VERSION)) { VERSION } else { latest_version().unwrap_or(VERSION) };
        q.push(this.to_string());
    }
    let mut best: Option<(f32, usize, usize)> = None;
    for (i, e) in MANUAL.iter().enumerate() {
        if !keep(e) {
            continue;
        }
        let (s, strong) = score(i, &q);
        if s <= 0.0 {
            continue;
        }
        let better = match best {
            None => true,
            Some((bs, _, bi)) => s > bs + 1e-6 || ((s - bs).abs() <= 1e-6 && rank(e.kind) < rank(MANUAL[bi].kind)),
        };
        if better {
            best = Some((s, strong, i));
        }
    }
    match best {
        Some((s, strong, i)) if s >= FOUND_AT && strong >= 1 => Hit::Found(&MANUAL[i]),
        Some((_, _, i)) => Hit::NotFound { closest: Some(&MANUAL[i]) },
        None => Hit::NotFound { closest: None },
    }
}

fn latest_version() -> Option<&'static str> {
    let key = |v: &str| v.split('.').map(|p| p.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    MANUAL.iter().filter(|e| e.kind == "whatsnew").filter_map(|e| e.version).max_by_key(|v| key(v))
}

/// `summary` cut to [`ANSWER_WORDS`] words.
pub fn answer_md(e: &Entry) -> String {
    let words: Vec<&str> = e.summary.split_whitespace().collect();
    if words.len() <= ANSWER_WORDS {
        return words.join(" ");
    }
    format!("{}…", words[..ANSWER_WORDS].join(" "))
}

/// `s` starts with the ASCII `prefix`, ignoring case (byte-safe for any input).
fn starts_with_ascii(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.is_char_boundary(prefix.len()) && s[..prefix.len()].eq_ignore_ascii_case(prefix)
}

/// What the person asked about, for "I couldn't find “<thing>” in the kwant manual": the question
/// without a lead such as "how do I", a trailing "in kwant", quotes and its question mark, at most
/// 80 characters. Leads are tried in order and the first wins ("what's new in 9.9.9" stays whole).
pub fn thing(question: &str) -> String {
    let mut t = question.trim().trim_end_matches(['?', '.', '!']).trim().to_string();
    for lead in [
        "how do i ", "how can i ", "how do you ", "how do we ", "how to ", "can i ", "can you ", "can kwant ", "does kwant have ", "does kwant support ", "does kwant ",
        "is there a way to ", "is there an ", "is there a ", "where do i ", "where is ", "where can i ", "is it possible to ",
    ] {
        if starts_with_ascii(&t, lead) {
            t = t[lead.len()..].to_string();
            break;
        }
    }
    for tail in [" in kwant", " on kwant", " with kwant", " from kwant"] {
        let cut = t.len().wrapping_sub(tail.len());
        if t.len() > tail.len() && t.is_char_boundary(cut) && t[cut..].eq_ignore_ascii_case(tail) {
            t.truncate(cut);
            break;
        }
    }
    // the line puts the thing in “ ”, so quotes of its own would pair up wrongly (QA, Rigel)
    let mut t: String = t.chars().filter(|c| !matches!(c, '"' | '“' | '”')).collect::<String>().trim().to_string();
    if t.chars().count() > 80 {
        t = t.chars().take(79).collect::<String>() + "…";
    }
    t
}

/// The line a bot says when the manual has no answer (design.md A.7).
pub fn not_found_line(question: &str) -> String {
    format!("I couldn't find “{}” in the kwant {VERSION} manual, so I won't guess.", thing(question))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(q: &str) -> &'static Entry {
        match search(q) {
            Hit::Found(e) => e,
            Hit::NotFound { closest } => panic!("{q:?}: not found (closest {:?})", closest.map(|e| e.id)),
        }
    }

    #[test]
    fn the_build_embeds_every_source() {
        let count = |k: &str| MANUAL.iter().filter(|e| e.kind == k).count();
        assert!(MANUAL.len() >= 300, "{} entries", MANUAL.len());
        assert!(count("setting") + count("howto") + count("kit") + count("tool") >= 30);
        // every docs page (27) and the Pocket apps page has its page entry
        let pages = MANUAL.iter().filter(|e| e.kind == "docs" && !e.url.contains('#')).count();
        assert!(pages >= 28, "{pages} docs pages");
        assert!(MANUAL.iter().any(|e| e.url == "https://kwant.si/pocket-apps#off"));
        assert!(count("whatsnew") >= 60, "{} versions", count("whatsnew"));
        assert!(MANUAL.iter().any(|e| e.kind == "whatsnew" && e.version == Some(VERSION)), "What's new for {VERSION}");
        for e in MANUAL {
            assert!(e.summary.split_whitespace().count() <= ANSWER_WORDS, "{}: summary over {ANSWER_WORDS} words", e.id);
            assert!(!e.title.is_empty() && e.url.starts_with("https://"), "{}", e.id);
            // a Windows (CRLF) checkout builds the same manual
            assert!(![e.title, e.page, e.summary, e.text, e.url].iter().any(|s| s.contains('\r')), "{}: carriage return", e.id);
            // no HTML tags or shot markers left (placeholders like `<server>` or `<pid>` in code samples are text)
            let tag = ["<p>", "<p class", "</", "<a href", "<code>", "<span", "<br>", "<br/", "<li>", "<em>", "<strong>", "{{"];
            assert!(!tag.iter().any(|t| e.summary.contains(t) || e.text.contains(t)), "{}: markup left in {:?}", e.id, e.summary);
        }
    }

    #[test]
    fn how_to_questions_find_the_right_place() {
        let fixtures: &[(&str, &str, &[&str])] = &[
            ("How do I turn on pocket apps?", "feature-pocket-apps-switch", &["Settings", "All spaces", "Bots on their own", "Pocket apps"]),
            ("turn off pocket apps", "feature-pocket-apps-switch", &["Settings", "All spaces", "Bots on their own", "Pocket apps"]),
            ("How do I add a Claude account?", "feature-accounts-add", &["Settings", "This space", "Apps & accounts", "AI accounts", "Add an account"]),
            ("How can I make a team?", "feature-team-make", &["Team chats", "New team"]),
            ("create a new bot", "feature-bot-make", &["Direct chats", "New bot"]),
            ("How do I schedule a routine every morning?", "feature-routine-make", &["Settings", "This space", "Routines", "New routine"]),
            ("connect Telegram", "feature-telegram-pair", &["Settings", "This space", "Apps & accounts", "Advanced", "Telegram"]),
            ("How do I add an MCP server?", "feature-mcp-add", &["Settings", "This space", "Apps & accounts", "Advanced"]),
            ("Where do I set the daily spending stop?", "feature-spend-stop", &["Settings", "All spaces", "Usage"]),
            ("how do I install kwant on my iPhone", "feature-phone-install", &["Settings", "All spaces", "General", "Use kwant on your phone"]),
            ("Can kwant run a Secret Santa?", "feature-kit-santa", &[]),
        ];
        for (q, id, path) in fixtures {
            let e = found(q);
            assert_eq!(e.id, *id, "{q:?}");
            assert_eq!(e.path, *path, "{q:?}");
        }
        let e = found("How do I turn on pocket apps?");
        assert_eq!((e.screen_id, e.control_id), (Some("settings/app/bots"), Some("pocket-apps")));
    }

    #[test]
    fn whats_new_names_the_version() {
        let e = found("what's new in 0.10.1");
        assert_eq!((e.kind, e.version), ("whatsnew", Some("0.10.1")));
        assert_eq!(e.path, ["Settings", "All spaces", "General", "What’s new"]);
        let e = found("What’s new in 0.9.62?");
        assert_eq!(e.version, Some("0.9.62"));
        let e = found("what's new?");
        assert_eq!(e.kind, "whatsnew");
        assert!(e.version.is_some());
    }

    #[test]
    fn what_isnt_in_the_manual_is_not_found() {
        for q in ["How do I export to PDF?", "dark mode for the TV page", "Can I pay with Stripe?", "what's new in 9.9.9", "", "how do I"] {
            assert!(matches!(search(q), Hit::NotFound { .. }), "{q:?} found {:?}", search(q));
        }
        assert_eq!(not_found_line("How do I export to PDF?"), format!("I couldn't find “export to PDF” in the kwant {VERSION} manual, so I won't guess."));
        // copy-check fix 2: the person's words in quotes, leads and a trailing "kwant" dropped
        assert_eq!(thing("Does kwant have dark mode?"), "dark mode");
        assert_eq!(thing("Can you send SMS from kwant?"), "send SMS");
        assert_eq!(thing("Is there an \"undo\" button?"), "undo button");
        assert_eq!(thing("“dark mode”"), "dark mode");
        assert_eq!(thing("what's new in 9.9.9"), "what's new in 9.9.9");
        // untrusted input never panics: a Kelvin sign lowercases to an ASCII k of another length
        assert_eq!(thing("Can \u{212A}want export?"), "Can \u{212A}want export");
        assert_eq!(thing("x in \u{212A}want"), "x in \u{212A}want");
    }

    #[test]
    fn answers_stay_short() {
        for e in MANUAL {
            assert!(answer_md(e).split_whitespace().count() <= ANSWER_WORDS, "{}", e.id);
        }
        assert_eq!(thing(&"x".repeat(200)).chars().count(), 80);
    }

    #[test]
    fn words_and_stems() {
        assert_eq!(content_words("How do I turn on Pocket Apps?"), ["turn", "on", "pocket", "app"]);
        assert_eq!(content_words("what’s new in 0.10.1"), ["new", "0.10.1"]);
        assert!(is_version("0.10.1") && !is_version("e.g"));
    }
}
