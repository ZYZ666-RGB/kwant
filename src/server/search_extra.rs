//! search-notes-and-files (server half): `GET /api/search/extra`, what app search finds besides
//! chat lines (`/api/search`, unchanged): Memory notes of the space's bots, and files by name,
//! from the space's documents and from attachments in its chats.

use super::AppState;
use crate::db::continuity::fts_query;
use crate::db::search_extra::{name_matches, name_words, FileScope, NamedAttachment, NoteHit, MAX_EXTRA_LIMIT};
use crate::db::spaces::SpaceId;
use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// What a search answers with when `limit` isn't given.
pub const DEFAULT_EXTRA_LIMIT: i64 = 5;

#[derive(Deserialize)]
pub struct ExtraQuery {
    pub q: Option<String>,
    pub channel_id: Option<String>,
    pub kwant_id: Option<String>,
    pub limit: Option<i64>,
}

/// One file that matched: a space document (`kind: "doc"`) or a chat attachment
/// (`kind: "attachment"`, with the chat it is in).
#[derive(Debug, Serialize, PartialEq)]
pub struct FileHit {
    pub kind: &'static str,
    /// The attachment's id; absent for a document (its name is its key).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    pub size: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    /// What opens it: a document's `kwant-doc://<space>/<file>` address (what the Space docs
    /// viewer and cited quotes open), an attachment's `/api/attachments/:id/content`.
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kwant_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    /// RFC 3339: an attachment's upload time, a document's last change (null when unknown).
    pub created_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ExtraResults {
    pub notes: Vec<NoteHit>,
    pub files: Vec<FileHit>,
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

fn internal() -> Response {
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

fn doc_mime(name: &str) -> Option<&'static str> {
    match name.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "pdf" => Some("application/pdf"),
        "md" | "markdown" => Some("text/markdown"),
        "txt" => Some("text/plain"),
        _ => None,
    }
}

fn attachment_hit(a: NamedAttachment) -> FileHit {
    FileHit {
        kind: "attachment",
        url: format!("/api/attachments/{}/content", a.id),
        id: Some(a.id),
        name: a.name,
        size: a.size,
        mime: Some(a.mime),
        kwant_id: a.kwant_id,
        channel_id: a.channel_id,
        thread_id: a.thread_id,
        message_id: a.message_id,
        created_at: Some(a.created_at.to_rfc3339()),
    }
}

/// Documents and attachments together, newest first, unknown dates last; equal dates keep the
/// order they came in (documents by name, attachments newest row first).
fn newest_first(files: &mut [FileHit]) {
    let when = |f: &FileHit| f.created_at.as_deref().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
    files.sort_by_key(|f| std::cmp::Reverse(when(f)));
}

/// `GET /api/search/extra?q=&space=&channel_id=&kwant_id=&limit=`: Memory notes and files that
/// match `q`, in the channel's or kwant's space, else the `?space=` one (Default when there is
/// none), as `/api/search` picks it; `channel_id` and `kwant_id` pick the space only, they don't
/// narrow the results. 400 "q needs at least one word" for a query with no words, as
/// `/api/search`.
///
/// `{notes: [{id, kwant_id, kwant_name, text, snippet, pinned, updated_at}],
///   files: [{kind: "doc"|"attachment", id?, name, size, mime?, url, kwant_id?, channel_id?,
///            thread_id?, message_id?, created_at}]}`
///
/// - notes: every bot's notes in the space matching every word as a prefix (the Memory search
///   rule), best match first; the same text in several bots' notes is listed once. `snippet`
///   marks the words with `<mark>`, like `/api/search`.
/// - files: space documents and chat attachments whose name contains every word (case
///   ignored; names only, never the content), newest first. Attachments come only from the
///   space's chats; a bot's turn token finds only the chats it may search (its channels,
///   #general, its own direct chat and threads) and files it shared, and only its own notes.
/// - Each list has at most `limit` items (default 5, at most 20).
///
/// Never the docs folder's path on this machine: a document is named by its `kwant-doc://`
/// address only.
pub async fn search_extra(
    State(state): State<AppState>,
    super::spaces::Scope(scope): super::spaces::Scope,
    headers: HeaderMap,
    Query(q): Query<ExtraQuery>,
) -> Response {
    let text = q.q.unwrap_or_default();
    if fts_query(&text).is_none() {
        return error(StatusCode::BAD_REQUEST, "q needs at least one word");
    }
    let space = match (q.channel_id.as_deref().filter(|s| !s.is_empty()), q.kwant_id.as_deref().filter(|s| !s.is_empty())) {
        (Some(c), _) => state.db.space_of_channel(c).await,
        (None, Some(k)) => state.db.space_of_kwant(k).await,
        (None, None) => Ok(None),
    };
    let space = match space {
        Ok(s) => s.unwrap_or(scope),
        Err(_) => return internal(),
    };
    let limit = q.limit.unwrap_or(DEFAULT_EXTRA_LIMIT).clamp(1, MAX_EXTRA_LIMIT);

    let file_scope = match super::mcp_suggest::calling_bot(&state, &headers).await {
        None => FileScope::Person,
        Some((kwant_id, _)) => {
            // A bot of another space finds nothing here
            if state.db.space_of_kwant(&kwant_id).await.ok().flatten().as_ref() != Some(&space) {
                return Json(ExtraResults { notes: Vec::new(), files: Vec::new() }).into_response();
            }
            let channels = state.db.list_channels(&space).await.unwrap_or_default();
            FileScope::Bot { channels: super::continuity::visible_channels(&channels, &kwant_id), kwant_id }
        }
    };
    let only_kwant = match &file_scope {
        FileScope::Bot { kwant_id, .. } => Some(kwant_id.as_str()),
        FileScope::Person => None,
    };

    let notes = match state.db.search_space_notes(&space, &text, only_kwant, limit).await {
        Ok(n) => n,
        Err(e) => {
            tracing::warn!(error = %e, "note search failed");
            return internal();
        }
    };
    let words = name_words(&text);
    let mut files = docs_named(&state, &space, &words).await;
    match state.db.space_attachments_named(&space, &words, &file_scope, limit).await {
        Ok(list) => files.extend(list.into_iter().map(attachment_hit)),
        Err(e) => {
            tracing::warn!(error = %e, "file search failed");
            return internal();
        }
    }
    newest_first(&mut files);
    files.truncate(limit as usize);
    Json(ExtraResults { notes, files }).into_response()
}

/// The space's documents whose name contains every word, as `FileHit`s. None when the docs folder
/// can't be read (kwant reads only a real folder, never a link), so the rest still answers.
async fn docs_named(state: &AppState, space: &SpaceId, words: &[String]) -> Vec<FileHit> {
    let dir = super::space_docs::docs_dir(&state.config.data_dir, space);
    let Ok((docs, _)) = super::space_docs::list_docs(&dir).await else {
        return Vec::new();
    };
    docs
        .into_iter()
        .filter(|d| name_matches(&d.name, words))
        .map(|d| FileHit {
            kind: "doc",
            id: None,
            url: super::space_docs::doc_url(space, &d.name, None),
            mime: doc_mime(&d.name).map(str::to_string),
            size: d.size as i64,
            created_at: d.modified,
            name: d.name,
            kwant_id: None,
            channel_id: None,
            thread_id: None,
            message_id: None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(name: &str, at: Option<&str>) -> FileHit {
        FileHit {
            kind: "doc",
            id: None,
            name: name.into(),
            size: 1,
            mime: None,
            url: String::new(),
            kwant_id: None,
            channel_id: None,
            thread_id: None,
            message_id: None,
            created_at: at.map(str::to_string),
        }
    }

    #[test]
    fn files_are_newest_first_with_unknown_dates_last_in_their_order() {
        let mut f = vec![
            hit("a", None),
            hit("old", Some("2026-01-01T00:00:00+00:00")),
            hit("new", Some("2026-11-29T10:00:00Z")),
            hit("b", None),
        ];
        newest_first(&mut f);
        let names: Vec<_> = f.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(names, ["new", "old", "a", "b"]);
    }

    #[test]
    fn document_kinds_have_a_mime() {
        assert_eq!(doc_mime("price-list.PDF"), Some("application/pdf"));
        assert_eq!(doc_mime("notes.markdown"), Some("text/markdown"));
        assert_eq!(doc_mime("a.txt"), Some("text/plain"));
        assert_eq!(doc_mime("noext"), None);
    }
}
