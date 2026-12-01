//! Split costs (kit `split`, trip-split-kit). Design and the normative maths:
//! /home/maus/shared/ship-software-safely/autonomy/trip-split-kit/ (design.md §3, src/settle.py).
//!
//! A group shares the costs of a trip: anyone on the list adds what they paid and who it was for,
//! kwant splits each cost equally and keeps a settle-up list of who pays whom. Nobody pays through
//! kwant: people pay each other their usual way and tap Mark as paid. The host (the person) locks
//! the trip when it's over; once every payment is marked paid the trip ends by itself.
//!
//! Money is integers in the currency's minor unit (cents) only, and every rule here gives the same
//! numbers as `settle.py` (the vectors are ported in the tests below). Members are in list order
//! (`m1`, `m2`, ...) and every tie is broken by that order.
//!
//! Spec (`split_create`, or `POST /api/pockets` with `kit: "split"`): `title` (1-80), `people`
//! (2-30 different first names, in order), `host_name` (one of `people`: the person's own seat),
//! `currency` (one of [`CURRENCIES`], default EUR), `open_list` (bool: guests may type a new name).
//!
//! Everything lives in the pocket's kit state and goes 30 days after the pocket ends.

use super::kits::{Kit, KitCtx, KitError, KitRules, Player, Retention, Viewer};
use super::words;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const ID: &str = "split";
/// The fewest and most people on a trip (the spec's list plus names added later).
pub const MIN_PEOPLE: usize = 2;
pub const MAX_PEOPLE: usize = 30;
/// The most costs one trip holds.
pub const MAX_COSTS: usize = 500;
/// The most payments marked paid at once (they only ever match a settle-up line).
pub const MAX_PAYMENTS: usize = 1000;
/// The biggest single cost: 1,000,000.00 (or 100,000,000 in a 0-digit currency).
pub const MAX_MINOR: i64 = 100_000_000;
pub const TITLE_MAX: usize = 80;
pub const WHAT_MAX: usize = 60;
pub const CLIENT_ID_MAX: usize = 40;
/// Days the names and costs are kept after the pocket ends.
pub const RETENTION_DAYS: i64 = 30;
/// A trip nobody touched for this many days ends by itself.
pub const IDLE_DAYS: i64 = 60;
/// Notices kept in all (oldest go first), and how many of a viewer's own the view shows.
const NOTICES_KEPT: usize = 200;
const NOTICES_SHOWN: usize = 10;
pub const DEFAULT_CURRENCY: &str = "EUR";

/// `(code, symbol, minor digits, symbol after the number)`, as `settle.py` `CURRENCIES`.
pub const CURRENCIES: [(&str, &str, u32, bool); 14] = [
    ("EUR", "€", 2, false),
    ("USD", "$", 2, false),
    ("GBP", "£", 2, false),
    ("CHF", "CHF ", 2, false),
    ("PLN", " zł", 2, true),
    ("UAH", "₴", 2, false),
    ("CZK", " Kč", 2, true),
    ("SEK", " kr", 2, true),
    ("NOK", " kr", 2, true),
    ("DKK", " kr", 2, true),
    ("HUF", " Ft", 0, true),
    ("JPY", "¥", 0, false),
    ("CAD", "CA$", 2, false),
    ("AUD", "A$", 2, false),
];

pub const GUEST_ACTIONS: &[&str] = &["add_cost", "edit_cost", "delete_cost", "mark_paid", "undo_paid"];
pub const HOST_ACTIONS: &[&str] =
    &["add_cost", "edit_cost", "delete_cost", "mark_paid", "undo_paid", "lock", "unlock", "add_person", "remove_person"];

// ---- Money (pure: the settle.py rules) ----
//
// `parse_amount`, `shares`, `balances` and `settle` are plain functions over member indexes and
// integer minor units: no kit state, ctx, Pocket, Rng or serde views (the toolkit.rs pattern of
// `count_ranked`/`draw_loop`). The kit below only wraps them, so roadmap pa12-money can
// `pub use crate::pocket::split::{parse_amount, shares, settle}` from toolkit.rs unchanged.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Currency {
    pub code: &'static str,
    pub symbol: &'static str,
    pub minor: u32,
    pub after: bool,
}

impl Currency {
    pub fn of(code: &str) -> Option<Currency> {
        CURRENCIES.iter().find(|c| c.0 == code).map(|&(code, symbol, minor, after)| Currency { code, symbol, minor, after })
    }

    fn json(&self) -> Value {
        json!({ "code": self.code, "symbol": self.symbol, "minor": self.minor, "after": self.after })
    }
}

fn currency_or_default(code: &str) -> Currency {
    Currency::of(code).or_else(|| Currency::of(DEFAULT_CURRENCY)).expect("EUR is in the table")
}

/// `"12,5"` → 1250. `Err` is the stable code the page shows its own words for.
pub fn parse_amount(raw: &str, cur: Currency) -> Result<i64, &'static str> {
    let s = strip_marks(raw);
    if s.is_empty() {
        return Err("amount_empty");
    }
    if s.contains('.') && s.contains(',') {
        return Err("amount_bad");
    }
    let digits = |t: &str, lo: usize, hi: usize| (lo..=hi).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit());
    let cents: i64 = if cur.minor == 0 {
        if !digits(&s, 1, 9) {
            return Err("amount_bad");
        }
        s.parse().map_err(|_| "amount_bad")?
    } else {
        let (whole, frac) = match s.find(['.', ',']) {
            Some(i) => (&s[..i], Some(&s[i + 1..])),
            None => (s.as_str(), None),
        };
        if !digits(whole, 1, 7) || frac.is_some_and(|f| !digits(f, 1, 2)) {
            return Err("amount_bad");
        }
        let scale = 10i64.pow(cur.minor);
        let mut frac_cents = 0i64;
        if let Some(f) = frac {
            let padded = format!("{f:0<width$}", width = cur.minor as usize);
            frac_cents = padded.parse().map_err(|_| "amount_bad")?;
        }
        whole.parse::<i64>().map_err(|_| "amount_bad")? * scale + frac_cents
    };
    if cents == 0 {
        return Err("amount_zero");
    }
    if cents > MAX_MINOR {
        return Err("amount_too_big");
    }
    Ok(cents)
}

/// `settle.py`'s `re.sub(r'[\s€$£¥₴]|CHF|zł|Kč|kr|Ft|CA|A(?=\$)', '', raw)`, left to right.
fn strip_marks(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        if c.is_whitespace() || "€$£¥₴".contains(c) {
            rest = &rest[c.len_utf8()..];
            continue;
        }
        if let Some(word) = ["CHF", "zł", "Kč", "kr", "Ft", "CA"].iter().find(|w| rest.starts_with(**w)) {
            rest = &rest[word.len()..];
            continue;
        }
        if rest.starts_with("A$") {
            rest = &rest[1..];
            continue;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// `4210` → `€42.10`, `123456` PLN → `1,234.56 zł`, `1500` JPY → `¥1,500`; a minus is U+2212.
pub fn fmt(cents: i64, cur: Currency) -> String {
    let c = cents.unsigned_abs();
    let scale = 10u64.pow(cur.minor);
    let whole = (c / scale).to_string();
    let mut grouped = String::new();
    for (i, ch) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    if cur.minor > 0 {
        grouped.push_str(&format!(".{:0width$}", c % scale, width = cur.minor as usize));
    }
    let n = if cur.after { format!("{grouped}{}", cur.symbol) } else { format!("{}{grouped}", cur.symbol) };
    if cents < 0 {
        format!("\u{2212}{n}")
    } else {
        n
    }
}

/// Equal shares of `cents` among `split` (member indexes, any order, repeats ignored), in list
/// order. The leftover cents go to the payer when the payer is in the split; otherwise one each to
/// the first people in the split, in list order.
pub fn shares(cents: i64, paid_by: usize, split: &[usize]) -> Vec<(usize, i64)> {
    let mut people: Vec<usize> = split.to_vec();
    people.sort_unstable();
    people.dedup();
    if people.is_empty() {
        return Vec::new();
    }
    let n = people.len() as i64;
    let (base, rem) = (cents.div_euclid(n), cents.rem_euclid(n));
    let mut out: Vec<(usize, i64)> = people.iter().map(|&m| (m, base)).collect();
    if rem > 0 {
        if let Some(p) = out.iter_mut().find(|(m, _)| *m == paid_by) {
            p.1 += rem;
        } else {
            for p in out.iter_mut().take(rem as usize) {
                p.1 += 1;
            }
        }
    }
    out
}

/// One member's money: `net > 0` gets money back, `net < 0` owes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Balance {
    pub paid: i64,
    pub share: i64,
    pub sent: i64,
    pub received: i64,
    pub net: i64,
}

/// A cost or payment as the maths sees it: member indexes only.
#[derive(Debug, Clone, PartialEq)]
pub struct MathCost {
    pub cents: i64,
    pub paid_by: usize,
    pub split: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MathPayment {
    pub from: usize,
    pub to: usize,
    pub cents: i64,
}

/// Each of `n` members' balance; the nets always sum to 0.
pub fn balances(n: usize, costs: &[MathCost], payments: &[MathPayment]) -> Vec<Balance> {
    let mut b = vec![Balance::default(); n];
    for c in costs {
        let parts = shares(c.cents, c.paid_by, &c.split);
        if parts.is_empty() || c.paid_by >= n || parts.iter().any(|(m, _)| *m >= n) {
            continue;
        }
        b[c.paid_by].paid += c.cents;
        for (m, s) in parts {
            b[m].share += s;
        }
    }
    for p in payments {
        if p.from < n && p.to < n {
            b[p.from].sent += p.cents;
            b[p.to].received += p.cents;
        }
    }
    for x in &mut b {
        x.net = x.paid - x.share + x.sent - x.received;
    }
    debug_assert_eq!(b.iter().map(|x| x.net).sum::<i64>(), 0, "nets sum to 0");
    b
}

/// Who pays whom, as `(payer, receiver, cents)` member indexes:
/// 1. a debtor and a creditor with the exact same amount pair up first (debtors in list order,
///    each with the first such creditor in list order);
/// 2. then the biggest debtor pays the biggest creditor, again and again (ties: list order).
///
/// Sorted by payer, then receiver. At most (people with a balance − 1) payments.
pub fn settle(nets: &[i64]) -> Vec<(usize, usize, i64)> {
    let mut owe: Vec<i64> = nets.iter().map(|&x| if x < 0 { -x } else { 0 }).collect();
    let mut get: Vec<i64> = nets.iter().map(|&x| if x > 0 { x } else { 0 }).collect();
    let mut out = Vec::new();
    for (d, o) in owe.iter_mut().enumerate() {
        if *o == 0 {
            continue;
        }
        if let Some(c) = get.iter().position(|&g| g > 0 && g == *o) {
            out.push((d, c, *o));
            get[c] = 0;
            *o = 0;
        }
    }
    // The biggest amount, the earliest member on a tie
    let biggest = |v: &[i64]| v.iter().enumerate().filter(|(_, x)| **x > 0).max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(&a.0))).map(|(i, _)| i);
    while let (Some(d), Some(c)) = (biggest(&owe), biggest(&get)) {
        let x = owe[d].min(get[c]);
        out.push((d, c, x));
        owe[d] -= x;
        get[c] -= x;
    }
    out.sort_by_key(|&(d, c, _)| (d, c));
    out
}

