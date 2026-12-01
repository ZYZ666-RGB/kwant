//! Checks every block set before it is stored, and again when a stored one is read back.

use std::collections::HashSet;

use super::items::severity_of;
use super::selector::plain;
use super::recipe::{
    GLYPHS, GROUP_MAX, INGREDIENTS, INGREDIENT_MAX, MAX_LEAD, MAX_NOTES, MAX_TIMES, NOTE_MAX, QTY_MAX, SERVES, STEPS, STEP_MAX,
    TIME_LABEL_MAX, TIME_TEXT_MAX,
};
use super::{AxisKind, Block, ChartKind, ResultSet, Role, Variant, ENABLED_TYPES, MAX_PAYLOAD, PICK_REASON, VERSION};

/// `Ok` when `set` is a block set this build may store and serve. With `reply`, every label, unit,
/// cell and item must also be text of that reply (values are copied, never made up).
pub fn validate(set: &ResultSet, reply: Option<&str>) -> Result<(), String> {
    if set.version != VERSION {
        return Err(format!("unknown version {}", set.version));
    }
    if set.blocks.len() != 1 {
        return Err(format!("{} blocks; v1 has exactly one", set.blocks.len()));
    }
    if let Some(off) = set.blocks.iter().find(|b| !ENABLED_TYPES.contains(&b.kind())) {
        return Err(format!("type {} is not enabled", off.kind()));
    }
    let mut texts: Vec<&str> = Vec::new();
    for (i, block) in set.blocks.iter().enumerate() {
        if block.id() != format!("b{i}") {
            return Err(format!("block id {:?}", block.id()));
        }
        if let Some(title) = block.title() {
            check_text(title, 300, "title")?;
            texts.push(title);
        }
        check_source(block)?;
        // `present_result` may declare a comparison, steps or recipe block itself (`bot_declared`,
        // grounded against the reply by its call); the typed task and file blocks come from kwant's data.
        let prov = block.provenance().kind.as_str();
        let prov_ok = match block {
            Block::Comparison(_) | Block::Steps(_) | Block::Recipe(_) => matches!(prov, "reply_text" | "bot_declared"),
            Block::Verification(_) | Block::Files(_) | Block::Pocket(_) => prov == "kwant_data",
            _ => prov == "reply_text",
        };
        if !prov_ok {
            return Err(format!("{} provenance", block.kind()));
        }
        // Only text copied from the reply is checked against it.
        let strict = prov == "reply_text";
        match block {
            Block::Recipe(r) => {
                if let Some(n) = r.serves {
                    if !(SERVES.0..=SERVES.1).contains(&n) || reply.is_some_and(|reply| !reply.contains(&n.to_string())) {
                        return Err(format!("serves {n}"));
                    }
                }
                if r.times.len() > MAX_TIMES {
                    return Err(format!("{} times", r.times.len()));
                }
                for t in &r.times {
                    check_text(&t.label, TIME_LABEL_MAX, "time label")?;
                    check_text(&t.text, TIME_TEXT_MAX, "time")?;
                    texts.push(&t.label);
                    texts.push(&t.text);
                }
                if !(INGREDIENTS.0..=INGREDIENTS.1).contains(&r.ingredients.len()) {
                    return Err(format!("{} ingredients", r.ingredients.len()));
                }
                for (k, i) in r.ingredients.iter().enumerate() {
                    if i.id != format!("i{k}") {
                        return Err(format!("ingredient id {:?}", i.id));
                    }
                    check_text(&i.text, INGREDIENT_MAX, "ingredient")?;
                    if let Some(q) = &i.qty {
                        check_text(q, QTY_MAX, "qty")?;
                        if !q.starts_with(|c: char| c.is_ascii_digit() || GLYPHS.contains(&c)) {
                            return Err(format!("qty {q:?}"));
                        }
                    }
                    if let Some(g) = &i.group {
                        check_text(g, GROUP_MAX, "group")?;
                        texts.push(g);
                    }
                    // qty + text is the line as the reply wrote it
                    let line = i.line();
                    if reply.is_some_and(|reply| !reply.contains(&line)) {
                        return Err(format!("{line:?} is not text of the reply"));
                    }
                }
                if !(STEPS.0..=STEPS.1).contains(&r.steps.len()) {
                    return Err(format!("{} steps", r.steps.len()));
                }
                for (k, step) in r.steps.iter().enumerate() {
                    if step.id != format!("s{k}") {
                        return Err(format!("step id {:?}", step.id));
                    }
                    check_text(&step.text, STEP_MAX, "step")?;
                    texts.push(&step.text);
                }
                if r.notes.len() > MAX_NOTES {
                    return Err(format!("{} notes", r.notes.len()));
                }
                for n in &r.notes {
                    check_text(n, NOTE_MAX, "note")?;
                    texts.push(n);
                }
            }
            Block::Comparison(c) => {
                if !(2..=8).contains(&c.columns.len()) {
                    return Err(format!("{} columns", c.columns.len()));
                }
                for (k, col) in c.columns.iter().enumerate() {
                    if col.key != format!("c{k}") {
                        return Err(format!("column key {:?}", col.key));
                    }
                    check_label(&col.label, "column label")?;
                    if strict {
                        texts.push(&col.label);
                    }
                    match &col.unit {
                        Some(_) if !col.numeric => return Err("a unit on a text column".into()),
                        Some(unit) => {
                            check_text(unit, 10, "unit")?;
                            if strict {
                                texts.push(unit);
                            }
                        }
                        None => {}
                    }
                    if k == 0 && col.role.is_some_and(|r| r != Role::Label) || k > 0 && col.role == Some(Role::Label) {
                        return Err(format!("column {k} role"));
                    }
                }
                if !(3..=50).contains(&c.rows.len()) {
                    return Err(format!("{} rows", c.rows.len()));
                }
                let mut labels = HashSet::new();
                for (r, row) in c.rows.iter().enumerate() {
                    if row.id != format!("r{r}") {
                        return Err(format!("row id {:?}", row.id));
                    }
                    if row.cells.len() != c.columns.len() {
                        return Err(format!("row {r} has {} cells", row.cells.len()));
                    }
                    check_label(&row.cells[0], "row label")?;
                    if !labels.insert(label_key(&row.cells[0])) {
                        return Err(format!("row label {:?} repeats", row.cells[0]));
                    }
                    for cell in &row.cells {
                        check_cell(cell)?;
                        if strict {
                            texts.push(cell);
                        }
                    }
                }
                match (&c.highlight_row, &c.highlight_reason) {
                    (None, None) => {}
                    (Some(row), Some(reason)) => {
                        if !c.rows.iter().any(|r| &r.id == row) {
                            return Err(format!("highlight_row {row:?} is not a row"));
                        }
                        if reason != PICK_REASON {
                            return Err("highlight_reason".into());
                        }
                    }
                    _ => return Err("highlight_row and highlight_reason come together".into()),
                }
            }
            Block::Chart(c) => {
                check_label(&c.x.label, "axis label")?;
                texts.push(&c.x.label);
                let axis_ok = matches!((c.chart_kind, c.x.kind), (ChartKind::Line, AxisKind::Time) | (ChartKind::Bar, AxisKind::Category));
                if !axis_ok {
                    return Err("chart axis".into());
                }
                if !(1..=4).contains(&c.series.len()) {
                    return Err(format!("{} series", c.series.len()));
                }
                for (k, s) in c.series.iter().enumerate() {
                    if s.key != format!("s{k}") {
                        return Err(format!("series key {:?}", s.key));
                    }
                    check_label(&s.label, "series label")?;
                    texts.push(&s.label);
                    if let Some(unit) = &s.unit {
                        check_text(unit, 10, "unit")?;
                        texts.push(unit);
                    }
                }
                // One shared axis means one unit; the client draws no chart whose series differ
                if c.series.iter().any(|s| s.unit != c.series[0].unit) {
                    return Err("series in more than one unit".into());
                }
                if !(3..=60).contains(&c.points.len()) || c.chart_kind == ChartKind::Bar && c.points.len() < 5 {
                    return Err(format!("{} points", c.points.len()));
                }
                let mut xs = HashSet::new();
                for (k, p) in c.points.iter().enumerate() {
                    if p.id != format!("p{k}") {
                        return Err(format!("point id {:?}", p.id));
                    }
                    check_label(&p.x, "point label")?;
                    if !xs.insert(p.x.as_str()) {
                        return Err(format!("point {:?} repeats", p.x));
                    }
                    texts.push(&p.x);
                    if p.cells.len() != c.series.len() || p.values.len() != c.series.len() {
                        return Err(format!("point {k} has {} cells, {} values", p.cells.len(), p.values.len()));
                    }
                    if p.values.iter().flatten().any(|v| !in_range(*v)) {
                        return Err("a value that isn't a number or is out of range".into());
                    }
                    for cell in &p.cells {
                        check_cell(cell)?;
                        if !cell.trim().is_empty() {
                            texts.push(cell);
                        }
                    }
                }
                if c.points.iter().all(|p| p.values.iter().all(Option::is_none)) {
                    return Err("a chart with no values".into());
                }
                if let Some(summary) = &c.summary {
                    check_text(summary, 300, "summary")?;
                    texts.push(summary);
                }
            }
            Block::Metrics(m) => {
                if !(2..=6).contains(&m.items.len()) {
                    return Err(format!("{} metrics", m.items.len()));
                }
                for (k, x) in m.items.iter().enumerate() {
                    if x.id != format!("m{k}") {
                        return Err(format!("metric id {:?}", x.id));
                    }
                    check_text(&x.label, 200, "metric label")?;
                    check_text(&x.value_text, 100, "metric value")?;
                    if !in_range(x.value) {
                        return Err("a value that isn't a number or is out of range".into());
                    }
                    texts.extend([x.label.as_str(), x.value_text.as_str()]);
                    if let Some(unit) = &x.unit {
                        check_text(unit, 10, "unit")?;
                        if !x.value_text.contains(unit.as_str()) {
                            return Err(format!("unit {unit:?} is not in its value"));
                        }
                    }
                    if let Some(note) = &x.note {
                        check_text(note, 300, "note")?;
                        texts.push(note);
                    }
                }
            }
            Block::Facts(f) => {
                if !(3..=12).contains(&f.items.len()) {
                    return Err(format!("{} facts", f.items.len()));
                }
                for (k, x) in f.items.iter().enumerate() {
                    if x.id != format!("f{k}") {
                        return Err(format!("fact id {:?}", x.id));
                    }
                    check_text(&x.label, 200, "fact label")?;
                    check_text(&x.value, 300, "fact value")?;
                    texts.extend([x.label.as_str(), x.value.as_str()]);
                }
            }
            Block::Steps(s) => {
                if !(3..=20).contains(&s.items.len()) {
                    return Err(format!("{} steps", s.items.len()));
                }
                for (k, item) in s.items.iter().enumerate() {
                    if item.id != format!("s{k}") {
                        return Err(format!("step id {:?}", item.id));
                    }
                    check_text(&item.text, 300, "step")?;
                    if strict {
                        texts.push(&item.text);
                    }
                    let shape = match s.variant {
                        Variant::Steps => item.done.is_none() && item.when.is_none(),
                        Variant::Checklist => item.done.is_some() && item.when.is_none(),
                        Variant::Timeline => item.done.is_none() && item.when.is_some(),
                    };
                    if !shape {
                        return Err(format!("step {k} doesn't fit its variant"));
                    }
                    for extra in [&item.when, &item.owner].into_iter().flatten() {
                        check_text(extra, 60, "step label")?;
                        if strict {
                            texts.push(extra);
                        }
                    }
                }
            }
            Block::Cards(c) => {
                if !(3..=12).contains(&c.items.len()) {
                    return Err(format!("{} cards", c.items.len()));
                }
                for (k, x) in c.items.iter().enumerate() {
                    if x.id != format!("k{k}") {
                        return Err(format!("card id {:?}", x.id));
                    }
                    check_text(&x.title, 200, "card title")?;
                    check_text(&x.description, 300, "card description")?;
                    texts.extend([x.title.as_str(), x.description.as_str()]);
                    if let Some(url) = &x.url {
                        let safe = url.starts_with("https://")
                            && url.len() <= 2048
                            && !url.contains(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"' | '\'' | '`'))
                            && has_plain_host(url);
                        if !safe {
                            return Err("a card link that isn't a plain https link".into());
                        }
                        texts.push(url);
                    }
                    if x.meta.len() > 4 {
                        return Err("card meta".into());
                    }
                    for m in &x.meta {
                        check_text(m, 40, "card meta")?;
                        texts.push(m);
                    }
                }
            }
            Block::Findings(f) => {
                if !(2..=30).contains(&f.items.len()) {
                    return Err(format!("{} findings", f.items.len()));
                }
                for (k, x) in f.items.iter().enumerate() {
                    if x.id != format!("x{k}") {
                        return Err(format!("finding id {:?}", x.id));
                    }
                    if severity_of(&x.severity_text) != Some(x.severity) {
                        return Err(format!("severity {:?} for {:?}", x.severity, x.severity_text));
                    }
                    check_text(&x.title, 300, "finding title")?;
                    texts.extend([x.severity_text.as_str(), x.title.as_str()]);
                    if !x.detail.is_empty() {
                        check_text(&x.detail, 300, "finding detail")?;
                        texts.push(&x.detail);
                    }
                    if x.refs.len() > 10 {
                        return Err("too many refs".into());
                    }
                    for r in &x.refs {
                        check_text(&r.path, 300, "ref")?;
                        if r.path.contains("://") || r.path.contains(char::is_whitespace) {
                            return Err("a ref that isn't a path".into());
                        }
                        texts.push(&r.path);
                    }
                }
            }
            Block::Verification(v) => {
                let task = v.provenance.reference.as_deref().and_then(|r| r.strip_prefix("task:"));
                if v.provenance.kind != "kwant_data" || task.is_none_or(|t| t.is_empty() || t != v.target.id) {
                    return Err("verification provenance".into());
                }
                if v.target.kind != "task" {
                    return Err("verification target".into());
                }
                check_text(&v.target.id, 200, "verification target id")?;
                check_text(&v.target.title, 300, "verification target title")?;
                check_text(&v.summary, 300, "verification summary")?;
                if let Some(title) = &v.title {
                    check_text(title, 300, "verification title")?;
                }
                if v.checks.is_empty() || v.checks.len() > 20 {
                    return Err(format!("{} checks", v.checks.len()));
                }
                for check in &v.checks {
                    if !matches!(check.status.as_str(), "passed" | "failed" | "error" | "pending") {
                        return Err(format!("check status {:?}", check.status));
                    }
                    check_text(&check.id, 200, "check id")?;
                    check_text(&check.label, 300, "check label")?;
                    check_text(&check.kind, 100, "check kind")?;
                    if let Some(excerpt) = &check.excerpt {
                        check_text(excerpt, 300, "check excerpt")?;
                    }
                    if let Some(at) = &check.checked_at {
                        check_text(at, 100, "check time")?;
                    }
                }
            }
            Block::Files(files) => {
                if files.provenance.kind != "kwant_data"
                    || files.provenance.reference.as_deref().is_none_or(|r| !r.starts_with("attachment:") || r.len() > 200)
                {
                    return Err("files provenance".into());
                }
                if let Some(title) = &files.title {
                    check_text(title, 300, "files title")?;
                }
                if files.items.is_empty() || files.items.len() > 10 {
                    return Err(format!("{} files", files.items.len()));
                }
                for item in &files.items {
                    check_text(&item.id, 200, "file id")?;
                    check_text(&item.attachment_id, 200, "attachment id")?;
                    check_text(&item.name, 300, "file name")?;
                    check_text(&item.mime, 200, "file type")?;
                    if item.size_bytes < 0 {
                        return Err("a negative file size".into());
                    }
                    match &item.preview {
                        None | Some(super::FilePreview::Image) => {}
                        Some(super::FilePreview::Table { columns, rows, truncated, total_rows, total_cols }) => {
                            // A total only exists on a cut preview and is never below what is shown
                            if (total_rows.is_some() || total_cols.is_some()) && !*truncated {
                                return Err("file totals on a complete preview".into());
                            }
                            if total_rows.is_some_and(|n| n < rows.len() as u64) || total_cols.is_some_and(|n| n < columns.len() as u64) {
                                return Err("a file total below the preview".into());
                            }
                            if columns.is_empty() || columns.len() > 8 {
                                return Err(format!("{} file columns", columns.len()));
                            }
                            if rows.len() > 20 {
                                return Err(format!("{} file rows", rows.len()));
                            }
                            for c in columns {
                                if c.chars().count() > 300 || has_html(c) {
                                    return Err("a file column label".into());
                                }
                            }
                            for row in rows {
                                if row.len() != columns.len() {
                                    return Err("file row width".into());
                                }
                                for cell in row {
                                    if cell.chars().count() > 300 || has_html(cell) {
                                        return Err("a file cell".into());
                                    }
                                }
                            }
                        }
                        Some(super::FilePreview::Text { excerpt, truncated, total_lines }) => {
                            if let Some(n) = total_lines {
                                if !*truncated || *n < excerpt.lines().count() as u64 {
                                    return Err("a file line total".into());
                                }
                            }
                            if excerpt.chars().count() > 4000 || has_html(excerpt) {
                                return Err("a file excerpt".into());
                            }
                        }
                    }
                }
            }
            Block::Pocket(p) => check_pocket(p)?,
        }
    }
    if let Some(reply) = reply {
        if let Some(t) = texts.iter().find(|t| !reply.contains(**t)) {
            return Err(format!("{t:?} is not text of the reply"));
        }
    }
    let size = serde_json::to_vec(set).map_err(|e| e.to_string())?.len();
    if size > MAX_PAYLOAD {
        return Err(format!("payload of {size} bytes"));
    }
    Ok(())
}

/// The Quizmaster's card (pa3c): kwant's own draft, drawn by the frontend's `validPocket`, whose
/// rules these mirror so a block the server stores is one the chat draws. The parts kwant doesn't
/// fill yet (rounds, live, join, ended, budget, results) must be empty.
fn check_pocket(p: &super::Pocket) -> Result<(), String> {
    const STATES: [&str; 6] = ["writing", "checking", "dry_run_stopped", "ready", "live", "ended"];
    let reference = p.provenance.reference.as_deref().and_then(|r| r.strip_prefix("pocket:"));
    if reference.is_none_or(|r| !id_like(r, 120)) || p.provenance.tool_call_id.is_some() {
        return Err("pocket provenance".into());
    }
    if p.title.is_some() {
        return Err("a pocket title".into());
    }
    if !(3..=32).contains(&p.code.len()) || !id_like(&p.code, 32) {
        return Err("pocket code".into());
    }
    let kit_ok = p.kit.len() <= 24
        && p.kit.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && p.kit.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if !kit_ok {
        return Err("pocket kit".into());
    }
    check_text(&p.name, 80, "pocket name")?;
    if !STATES.contains(&p.state.as_str()) {
        return Err(format!("pocket state {:?}", p.state));
    }
    if let Some(w) = &p.when {
        check_text(w, 160, "pocket time")?;
    }
    if p.paused && p.state != "live" {
        return Err("a paused pocket that isn't live".into());
    }
    if p.progress.as_ref().is_some_and(|g| g.total == 0 || g.done > g.total) {
        return Err("pocket progress".into());
    }
    if let Some(c) = &p.checks {
        if c.matched > c.total || c.swapped.len() > 20 {
            return Err("pocket checks".into());
        }
        for q in &c.swapped {
            check_text(q, 12, "swapped question")?;
        }
    }
    if let Some(d) = &p.dry_run {
        for (t, max, what) in [(&d.stopped_at, 80, "dry run stop"), (&d.what_happened, 400, "dry run line"), (&d.what_im_doing, 400, "dry run line")] {
            if let Some(t) = t {
                check_text(t, max, what)?;
            }
        }
    }
    let passed = p.dry_run.as_ref().map(|d| d.passed);
    if (p.state == "ready" && passed != Some(true)) || (p.state == "dry_run_stopped" && passed == Some(true)) {
        return Err(format!("a {} pocket's dry run", p.state));
    }
    for (t, max, what) in [(&p.eta, 120, "pocket eta"), (&p.opens_line, 200, "pocket opening")] {
        if let Some(t) = t {
            check_text(t, max, what)?;
        }
    }
    if !p.rounds.is_empty() || p.live.is_some() || p.budget.is_some() {
        return Err("a pocket part kwant doesn't fill".into());
    }
    // quiz-card-and-results: an ended pocket's results message carries how it ended and the
    // scores, in the shape the chat's results card takes (`validEnded`, `validResults`)
    if p.ended.is_some() || p.results.is_some() {
        if p.state != "ended" {
            return Err("pocket results before the end".into());
        }
        if let Some(e) = &p.ended {
            check_pocket_ended(e)?;
        }
        if let Some(r) = &p.results {
            check_pocket_results(r)?;
        }
    }
    // pa11: the only join kwant fills says "no quick link" on a ready or live card
    if let Some(j) = &p.join {
        let no_quick = serde_json::json!({ "mode": "anywhere", "wifi_url": null, "anywhere_url": null, "quick_tunnel": false });
        if *j != no_quick || !matches!(p.state.as_str(), "ready" | "live") {
            return Err("a pocket part kwant doesn't fill".into());
        }
    }
    if let Some(n) = &p.notice {
        check_text(n, super::pocket::NOTICE_MAX, "pocket notice")?;
    }
    if p.draft.as_deref().is_some_and(|d| !id_like(d, 64)) {
        return Err("pocket draft".into());
    }
    if p.yours.is_some_and(|n| n > 10_000) {
        return Err("pocket yours".into());
    }
    // santa-create-from-chat: kit `santa` carries `santa` and nothing else does
    if (p.kit == crate::pocket::santa::ID) != p.santa.is_some() {
        return Err("a pocket's santa part".into());
    }
    if let Some(s) = &p.santa {
        check_santa(p, s)?;
    }
    // desk-create-from-chat: kit `desk` carries `desk` and nothing else does
    if (p.kit == crate::pocket::desk::ID) != p.desk.is_some() {
        return Err("a pocket's desk part".into());
    }
    if let Some(d) = &p.desk {
        check_desk(p, d)?;
    }
    // queue-card-in-chat: kit `queue` carries `queue` and nothing else does
    if (p.kit == crate::pocket::queue::ID) != p.queue.is_some() {
        return Err("a pocket's queue part".into());
    }
    if let Some(q) = &p.queue {
        check_queue(p, q)?;
    }
    // party-card-and-results: kit `gather` carries `gather`, kit `wall` carries `wall`, and
    // nothing else does
    if (p.kit == crate::pocket::gather::ID) != p.gather.is_some() {
        return Err("a pocket's gather part".into());
    }
    if let Some(g) = &p.gather {
        check_gather(p, g)?;
    }
    if (p.kit == crate::pocket::wall::ID) != p.wall.is_some() {
        return Err("a pocket's wall part".into());
    }
    if let Some(w) = &p.wall {
        check_wall(p, w)?;
    }
    // trip-split-kit: kit `split` carries `split` and nothing else does
    if (p.kit == crate::pocket::split::ID) != p.split.is_some() {
        return Err("a pocket's split part".into());
    }
    if let Some(t) = &p.split {
        check_split(p, t)?;
    }
    Ok(())
}

/// Keys a Split costs card never has, at any depth: a guest's id, a key, a token or a PIN.
const SPLIT_SECRET_KEYS: [&str; 7] = ["guest_id", "player_id", "key", "host_key", "guest_key", "token", "pin"];

/// A Split costs trip's card (frontend `validSplit`, Pixel): live, or ended with `ended: true`; its
/// join rides inside it (never at the top); members and costs within the kit's caps; no guest id,
/// key, token or PIN; no other kit's part and no quiz results.
fn check_split(p: &super::Pocket, t: &serde_json::Value) -> Result<(), String> {
    use serde_json::Value;
    let Some(o) = t.as_object() else { return Err("a split part that isn't an object".into()) };
    if let Some(k) = find_key(t, &SPLIT_SECRET_KEYS, 0) {
        return Err(format!("a split part carrying {k}"));
    }
    let ended = o.get("ended").and_then(Value::as_bool).ok_or("split ended")?;
    if p.state != if ended { "ended" } else { "live" } {
        return Err(format!("a {} pocket's split", p.state));
    }
    if p.join.is_some() || p.santa.is_some() || p.desk.is_some() || p.queue.is_some() || p.gather.is_some() || p.wall.is_some() || p.results.is_some() {
        return Err("a split pocket with another kit's part".into());
    }
    let members = o.get("members").and_then(Value::as_array).ok_or("split members")?;
    if members.len() > crate::pocket::split::MAX_PEOPLE || members.iter().any(|m| m.get("name").and_then(Value::as_str).is_none_or(|n| utf16_len(n) > 40)) {
        return Err("split members".into());
    }
    let costs = o.get("costs").and_then(Value::as_array).ok_or("split costs")?;
    if costs.len() > crate::pocket::split::MAX_COSTS {
        return Err("split costs".into());
    }
    o.get("currency").and_then(|c| c.get("code")).and_then(Value::as_str).and_then(crate::pocket::split::Currency::of).ok_or("split currency")?;
    Ok(())
}

/// A customer's or the host's own words on a queue's card (the client's `optPlain`): absent, null,
/// empty or a string within `max` with no control character but a tab or newline. The card shows it
/// as plain text, so a `<` a guest typed doesn't refuse the host's card.
fn opt_plain(v: Option<&serde_json::Value>, max: usize) -> bool {
    match v {
        None | Some(serde_json::Value::Null) => true,
        Some(serde_json::Value::String(t)) => utf16_len(t) <= max && !t.chars().any(|c| (c as u32) < 0x20 && c != '\t' && c != '\n'),
        Some(_) => false,
    }
}

/// Keys that would let someone act as a customer or the host on a queue's card: a guest's id, a key
/// or a token, at any depth.
const QUEUE_SECRET_KEYS: [&str; 8] = ["guest", "guest_id", "player_id", "key", "host_key", "guest_key", "token", "pin"];

/// A take-a-number queue's card (frontend `validQueue` and `validPocket`'s queue rules): writing,
/// live or ended; its join rides inside it (never at the top, never a quick tunnel); a known
/// state, whole counts, at most 260 tickets with distinct numbers and at most one called, first
/// names within 40 characters; no guest id, key or token.
fn check_queue(p: &super::Pocket, q: &serde_json::Value) -> Result<(), String> {
    use serde_json::Value;
    if !matches!(p.state.as_str(), "writing" | "live" | "ended") {
        return Err(format!("a queue pocket {:?}", p.state));
    }
    if p.join.is_some() || p.santa.is_some() || p.desk.is_some() || p.gather.is_some() || p.wall.is_some() || p.results.is_some() {
        return Err("a queue pocket with another kit's part".into());
    }
    let Some(o) = q.as_object() else { return Err("a queue part that isn't an object".into()) };
    if let Some(k) = find_key(q, &QUEUE_SECRET_KEYS, 0) {
        return Err(format!("a queue part carrying {k}"));
    }
    match o.get("state").and_then(Value::as_str) {
        Some("setup" | "open" | "paused" | "closed" | "ended") => {}
        None if p.state == "writing" => {}
        _ => return Err("queue state".into()),
    }
    let spec = o.get("spec").filter(|s| !s.is_null());
    if let Some(sp) = spec {
        if !sp.is_object() {
            return Err("queue spec".into());
        }
        opt_pocket_text(sp.get("title").filter(|t| t.as_str() != Some("")), 80, "queue title")?;
        opt_pocket_text(sp.get("line"), 80, "queue line")?;
        opt_pocket_text(sp.get("host_name"), 40, "queue host")?;
        if sp.get("call_minutes").is_some_and(|c| !c.is_null() && c.as_u64().is_none_or(|n| !(1..=10).contains(&n))) {
            return Err("queue call minutes".into());
        }
    }
    let count_ok = |v: Option<&Value>| v.is_none_or(|v| v.is_null() || v.as_u64().is_some_and(|n| n <= 1_000_000));
    for k in ["closed_waiting", "now_serving", "next_number"] {
        if !count_ok(o.get(k)) {
            return Err(format!("queue {k}"));
        }
    }
    if let Some(s) = o.get("summary").filter(|s| !s.is_null()) {
        let Some(s) = s.as_object() else { return Err("queue summary".into()) };
        for k in ["served_today", "skipped_today", "left_today", "waiting", "avg_minutes", "longest_wait_minutes", "days", "served_total", "avg_total_minutes"] {
            if !count_ok(s.get(k)) {
                return Err(format!("queue summary {k}"));
            }
        }
    }
    for (k, max) in [("pause_text", 60), ("close_text", 140)] {
        if !opt_plain(o.get(k), max) {
            return Err(format!("queue {k}"));
        }
    }
    let tickets = match o.get("tickets") {
        None | Some(Value::Null) => &[][..],
        Some(Value::Array(a)) if a.len() <= 260 => a.as_slice(),
        Some(_) => return Err("queue tickets".into()),
    };
    let mut numbers = std::collections::HashSet::new();
    let mut called = 0;
    for t in tickets {
        let n = t["number"].as_u64().filter(|n| (1..=100_000).contains(n)).ok_or("queue ticket number")?;
        if !numbers.insert(n) {
            return Err("queue ticket numbers".into());
        }
        match t["state"].as_str() {
            Some("waiting" | "skipped") => {}
            Some("called") => called += 1,
            _ => return Err("queue ticket state".into()),
        }
        if !opt_plain(t.get("name"), 40) {
            return Err("queue ticket name".into());
        }
    }
    if called > 1 {
        return Err("queue tickets called".into());
    }
    if let Some(j) = o.get("join").filter(|j| !j.is_null()) {
        check_stable_join(j, "queue")?;
    }
    Ok(())
}

/// Keys a wall card never has, at any depth (frontend `WALL_FORBIDDEN`): a guest id, a file
/// size or a photo list.
const WALL_FORBIDDEN: [&str; 10] = ["by", "bytes", "guest", "guest_id", "player_id", "players", "queue", "wall", "photos", "pin"];

/// A photo wall's card (frontend `validWall` and `validPocket`'s wall rules): live while open,
/// ended once closed; counts that add up; space in MB with a cap; no quiz or other kit's part,
/// and no photo list, guest id or file size anywhere.
fn check_wall(p: &super::Pocket, w: &serde_json::Value) -> Result<(), String> {
    use serde_json::Value;
    let Some(o) = w.as_object() else { return Err("a wall part that isn't an object".into()) };
    if let Some(k) = find_key(w, &WALL_FORBIDDEN, 0) {
        return Err(format!("a wall part carrying {k}"));
    }
    let live = match o.get("state").and_then(Value::as_str) {
        Some("open") => true,
        Some("closed") => false,
        _ => return Err("wall state".into()),
    };
    if p.state != if live { "live" } else { "ended" } {
        return Err(format!("a {} pocket's wall", p.state));
    }
    if p.join.is_some() || p.santa.is_some() || p.desk.is_some() || p.queue.is_some() || p.gather.is_some() || p.results.is_some() {
        return Err("a wall pocket with another kit's part".into());
    }
    let c = o.get("counts").and_then(Value::as_object).ok_or("wall counts")?;
    let n = |k: &str| c.get(k).and_then(Value::as_u64).filter(|n| *n <= 1_000_000);
    let [Some(total), Some(waiting), Some(approved), Some(hidden), Some(_), Some(_)] = ["total", "waiting", "approved", "hidden", "guests", "senders"].map(n) else {
        return Err("wall counts".into());
    };
    if waiting + approved + hidden != total {
        return Err("wall counts that don't add up".into());
    }
    let mb = |k: &str| o.get(k).and_then(Value::as_f64).filter(|m| (0.0..=10_000_000.0).contains(m));
    if mb("used_mb").is_none() || mb("pocket_cap_mb").is_none_or(|m| m <= 0.0) {
        return Err("wall space".into());
    }
    let best = o.get("best").filter(|b| !b.is_null()).map(|b| b.as_array().ok_or("wall best")).transpose()?.map(Vec::as_slice).unwrap_or(&[]);
    if best.iter().any(|id| !id.as_str().is_some_and(|id| id_like(id, 64))) {
        return Err("wall best".into());
    }
    let best_max = o.get("best_max").filter(|b| !b.is_null()).map_or(Some(30), Value::as_u64).filter(|m| (1..=1_000_000).contains(m)).ok_or("wall best max")?;
    if best.len() as u64 > best_max {
        return Err("wall best".into());
    }
    opt_pocket_text(o.get("host_name"), 40, "wall host")?;
    Ok(())
}

/// Keys that would put a ballot on a gather card (frontend `BALLOT_KEYS`): anywhere for
/// `ballots`/`rankings`, on a person-shaped object (or under a list of people) for the rest.
const BALLOT_KEYS: [&str; 14] = ["ballot", "ballots", "ranking", "rankings", "ranked", "picks", "pick", "picked", "choice", "choices", "my_vote", "voted_for", "preference", "preferences"];
const PERSON_LISTS: [&str; 15] = ["people", "person", "voters", "voter", "members", "member", "nudges", "drafts", "who", "waiting_people", "guests", "guest", "not_answered", "moved_up", "me"];

/// The first path where a person and a ballot meet (frontend `findBallotPair`).
fn ballot_pair(v: &serde_json::Value, depth: usize, person: bool) -> Option<String> {
    use serde_json::Value;
    if depth > 10 {
        return None;
    }
    match v {
        Value::Array(a) => a.iter().find_map(|x| ballot_pair(x, depth + 1, person)),
        Value::Object(o) => {
            let shaped = person || o.keys().any(|k| matches!(k.to_lowercase().as_str(), "name" | "to" | "person_id" | "player_id"));
            o.iter().find_map(|(k, x)| {
                let lk = k.to_lowercase();
                if matches!(lk.as_str(), "ballots" | "rankings") || (shaped && BALLOT_KEYS.contains(&lk.as_str())) {
                    return Some(k.clone());
                }
                ballot_pair(x, depth + 1, shaped || PERSON_LISTS.contains(&lk.as_str()))
            })
        }
        _ => None,
    }
}

/// An RSVP, sign-up or vote's card (frontend `validGather` and `validPocket`'s gather rules):
/// face and phase, live until closed and ended once it is, the pocket's title and deletion date,
/// each face's own part, its join only inside it, and no person ever carrying a ballot.
fn check_gather(p: &super::Pocket, g: &serde_json::Value) -> Result<(), String> {
    use serde_json::Value;
    let Some(o) = g.as_object() else { return Err("a gather part that isn't an object".into()) };
    if let Some(k) = ballot_pair(g, 0, false) {
        return Err(format!("a gather part carrying {k}"));
    }
    let face = o.get("face").and_then(Value::as_str).filter(|f| matches!(*f, "rsvp" | "signup" | "vote")).ok_or("gather face")?;
    let phase = o.get("phase").and_then(Value::as_str).filter(|f| matches!(*f, "open" | "tie" | "closed")).ok_or("gather phase")?;
    if phase == "tie" && face != "vote" {
        return Err("a tie that isn't a vote".into());
    }
    if p.state != if phase == "closed" { "ended" } else { "live" } {
        return Err(format!("a {} pocket's gather", p.state));
    }
    if p.join.is_some() || p.santa.is_some() || p.desk.is_some() || p.queue.is_some() || p.wall.is_some() || p.results.is_some() {
        return Err("a gather pocket with another kit's part".into());
    }
    match o.get("title") {
        None | Some(Value::Null) => {}
        Some(Value::String(t)) => check_text(t, 80, "gather title")?,
        Some(_) => return Err("gather title".into()),
    }
    if !o.get("expires_at").and_then(Value::as_str).is_some_and(|t| !t.trim().is_empty() && utf16_len(t) <= 60) {
        return Err("gather deletion date".into());
    }
    let list = |k: &str| o.get(k).filter(|v| !v.is_null()).map(|v| v.as_array().map(Vec::len).ok_or(format!("gather {k}"))).transpose();
    list("people")?;
    list("not_answered")?;
    list("drafts")?;
    match face {
        "rsvp" => {
            let c = o.get("counts").and_then(Value::as_object).ok_or("gather counts")?;
            if !["yes", "maybe", "no"].iter().all(|k| c.get(*k).and_then(Value::as_u64).is_some()) {
                return Err("gather counts".into());
            }
        }
        "signup" => {
            let slots = o.get("slots").and_then(Value::as_array).filter(|s| !s.is_empty()).ok_or("gather slots")?;
            for (i, x) in slots.iter().enumerate() {
                let cap = x["cap"].as_u64().unwrap_or(0);
                if x["slot"].as_u64() != Some(i as u64) || !x["name"].is_string() || !(1..=99).contains(&cap) || !x["people"].is_array() || !x["waiting_people"].is_array() {
                    return Err("gather slot".into());
                }
            }
        }
        _ => {
            let b = o.get("ballot").and_then(Value::as_object).ok_or("gather ballot")?;
            let options = b.get("options").and_then(Value::as_array).filter(|a| a.len() >= 2).ok_or("gather options")?;
            if options.iter().enumerate().any(|(i, x)| x["option"].as_u64() != Some(i as u64) || !x["name"].is_string()) || !b.get("in_play").is_some_and(Value::is_array) {
                return Err("gather options".into());
            }
            if o.get("voted").and_then(Value::as_u64).is_none() || !o.get("voters").is_some_and(Value::is_array) {
                return Err("gather voters".into());
            }
            if phase != "open" && !o.get("result").is_some_and(Value::is_object) {
                return Err("gather result".into());
            }
        }
    }
    Ok(())
}

/// Keys that would put a secret on a front desk's card: a guest's PIN or a key, at any depth.
const DESK_SECRET_KEYS: [&str; 7] = ["pin", "pin_hash", "key", "host_key", "name_key", "guest_key", "reset_code"];

fn find_key(v: &serde_json::Value, keys: &[&str], depth: usize) -> Option<String> {
    use serde_json::Value;
    if depth > 8 {
        return None;
    }
    match v {
        Value::Array(a) => a.iter().find_map(|x| find_key(x, keys, depth + 1)),
        Value::Object(o) => o.iter().find_map(|(k, x)| if keys.contains(&k.to_lowercase().as_str()) { Some(k.clone()) } else { find_key(x, keys, depth + 1) }),
        _ => None,
    }
}

/// A front desk's card (frontend `validDesk` and `validPocket`'s desk rules): writing, live or
/// ended; its join rides inside it (never at the top, never a quick tunnel); counts are counts
/// and the cap is 10 to 200; guests and slots are within the client's limits; no PIN or key.
fn check_desk(p: &super::Pocket, d: &serde_json::Value) -> Result<(), String> {
    use serde_json::Value;
    if !matches!(p.state.as_str(), "writing" | "live" | "ended") {
        return Err(format!("a desk pocket {:?}", p.state));
    }
    if p.join.is_some() || p.santa.is_some() || p.results.is_some() {
        return Err("a desk pocket with another kit's part".into());
    }
    let Some(o) = d.as_object() else { return Err("a desk part that isn't an object".into()) };
    if let Some(k) = find_key(d, &DESK_SECRET_KEYS, 0) {
        return Err(format!("a desk part carrying {k}"));
    }
    match o.get("title") {
        None | Some(Value::Null) => {}
        Some(Value::String(t)) => check_text(t, 80, "desk title")?,
        Some(_) => return Err("desk title".into()),
    }
    opt_pocket_text(o.get("place"), 80, "desk place")?;
    opt_pocket_text(o.get("host_name"), 40, "desk host")?;
    let counts = o.get("counts").filter(|c| !c.is_null());
    if let Some(c) = counts {
        let Some(c) = c.as_object() else { return Err("desk counts".into()) };
        for (k, v) in c {
            if !v.is_null() && v.as_u64().is_none_or(|n| n > 1_000_000) {
                return Err(format!("desk count {k}"));
            }
        }
        if c.get("daily_cap").and_then(Value::as_u64).is_some_and(|n| !(crate::pocket::desk::DAILY_CAP_MIN..=crate::pocket::desk::DAILY_CAP_MAX).contains(&n)) {
            return Err("desk daily cap".into());
        }
    }
    let bot = o.get("answer_bot").ok_or("desk bot")?;
    check_text(bot["name"].as_str().ok_or("desk bot name")?, 40, "desk bot name")?;
    let guests = o.get("guests").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    if guests.len() > 60 {
        return Err("desk guests".into());
    }
    for g in guests {
        if !g["id"].as_str().is_some_and(|id| id_like(id, 64)) || !g["waiting"].is_boolean() {
            return Err("desk guest".into());
        }
        check_text(g["name"].as_str().ok_or("desk guest name")?, 40, "desk guest name")?;
    }
    let slots = o.get("slots").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    if slots.len() > crate::pocket::desk::MAX_SLOTS {
        return Err("desk slots".into());
    }
    for x in slots {
        let start = x["start"].as_str().unwrap_or("");
        if chrono::NaiveDateTime::parse_from_str(start, crate::pocket::desk::SLOT_START_FORMAT).is_err() || start.len() != 16 {
            return Err("desk slot start".into());
        }
    }
    if let Some(j) = o.get("join").filter(|j| !j.is_null()) {
        check_stable_join(j, "desk")?;
    }
    Ok(())
}

/// Keys that would put a match, the loop, a wish or a question's words on a Secret Santa's card
/// (frontend `MATCH_KEYS`): any of them, at any depth of the block, refuses it.
pub(super) const SANTA_MATCH_KEYS: [&str; 41] = [
    "match", "matches", "my_match", "pair", "pairs", "pairing", "pairings", "gives_to", "giving_to", "buys_for", "buying_for",
    "receives_from", "giver", "givers", "receiver", "receivers", "recipient", "recipients", "assigned", "assignment", "assignments",
    "santa_of", "my_santa", "loop", "ring", "reveal_loop", "derangement", "draw_result",
    "questions", "question", "asks", "ask", "answers", "answer", "q", "a", "text", "body", "wish", "wishes", "wish_list",
];

/// The first key of [`SANTA_MATCH_KEYS`] (or `my_wish`) anywhere in `v`, as a path.
pub(super) fn find_match_like(v: &serde_json::Value, path: &str, depth: usize) -> Option<String> {
    use serde_json::Value;
    if depth > 8 {
        return None;
    }
    match v {
        Value::Array(a) => a.iter().enumerate().find_map(|(i, x)| find_match_like(x, &format!("{path}[{i}]"), depth + 1)),
        Value::Object(o) => o.iter().find_map(|(k, x)| {
            let low = k.to_lowercase();
            if SANTA_MATCH_KEYS.contains(&low.as_str()) || low == "my_wish" {
                Some(format!("{path}.{k}"))
            } else {
                find_match_like(x, &format!("{path}.{k}"), depth + 1)
            }
        }),
        _ => None,
    }
}

/// A Secret Santa's card (frontend `validSanta` and `validPocket`'s Santa rules): its phase and
/// the block's state agree, counts stay within who joined, joins never offer a quick tunnel, and
/// nothing anywhere in the block names a match or carries a question's words.
fn check_santa(p: &super::Pocket, s: &serde_json::Value) -> Result<(), String> {
    use serde_json::Value;
    const PHASES: [&str; 4] = ["collecting", "drawn", "reveal_day", "ended"];
    const MAX_PEOPLE: usize = 60;
    let whole = serde_json::to_value(p).map_err(|e| e.to_string())?;
    if let Some(at) = find_match_like(&whole, "", 0) {
        return Err(format!("a match-like key on a Secret Santa card ({at})"));
    }
    let Some(o) = s.as_object() else { return Err("a santa part that isn't an object".into()) };
    let phase = o.get("phase").and_then(Value::as_str).filter(|ph| PHASES.contains(ph)).ok_or("a santa phase")?;
    if p.state != if phase == "ended" { "ended" } else { "live" } {
        return Err(format!("a {} Secret Santa in phase {phase}", p.state));
    }
    if p.join.is_some() || p.results.is_some() || p.checks.is_some() || p.dry_run.is_some() || p.progress.is_some() || p.draft.is_some() || p.yours.is_some() {
        return Err("a quiz part on a Secret Santa card".into());
    }
    let count = |k: &str| -> Result<Option<u64>, String> {
        match o.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v.as_u64().filter(|n| *n <= 100_000).map(Some).ok_or_else(|| format!("santa {k}")),
        }
    };
    let joined = count("joined")?.ok_or("santa joined")?;
    count("expected")?;
    for k in ["looked", "gifts_ready"] {
        if count(k)?.is_some_and(|n| n > joined) {
            return Err(format!("santa {k} over joined"));
        }
    }
    let (asked, answered) = (count("asks_asked")?, count("asks_answered")?);
    if answered.is_some_and(|a| asked.is_none_or(|q| a > q)) {
        return Err("santa answers over questions".into());
    }
    let list = |k: &str| -> Result<Vec<Value>, String> {
        match o.get(k) {
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(Value::Array(a)) if a.len() <= MAX_PEOPLE => Ok(a.clone()),
            Some(_) => Err(format!("santa {k}")),
        }
    };
    let first_name = |v: &Value| v.as_str().map(|n| check_text(n, 40, "santa name")).unwrap_or_else(|| Err("santa name".into()));
    for n in list("waiting_for")? {
        first_name(&n)?;
    }
    for pair in list("keep_apart")? {
        match pair.as_array().map(Vec::as_slice) {
            Some([a, b]) => {
                first_name(a)?;
                first_name(b)?;
            }
            _ => return Err("santa keep_apart".into()),
        }
    }
    for person in list("people")? {
        let id = person.get("id").and_then(Value::as_str).ok_or("santa person id")?;
        check_text(id, 64, "santa person id")?;
        first_name(&person["name"])?;
        if let Some(a) = person.get("avatar").filter(|a| !a.is_null()) {
            let ok = a.as_str().is_some_and(|a| (1..=32).contains(&a.len()) && a.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'));
            if !ok {
                return Err("santa person avatar".into());
            }
        }
        for f in ["looked", "gift_ready", "you", "locked"] {
            if person.get(f).is_some_and(|v| !v.is_null() && !v.is_boolean()) {
                return Err(format!("santa person {f}"));
            }
        }
    }
    for (k, max) in [("draw_rule", 200), ("drawn_at", 60), ("reveal_at", 40), ("revealed_at", 60), ("deletes_on", 40), ("ended_on", 40), ("blocked", 300)] {
        match o.get(k) {
            None | Some(Value::Null) => {}
            Some(Value::String(t)) => check_text(t, max, &format!("santa {k}"))?,
            Some(_) => return Err(format!("santa {k}")),
        }
    }
    if o.get("reveal").is_some_and(|r| !r.is_null() && !matches!(r.as_str(), Some("scheduled" | "shown" | "skipped" | "never"))) {
        return Err("santa reveal".into());
    }
    if o.get("can_draw").is_some_and(|v| !v.is_null() && !v.is_boolean()) {
        return Err("santa can_draw".into());
    }
    if let Some(j) = o.get("join").filter(|j| !j.is_null()) {
        check_stable_join(j, "santa")?;
    }
    Ok(())
}

/// A join a long-lived pocket's card carries (Santa, front desk): never a quick tunnel, and
/// "anywhere" only with its address and kind. `what` names the kit in the refusal.
fn check_stable_join(j: &serde_json::Value, what: &str) -> Result<(), String> {
    use serde_json::Value;
    let mode = j["mode"].as_str().filter(|m| matches!(*m, "anywhere" | "wifi" | "none")).ok_or_else(|| format!("{what} join mode"))?;
    let url = |k: &str| -> Result<Option<&str>, String> {
        match &j[k] {
            Value::Null => Ok(None),
            Value::String(u) if u.len() <= 2048 && (u.starts_with("https://") || u.starts_with("http://")) => {
                let host = u.split('/').nth(2).unwrap_or("");
                if host.contains('@') || host.split(':').next().unwrap_or("").to_ascii_lowercase().ends_with(".trycloudflare.com") {
                    return Err(format!("a {what} join that offers a quick tunnel"));
                }
                Ok(Some(u))
            }
            _ => Err(format!("{what} join {k}")),
        }
    };
    let anywhere = url("anywhere_url")?;
    url("wifi_url")?;
    let kind = match &j["anywhere_kind"] {
        Value::Null => None,
        Value::String(k) if k == "https" || k == "funnel" => Some(k),
        _ => return Err(format!("{what} join kind")),
    };
    if j["quick_tunnel"] == Value::Bool(true) {
        return Err(format!("a {what} join that offers a quick tunnel"));
    }
    if mode == "anywhere" && (anywhere.is_none() || kind.is_none()) {
        return Err(format!("a {what} join from anywhere without its address"));
    }
    Ok(())
}

/// The palettes a team's colour may name (the client's `PALETTES` in `ModernAvatar.tsx`).
const POCKET_PALETTES: [&str; 23] = [
    "yellow", "green", "pink", "cyan", "violet", "orange", "blue", "coral", "teal", "red", "gold", "lilac", "mint", "sky", "magenta", "slate", "amber",
    "ocean", "berry", "lime", "peach", "steel", "blossom",
];

/// `null` or absent, else a text within `max` (the client's `optText`).
fn opt_pocket_text(v: Option<&serde_json::Value>, max: usize, what: &str) -> Result<(), String> {
    match v {
        None | Some(serde_json::Value::Null) => Ok(()),
        Some(serde_json::Value::String(t)) => check_text(t, max, what),
        Some(_) => Err(format!("a {what} that isn't text")),
    }
}

/// A whole number from 0 to 100,000 (the client's `isCount` in `Pocket.tsx`).
fn pocket_count(v: &serde_json::Value) -> Option<u64> {
    v.as_u64().filter(|n| *n <= 100_000)
}

/// Points: a finite number within ten million either way.
fn pocket_points(v: &serde_json::Value) -> bool {
    v.as_f64().is_some_and(|n| n.is_finite() && n.abs() <= 10_000_000.0)
}

/// `{name, points}` (the client's `validScore`).
fn check_pocket_score(v: &serde_json::Value) -> Result<(), String> {
    check_text(v.get("name").and_then(|n| n.as_str()).ok_or("a pocket score without a name")?, 40, "pocket team name")?;
    if !v.get("points").is_some_and(pocket_points) {
        return Err("pocket points".into());
    }
    Ok(())
}

/// How a pocket ended (the client's `validEnded`).
fn check_pocket_ended(e: &serde_json::Value) -> Result<(), String> {
    check_text(e.get("at").and_then(|a| a.as_str()).ok_or("a pocket end without a time")?, 40, "pocket end time")?;
    match e.get("winner") {
        None | Some(serde_json::Value::Null) => {}
        Some(w) => check_pocket_score(w)?,
    }
    opt_pocket_text(e.get("stats"), 200, "pocket stats")?;
    opt_pocket_text(e.get("deletes_on"), 40, "pocket deletion date")
}

/// The scores (the client's `validResults`, `validTeam`, `validMiss`): 1 to 12 teams, up to 3
/// missed questions, and counts that agree.
fn check_pocket_results(r: &serde_json::Value) -> Result<(), String> {
    let teams = r.get("teams").and_then(|t| t.as_array()).filter(|t| (1..=12).contains(&t.len())).ok_or("pocket results teams")?;
    for t in teams {
        check_text(t.get("name").and_then(|n| n.as_str()).ok_or("a pocket team without a name")?, 40, "pocket team name")?;
        if t.get("players").and_then(pocket_count).is_none() || !t.get("points").is_some_and(pocket_points) {
            return Err("a pocket team's counts".into());
        }
        match t.get("palette") {
            None | Some(serde_json::Value::Null) => {}
            Some(c) if c.as_str().is_some_and(|c| POCKET_PALETTES.contains(&c)) => {}
            Some(_) => return Err("a pocket team colour".into()),
        }
        let members = match t.get("members") {
            None | Some(serde_json::Value::Null) => &[][..],
            Some(m) => m.as_array().filter(|m| m.len() <= 12).ok_or("a pocket team's members")?.as_slice(),
        };
        for m in members {
            check_text(m.as_str().ok_or("a pocket player name that isn't text")?, 24, "pocket player name")?;
        }
    }
    let missed = match r.get("missed") {
        None | Some(serde_json::Value::Null) => &[][..],
        Some(m) => m.as_array().filter(|m| m.len() <= 3).ok_or("pocket missed questions")?.as_slice(),
    };
    for m in missed {
        check_text(m.get("label").and_then(|l| l.as_str()).ok_or("a missed question without a label")?, 12, "missed question label")?;
        check_text(m.get("question").and_then(|q| q.as_str()).ok_or("a missed question without its words")?, 200, "missed question")?;
        opt_pocket_text(m.get("answer"), 80, "missed answer")?;
        if !m.get("pct_right").and_then(|p| p.as_f64()).is_some_and(|p| (0.0..=100.0).contains(&p)) {
            return Err("a missed question's share".into());
        }
    }
    let count = |k: &str| match r.get(k) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(v) => pocket_count(v).map(Some).ok_or(format!("pocket {k}")),
    };
    let (_, near, accepted) = (count("margin")?, count("near_misses")?, count("near_misses_accepted")?);
    if let (Some(n), Some(a)) = (near, accepted) {
        if a > n {
            return Err("more near misses accepted than there were".into());
        }
    }
    Ok(())
}

