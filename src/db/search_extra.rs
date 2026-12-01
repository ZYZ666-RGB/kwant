//! search-notes-and-files (server half): what app search finds besides chat lines. Notes are the
//! Memory notes of every bot in a space (one FTS query over `kwant_memories_fts`); files are chat
//! attachments of the space matched by name. Read-only: no table of its own, no migration.

use super::continuity::fts_query;
use super::spaces::SpaceId;
use super::{Database, DbError};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{FromRow, QueryBuilder, Sqlite};

/// Most notes or files one search answers with.
pub const MAX_EXTRA_LIMIT: i64 = 20;
/// Most attachment rows of a space read for one name search when a query word isn't plain ASCII
/// (SQLite's `LIKE` folds ASCII case only, so those words are matched here, after the read).
const MAX_NAME_SCAN: i64 = 5000;

/// One Memory note that matched, with the bot it belongs to.
#[derive(Debug, Clone, Serialize, FromRow, PartialEq)]
pub struct NoteHit {
    pub id: String,
    pub kwant_id: String,
    pub kwant_name: String,
    pub text: String,
    /// The matching words wrapped in `<mark>`, as message search's snippet.
    pub snippet: String,
    pub pinned: bool,
    pub updated_at: DateTime<Utc>,
}

/// One chat attachment whose name matched, with the chat it is in.
#[derive(Debug, Clone, Serialize, FromRow, PartialEq)]
pub struct NamedAttachment {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub size: i64,
    /// The bot whose chat holds it: the direct chat's bot, else the thread's bot; null in a
    /// channel (as message search's `kwant_id`, so the app opens the same chat).
    pub kwant_id: Option<String>,
    pub channel_id: Option<String>,
    pub thread_id: Option<String>,
    pub message_id: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// Which chats' files a caller may find. The person sees every chat of the space; a bot's turn
/// token only the chats `search_history` lets it read, plus files it shared itself.
#[derive(Debug, Clone, Default)]
pub enum FileScope {
    #[default]
    Person,
    Bot {
        kwant_id: String,
        /// Channels it leads or is a member of, and #general (`continuity::visible_channels`).
        channels: Vec<String>,
    },
}

/// The words of `q` a name must contain, lowercased: the same split as message search
/// ([`fts_query`]: letters, digits and `_`), at most 16. Empty when `q` has no words.
pub fn name_words(q: &str) -> Vec<String> {
    q.split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|t| !t.is_empty())
        .take(16)
        .map(str::to_lowercase)
        .collect()
}

/// Whether `name` contains every one of `words` (already lowercased), ignoring case.
pub fn name_matches(name: &str, words: &[String]) -> bool {
    let name = name.to_lowercase();
    !words.is_empty() && words.iter().all(|w| name.contains(w.as_str()))
}