// ---- Kit state ----

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Member {
    id: String,
    name: String,
    player_id: Option<String>,
    /// `spec`, `host` (the host's Add person) or `self` (typed at join, with `open_list`).
    added: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Cost {
    id: String,
    client_id: Option<String>,
    what: String,
    cents: i64,
    paid_by: String,
    split: Vec<String>,
    /// A member id, or `host` when the host has no seat.
    added_by: String,
    added_at: Option<DateTime<Utc>>,
    edited_by: Option<String>,
    edited_at: Option<DateTime<Utc>>,
    rev: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Payment {
    id: String,
    from: String,
    to: String,
    cents: i64,
    marked_by: String,
    at: Option<DateTime<Utc>>,
}

/// A plain line for one member's page ("Ben deleted "Groceries"").
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Notice {
    id: u64,
    to: String,
    kind: String,
    text: String,
    at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct NextId {
    m: u64,
    c: u64,
    p: u64,
    n: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct St {
    currency: String,
    open_list: bool,
    host_seat: Option<String>,
    members: Vec<Member>,
    costs: Vec<Cost>,
    payments: Vec<Payment>,
    locked_at: Option<DateTime<Utc>>,
    last_change: Option<DateTime<Utc>>,
    next_id: NextId,
    notices: Vec<Notice>,
    /// When the minute tick found the trip idle for [`IDLE_DAYS`]: `finished` then lets the core end it.
    #[serde(skip_serializing_if = "Option::is_none")]
    done_at: Option<DateTime<Utc>>,
    /// When the pocket ended (set once by `on_end`), so the view can say `ended`.
    #[serde(skip_serializing_if = "Option::is_none")]
    ended_at: Option<DateTime<Utc>>,
}

fn load(state: &Value) -> St {
    serde_json::from_value(state.clone()).unwrap_or_default()
}

fn store(state: &mut Value, s: &St) {
    if let Ok(v) = serde_json::to_value(s) {
        *state = v;
    }
}

fn key(name: &str) -> Option<String> {
    words::clean_name(name).ok().map(|(_, k)| k)
}

fn coded(status: u16, code: &'static str, message: impl Into<String>) -> KitError {
    KitError::Coded { status, code, message: message.into(), extra: json!({}) }
}

fn coded_with(status: u16, code: &'static str, message: impl Into<String>, extra: Value) -> KitError {
    KitError::Coded { status, code, message: message.into(), extra }
}

fn bad(message: impl Into<String>) -> KitError {
    KitError::BadInput(message.into())
}

/// Who is acting: their member id (`None` for a host without a seat) and whether they're the host.
struct Actor {
    me: Option<String>,
    host: bool,
}

impl Actor {
    /// What `added_by` / `marked_by` records for them.
    fn tag(&self) -> String {
        self.me.clone().unwrap_or_else(|| "host".into())
    }
}

impl St {
    fn currency(&self) -> Currency {
        currency_or_default(&self.currency)
    }

    fn index(&self, id: &str) -> Option<usize> {
        self.members.iter().position(|m| m.id == id)
    }

    fn member(&self, id: &str) -> Option<&Member> {
        self.members.iter().find(|m| m.id == id)
    }

    fn name_of(&self, id: &str) -> String {
        match self.member(id) {
            Some(m) => m.name.clone(),
            None if id == "host" => "The host".into(),
            None => "Someone".into(),
        }
    }

    /// The host's first name for copy ("Ask Oleks to add you."), else "the host".
    fn host_name(&self) -> String {
        self.host_seat.as_deref().and_then(|id| self.member(id)).map_or_else(|| "the host".into(), |m| m.name.clone())
    }

    /// The host mid-sentence, said once: "Oleks (the host)", else "the host".
    fn host_ref(&self) -> String {
        self.host_seat.as_deref().and_then(|id| self.member(id)).map_or_else(|| "the host".into(), |m| format!("{} (the host)", m.name))
    }

    /// Whether a tag (a member id, or "host") is the host.
    fn is_host_tag(&self, tag: &str) -> bool {
        tag == "host" || self.host_seat.as_deref() == Some(tag)
    }

    fn by_key(&self, k: &str) -> Option<&Member> {
        self.members.iter().find(|m| key(&m.name).as_deref() == Some(k))
    }

    fn actor(&self, viewer: &Viewer) -> Option<Actor> {
        match viewer {
            Viewer::Host => Some(Actor { me: self.host_seat.clone(), host: true }),
            Viewer::Guest(pid) => self.members.iter().find(|m| m.player_id.as_deref() == Some(pid)).map(|m| Actor { me: Some(m.id.clone()), host: false }),
            Viewer::BigScreen => None,
        }
    }

    fn math_costs(&self) -> Vec<MathCost> {
        self.costs
            .iter()
            .filter_map(|c| {
                let paid_by = self.index(&c.paid_by)?;
                let split: Vec<usize> = c.split.iter().filter_map(|m| self.index(m)).collect();
                (!split.is_empty()).then_some(MathCost { cents: c.cents, paid_by, split })
            })
            .collect()
    }

    fn math_payments(&self) -> Vec<MathPayment> {
        self.payments.iter().filter_map(|p| Some(MathPayment { from: self.index(&p.from)?, to: self.index(&p.to)?, cents: p.cents })).collect()
    }

    fn balances(&self) -> Vec<Balance> {
        balances(self.members.len(), &self.math_costs(), &self.math_payments())
    }

    /// The settle-up list as member ids.
    fn settle(&self) -> Vec<(String, String, i64)> {
        let nets: Vec<i64> = self.balances().iter().map(|b| b.net).collect();
        settle(&nets).into_iter().map(|(d, c, x)| (self.members[d].id.clone(), self.members[c].id.clone(), x)).collect()
    }

    fn total(&self) -> i64 {
        self.costs.iter().map(|c| c.cents).sum()
    }

    fn square(&self) -> bool {
        self.balances().iter().all(|b| b.net == 0)
    }

    fn costs_with(&self, id: &str) -> usize {
        self.costs.iter().filter(|c| c.paid_by == id || c.split.iter().any(|m| m == id)).count()
    }

    fn next(&mut self, kind: char) -> String {
        let n = match kind {
            'm' => &mut self.next_id.m,
            'c' => &mut self.next_id.c,
            _ => &mut self.next_id.p,
        };
        *n += 1;
        format!("{kind}{n}")
    }

    fn notify(&mut self, to: &str, kind: &str, text: String, now: DateTime<Utc>) {
        self.next_id.n += 1;
        self.notices.push(Notice { id: self.next_id.n, to: to.to_string(), kind: kind.into(), text, at: Some(now) });
        if self.notices.len() > NOTICES_KEPT {
            let drop = self.notices.len() - NOTICES_KEPT;
            self.notices.drain(..drop);
        }
    }

    /// Refuses a member who is in a cost or a payment: removing them would change the maths.
    fn removable(&self, id: &str) -> Result<(), KitError> {
        let name = self.name_of(id);
        let n = self.costs_with(id);
        if n > 0 {
            let costs = if n == 1 { "1 cost".to_string() } else { format!("{n} costs") };
            return Err(coded(
                409,
                "has_costs",
                format!("{name} is in {costs}, so removing {name} would change everyone's share. Take {name} out of those costs first (you can edit any cost); then {name} can go."),
            ));
        }
        if self.payments.iter().any(|p| p.from == id || p.to == id) {
            return Err(coded(409, "has_costs", format!("{name} has a payment marked paid, so removing {name} would change the settle-up list. Undo that payment first; then {name} can go.")));
        }
        Ok(())
    }

    fn locked_error(&self) -> KitError {
        coded(409, "locked", format!("The trip is locked, so costs can't change. Ask {} to unlock it.", self.host_name()))
    }

    fn cost_json(&self, c: &Cost, actor: Option<&Actor>, open: bool) -> Value {
        let parts: serde_json::Map<String, Value> = match (self.index(&c.paid_by), c.split.iter().filter_map(|m| self.index(m)).collect::<Vec<_>>()) {
            (Some(p), split) => shares(c.cents, p, &split).into_iter().map(|(m, s)| (self.members[m].id.clone(), json!(s))).collect(),
            _ => serde_json::Map::new(),
        };
        let mine = actor.is_some_and(|a| a.tag() == c.added_by);
        let can_edit = open && self.locked_at.is_none() && actor.is_some_and(|a| a.host || mine);
        json!({
            "id": c.id, "what": c.what, "cents": c.cents, "paid_by": c.paid_by, "split": c.split, "shares": parts,
            "added_by": c.added_by, "added_at": c.added_at, "edited_by": c.edited_by, "edited_at": c.edited_at,
            "mine": mine, "can_edit": can_edit, "rev": c.rev,
        })
    }

    fn settle_json(&self, actor: Option<&Actor>, open: bool) -> Value {
        let lines: Vec<Value> = self
            .settle()
            .into_iter()
            .map(|(from, to, cents)| {
                let can_mark = open && actor.is_some_and(|a| a.host || a.me.as_deref() == Some(&from) || a.me.as_deref() == Some(&to));
                json!({ "from": from, "to": to, "cents": cents, "can_mark": can_mark })
            })
            .collect();
        Value::Array(lines)
    }

    fn view(&self, ctx: &KitCtx, actor: Option<&Actor>) -> Value {
        let open = self.ended_at.is_none();
        let b = self.balances();
        let members: Vec<Value> = self
            .members
            .iter()
            .zip(&b)
            .map(|(m, x)| {
                let host = self.host_seat.as_deref() == Some(&m.id);
                let player = m.player_id.as_deref().and_then(|p| ctx.player(p));
                let avatar = match (player, host) {
                    (Some(p), _) => json!(p.avatar),
                    (None, true) => json!("brand"),
                    (None, false) => Value::Null,
                };
                json!({
                    "id": m.id, "name": m.name, "avatar": avatar, "joined": m.player_id.is_some() || host, "host": host,
                    "paid": x.paid, "share": x.share, "sent": x.sent, "received": x.received, "net": x.net,
                    "in_costs": self.costs_with(&m.id),
                })
            })
            .collect();
        let costs: Vec<Value> = self.costs.iter().rev().map(|c| self.cost_json(c, actor, open)).collect();
        let payments: Vec<Value> = self
            .payments
            .iter()
            .map(|p| {
                let can_undo = open && actor.is_some_and(|a| a.host || a.tag() == p.marked_by);
                json!({ "id": p.id, "from": p.from, "to": p.to, "cents": p.cents, "marked_by": p.marked_by, "at": p.at, "can_undo": can_undo })
            })
            .collect();
        let me = actor.and_then(|a| a.me.clone());
        let is_host = actor.is_some_and(|a| a.host);
        let notices: Vec<Value> = match &me {
            Some(id) => self
                .notices
                .iter()
                .rev()
                .filter(|n| &n.to == id)
                .take(NOTICES_SHOWN)
                .map(|n| json!({ "id": n.id, "kind": n.kind, "text": n.text, "at": n.at }))
                .collect(),
            None => Vec::new(),
        };
        json!({
            "currency": self.currency().json(),
            "open_list": self.open_list,
            "locked_at": self.locked_at,
            "ended": !open,
            "me": me,
            "is_host": is_host,
            "can": {
                "add": open && self.locked_at.is_none() && actor.is_some_and(|a| a.host || a.me.is_some()),
                "lock": open && is_host,
                "edit_any": open && is_host && self.locked_at.is_none(),
            },
            "members": members,
            "costs": costs,
            "settle": self.settle_json(actor, open),
            "payments": payments,
            "total": { "cents": self.total(), "count": self.costs.len() },
            "notices": notices,
        })
    }

    /// What anyone with the link sees before joining: the name tiles, who has joined, the currency.
    fn lobby(&self, ctx: &KitCtx) -> Value {
        let members: Vec<Value> = self
            .members
            .iter()
            .map(|m| {
                let host = self.host_seat.as_deref() == Some(&m.id);
                let avatar = m.player_id.as_deref().and_then(|p| ctx.player(p)).map(|p| p.avatar.clone());
                json!({ "id": m.id, "name": m.name, "joined": m.player_id.is_some(), "avatar": avatar, "host": host })
            })
            .collect();
        json!({
            "currency": self.currency().json(),
            "open_list": self.open_list,
            "host": self.host_seat.as_deref().and_then(|id| self.member(id)).map(|m| m.name.clone()),
            "members": members,
            "locked_at": self.locked_at,
            "ended": self.ended_at.is_some(),
        })
    }

    fn summary_line(&self) -> String {
        let cur = self.currency();
        let n = self.costs.len();
        if n == 0 {
            return "No costs were added.".into();
        }
        let costs = if n == 1 { "1 cost".to_string() } else { format!("{n} costs") };
        let total = fmt(self.total(), cur);
        if self.square() {
            let paid = match self.payments.len() {
                0 => "no payments needed".to_string(),
                1 => "1 payment marked paid".to_string(),
                p => format!("{p} payments marked paid"),
            };
            return format!("Everyone is square: {costs}, {total}, {paid}.");
        }
        let lines: Vec<String> = self.settle().iter().map(|(d, c, x)| format!("{} pays {} {}", self.name_of(d), self.name_of(c), fmt(*x, cur))).collect();
        format!("{costs}, {total}. Not marked paid yet: {}.", lines.join(", "))
    }
}

// ---- The spec ----

/// The cleaned spec fields, or the plain sentence the bot gets back (the same as `split_create`'s).
pub struct CleanSpec {
    pub title: String,
    pub people: Vec<String>,
    pub host_name: Option<String>,
    pub currency: Currency,
    pub open_list: bool,
}

pub const ERR_TITLE: &str = "title: 1 to 80 characters";
pub const ERR_PEOPLE: &str = "people: 2 to 30 different first names";
pub const ERR_HOST: &str = "host_name must be one of people";

pub fn currency_error() -> String {
    let codes: Vec<&str> = CURRENCIES.iter().map(|c| c.0).collect();
    format!("currency: one of {}", codes.join(", "))
}

pub fn clean_spec(spec: &Value) -> Result<CleanSpec, String> {
    let title = spec.get("title").and_then(Value::as_str).ok_or(ERR_TITLE)?;
    let title = words::clean_text(title, TITLE_MAX).map_err(|_| ERR_TITLE.to_string())?;
    let raw = spec.get("people").and_then(Value::as_array).ok_or(ERR_PEOPLE)?;
    if !(MIN_PEOPLE..=MAX_PEOPLE).contains(&raw.len()) {
        return Err(ERR_PEOPLE.into());
    }
    let mut people = Vec::new();
    let mut keys = Vec::new();
    for p in raw {
        let (name, k) = p.as_str().and_then(|s| words::clean_name(s).ok()).ok_or(ERR_PEOPLE)?;
        if keys.contains(&k) {
            return Err(ERR_PEOPLE.into());
        }
        keys.push(k);
        people.push(name);
    }
    let host_name = match spec.get("host_name") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let k = v.as_str().and_then(key).ok_or(ERR_HOST)?;
            let i = keys.iter().position(|x| *x == k).ok_or(ERR_HOST)?;
            Some(people[i].clone())
        }
    };
    let currency = match spec.get("currency") {
        None | Some(Value::Null) => currency_or_default(DEFAULT_CURRENCY),
        Some(v) => v.as_str().map(|s| s.trim().to_ascii_uppercase()).and_then(|s| Currency::of(&s)).ok_or_else(currency_error)?,
    };
    let open_list = match spec.get("open_list") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err("open_list: true or false".into()),
    };
    Ok(CleanSpec { title, people, host_name, currency, open_list })
}

// ---- Action bodies ----

fn str_field<'a>(body: &'a Value, f: &str) -> Option<&'a str> {
    body.get(f).and_then(Value::as_str)
}