/// Letters, digits, `_` and `-`, 1 to `max` long.
fn id_like(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Tables (lists) are indexed in their own count; `slot` has no index. A list's `ordered` absent
/// means numbered (v1).
fn check_source(block: &Block) -> Result<(), String> {
    let s = block.source();
    let kind = block.kind();
    let table_ok = matches!(kind, "comparison" | "chart" | "metrics");
    let list_ok = matches!(kind, "steps" | "metrics" | "facts" | "cards" | "findings");
    let section_only = s.last_index.is_none() && s.last_ordered.is_none() && s.lead.is_none();
    let ok = match s.kind.as_str() {
        "markdown_table" => table_ok && section_only && s.ordered.is_none() && s.index.is_some_and(|i| i <= 10_000),
        "markdown_list" => list_ok && section_only && s.index.is_some_and(|i| i <= 10_000),
        "markdown_section" => {
            kind == "recipe"
                && s.ordered.is_some()
                && s.last_ordered.is_some()
                && s.lead.is_some_and(|l| l <= MAX_LEAD)
                && match (s.index, s.last_index) {
                    // The section can't end before it starts
                    (Some(a), Some(b)) => a <= 10_000 && b <= 10_000 && (s.ordered != s.last_ordered || a <= b),
                    _ => false,
                }
        }
        "slot" => matches!(kind, "verification" | "files" | "pocket") && section_only && s.index.is_none() && s.ordered.is_none(),
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(format!("{kind} source"))
    }
}

/// A shown cell: no HTML, within [`cell_fits`]; it may be empty (a gap).
fn check_cell(cell: &str) -> Result<(), String> {
    if !cell_fits(cell) {
        return Err(format!("a cell over {MAX_CELL} characters"));
    }
    if has_html(cell) {
        return Err("HTML in a cell".into());
    }
    Ok(())
}

/// A table label (a header or a row's first cell): a cell that isn't blank.
fn check_label(s: &str, what: &str) -> Result<(), String> {
    if s.trim().is_empty() {
        return Err(format!("an empty {what}"));
    }
    check_cell(s).map_err(|e| e.replace("cell", what))
}

/// The most a table cell may show, in characters.
pub(super) const MAX_CELL: usize = 200;
/// The most a table cell may hold raw, URLs included, so a long link can't bloat a stored block.
pub(super) const MAX_CELL_RAW: usize = 1000;

/// A table cell short enough to store: at most [`MAX_CELL`] shown characters ([`shown_len`]) and
/// [`MAX_CELL_RAW`] raw ones. Lengths are UTF-16 units, as the client counts (`isCell`).
pub(super) fn cell_fits(cell: &str) -> bool {
    cell.encode_utf16().count() <= MAX_CELL_RAW && shown_len(cell) <= MAX_CELL
}

/// A cell's length as the reader sees it: a markdown link `[text](url)` (or image `![text](url)`)
/// counts as its text, since a source link's URL isn't shown. A bare URL is shown, so it counts.
/// The client's `shownLength` does the same (`/!?\[([^\]]*)\]\([^)]*\)/g` → `$1`).
pub(super) fn shown_len(s: &str) -> usize {
    let mut n = 0;
    let mut rest = s;
    while !rest.is_empty() {
        let at = rest.find('[').unwrap_or(rest.len());
        let (before, from) = rest.split_at(at);
        // The `!` of an image goes with its link
        let link = link_text(from);
        let bang = link.is_some() && before.ends_with('!');
        n += before.encode_utf16().count() - usize::from(bang);
        match link {
            Some((text, len)) => {
                n += text.encode_utf16().count();
                rest = &from[len..];
            }
            None if from.is_empty() => break,
            None => {
                n += 1;
                rest = &from[1..];
            }
        }
    }
    n
}

/// `[text](url)` at the start of `s`: the text and the link's length in bytes.
fn link_text(s: &str) -> Option<(&str, usize)> {
    let body = s.strip_prefix('[')?;
    let close = body.find(']')?;
    let after = body[close + 1..].strip_prefix('(')?;
    let end = after.find(')')?;
    Some((&body[..close], 1 + close + 2 + end + 1))
}

fn check_text(s: &str, max: usize, what: &str) -> Result<(), String> {
    if s.trim().is_empty() {
        return Err(format!("an empty {what}"));
    }
    if utf16_len(s) > max {
        return Err(format!("a {what} over {max} characters"));
    }
    if has_html(s) {
        return Err(format!("HTML in a {what}"));
    }
    Ok(())
}

/// A text's length as the client counts it (UTF-16 units: an emoji is two), so a text the server
/// stores is one the client's own limit lets through.
pub(super) fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// The largest number a value may be: what an SVG coordinate carries without turning every scaled
/// position into NaN (the client's own bound, `MAX_VALUE` in `Chart.tsx`); below
/// `Number.MAX_SAFE_INTEGER`.
const MAX_VALUE: f64 = 1e15;

fn in_range(v: f64) -> bool {
    v.is_finite() && v.abs() <= MAX_VALUE
}

/// A row label as the client compares them: markdown out, whitespace collapsed, lowercase.
fn label_key(label: &str) -> String {
    plain(label).split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// A URL (already `https://`) with a host of its own and no login in front of it
/// (`https://user:pw@host/`, `https://host@evil/`): an `@` after the host is part of the path.
pub(super) fn has_plain_host(url: &str) -> bool {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or(url);
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or("");
    let host = authority.split(':').next().unwrap_or("");
    !authority.contains('@') && !host.is_empty() && !url.contains('\\')
}

/// Anything that could open an HTML tag, comment or declaration (`<b`, `</`, `<!`, `<?`).
pub(super) fn has_html(s: &str) -> bool {
    s.char_indices().any(|(i, c)| {
        c == '<' && s[i + 1..].chars().next().is_some_and(|n| n.is_ascii_alphabetic() || matches!(n, '/' | '!' | '?'))
    })
}

/// Rigel's QA of #1493 at 92b24f24, finding 2: `check_split` is the Split costs card's only privacy
/// gate, so it gets its own test.
#[cfg(test)]
mod split_card_tests {
    use super::check_split;
    use crate::server::smart_results::pocket::party_block;
    use serde_json::{json, Value};

    /// A live card shaped like the kit's host view: two members, one cost, the settle-up list.
    fn card() -> Value {
        json!({
            "currency": {"code": "EUR", "symbol": "€", "minor": 2, "after": false},
            "open_list": false,
            "locked_at": null,
            "ended": false,
            "me": "m1",
            "is_host": true,
            "can": {"add": true, "lock": true, "edit_any": true},
            "members": [
                {"id": "m1", "name": "Oleks", "avatar": null, "joined": true, "paid": 2400, "share": 1200, "balance": 1200},
                {"id": "m2", "name": "Ana", "avatar": "fox", "joined": true, "paid": 0, "share": 1200, "balance": -1200}
            ],
            "costs": [{"id": "c1", "what": "Dinner", "cents": 2400, "paid_by": "m1", "shares": {"m1": 1200, "m2": 1200}}],
            "settle": [{"from": "m2", "to": "m1", "cents": 1200}],
            "payments": [],
            "total": {"cents": 2400, "count": 1},
            "notices": [],
            "summary": {"joined": 2, "people": 2, "costs": 1, "payments": 0},
            "join": {"mode": "anywhere", "anywhere_url": "https://kwant.si/p/ABCD"}
        })
    }

    fn check(part: Value) -> Result<(), String> {
        let p = party_block("ABCD", crate::pocket::split::ID, "Lisbon trip", "live", part);
        check_split(&p, p.split.as_ref().unwrap())
    }

    #[test]
    fn a_split_card_passes_and_one_carrying_a_secret_or_31_members_fails() {
        assert_eq!(check(card()), Ok(()));

        // A PIN, a token or a guest's player id at depth: refused, whatever the nesting
        for (k, put) in [
            ("pin", "/members/1"),
            ("token", "/join"),
            ("player_id", "/costs/0/shares"),
        ] {
            let mut c = card();
            c.pointer_mut(put).unwrap().as_object_mut().unwrap().insert(k.into(), json!("x"));
            assert_eq!(check(c), Err(format!("a split part carrying {k}")), "{k} at {put}");
        }

        // 31 members, one over the kit's cap
        let mut c = card();
        c["members"] = Value::Array((1..=31).map(|i| json!({"id": format!("m{i}"), "name": format!("P{i}")})).collect());
        assert_eq!(check(c), Err("split members".into()));
        // 30 is fine
        let mut c = card();
        c["members"] = Value::Array((1..=30).map(|i| json!({"id": format!("m{i}"), "name": format!("P{i}")})).collect());
        assert_eq!(check(c), Ok(()));
    }
}