/// A word for `LIKE '%…%' ESCAPE '\'`: its own `%`, `_` and `\` are literal.
fn like_pattern(word: &str) -> String {
    let mut out = String::from("%");
    for c in word.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

/// Lowercased, with runs of whitespace as one space: two notes that read the same.
fn same_text_key(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

impl Database {
    /// Notes of the space's bots matching every word of `q` (as prefixes), best match first, newer
    /// first among equals; only `only_kwant`'s when set. A note whose text another, better-ranked
    /// match already has (the same note given to several bots) is listed once. Empty for a query
    /// with no words.
    pub async fn search_space_notes(
        &self,
        space: &SpaceId,
        q: &str,
        only_kwant: Option<&str>,
        limit: i64,
    ) -> Result<Vec<NoteHit>, DbError> {
        let Some(query) = fts_query(q) else {
            return Ok(Vec::new());
        };
        let limit = limit.clamp(1, MAX_EXTRA_LIMIT);
        let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new(
            "SELECT m.id, m.kwant_id, k.name AS kwant_name, m.text, \
             snippet(kwant_memories_fts, 0, '<mark>', '</mark>', '…', 16) AS snippet, \
             (m.pinned_by IS NOT NULL) AS pinned, m.updated_at \
             FROM kwant_memories_fts f JOIN kwant_memories m ON m.rowid = f.rowid \
             JOIN kwants k ON k.id = m.kwant_id \
             WHERE kwant_memories_fts MATCH ",
        );
        qb.push_bind(query);
        qb.push(" AND k.space_id = ").push_bind(space.as_str().to_string());
        if let Some(kwant) = only_kwant {
            qb.push(" AND m.kwant_id = ").push_bind(kwant.to_string());
        }
        // Room for the copies folded away below
        qb.push(" ORDER BY bm25(kwant_memories_fts), m.updated_at DESC, m.rowid DESC LIMIT ");
        qb.push_bind(limit * 4);
        let rows = qb.build_query_as::<NoteHit>().fetch_all(&self.pool).await?;
        let mut seen = std::collections::HashSet::new();
        Ok(rows
            .into_iter()
            .filter(|n| seen.insert(same_text_key(&n.text)))
            .take(limit as usize)
            .collect())
    }

    /// Attachments in the space's chats (channels, direct chats, threads) whose name contains every
    /// one of `words` (lowercased, see [`name_words`]), newest first, at most `limit`; only the
    /// chats `scope` may see. Files not yet sent with a message (no chat) are never listed.
    pub async fn space_attachments_named(
        &self,
        space: &SpaceId,
        words: &[String],
        scope: &FileScope,
        limit: i64,
    ) -> Result<Vec<NamedAttachment>, DbError> {
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let limit = limit.clamp(1, MAX_EXTRA_LIMIT);
        let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new(
            "SELECT a.id, a.name, a.mime, a.size, COALESCE(a.direct_kwant_id, tk.id) AS kwant_id, \
             a.channel_id, a.thread_id, a.message_id, a.created_at \
             FROM attachments a \
             LEFT JOIN channels c ON c.id = a.channel_id \
             LEFT JOIN kwants dk ON dk.id = a.direct_kwant_id \
             LEFT JOIN threads t ON t.id = a.thread_id \
             LEFT JOIN kwants tk ON tk.id = t.kwant_id \
             WHERE a.message_id IS NOT NULL AND COALESCE(c.space_id, dk.space_id, tk.space_id) = ",
        );
        qb.push_bind(space.as_str().to_string());
        // ASCII words narrow the read here; every word is checked again below, case folded fully
        let all_ascii = words.iter().all(|w| w.is_ascii());
        for w in words.iter().filter(|w| w.is_ascii()) {
            qb.push(" AND a.name LIKE ").push_bind(like_pattern(w)).push(" ESCAPE '\\'");
        }
        if let FileScope::Bot { kwant_id, channels } = scope {
            qb.push(" AND ((a.thread_id IS NULL AND a.channel_id IN (");
            if channels.is_empty() {
                qb.push("NULL");
            } else {
                let mut list = qb.separated(", ");
                for id in channels {
                    list.push_bind(id.clone());
                }
            }
            qb.push(")) OR (a.thread_id IS NULL AND a.channel_id IS NULL AND a.direct_kwant_id = ")
                .push_bind(kwant_id.clone());
            qb.push(") OR (a.thread_id IS NOT NULL AND t.kwant_id = ").push_bind(kwant_id.clone());
            qb.push(") OR (a.source = 'agent' AND a.kwant_id = ").push_bind(kwant_id.clone());
            qb.push("))");
        }
        qb.push(" ORDER BY a.created_at DESC, a.rowid DESC LIMIT ");
        qb.push_bind(if all_ascii { limit } else { MAX_NAME_SCAN });
        let rows = qb.build_query_as::<NamedAttachment>().fetch_all(&self.pool).await?;
        Ok(rows.into_iter().filter(|a| name_matches(&a.name, words)).take(limit as usize).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_words_split_like_message_search_and_fold_case() {
        assert_eq!(name_words("Price list"), vec!["price", "list"]);
        assert_eq!(name_words("  price-list.PDF "), vec!["price", "list", "pdf"]);
        assert_eq!(name_words("price_list"), vec!["price_list"]);
        assert!(name_words(" -- ").is_empty());
        assert_eq!(name_words(&"a ".repeat(40)).len(), 16);
    }

    #[test]
    fn a_name_needs_every_word_in_any_case() {
        let w = name_words("price list");
        assert!(name_matches("price-list.pdf", &w));
        assert!(name_matches("PRICE_LIST_2026.csv", &w));
        assert!(!name_matches("price.pdf", &w));
        assert!(name_matches("Ölpreise.txt", &name_words("ÖL")));
        assert!(!name_matches("anything", &[]));
    }

    #[test]
    fn like_patterns_keep_wildcards_literal() {
        assert_eq!(like_pattern("100%"), "%100\\%%");
        assert_eq!(like_pattern("a_b"), "%a\\_b%");
        assert_eq!(like_pattern("x\\y"), "%x\\\\y%");
    }

    #[test]
    fn the_same_note_twice_has_one_key() {
        assert_eq!(same_text_key("Flour  supplier is\nMill & Co"), same_text_key("flour supplier is mill & co"));
        assert_ne!(same_text_key("a b"), same_text_key("ab"));
    }
}