fn clean_what(raw: Option<&str>) -> Result<String, KitError> {
    let raw = raw.unwrap_or("");
    words::clean_text(raw, WHAT_MAX).map_err(|e| match e {
        words::TextError::Empty => coded(400, "what_empty", "Say what it was, like Dinner or Taxi."),
        words::TextError::TooLong(_) => coded(400, "what_long", format!("At most {WHAT_MAX} characters.")),
        words::TextError::NotAllowed => coded(400, "what_not_allowed", "Please use other words."),
    })
}

fn amount_error(code: &'static str, cur: Currency) -> KitError {
    let message = match code {
        "amount_empty" => "Type an amount.".to_string(),
        "amount_zero" => "The amount can't be 0.".to_string(),
        "amount_too_big" => format!("One cost can be at most {}.", fmt(MAX_MINOR, cur)),
        _ if cur.minor == 0 => "Type a whole amount, like 1500.".to_string(),
        _ => "Type the amount like 12.50 or 12,50: one decimal mark, two digits after it at most.".to_string(),
    };
    coded(400, code, message)
}

impl St {
    fn amount(&self, body: &Value) -> Result<i64, KitError> {
        let cur = self.currency();
        // A number is read the way it would be typed
        let raw = match body.get("amount") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        parse_amount(&raw, cur).map_err(|c| amount_error(c, cur))
    }

    fn payer(&self, body: &Value) -> Result<String, KitError> {
        let id = str_field(body, "paid_by").unwrap_or("");
        self.member(id).map(|m| m.id.clone()).ok_or_else(|| coded(400, "bad_member", "That person isn't on the trip."))
    }

    /// The split as member ids, in list order, each once.
    fn split(&self, body: &Value) -> Result<Vec<String>, KitError> {
        let ids = body.get("split").and_then(Value::as_array).ok_or_else(|| coded(400, "split_empty", "Tick at least one person to split it with."))?;
        let mut picked = Vec::new();
        for v in ids {
            let id = v.as_str().unwrap_or("");
            let i = self.index(id).ok_or_else(|| coded(400, "bad_member", "That person isn't on the trip."))?;
            picked.push(i);
        }
        picked.sort_unstable();
        picked.dedup();
        if picked.is_empty() {
            return Err(coded(400, "split_empty", "Tick at least one person to split it with."));
        }
        Ok(picked.into_iter().map(|i| self.members[i].id.clone()).collect())
    }

    fn cost_for_change(&self, body: &Value, actor: &Actor) -> Result<usize, KitError> {
        let id = str_field(body, "id").ok_or_else(|| bad("Which cost?"))?;
        let i = self.costs.iter().position(|c| c.id == id).ok_or_else(|| coded(404, "gone", "That cost was deleted."))?;
        let c = &self.costs[i];
        if !(actor.host || actor.tag() == c.added_by) {
            let msg = if self.is_host_tag(&c.added_by) {
                format!("Only {} can change this cost.", self.host_ref())
            } else {
                format!("Only {} (who added it) or {} can change this cost.", self.name_of(&c.added_by), self.host_ref())
            };
            return Err(coded(403, "not_yours", msg));
        }
        if self.locked_at.is_some() {
            return Err(self.locked_error());
        }
        Ok(i)
    }

    fn add_cost(&mut self, body: &Value, actor: &Actor, now: DateTime<Utc>) -> Result<(), KitError> {
        if self.locked_at.is_some() {
            return Err(self.locked_error());
        }
        let client_id = match body.get("client_id") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if !s.is_empty() && s.chars().count() <= CLIENT_ID_MAX => Some(s.clone()),
            Some(_) => return Err(bad(format!("client_id is 1 to {CLIENT_ID_MAX} characters."))),
        };
        let tag = actor.tag();
        // The same cost sent again (the page resends after the computer slept): already there
        if client_id.is_some() && self.costs.iter().any(|c| c.client_id == client_id && c.added_by == tag) {
            return Ok(());
        }
        if self.costs.len() >= MAX_COSTS {
            return Err(coded(409, "too_many_costs", format!("This trip has {MAX_COSTS} costs, the most it can hold.")));
        }
        let what = clean_what(str_field(body, "what"))?;
        let cents = self.amount(body)?;
        let paid_by = self.payer(body)?;
        let split = self.split(body)?;
        let id = self.next('c');
        self.costs.push(Cost { id, client_id, what, cents, paid_by, split, added_by: tag, added_at: Some(now), edited_by: None, edited_at: None, rev: 1 });
        Ok(())
    }

    fn edit_cost(&mut self, body: &Value, actor: &Actor, now: DateTime<Utc>) -> Result<(), KitError> {
        let i = self.cost_for_change(body, actor)?;
        let rev = body.get("rev").and_then(Value::as_u64).ok_or_else(|| bad("rev is the cost's rev from the view."))?;
        if rev != self.costs[i].rev {
            let cost = self.cost_json(&self.costs[i], Some(actor), true);
            return Err(coded_with(409, "changed", format!("{} changed this cost while you were editing it.", self.name_of(self.costs[i].edited_by.as_deref().unwrap_or(&self.costs[i].added_by))), json!({ "cost": cost })));
        }
        let given = |f: &str| body.get(f).is_some_and(|v| !v.is_null());
        if !["what", "amount", "paid_by", "split"].iter().any(|f| given(f)) {
            return Err(bad("Nothing to change."));
        }
        let what = if given("what") { Some(clean_what(str_field(body, "what"))?) } else { None };
        let cents = if given("amount") { Some(self.amount(body)?) } else { None };
        let paid_by = if given("paid_by") { Some(self.payer(body)?) } else { None };
        let split = if given("split") { Some(self.split(body)?) } else { None };
        let tag = actor.tag();
        let c = &mut self.costs[i];
        if let Some(w) = what {
            c.what = w;
        }
        if let Some(x) = cents {
            c.cents = x;
        }
        if let Some(p) = paid_by {
            c.paid_by = p;
        }
        if let Some(s) = split {
            c.split = s;
        }
        c.edited_by = Some(tag);
        c.edited_at = Some(now);
        c.rev += 1;
        Ok(())
    }

    fn delete_cost(&mut self, body: &Value, actor: &Actor, now: DateTime<Utc>) -> Result<(), KitError> {
        let i = self.cost_for_change(body, actor)?;
        let c = self.costs.remove(i);
        let who = self.name_of(&actor.tag());
        let text = format!("{who} deleted \"{}\"", c.what);
        for m in c.split.iter().filter(|m| actor.me.as_deref() != Some(m.as_str())) {
            self.notify(m, "cost_deleted", text.clone(), now);
        }
        Ok(())
    }

    fn mark_paid(&mut self, body: &Value, actor: &Actor, now: DateTime<Utc>) -> Result<(), KitError> {
        let from = str_field(body, "from").unwrap_or("").to_string();
        let to = str_field(body, "to").unwrap_or("").to_string();
        let cents = body.get("cents").and_then(Value::as_i64).ok_or_else(|| bad("cents is the settle-up line's amount."))?;
        let mine = actor.me.as_deref().is_some_and(|me| me == from || me == to);
        if !(actor.host || mine) {
            return Err(coded(403, "not_yours", "Only the two people in a payment, or the host, can mark it paid."));
        }
        if !self.settle().iter().any(|(d, c, x)| *d == from && *c == to && *x == cents) {
            return Err(coded_with(409, "settle_changed", "The list just changed: someone changed a cost or marked a payment. Here it is again.", json!({ "settle": self.settle_json(Some(actor), true) })));
        }
        if self.payments.len() >= MAX_PAYMENTS {
            return Err(coded(409, "too_many_payments", "This trip can't take more payments."));
        }
        let id = self.next('p');
        let tag = actor.tag();
        self.payments.push(Payment { id, from: from.clone(), to: to.clone(), cents, marked_by: tag.clone(), at: Some(now) });
        let amount = fmt(cents, self.currency());
        let who = self.name_of(&tag);
        if tag != to {
            let text = if tag == from { format!("{who} marked paid: {amount} to you") } else { format!("{who} marked paid: {} paid you {amount}", self.name_of(&from)) };
            self.notify(&to, "paid", text, now);
        }
        if tag != from {
            let text = if tag == to { format!("{who} marked your payment paid: {amount}") } else { format!("{who} marked paid: you paid {} {amount}", self.name_of(&to)) };
            self.notify(&from, "paid", text, now);
        }
        Ok(())
    }

    fn undo_paid(&mut self, body: &Value, actor: &Actor) -> Result<(), KitError> {
        let id = str_field(body, "payment_id").ok_or_else(|| bad("Which payment?"))?;
        let i = self.payments.iter().position(|p| p.id == id).ok_or_else(|| coded(404, "gone", "That payment isn't marked paid any more."))?;
        if !(actor.host || actor.tag() == self.payments[i].marked_by) {
            let by = &self.payments[i].marked_by;
            let msg = if self.is_host_tag(by) {
                format!("Only {} can undo this.", self.host_ref())
            } else {
                format!("Only {} (who marked it) or {} can undo this.", self.name_of(by), self.host_ref())
            };
            return Err(coded(403, "not_yours", msg));
        }
        self.payments.remove(i);
        Ok(())
    }

    fn add_person(&mut self, body: &Value) -> Result<(), KitError> {
        let (name, k) = words::clean_name(str_field(body, "name").unwrap_or("")).map_err(|e| coded(400, e.code(), e.message()))?;
        if self.by_key(&k).is_some() {
            return Err(coded(409, "name_taken", format!("{name} is already on the trip.")));
        }
        if self.members.len() >= MAX_PEOPLE {
            return Err(coded(409, "full", format!("A trip has at most {MAX_PEOPLE} people.")));
        }
        let id = self.next('m');
        self.members.push(Member { id, name, player_id: None, added: "host".into() });
        Ok(())
    }

    /// A name nobody has joined as (a joined one goes through the core's Remove).
    fn remove_person(&mut self, body: &Value) -> Result<(), KitError> {
        let id = str_field(body, "id").unwrap_or("");
        let m = self.member(id).ok_or_else(|| coded(404, "gone", "That person isn't on the trip any more."))?;
        if self.host_seat.as_deref() == Some(id) {
            return Err(coded(409, "host_seat", "That's your own place on the trip."));
        }
        if m.player_id.is_some() {
            return Err(coded(409, "joined", format!("{} has joined, so remove them from the people list instead.", m.name)));
        }
        self.removable(id)?;
        self.members.retain(|m| m.id != id);
        Ok(())
    }
}

// ---- The kit ----

pub struct Split;

impl Kit for Split {
    fn id(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        "Split costs"
    }

    fn rules(&self, _spec: &Value) -> KitRules {
        KitRules {
            retention: Retention::AfterEnd { days: RETENTION_DAYS },
            needs_pin: true,
            max_players: MAX_PEOPLE,
            guest_actions: GUEST_ACTIONS,
            host_actions: HOST_ACTIONS,
        }
    }

    fn validate_spec(&self, spec: &Value) -> Result<(), String> {
        clean_spec(spec).map(|_| ())
    }

    fn init(&self, spec: &Value) -> Value {
        let mut s = St::default();
        if let Ok(c) = clean_spec(spec) {
            s.currency = c.currency.code.into();
            s.open_list = c.open_list;
            for name in c.people {
                let id = s.next('m');
                if c.host_name.as_deref() == Some(name.as_str()) {
                    s.host_seat = Some(id.clone());
                }
                s.members.push(Member { id, name, player_id: None, added: "spec".into() });
            }
        }
        serde_json::to_value(&s).unwrap_or(Value::Null)
    }

    fn admit(&self, _ctx: &KitCtx, state: &Value, name_key: &str) -> Result<(), KitError> {
        let s = load(state);
        match s.by_key(name_key) {
            Some(m) if s.host_seat.as_deref() == Some(m.id.as_str()) => {
                let host = s.host_name();
                Err(coded(403, "host_seat", format!("That's {host}'s place. {host} opens it from kwant.")))
            }
            Some(m) if m.player_id.is_some() => Err(coded(
                409,
                "name_taken",
                format!("{} has already joined, on another phone. If that was you, open your page with your PIN. If it wasn't, tell {}.", m.name, s.host_name()),
            )),
            Some(_) => Ok(()),
            None if !s.open_list => Err(coded(403, "not_on_list", format!("That name isn't on the trip. Ask {} to add you.", s.host_name()))),
            None if s.members.len() >= MAX_PEOPLE => Err(coded(409, "full", format!("A trip has at most {MAX_PEOPLE} people."))),
            None => Ok(()),
        }
    }

    fn on_join(&self, ctx: &mut KitCtx, state: &mut Value, player: &Player) {
        let mut s = load(state);
        let Some(k) = key(&player.name) else { return };
        match s.members.iter_mut().find(|m| key(&m.name).as_deref() == Some(k.as_str())) {
            Some(m) => m.player_id = Some(player.id.clone()),
            None => {
                let id = s.next('m');
                s.members.push(Member { id, name: player.name.clone(), player_id: Some(player.id.clone()), added: "self".into() });
            }
        }
        s.last_change = Some(ctx.now);
        store(state, &s);
    }

    fn may_remove(&self, _ctx: &KitCtx, state: &Value, player_id: &str) -> Result<(), KitError> {
        let s = load(state);
        match s.members.iter().find(|m| m.player_id.as_deref() == Some(player_id)) {
            Some(m) => s.removable(&m.id),
            None => Ok(()),
        }
    }

    fn on_remove(&self, ctx: &mut KitCtx, state: &mut Value, player_id: &str) {
        let mut s = load(state);
        let Some(id) = s.members.iter().find(|m| m.player_id.as_deref() == Some(player_id)).map(|m| m.id.clone()) else { return };
        s.members.retain(|m| m.id != id);
        s.notices.retain(|n| n.to != id);
        s.last_change = Some(ctx.now);
        store(state, &s);
    }

    fn act(&self, ctx: &mut KitCtx, state: &mut Value, actor: &Viewer, name: &str, body: &Value) -> Result<(), KitError> {
        let mut s = load(state);
        let a = s.actor(actor).ok_or_else(|| coded(403, "not_member", "Join the trip first."))?;
        let now = ctx.now;
        let host_only = |a: &Actor| if a.host { Ok(()) } else { Err(coded(403, "not_host", "Only the host can do that.")) };
        match name {
            "add_cost" => s.add_cost(body, &a, now)?,
            "edit_cost" => s.edit_cost(body, &a, now)?,
            "delete_cost" => s.delete_cost(body, &a, now)?,
            "mark_paid" => s.mark_paid(body, &a, now)?,
            "undo_paid" => s.undo_paid(body, &a)?,
            "lock" => {
                host_only(&a)?;
                if s.locked_at.is_none() {
                    s.locked_at = Some(now);
                }
            }
            "unlock" => {
                host_only(&a)?;
                s.locked_at = None;
            }
            "add_person" => {
                host_only(&a)?;
                s.add_person(body)?;
            }
            "remove_person" => {
                host_only(&a)?;
                s.remove_person(body)?;
            }
            _ => return Err(bad("Unknown action.")),
        }
        ctx.event(actor.player_id(), name, json!({}));
        s.last_change = Some(now);
        store(state, &s);
        Ok(())
    }

    /// The 60-day idle end: a trip nobody touched for [`IDLE_DAYS`] ends by itself.
    fn tick(&self, ctx: &mut KitCtx, state: &mut Value) -> bool {
        let mut s = load(state);
        if s.done_at.is_some() || s.ended_at.is_some() {
            return false;
        }
        match s.last_change {
            None => s.last_change = Some(ctx.now),
            Some(t) if t + Duration::days(IDLE_DAYS) <= ctx.now => s.done_at = Some(ctx.now),
            Some(_) => return false,
        }
        store(state, &s);
        true
    }

    fn ticks_unwatched(&self) -> bool {
        true
    }

    fn stable_address_only(&self) -> bool {
        true
    }

    fn notice(&self, _spec: &Value) -> Option<&'static str> {
        Some("Names and costs only. kwant only does the maths: nobody pays through kwant.")
    }

    fn view(&self, ctx: &KitCtx, state: &Value, viewer: &Viewer) -> Value {
        let s = load(state);
        match viewer {
            Viewer::BigScreen => s.lobby(ctx),
            _ => {
                let a = s.actor(viewer);
                s.view(ctx, a.as_ref())
            }
        }
    }

    fn lobby(&self, ctx: &KitCtx, state: &Value) -> Value {
        load(state).lobby(ctx)
    }

    fn host_summary(&self, _ctx: &KitCtx, state: &Value) -> Value {
        let s = load(state);
        let b = s.balances();
        let my_net = s.host_seat.as_deref().and_then(|id| s.index(id)).map(|i| b[i].net);
        let last = s.costs.last().map(|c| json!({ "what": c.what, "by": if c.added_by == "host" { "the host".to_string() } else { s.name_of(&c.added_by) }, "at": c.added_at }));
        json!({
            "people": s.members.len(),
            "joined": s.members.iter().filter(|m| m.player_id.is_some() || s.host_seat.as_deref() == Some(m.id.as_str())).count(),
            "costs": s.costs.len(),
            "total_cents": s.total(),
            "currency": s.currency().json(),
            "payments": s.payments.len(),
            "to_settle": s.settle().len(),
            "my_net": my_net,
            "locked_at": s.locked_at,
            "last": last,
            "square": !s.costs.is_empty() && s.square(),
        })
    }

    fn finished(&self, state: &Value) -> bool {
        let s = load(state);
        s.done_at.is_some() || (s.locked_at.is_some() && !s.costs.is_empty() && s.square())
    }

    fn taking_part(&self) -> (&'static str, &'static str) {
        ("person", "people")
    }

    fn end_summary(&self, state: &Value) -> Option<String> {
        Some(load(state).summary_line())
    }

    fn on_end(&self, ctx: &KitCtx, state: &mut Value) -> bool {
        let mut s = load(state);
        if s.ended_at.is_some() {
            return false;
        }
        s.ended_at = Some(ctx.now);
        store(state, &s);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    const EUR: Currency = Currency { code: "EUR", symbol: "€", minor: 2, after: false };

    fn cur(code: &str) -> Currency {
        Currency::of(code).unwrap()
    }

    // ---- settle.py vectors ----

    #[test]
    fn parse_amount_matches_settle_py() {
        assert_eq!(parse_amount("12,5", EUR), Ok(1250));
        assert_eq!(parse_amount("€ 0.07", EUR), Ok(7));
        assert_eq!(parse_amount("1.234,50", EUR), Err("amount_bad"));
        assert_eq!(parse_amount("12.345", EUR), Err("amount_bad"));
        assert_eq!(parse_amount("0", EUR), Err("amount_zero"));
        assert_eq!(parse_amount("1000000.01", EUR), Err("amount_too_big"));
        assert_eq!(parse_amount("1500", cur("JPY")), Ok(1500));
        assert_eq!(parse_amount("15.5", cur("JPY")), Err("amount_bad"));
    }

    #[test]
    fn parse_amount_edges() {
        assert_eq!(parse_amount("", EUR), Err("amount_empty"));
        assert_eq!(parse_amount("  € ", EUR), Err("amount_empty"));
        assert_eq!(parse_amount("1000000", EUR), Ok(100_000_000), "the cap itself is fine");
        assert_eq!(parse_amount("12.", EUR), Err("amount_bad"));
        assert_eq!(parse_amount(".5", EUR), Err("amount_bad"));
        assert_eq!(parse_amount("12,50", EUR), Ok(1250));
        assert_eq!(parse_amount("12.05", EUR), Ok(1205));
        assert_eq!(parse_amount("-5", EUR), Err("amount_bad"));
        assert_eq!(parse_amount("1 234,50 zł", cur("PLN")), Ok(123450));
        assert_eq!(parse_amount("CHF 20", cur("CHF")), Ok(2000));
        assert_eq!(parse_amount("A$15", cur("AUD")), Ok(1500));
        assert_eq!(parse_amount("CA$9.99", cur("CAD")), Ok(999));
        assert_eq!(parse_amount("350 Kč", cur("CZK")), Ok(35000));
        assert_eq!(parse_amount("2500 Ft", cur("HUF")), Ok(2500));
        assert_eq!(parse_amount("100000000", cur("HUF")), Ok(100_000_000));
        assert_eq!(parse_amount("100000001", cur("HUF")), Err("amount_too_big"));
        assert_eq!(parse_amount("1000000000", cur("JPY")), Err("amount_bad"), "10 digits");
        assert_eq!(parse_amount("12abc", EUR), Err("amount_bad"));
        assert_eq!(parse_amount("١٢", EUR), Err("amount_bad"), "ASCII digits only");
    }

    #[test]
    fn shares_match_settle_py() {
        // m1..m5 are indexes 0..4
        assert_eq!(shares(10000, 2, &[0, 2, 4]), vec![(0, 3333), (2, 3334), (4, 3333)], "payer takes the cent");
        assert_eq!(shares(100, 0, &[1, 2, 3]), vec![(1, 34), (2, 33), (3, 33)], "payer not in split: list order");
        assert_eq!(shares(4723, 3, &[0, 1, 2, 3, 4]), vec![(0, 944), (1, 944), (2, 944), (3, 947), (4, 944)], "3 leftover cents to payer");
        assert_eq!(shares(100, 0, &[3, 1, 2, 1]), vec![(1, 34), (2, 33), (3, 33)], "order and repeats don't matter");
        assert_eq!(shares(100, 0, &[]), vec![]);
    }

    #[test]
    fn fmt_matches_settle_py() {
        assert_eq!(fmt(4210, EUR), "€42.10");
        assert_eq!(fmt(123456, cur("PLN")), "1,234.56 zł");
        assert_eq!(fmt(1500, cur("JPY")), "¥1,500");
        assert_eq!(fmt(-4210, EUR), "\u{2212}€42.10");
        assert_eq!(fmt(7, EUR), "€0.07");
        assert_eq!(fmt(103943, EUR), "€1,039.43");
        assert_eq!(fmt(100_000_000, EUR), "€1,000,000.00");
        assert_eq!(fmt(2500, cur("HUF")), "2,500 Ft");
        assert_eq!(fmt(2000, cur("CHF")), "CHF 20.00");
    }

    /// The Lisbon trip in every mockup: m1 Oleks (host), m2 Ana, m3 Ben, m4 Kai, m5 Zoe.
    fn lisbon() -> Vec<MathCost> {
        let all = vec![0, 1, 2, 3, 4];
        [("38,50", 3, all.clone()), ("612", 0, all.clone()), ("47.23", 3, all.clone()), ("31.80", 1, vec![1, 2, 3]), ("12.40", 1, all.clone()), ("143.50", 2, all.clone()), ("100", 2, vec![0, 2, 4]), ("54", 4, vec![1, 2, 3, 4])]
            .into_iter()
            .map(|(a, p, s)| MathCost { cents: parse_amount(a, EUR).unwrap(), paid_by: p, split: s })
            .collect()
    }

    fn nets(b: &[Balance]) -> Vec<i64> {
        b.iter().map(|x| x.net).collect()
    }

    #[test]
    fn lisbon_settles_like_settle_py() {
        let c = lisbon();
        assert_eq!(c.iter().map(|x| x.cents).sum::<i64>(), 103943);
        let b = balances(5, &c, &[]);
        assert_eq!(nets(&b).iter().sum::<i64>(), 0);
        let s = settle(&nets(&b));
        assert_eq!(s, vec![(1, 0, 15062), (3, 0, 9378), (3, 2, 1534), (4, 0, 16355)]);
        assert_eq!(b[0], Balance { paid: 61200, share: 20405, sent: 0, received: 0, net: 40795 }, "the design's Oleks row");
        // After Ana marks her payment paid, she drops out and nobody else's line changes
        let b2 = balances(5, &c, &[MathPayment { from: 1, to: 0, cents: 15062 }]);
        assert_eq!(settle(&nets(&b2)), s[1..].to_vec());
        // Every line marked: all square
        let paid: Vec<MathPayment> = s.iter().map(|&(from, to, cents)| MathPayment { from, to, cents }).collect();
        assert!(settle(&nets(&balances(5, &c, &paid))).is_empty());
    }

    #[test]
    fn exact_pairs_come_first() {
        assert_eq!(settle(&[-3000, -7000, 7000, 3000]), vec![(0, 3, 3000), (1, 2, 7000)]);
    }

    #[test]
    fn all_square_is_empty() {
        let c = [MathCost { cents: 1000, paid_by: 0, split: vec![0, 1] }, MathCost { cents: 1000, paid_by: 1, split: vec![0, 1] }];
        assert!(settle(&nets(&balances(2, &c, &[]))).is_empty());
        assert!(settle(&[0, 0, 0]).is_empty());
    }

    /// A tiny deterministic generator (no rand in tests): xorshift.
    struct Xs(u64);
    impl Xs {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    #[test]
    fn random_trips_settle_to_zero_in_few_payments() {
        // 3-10 people, uneven splits, payers outside the split
        let mut r = Xs(0x5eed_1234_abcd);
        for _ in 0..500 {
            let n = 3 + r.below(8) as usize;
            let costs: Vec<MathCost> = (0..1 + r.below(30))
                .map(|_| {
                    let mut split: Vec<usize> = (0..n).filter(|_| r.below(3) > 0).collect();
                    if split.is_empty() {
                        split.push(r.below(n as u64) as usize);
                    }
                    MathCost { cents: 1 + r.below(MAX_MINOR as u64) as i64, paid_by: r.below(n as u64) as usize, split }
                })
                .collect();
            let b = balances(n, &costs, &[]);
            let ns = nets(&b);
            assert_eq!(ns.iter().sum::<i64>(), 0);
            let s = settle(&ns);
            let with_balance = ns.iter().filter(|x| **x != 0).count();
            assert!(s.len() <= with_balance.saturating_sub(1), "{} payments for {with_balance} balances", s.len());
            assert!(s.windows(2).all(|w| (w[0].0, w[0].1) < (w[1].0, w[1].1)), "sorted by payer, then receiver");
            for &(d, c, x) in &s {
                assert!(ns[d] < 0 && ns[c] > 0 && x > 0, "debtors pay creditors");
            }
            // Paying every line leaves everyone square. (Paying only the first line can reshuffle the
            // rest in general; settle.py checks "removes exactly that line" for Lisbon only.)
            let paid: Vec<MathPayment> = s.iter().map(|&(from, to, cents)| MathPayment { from, to, cents }).collect();
            assert!(nets(&balances(n, &costs, &paid)).iter().all(|x| *x == 0));
            // Each person's shares add up to the cost
            for c in &costs {
                assert_eq!(shares(c.cents, c.paid_by, &c.split).iter().map(|x| x.1).sum::<i64>(), c.cents);
            }
        }
    }

    #[test]
    fn the_pure_maths_is_deterministic_and_adds_up() {
        // The same inputs always give the same answer, and nothing is lost to rounding
        let mut r = Xs(0xc0ff_ee11);
        for _ in 0..200 {
            let n = 2 + r.below(29) as usize;
            let cents = 1 + r.below(MAX_MINOR as u64) as i64;
            let split: Vec<usize> = (0..n).filter(|_| r.below(2) == 0).collect();
            let split = if split.is_empty() { vec![0] } else { split };
            let payer = r.below(n as u64) as usize;
            let a = shares(cents, payer, &split);
            assert_eq!(a, shares(cents, payer, &split));
            assert_eq!(a.iter().map(|x| x.1).sum::<i64>(), cents, "sum of shares is the total");
            let costs = vec![MathCost { cents, paid_by: payer, split: split.clone() }, MathCost { cents: cents / 3 + 1, paid_by: (payer + 1) % n, split }];
            let ns = nets(&balances(n, &costs, &[]));
            assert_eq!(ns.iter().sum::<i64>(), 0, "balances sum to 0");
            assert_eq!(settle(&ns), settle(&ns.clone()), "settle is deterministic");
        }
        assert_eq!(parse_amount("12,5", EUR), parse_amount("12,5", EUR));
    }

    #[test]
    fn zero_digit_currencies_split_whole_units() {
        let jpy = cur("JPY");
        let c = [MathCost { cents: parse_amount("10000", jpy).unwrap(), paid_by: 0, split: vec![0, 1, 2] }];
        let b = balances(3, &c, &[]);
        assert_eq!((b[0].share, b[1].share, b[2].share), (3334, 3333, 3333));
        assert_eq!(settle(&nets(&b)), vec![(1, 0, 3333), (2, 0, 3333)]);
        assert_eq!(fmt(3333, jpy), "¥3,333");
        let huf = cur("HUF");
        let c = [MathCost { cents: parse_amount("1001", huf).unwrap(), paid_by: 3, split: vec![0, 1] }];
        let b = balances(4, &c, &[]);
        assert_eq!((b[0].share, b[1].share), (501, 500), "payer outside the split: first in list order gets the extra unit");
        assert_eq!(settle(&nets(&b)), vec![(0, 3, 501), (1, 3, 500)]);
    }

    // ---- The kit ----

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn spec() -> Value {
        json!({"title": "Lisbon trip", "people": ["Oleks", "Ana", "Ben", "Kai", "Zoe"], "host_name": "Oleks", "currency": "EUR"})
    }

    fn player(id: &str, name: &str) -> Player {
        Player { id: id.into(), name: name.into(), avatar: "fox".into(), team: None, joined_at: Utc.with_ymd_and_hms(2026, 6, 12, 9, 0, 0).unwrap() }
    }

    /// Lisbon with Ana, Ben, Kai and Zoe joined (Oleks is the host seat).
    fn joined() -> (Value, Value, Vec<Player>) {
        let spec = spec();
        let mut state = Split.init(&spec);
        let ps = vec![player("p2", "Ana"), player("p3", "Ben"), player("p4", "Kai"), player("p5", "Zoe")];
        for i in 0..ps.len() {
            let ctx = KitCtx::new(&spec, &ps[..i], at("2026-06-12T09:00:00Z"));
            assert_eq!(Split.admit(&ctx, &state, &ps[i].name.to_lowercase()), Ok(()));
            Split.on_join(&mut KitCtx::new(&spec, &ps[..=i], at("2026-06-12T09:00:00Z")), &mut state, &ps[i]);
        }
        (spec, state, ps)
    }

    fn act(spec: &Value, ps: &[Player], state: &mut Value, who: &Viewer, name: &str, body: Value) -> Result<(), KitError> {
        Split.act(&mut KitCtx::new(spec, ps, at("2026-06-13T10:00:00Z")), state, who, name, &body)
    }

    fn code(r: Result<(), KitError>) -> (u16, &'static str) {
        match r {
            Err(KitError::Coded { status, code, .. }) => (status, code),
            Err(KitError::BadInput(_)) => (400, "bad_action"),
            Err(KitError::NotNow(_)) => (409, "not_now"),
            Ok(()) => (200, "ok"),
        }
    }

    fn guest(id: &str) -> Viewer {
        Viewer::Guest(id.into())
    }

    fn view(spec: &Value, ps: &[Player], state: &Value, who: &Viewer) -> Value {
        Split.view(&KitCtx::new(spec, ps, at("2026-06-13T10:00:00Z")), state, who)
    }

    const ALL: [&str; 5] = ["m1", "m2", "m3", "m4", "m5"];

    /// The eight Lisbon costs, added by who paid them (Oleks's Airbnb by the host).
    fn add_lisbon(spec: &Value, ps: &[Player], state: &mut Value) {
        let rows: [(&str, &str, &str, Vec<&str>); 8] = [
            ("Taxi from the airport", "38,50", "m4", ALL.to_vec()),
            ("Airbnb, 3 nights", "612", "m1", ALL.to_vec()),
            ("Groceries", "47.23", "m4", ALL.to_vec()),
            ("Tram 28", "31.80", "m2", vec!["m2", "m3", "m4"]),
            ("Pastéis de nata", "12.40", "m2", ALL.to_vec()),
            ("Dinner at Taberna", "143.50", "m3", ALL.to_vec()),
            ("Fado tickets", "100", "m3", vec!["m1", "m3", "m5"]),
            ("Train to Sintra", "54", "m5", vec!["m2", "m3", "m4", "m5"]),
        ];
        for (i, (what, amount, paid_by, split)) in rows.into_iter().enumerate() {
            let who = if paid_by == "m1" { Viewer::Host } else { guest(&format!("p{}", &paid_by[1..])) };
            let body = json!({"client_id": format!("k{i}"), "what": what, "amount": amount, "paid_by": paid_by, "split": split});
            assert_eq!(act(spec, ps, state, &who, "add_cost", body), Ok(()), "{what}");
        }
    }

    #[test]
    fn the_spec_is_checked_with_the_tool_words() {
        assert!(Split.validate_spec(&spec()).is_ok());
        let with = |f: &str, v: Value| {
            let mut s = spec();
            s[f] = v;
            Split.validate_spec(&s)
        };
        assert_eq!(with("title", json!("")), Err(ERR_TITLE.into()));
        assert_eq!(with("title", json!("x".repeat(81))), Err(ERR_TITLE.into()));
        assert_eq!(with("people", json!(["Ana"])), Err(ERR_PEOPLE.into()));
        assert_eq!(with("people", json!(["Ana", "ana"])), Err(ERR_PEOPLE.into()), "unique by name key");
        assert_eq!(with("people", json!(["Ana", "x".repeat(21)])), Err(ERR_PEOPLE.into()));
        assert_eq!(with("people", json!((0..31).map(|i| format!("P{i}")).collect::<Vec<_>>())), Err(ERR_PEOPLE.into()));
        assert!(with("people", json!((0..30).map(|i| format!("P{i}")).collect::<Vec<_>>())).is_err(), "host_name Oleks isn't in it");
        assert_eq!(with("host_name", json!("Mia")), Err(ERR_HOST.into()));
        assert!(with("host_name", json!("oleks")).is_ok(), "case folded");
        assert!(with("host_name", Value::Null).is_ok());
        assert_eq!(with("currency", json!("BTC")), Err(currency_error()));
        assert!(currency_error().starts_with("currency: one of EUR, USD, GBP"));
        assert!(with("currency", json!("jpy")).is_ok());
        assert_eq!(with("open_list", json!("yes")), Err("open_list: true or false".into()));
        let mut s = spec();
        s.as_object_mut().unwrap().remove("currency");
        assert_eq!(load(&Split.init(&s)).currency, "EUR", "EUR by default");
    }

    #[test]
    fn init_keeps_the_list_and_the_host_seat() {
        let s = load(&Split.init(&spec()));
        assert_eq!(s.members.iter().map(|m| (m.id.as_str(), m.name.as_str(), m.added.as_str())).collect::<Vec<_>>(), [
            ("m1", "Oleks", "spec"),
            ("m2", "Ana", "spec"),
            ("m3", "Ben", "spec"),
            ("m4", "Kai", "spec"),
            ("m5", "Zoe", "spec")
        ]);
        assert_eq!(s.host_seat.as_deref(), Some("m1"));
        assert_eq!(s.next_id.m, 5);
    }

    #[test]
    fn joining_picks_a_name_from_the_list() {
        let (spec, state, ps) = joined();
        let ctx = KitCtx::new(&spec, &ps, at("2026-06-12T09:00:00Z"));
        assert_eq!(code(Split.admit(&ctx, &state, "oleks")), (403, "host_seat"));
        match Split.admit(&ctx, &state, "oleks") {
            Err(KitError::Coded { message, .. }) => assert_eq!(message, "That's Oleks's place. Oleks opens it from kwant."),
            other => panic!("{other:?}"),
        }
        assert_eq!(code(Split.admit(&ctx, &state, "mia")), (403, "not_on_list"));
        match Split.admit(&ctx, &state, "mia") {
            Err(KitError::Coded { message, .. }) => assert_eq!(message, "That name isn't on the trip. Ask Oleks to add you."),
            other => panic!("{other:?}"),
        }
        let s = load(&state);
        assert_eq!(s.members[1].player_id.as_deref(), Some("p2"));
        assert_eq!(s.members[0].player_id, None, "the host seat is never a guest");
    }

    #[test]
    fn an_open_list_takes_a_new_name_up_to_30() {
        let mut sp = spec();
        sp["open_list"] = json!(true);
        let mut state = Split.init(&sp);
        let ctx = KitCtx::new(&sp, &[], at("2026-06-12T09:00:00Z"));
        assert_eq!(Split.admit(&ctx, &state, "mia"), Ok(()));
        let mia = player("p9", "Mia");
        Split.on_join(&mut KitCtx::new(&sp, std::slice::from_ref(&mia), at("2026-06-12T09:00:00Z")), &mut state, &mia);
        let s = load(&state);
        assert_eq!((s.members[5].id.as_str(), s.members[5].added.as_str(), s.members[5].player_id.as_deref()), ("m6", "self", Some("p9")));
        let mut s = load(&state);
        for i in 0..24 {
            s.members.push(Member { id: format!("x{i}"), name: format!("X{i}"), player_id: None, added: "host".into() });
        }
        assert_eq!(s.members.len(), 30);
        store(&mut state, &s);
        assert_eq!(code(Split.admit(&ctx, &state, "newbie")), (409, "full"));
    }

    #[test]
    fn costs_add_with_errors_in_codes_and_resends_are_kept_once() {
        let (spec, mut state, ps) = joined();
        let ana = guest("p2");
        let ok = json!({"client_id": "a1", "what": "Tram 28", "amount": "31.80", "paid_by": "m2", "split": ["m2", "m3", "m4"]});
        assert_eq!(act(&spec, &ps, &mut state, &ana, "add_cost", ok.clone()), Ok(()));
        assert_eq!(act(&spec, &ps, &mut state, &ana, "add_cost", ok.clone()), Ok(()), "the same client_id again");
        assert_eq!(load(&state).costs.len(), 1);
        // Another guest's same client_id is their own cost
        assert_eq!(act(&spec, &ps, &mut state, &guest("p3"), "add_cost", ok.clone()), Ok(()));
        assert_eq!(load(&state).costs.len(), 2);
        let with = |f: &str, v: Value| {
            let mut b = ok.clone();
            b[f] = v;
            b
        };
        for (i, (body, want)) in [
            (with("what", json!("   ")), (400, "what_empty")),
            (with("what", json!("x".repeat(61))), (400, "what_long")),
            (with("amount", json!("")), (400, "amount_empty")),
            (with("amount", json!("1.234,50")), (400, "amount_bad")),
            (with("amount", json!("0,00")), (400, "amount_zero")),
            (with("amount", json!("2000000")), (400, "amount_too_big")),
            (with("paid_by", json!("m9")), (400, "bad_member")),
            (with("split", json!([])), (400, "split_empty")),
            (with("split", json!(["m2", "m99"])), (400, "bad_member")),
            (with("client_id", json!("x".repeat(41))), (400, "bad_action")),
        ]
        .into_iter()
        .enumerate()
        {
            // A short client_id of its own per row, so only the client_id row trips the 1-40 limit
            let mut body = body;
            if body["client_id"] == "a1" {
                body["client_id"] = json!(format!("x{i}"));
            }
            assert_eq!(code(act(&spec, &ps, &mut state, &ana, "add_cost", body.clone())), want, "{body}");
        }
        assert_eq!(load(&state).costs.len(), 2);
        // A typed number is read too, and the split is kept in list order, once each
        let body = json!({"what": "Coffee", "amount": 4.5, "paid_by": "m2", "split": ["m3", "m2", "m3"]});
        assert_eq!(act(&spec, &ps, &mut state, &ana, "add_cost", body), Ok(()));
        let c = load(&state).costs.last().cloned().unwrap();
        assert_eq!((c.cents, c.split.clone(), c.added_by.as_str(), c.rev), (450, vec!["m2".to_string(), "m3".to_string()], "m2", 1));
    }

    #[test]
    fn the_view_matches_the_design_for_lisbon() {
        let (spec, mut state, ps) = joined();
        add_lisbon(&spec, &ps, &mut state);
        let v = view(&spec, &ps, &state, &guest("p2"));
        assert_eq!(v["me"], "m2");
        assert_eq!(v["is_host"], false);
        assert_eq!(v["currency"], json!({"code": "EUR", "symbol": "€", "minor": 2, "after": false}));
        assert_eq!(v["can"], json!({"add": true, "lock": false, "edit_any": false}));
        assert_eq!(v["total"], json!({"cents": 103943, "count": 8}));
        assert_eq!(
            v["settle"],
            json!([
                {"from": "m2", "to": "m1", "cents": 15062, "can_mark": true},
                {"from": "m4", "to": "m1", "cents": 9378, "can_mark": false},
                {"from": "m4", "to": "m3", "cents": 1534, "can_mark": false},
                {"from": "m5", "to": "m1", "cents": 16355, "can_mark": false}
            ])
        );
        let oleks = &v["members"][0];
        assert_eq!(
            (oleks["paid"].as_i64(), oleks["share"].as_i64(), oleks["net"].as_i64(), oleks["host"].as_bool(), oleks["joined"].as_bool(), oleks["in_costs"].as_u64()),
            (Some(61200), Some(20405), Some(40795), Some(true), Some(true), Some(6))
        );
        assert_eq!(v["members"][1]["avatar"], "fox");
        // Newest first; Ana's own costs are hers to edit
        assert_eq!(v["costs"][0]["what"], "Train to Sintra");
        assert_eq!(v["costs"][0]["shares"], json!({"m2": 1350, "m3": 1350, "m4": 1350, "m5": 1350}));
        assert_eq!((v["costs"][0]["mine"].as_bool(), v["costs"][0]["can_edit"].as_bool()), (Some(false), Some(false)));
        let tram = v["costs"].as_array().unwrap().iter().find(|c| c["what"] == "Tram 28").unwrap();
        assert_eq!((tram["mine"].as_bool(), tram["can_edit"].as_bool()), (Some(true), Some(true)));
        // The host: the same shape, as Oleks, with every power
        let h = view(&spec, &ps, &state, &Viewer::Host);
        assert_eq!((h["me"].as_str(), h["is_host"].as_bool()), (Some("m1"), Some(true)));
        assert_eq!(h["can"], json!({"add": true, "lock": true, "edit_any": true}));
        assert!(h["settle"].as_array().unwrap().iter().all(|l| l["can_mark"] == true));
        assert!(h["costs"].as_array().unwrap().iter().all(|c| c["can_edit"] == true));
        let airbnb = h["costs"].as_array().unwrap().iter().find(|c| c["what"] == "Airbnb, 3 nights").unwrap();
        assert_eq!((airbnb["added_by"].as_str(), airbnb["mine"].as_bool()), (Some("m1"), Some(true)));
        // Before joining: the name tiles only, never money
        let l = Split.lobby(&KitCtx::new(&spec, &ps, at("2026-06-13T10:00:00Z")), &state);
        assert_eq!(l["members"].as_array().unwrap().len(), 5);
        assert_eq!((l["members"][0]["joined"].as_bool(), l["members"][0]["host"].as_bool()), (Some(false), Some(true)));
        assert_eq!(l["members"][1]["joined"], true);
        assert_eq!(l["host"], "Oleks");
        assert!(!l.to_string().contains("cents") && !l.to_string().contains("Airbnb"), "{l}");
        assert_eq!(view(&spec, &ps, &state, &Viewer::BigScreen), l);
    }

    #[test]
    fn edit_and_delete_check_rev_owner_and_lock() {
        let (spec, mut state, ps) = joined();
        let ana = guest("p2");
        let body = json!({"what": "Tram 28", "amount": "31.80", "paid_by": "m2", "split": ["m2", "m3", "m4"]});
        act(&spec, &ps, &mut state, &ana, "add_cost", body).unwrap();
        // Ben can't change Ana's cost; the host can
        assert_eq!(code(act(&spec, &ps, &mut state, &guest("p3"), "edit_cost", json!({"id": "c1", "rev": 1, "what": "x"}))), (403, "not_yours"));
        assert_eq!(code(act(&spec, &ps, &mut state, &guest("p3"), "delete_cost", json!({"id": "c1"}))), (403, "not_yours"));
        assert_eq!(act(&spec, &ps, &mut state, &ana, "edit_cost", json!({"id": "c1", "rev": 1, "amount": "30"})), Ok(()));
        let c = load(&state).costs[0].clone();
        assert_eq!((c.cents, c.rev, c.edited_by.as_deref(), c.edited_at.is_some()), (3000, 2, Some("m2"), true));
        // A stale rev: 409 changed, with the cost as it is now
        match act(&spec, &ps, &mut state, &Viewer::Host, "edit_cost", json!({"id": "c1", "rev": 1, "what": "Tram"})) {
            Err(KitError::Coded { status: 409, code: "changed", extra, .. }) => {
                assert_eq!((extra["cost"]["cents"].as_i64(), extra["cost"]["rev"].as_u64()), (Some(3000), Some(2)), "{extra}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(code(act(&spec, &ps, &mut state, &ana, "edit_cost", json!({"id": "c1", "rev": 2}))), (400, "bad_action"), "nothing to change");
        assert_eq!(code(act(&spec, &ps, &mut state, &ana, "edit_cost", json!({"id": "c1", "rev": 2, "split": []}))), (400, "split_empty"));
        assert_eq!(act(&spec, &ps, &mut state, &Viewer::Host, "edit_cost", json!({"id": "c1", "rev": 2, "split": ["m1", "m2"], "paid_by": "m1"})), Ok(()));
        assert_eq!(load(&state).costs[0].edited_by.as_deref(), Some("m1"));
        // Locked: no adding, changing or deleting
        assert_eq!(code(act(&spec, &ps, &mut state, &ana, "lock", json!({}))), (403, "not_host"));
        act(&spec, &ps, &mut state, &Viewer::Host, "lock", json!({})).unwrap();
        assert_eq!(code(act(&spec, &ps, &mut state, &ana, "edit_cost", json!({"id": "c1", "rev": 3, "what": "x"}))), (409, "locked"));
        assert_eq!(code(act(&spec, &ps, &mut state, &ana, "delete_cost", json!({"id": "c1"}))), (409, "locked"));
        assert_eq!(code(act(&spec, &ps, &mut state, &ana, "add_cost", json!({"what": "x", "amount": "1", "paid_by": "m2", "split": ["m2"]}))), (409, "locked"));
        assert_eq!(view(&spec, &ps, &state, &ana)["can"]["add"], false);
        act(&spec, &ps, &mut state, &Viewer::Host, "unlock", json!({})).unwrap();
        // Delete tells everyone in the split but the one who deleted it
        assert_eq!(act(&spec, &ps, &mut state, &ana, "delete_cost", json!({"id": "c1"})), Ok(()));
        assert_eq!(code(act(&spec, &ps, &mut state, &ana, "delete_cost", json!({"id": "c1"}))), (404, "gone"));
        assert_eq!(code(act(&spec, &ps, &mut state, &ana, "edit_cost", json!({"id": "c1", "rev": 3, "what": "x"}))), (404, "gone"));
        let s = load(&state);
        assert_eq!(s.notices.iter().map(|n| (n.to.as_str(), n.text.as_str())).collect::<Vec<_>>(), [("m1", "Ana deleted \"Tram 28\"")]);
        let h = view(&spec, &ps, &state, &Viewer::Host);
        assert_eq!(h["notices"][0]["text"], "Ana deleted \"Tram 28\"");
        assert_eq!(view(&spec, &ps, &state, &ana)["notices"], json!([]));
    }

    #[test]
    fn mark_paid_must_match_a_line_and_works_while_locked() {
        let (spec, mut state, ps) = joined();
        add_lisbon(&spec, &ps, &mut state);
        let ana = guest("p2");
        act(&spec, &ps, &mut state, &Viewer::Host, "lock", json!({})).unwrap();
        // Ben isn't in Ana's line
        assert_eq!(code(act(&spec, &ps, &mut state, &guest("p3"), "mark_paid", json!({"from": "m2", "to": "m1", "cents": 15062}))), (403, "not_yours"));
        // A stale amount: 409 with the list as it is now
        match act(&spec, &ps, &mut state, &ana, "mark_paid", json!({"from": "m2", "to": "m1", "cents": 15000})) {
            Err(KitError::Coded { status: 409, code: "settle_changed", extra, .. }) => assert_eq!(extra["settle"][0]["cents"], 15062, "{extra}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(act(&spec, &ps, &mut state, &ana, "mark_paid", json!({"from": "m2", "to": "m1", "cents": 15062})), Ok(()));
        let v = view(&spec, &ps, &state, &ana);
        assert_eq!(v["settle"].as_array().unwrap().len(), 3, "exactly that line went");
        assert_eq!(v["payments"][0]["can_undo"], true);
        let h = view(&spec, &ps, &state, &Viewer::Host);
        assert_eq!(h["notices"][0]["text"], "Ana marked paid: €150.62 to you");
        // Kai can't undo Ana's mark; Ana can
        assert_eq!(code(act(&spec, &ps, &mut state, &guest("p4"), "undo_paid", json!({"payment_id": "p1"}))), (403, "not_yours"));
        assert_eq!(act(&spec, &ps, &mut state, &ana, "undo_paid", json!({"payment_id": "p1"})), Ok(()));
        assert_eq!(code(act(&spec, &ps, &mut state, &ana, "undo_paid", json!({"payment_id": "p1"}))), (404, "gone"));
        assert!(!Split.finished(&state));
        // Everyone marks: square and locked, so it's finished, with the settled summary
        for (who, from, to, cents) in [("p2", "m2", "m1", 15062), ("p4", "m4", "m1", 9378), ("p4", "m4", "m3", 1534)] {
            act(&spec, &ps, &mut state, &guest(who), "mark_paid", json!({"from": from, "to": to, "cents": cents})).unwrap();
        }
        assert!(!Split.finished(&state));
        assert_eq!(Split.end_summary(&state).unwrap(), "8 costs, €1,039.43. Not marked paid yet: Zoe pays Oleks €163.55.");
        act(&spec, &ps, &mut state, &Viewer::Host, "mark_paid", json!({"from": "m5", "to": "m1", "cents": 16355})).unwrap();
        assert!(Split.finished(&state));
        assert_eq!(Split.end_summary(&state).unwrap(), "Everyone is square: 8 costs, €1,039.43, 4 payments marked paid.");
        let z = view(&spec, &ps, &state, &guest("p5"));
        assert_eq!(z["notices"][0]["text"], "Oleks marked your payment paid: €163.55");
        // Unlocked and square isn't finished: the host may still add costs
        act(&spec, &ps, &mut state, &Viewer::Host, "unlock", json!({})).unwrap();
        assert!(!Split.finished(&state));
    }

    #[test]
    fn the_open_summary_names_every_line() {
        let (spec, mut state, ps) = joined();
        add_lisbon(&spec, &ps, &mut state);
        for (who, from, to, cents) in [("p2", "m2", "m1", 15062), ("p4", "m4", "m1", 9378)] {
            act(&spec, &ps, &mut state, &guest(who), "mark_paid", json!({"from": from, "to": to, "cents": cents})).unwrap();
        }
        assert_eq!(Split.end_summary(&state).unwrap(), "8 costs, €1,039.43. Not marked paid yet: Kai pays Ben €15.34, Zoe pays Oleks €163.55.");
        assert_eq!(Split.end_summary(&Split.init(&spec)).unwrap(), "No costs were added.");
    }

    fn msg(r: Result<(), KitError>) -> String {
        match r {
            Err(KitError::Coded { message, .. }) => message,
            other => panic!("{other:?}"),
        }
    }

    /// Mira's copy check at a340f8a1: the host is named once, notices are past tense, the host seat counts as joined.
    #[test]
    fn the_words_a_guest_sees_name_the_host_once() {
        let (spec, mut state, ps) = joined();
        add_lisbon(&spec, &ps, &mut state);
        let ben = guest("p3");
        // c1 is Kai's taxi, c2 is the host's Airbnb (added from the host seat)
        assert_eq!(msg(act(&spec, &ps, &mut state, &ben, "delete_cost", json!({"id": "c1"}))), "Only Kai (who added it) or Oleks (the host) can change this cost.");
        assert_eq!(msg(act(&spec, &ps, &mut state, &ben, "delete_cost", json!({"id": "c2"}))), "Only Oleks (the host) can change this cost.");
        // The host marks Kai pays Ben: both hear it in the past tense
        act(&spec, &ps, &mut state, &guest("p2"), "mark_paid", json!({"from": "m2", "to": "m1", "cents": 15062})).unwrap();
        act(&spec, &ps, &mut state, &Viewer::Host, "mark_paid", json!({"from": "m4", "to": "m3", "cents": 1534})).unwrap();
        let st = load(&state);
        let text = |to: &str| st.notices.iter().filter(|n| n.to == to).map(|n| n.text.clone()).collect::<Vec<_>>();
        assert_eq!(text("m3"), ["Oleks marked paid: Kai paid you €15.34"]);
        assert_eq!(text("m4"), ["Oleks marked paid: you paid Ben €15.34"]);
        let pay = |from: &str| st.payments.iter().find(|p| p.from == from).unwrap().id.clone();
        let (by_host, by_ana) = (pay("m4"), pay("m2"));
        assert_eq!(msg(act(&spec, &ps, &mut state, &guest("p5"), "undo_paid", json!({"payment_id": by_host}))), "Only Oleks (the host) can undo this.");
        assert_eq!(msg(act(&spec, &ps, &mut state, &guest("p5"), "undo_paid", json!({"payment_id": by_ana}))), "Only Ana (who marked it) or Oleks (the host) can undo this.");
        // A name that already joined says who to tell
        let ctx = KitCtx::new(&spec, &ps, at("2026-06-13T10:00:00Z"));
        let taken = Split.admit(&ctx, &state, "ana").map_err(|e| msg(Err(e)));
        assert_eq!(taken, Err("Ana has already joined, on another phone. If that was you, open your page with your PIN. If it wasn't, tell Oleks.".to_string()));
        // The card's count: four guests plus the host seat
        assert_eq!(Split.host_summary(&ctx, &state)["joined"], 5);
        assert_eq!(Split.host_summary(&KitCtx::new(&spec, &[], at("2026-06-12T09:00:00Z")), &Split.init(&spec))["joined"], 1, "the host seat alone");
        // Bad input words
        let body = json!({"what": " ", "amount": "1", "paid_by": "m3", "split": ["m3"]});
        assert_eq!(msg(act(&spec, &ps, &mut state, &ben, "add_cost", body)), "Say what it was, like Dinner or Taxi.");
        let body = json!({"what": "Taxi", "amount": "1.234,50", "paid_by": "m3", "split": ["m3"]});
        assert_eq!(msg(act(&spec, &ps, &mut state, &ben, "add_cost", body)), "Type the amount like 12.50 or 12,50: one decimal mark, two digits after it at most.");
        let body = json!({"what": "Taxi", "amount": "1", "paid_by": "m3", "split": []});
        assert_eq!(msg(act(&spec, &ps, &mut state, &ben, "add_cost", body)), "Tick at least one person to split it with.");
        // A stale line says why it moved
        let r = act(&spec, &ps, &mut state, &ben, "mark_paid", json!({"from": "m4", "to": "m3", "cents": 1}));
        assert_eq!(msg(r), "The list just changed: someone changed a cost or marked a payment. Here it is again.");
    }

    #[test]
    fn with_no_host_seat_the_host_is_the_host() {
        let mut sp = spec();
        sp.as_object_mut().unwrap().remove("host_name");
        let mut state = Split.init(&sp);
        let ps = vec![player("p2", "Ana"), player("p3", "Ben")];
        for i in 0..ps.len() {
            let ctx = KitCtx::new(&sp, &ps[..i], at("2026-06-12T09:00:00Z"));
            assert_eq!(Split.admit(&ctx, &state, &ps[i].name.to_lowercase()), Ok(()));
            Split.on_join(&mut KitCtx::new(&sp, &ps[..=i], at("2026-06-12T09:00:00Z")), &mut state, &ps[i]);
        }
        let body = json!({"what": "Groceries", "amount": "20", "paid_by": "m2", "split": ["m2", "m3"]});
        act(&sp, &ps, &mut state, &Viewer::Host, "add_cost", body).unwrap();
        assert_eq!(msg(act(&sp, &ps, &mut state, &guest("p3"), "delete_cost", json!({"id": "c1"}))), "Only the host can change this cost.");
        let h = Split.host_summary(&KitCtx::new(&sp, &ps, at("2026-06-13T10:00:00Z")), &state);
        assert_eq!((h["joined"].as_u64(), h["last"]["by"].as_str()), (Some(2), Some("the host")));
    }

    #[test]
    fn people_are_added_and_removed_only_while_in_no_cost() {
        let (spec, mut state, ps) = joined();
        let ana = guest("p2");
        assert_eq!(code(act(&spec, &ps, &mut state, &ana, "add_person", json!({"name": "Mia"}))), (403, "not_host"));
        assert_eq!(act(&spec, &ps, &mut state, &Viewer::Host, "add_person", json!({"name": "Mia"})), Ok(()));
        assert_eq!(code(act(&spec, &ps, &mut state, &Viewer::Host, "add_person", json!({"name": "mia"}))), (409, "name_taken"));
        assert_eq!(code(act(&spec, &ps, &mut state, &Viewer::Host, "add_person", json!({"name": ""}))), (400, "name_empty"));
        let s = load(&state);
        assert_eq!((s.members[5].id.as_str(), s.members[5].added.as_str()), ("m6", "host"));
        // Mia is in a cost: she can't go
        act(&spec, &ps, &mut state, &ana, "add_cost", json!({"what": "Taxi", "amount": "20", "paid_by": "m2", "split": ["m2", "m6"]})).unwrap();
        match act(&spec, &ps, &mut state, &Viewer::Host, "remove_person", json!({"id": "m6"})) {
            Err(KitError::Coded { status: 409, code: "has_costs", message, .. }) => {
                assert_eq!(message, "Mia is in 1 cost, so removing Mia would change everyone's share. Take Mia out of those costs first (you can edit any cost); then Mia can go.")
            }
            other => panic!("{other:?}"),
        }
        // A joined member goes through the core's Remove, which asks may_remove first
        let ctx = KitCtx::new(&spec, &ps, at("2026-06-13T10:00:00Z"));
        assert_eq!(code(Split.may_remove(&ctx, &state, "p2")), (409, "has_costs"));
        assert_eq!(Split.may_remove(&ctx, &state, "p5"), Ok(()));
        assert_eq!(code(act(&spec, &ps, &mut state, &Viewer::Host, "remove_person", json!({"id": "m5"}))), (409, "joined"));
        assert_eq!(code(act(&spec, &ps, &mut state, &Viewer::Host, "remove_person", json!({"id": "m1"}))), (409, "host_seat"));
        Split.on_remove(&mut KitCtx::new(&spec, &ps[..3], at("2026-06-13T10:00:00Z")), &mut state, "p5");
        assert!(load(&state).member("m5").is_none());
        act(&spec, &ps, &mut state, &Viewer::Host, "edit_cost", json!({"id": "c1", "rev": 1, "split": ["m2"]})).unwrap();
        assert_eq!(act(&spec, &ps, &mut state, &Viewer::Host, "remove_person", json!({"id": "m6"})), Ok(()));
        assert_eq!(code(act(&spec, &ps, &mut state, &Viewer::Host, "remove_person", json!({"id": "m6"}))), (404, "gone"));
        // At most 30
        let mut s = load(&state);
        while s.members.len() < MAX_PEOPLE {
            let id = s.next('m');
            s.members.push(Member { id: id.clone(), name: format!("N{id}"), player_id: None, added: "host".into() });
        }
        store(&mut state, &s);
        assert_eq!(code(act(&spec, &ps, &mut state, &Viewer::Host, "add_person", json!({"name": "Late"}))), (409, "full"));
    }

    #[test]
    fn a_stranger_or_the_screen_can_do_nothing() {
        let (spec, mut state, ps) = joined();
        let body = json!({"what": "x", "amount": "1", "paid_by": "m2", "split": ["m2"]});
        assert_eq!(code(act(&spec, &ps, &mut state, &guest("nobody"), "add_cost", body.clone())), (403, "not_member"));
        assert_eq!(code(act(&spec, &ps, &mut state, &Viewer::BigScreen, "add_cost", body)), (403, "not_member"));
    }

    #[test]
    fn a_host_without_a_seat_adds_as_host() {
        let mut sp = spec();
        sp.as_object_mut().unwrap().remove("host_name");
        let mut state = Split.init(&sp);
        let body = json!({"what": "Fuel", "amount": "60", "paid_by": "m2", "split": ["m1", "m2"]});
        assert_eq!(Split.act(&mut KitCtx::new(&sp, &[], at("2026-06-13T10:00:00Z")), &mut state, &Viewer::Host, "add_cost", &body), Ok(()));
        assert_eq!(load(&state).costs[0].added_by, "host");
        let h = Split.view(&KitCtx::new(&sp, &[], at("2026-06-13T10:00:00Z")), &state, &Viewer::Host);
        assert_eq!((h["me"].clone(), h["is_host"].as_bool(), h["costs"][0]["mine"].as_bool()), (Value::Null, Some(true), Some(true)));
        let ctx = KitCtx::new(&sp, &[], at("2026-06-13T10:00:00Z"));
        match Split.admit(&ctx, &state, "mia") {
            Err(KitError::Coded { message, .. }) => assert_eq!(message, "That name isn't on the trip. Ask the host to add you."),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_idle_trip_ends_after_60_days_and_the_end_is_noted() {
        let (spec, mut state, ps) = joined();
        let tick = |state: &mut Value, now: &str| Split.tick(&mut KitCtx::new(&spec, &ps, at(now)), state);
        // The last join was 2026-06-12 09:00
        assert!(!tick(&mut state, "2026-08-11T08:59:00Z"));
        assert!(!Split.finished(&state));
        assert!(tick(&mut state, "2026-08-11T09:00:00Z"));
        assert!(Split.finished(&state));
        assert!(!tick(&mut state, "2026-08-11T09:01:00Z"), "set once");
        assert!(Split.ticks_unwatched());
        // A state that never had a change gets its clock started by the first tick
        let mut fresh = Split.init(&spec);
        assert!(tick(&mut fresh, "2026-06-01T00:00:00Z"));
        assert!(!Split.finished(&fresh));
        // on_end marks the view ended, once; nothing can be marked or edited after
        assert!(Split.on_end(&KitCtx::new(&spec, &ps, at("2026-08-11T09:02:00Z")), &mut state));
        assert!(!Split.on_end(&KitCtx::new(&spec, &ps, at("2026-08-11T09:03:00Z")), &mut state));
        let v = view(&spec, &ps, &state, &Viewer::Host);
        assert_eq!(v["ended"], true);
        assert_eq!(v["can"], json!({"add": false, "lock": false, "edit_any": false}));
    }

    #[test]
    fn rules_and_registration() {
        let r = Split.rules(&spec());
        assert_eq!(r.retention, Retention::AfterEnd { days: 30 });
        assert!(r.needs_pin);
        assert_eq!(r.max_players, 30);
        assert!(Split.stable_address_only());
        assert_eq!(Split.taking_part(), ("person", "people"));
        assert!(super::super::kits::kit(ID).is_some());
        assert!(super::super::kits::kit_ids().contains(&ID));
        // Every host action a guest may send is also the host's
        assert!(GUEST_ACTIONS.iter().all(|a| HOST_ACTIONS.contains(a)));
    }

    #[test]
    fn a_broken_state_never_panics() {
        let spec = spec();
        for st in [Value::Null, json!({}), json!({"members": [{"id": "m1"}], "costs": [{"id": "c1", "paid_by": "m9", "split": ["m7"], "cents": 5}]})] {
            let ctx = KitCtx::new(&spec, &[], at("2026-06-13T10:00:00Z"));
            let _ = Split.view(&ctx, &st, &Viewer::Host);
            let _ = Split.host_summary(&ctx, &st);
            let _ = Split.end_summary(&st);
            let _ = Split.finished(&st);
        }
    }
}
