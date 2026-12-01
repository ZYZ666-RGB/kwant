//! Pocket apps (pa1): small live apps guests join from their phones with no account. All tables
//! are add-only and nothing here runs unless the `pocket_apps` setting is `on` (see
//! `crate::pocket`). There are no foreign keys (`foreign_keys` is on for one pooled connection
//! only), so deleting a pocket deletes its players, keys and events in one transaction.
//!
//! What is never stored: a PIN or a reset code (only an argon2 hash with a per-player salt), a
//! guest or host key (only its sha256), and any IP address (the limiter keeps those in memory).

use super::{Database, DbError};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::FromRow;

/// A pocket that guests can join and play.
pub const OPEN: &str = "open";
/// Ended by the host (or its closing time): read-only until its data expires.
pub const ENDED: &str = "ended";

/// Guest keys one player may hold at once (phones, a laptop); the oldest goes first.
pub const MAX_KEYS_PER_PLAYER: i64 = 5;
/// Host-link sessions (pa1b) one pocket keeps per role (`host`, `screen`); the oldest goes first.
pub const MAX_LINK_SESSIONS_PER_ROLE: i64 = 5;
/// Unspent host-link tokens one pocket keeps per role; the oldest goes first.
pub const MAX_LINK_TOKENS_PER_ROLE: i64 = 10;
/// pa12 L5: versions of a bot-made app one pocket keeps; the oldest that isn't live goes first.
pub const MAX_APP_VERSIONS: i64 = 10;

#[derive(Debug, Clone, FromRow, PartialEq)]
pub struct PocketRow {
    pub code: String,
    pub kit: String,
    pub title: String,
    pub spec: String,
    pub kit_state: String,
    pub state: String,
    pub version: i64,
    pub owner_kwant_id: Option<String>,
    pub opens_at: Option<DateTime<Utc>>,
    pub closes_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
    pub host_key_hash: String,
    pub created_at: DateTime<Utc>,
}

/// One guest of a pocket. Never sent anywhere as is: the routes pick the public fields.
#[derive(Debug, Clone, FromRow, PartialEq)]
pub struct PlayerRow {
    pub pocket_code: String,
    pub id: String,
    pub name: String,
    pub name_key: String,
    pub avatar: String,
    pub team: Option<String>,
    pub pin_hash: Option<String>,
    pub pin_salt: Option<String>,
    /// Wrong tries since the last right one or the last 10-minute lock.
    pub wrong_tries: i64,
    /// Wrong tries in total; the 10-minute wait doesn't reset it, a host's reset code does.
    pub total_wrong: i64,
    pub locked_until: Option<DateTime<Utc>>,
    /// Locked until the host makes a reset code (10 wrong tries in total).
    pub pin_locked: bool,
    /// The last wrong try nobody has been told about yet.
    pub last_wrong_at: Option<DateTime<Utc>>,
    pub reset_code_hash: Option<String>,
    pub reset_expires_at: Option<DateTime<Utc>>,
    /// The host's last PIN reset nobody has been told about yet.
    pub pin_reset_at: Option<DateTime<Utc>>,
    pub joined_at: DateTime<Utc>,
    pub removed_at: Option<DateTime<Utc>>,
}

/// pa12 L5: one version of a bot-made app. `phone_doc` and `screen_doc` are whole documents,
/// byte for byte as served; `hashes` holds the CSP hashes taken over them when the version was made.
#[derive(Debug, Clone, FromRow, PartialEq)]
pub struct AppVersionRow {
    pub pocket_code: String,
    pub version: i64,
    pub spec: String,
    pub phone_doc: Option<String>,
    pub screen_doc: Option<String>,
    pub hashes: String,
    pub state: String,
    pub report: Option<String>,
    pub made_by: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// A version as the person's list shows it (no documents).
#[derive(Debug, Clone, FromRow, PartialEq, Serialize)]
pub struct AppVersionInfo {
    pub version: i64,
    pub state: String,
    pub report: Option<String>,
    pub made_by: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// pa12 P1s: the live version of a made pocket and the surfaces it has a document for.
#[derive(Debug, Clone, Copy, FromRow, PartialEq, Eq)]
pub struct LiveAppRow {
    pub version: i64,
    pub phone: bool,
    pub screen: bool,
}

const APP_VERSION_COLS: &str = "pocket_code, version, spec, phone_doc, screen_doc, hashes, state, report, made_by, created_at";

/// A new draft version as `crate::pocket::made::versions::draft` makes it.
pub struct NewAppVersion<'a> {
    pub code: &'a str,
    pub spec: &'a str,
    pub phone_doc: Option<&'a str>,
    pub screen_doc: Option<&'a str>,
    pub hashes: &'a str,
    pub made_by: Option<&'a str>,
    pub now: DateTime<Utc>,
}

/// The counts the main port's pocket list shows (no names, no guest text).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct PocketCounts {
    pub players: i64,
    pub removed: i64,
}

pub(crate) const POCKET_COLS: &str = "code, kit, title, spec, kit_state, state, version, owner_kwant_id, opens_at, closes_at, \
    ended_at, expires_at, host_key_hash, created_at";
const PLAYER_COLS: &str = "pocket_code, id, name, name_key, avatar, team, pin_hash, pin_salt, wrong_tries, \
    total_wrong, locked_until, pin_locked, last_wrong_at, reset_code_hash, reset_expires_at, pin_reset_at, \
    joined_at, removed_at";

/// A new pocket as `crate::pocket::create` makes it.
pub struct NewPocket<'a> {
    pub code: &'a str,
    pub kit: &'a str,
    pub title: &'a str,
    pub spec: &'a str,
    pub kit_state: &'a str,
    pub owner_kwant_id: Option<&'a str>,
    pub opens_at: Option<DateTime<Utc>>,
    pub closes_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
    pub host_key_hash: &'a str,
    pub now: DateTime<Utc>,
}

/// A new player as `crate::pocket::join` makes it.
pub struct NewPlayer<'a> {
    pub pocket_code: &'a str,
    pub id: &'a str,
    pub name: &'a str,
    pub name_key: &'a str,
    pub avatar: &'a str,
    pub team: Option<&'a str>,
    pub pin_hash: Option<&'a str>,
    pub pin_salt: Option<&'a str>,
    pub now: DateTime<Utc>,
}

/// How a PIN try changes a player's counters (`crate::pocket::pin` decides).
#[derive(Debug, Clone, PartialEq)]
pub struct PinCounters {
    pub wrong_tries: i64,
    pub total_wrong: i64,
    pub locked_until: Option<DateTime<Utc>>,
    pub pin_locked: bool,
    pub last_wrong_at: Option<DateTime<Utc>>,
}

impl Database {
    pub(super) async fn migrate_pocket(&self) -> Result<(), DbError> {
        for stmt in [
            "CREATE TABLE IF NOT EXISTS pocket_apps (
                code TEXT PRIMARY KEY,
                kit TEXT NOT NULL,
                title TEXT NOT NULL DEFAULT '',
                spec TEXT NOT NULL,
                kit_state TEXT NOT NULL DEFAULT '{}',
                state TEXT NOT NULL DEFAULT 'open' CHECK (state IN ('open', 'ended')),
                version INTEGER NOT NULL DEFAULT 0,
                owner_kwant_id TEXT,
                opens_at TEXT,
                closes_at TEXT,
                ended_at TEXT,
                expires_at TEXT,
                host_key_hash TEXT NOT NULL,
                created_at TEXT NOT NULL
            )",
            "CREATE INDEX IF NOT EXISTS pocket_apps_expires ON pocket_apps(expires_at)",
            "CREATE TABLE IF NOT EXISTS pocket_players (
                pocket_code TEXT NOT NULL,
                id TEXT NOT NULL,
                name TEXT NOT NULL,
                name_key TEXT NOT NULL,
                avatar TEXT NOT NULL DEFAULT '',
                team TEXT,
                pin_hash TEXT,
                pin_salt TEXT,
                wrong_tries INTEGER NOT NULL DEFAULT 0,
                total_wrong INTEGER NOT NULL DEFAULT 0,
                locked_until TEXT,
                pin_locked INTEGER NOT NULL DEFAULT 0,
                last_wrong_at TEXT,
                reset_code_hash TEXT,
                reset_expires_at TEXT,
                pin_reset_at TEXT,
                joined_at TEXT NOT NULL,
                removed_at TEXT,
                PRIMARY KEY (pocket_code, id)
            )",
            // Names are unique per pocket, trimmed and case-insensitive (removed players keep theirs)
            "CREATE UNIQUE INDEX IF NOT EXISTS pocket_players_name ON pocket_players(pocket_code, name_key)",
            // A guest key belongs to one player of one pocket; only its sha256 is kept
            "CREATE TABLE IF NOT EXISTS pocket_guest_keys (
                key_hash TEXT PRIMARY KEY,
                pocket_code TEXT NOT NULL,
                player_id TEXT NOT NULL,
                created_at TEXT NOT NULL
            )",
            "CREATE INDEX IF NOT EXISTS pocket_guest_keys_player ON pocket_guest_keys(pocket_code, player_id)",
            "CREATE TABLE IF NOT EXISTS pocket_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                pocket_code TEXT NOT NULL,
                player_id TEXT,
                kind TEXT NOT NULL,
                payload TEXT NOT NULL DEFAULT '{}',
                at TEXT NOT NULL
            )",
            "CREATE INDEX IF NOT EXISTS pocket_events_pocket ON pocket_events(pocket_code, id)",
            // pa1b host and screen links: a one-time `token` (10 minutes) becomes a `session`
            // with that role. Only the sha256 of either is kept
            "CREATE TABLE IF NOT EXISTS pocket_host_links (
                key_hash TEXT PRIMARY KEY,
                pocket_code TEXT NOT NULL,
                kind TEXT NOT NULL CHECK (kind IN ('token', 'session')),
                role TEXT NOT NULL CHECK (role IN ('host', 'screen')),
                created_at TEXT NOT NULL,
                expires_at TEXT
            )",
            "CREATE INDEX IF NOT EXISTS pocket_host_links_pocket ON pocket_host_links(pocket_code, kind, role)",
            // pa7 For Friday: a pocket's start time, the chat it came from, and the once-only
            // reminder and results post. One row per pocket, deleted with it.
            "CREATE TABLE IF NOT EXISTS pocket_schedule (
                pocket_code TEXT PRIMARY KEY,
                origin TEXT,
                starts_at TEXT,
                zone TEXT NOT NULL DEFAULT 'UTC',
                opens_from_when INTEGER NOT NULL DEFAULT 0,
                closes_from_when INTEGER NOT NULL DEFAULT 0,
                remind_at TEXT,
                reminded_at TEXT,
                results_posted_at TEXT
            )",
            // pa7: the chat messages that carry a pocket's results with guest names. Kept after
            // the pocket is deleted, so its expiry can blank those names in the chat too.
            "CREATE TABLE IF NOT EXISTS pocket_result_posts (
                message_id TEXT PRIMARY KEY,
                pocket_code TEXT NOT NULL
            )",
            // pa12 L5: the versions of a bot-made app (`made` kit): its spec and, per surface, the
            // whole document as served, with the CSP hashes taken over exactly those bytes. At most
            // one live per pocket; at most `MAX_APP_VERSIONS`; deleted with the pocket
            "CREATE TABLE IF NOT EXISTS pocket_app_versions (
                pocket_code TEXT NOT NULL,
                version INTEGER NOT NULL,
                spec TEXT NOT NULL,
                phone_doc TEXT,
                screen_doc TEXT,
                hashes TEXT NOT NULL DEFAULT '{}',
                state TEXT NOT NULL DEFAULT 'draft'
                    CHECK (state IN ('draft', 'checking', 'passed', 'failed', 'live', 'retired')),
                report TEXT,
                made_by TEXT,
                created_at TEXT NOT NULL,
                PRIMARY KEY (pocket_code, version)
            )",
            "CREATE UNIQUE INDEX IF NOT EXISTS pocket_app_versions_live ON pocket_app_versions(pocket_code) WHERE state = 'live'",
        ] {
            sqlx::query(stmt).execute(&self.pool).await?;
        }
        Ok(())
    }

    pub async fn pocket_insert(&self, p: NewPocket<'_>) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO pocket_apps (code, kit, title, spec, kit_state, state, version, owner_kwant_id, opens_at, \
             closes_at, expires_at, host_key_hash, created_at) VALUES (?, ?, ?, ?, ?, 'open', 1, ?, ?, ?, ?, ?, ?)",
        )
        .bind(p.code)
        .bind(p.kit)
        .bind(p.title)
        .bind(p.spec)
        .bind(p.kit_state)
        .bind(p.owner_kwant_id)
        .bind(p.opens_at)
        .bind(p.closes_at)
        .bind(p.expires_at)
        .bind(p.host_key_hash)
        .bind(p.now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// pocket-default-on: the kits that have a pocket stored now (open or ended, until the sweep
    /// or a delete removes it), for whether the guest port should listen.
    pub async fn pocket_kits_stored(&self) -> Result<Vec<String>, DbError> {
        let rows: Vec<(String,)> = sqlx::query_as("SELECT DISTINCT kit FROM pocket_apps").fetch_all(&self.pool).await?;
        Ok(rows.into_iter().map(|(k,)| k).collect())
    }

    pub async fn pocket_get(&self, code: &str) -> Result<Option<PocketRow>, DbError> {
        Ok(sqlx::query_as(&format!("SELECT {POCKET_COLS} FROM pocket_apps WHERE code = ?"))
            .bind(code)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Newest first.
    pub async fn pocket_list(&self) -> Result<Vec<PocketRow>, DbError> {
        Ok(sqlx::query_as(&format!("SELECT {POCKET_COLS} FROM pocket_apps ORDER BY created_at DESC, code")).fetch_all(&self.pool).await?)
    }

    pub async fn pocket_codes_open(&self) -> Result<Vec<String>, DbError> {
        let rows: Vec<(String,)> = sqlx::query_as("SELECT code FROM pocket_apps WHERE state = 'open'").fetch_all(&self.pool).await?;
        Ok(rows.into_iter().map(|r| r.0).collect())
    }

    /// pa13a: codes of open pockets of one kit (the front desk's Needs-you items and restarts).
    pub async fn pocket_codes_open_of_kit(&self, kit: &str) -> Result<Vec<String>, DbError> {
        let rows: Vec<(String,)> = sqlx::query_as("SELECT code FROM pocket_apps WHERE state = 'open' AND kit = ?").bind(kit).fetch_all(&self.pool).await?;
        Ok(rows.into_iter().map(|r| r.0).collect())
    }

    /// Codes of every pocket of one kit, open or ended, oldest first. pa13a: a front desk guest's
    /// data expires 7 days after their last message, also after the end. pa14b: walls whose
    /// best-30 pick may be due.
    pub async fn pocket_codes_of_kit(&self, kit: &str) -> Result<Vec<String>, DbError> {
        let rows: Vec<(String,)> = sqlx::query_as("SELECT code FROM pocket_apps WHERE kit = ? ORDER BY created_at").bind(kit).fetch_all(&self.pool).await?;
        Ok(rows.into_iter().map(|r| r.0).collect())
    }

    /// pa13a: forgets one player for good (their data expired): their row, keys and events.
    /// Unlike [`Self::pocket_player_remove`] nothing of them stays, not even the name.
    pub async fn pocket_player_forget(&self, code: &str, id: &str) -> Result<bool, DbError> {
        let mut tx = self.pool.begin().await?;
        for table in ["pocket_events", "pocket_guest_keys"] {
            sqlx::query(&format!("DELETE FROM {table} WHERE pocket_code = ? AND player_id = ?")).bind(code).bind(id).execute(&mut *tx).await?;
        }
        let done = sqlx::query("DELETE FROM pocket_players WHERE pocket_code = ? AND id = ?").bind(code).bind(id).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(done.rows_affected() > 0)
    }

    /// pa10c: forgets every player of a pocket for good (the host deleted the answers): rows
    /// (removed ones too), guest keys and every event about a player, in one transaction.
    /// Returns the ids that went; the pocket and its own events stay.
    pub async fn pocket_forget_all_players(&self, code: &str) -> Result<Vec<String>, DbError> {
        let mut tx = self.pool.begin().await?;
        let ids: Vec<(String,)> = sqlx::query_as("SELECT id FROM pocket_players WHERE pocket_code = ?").bind(code).fetch_all(&mut *tx).await?;
        sqlx::query("DELETE FROM pocket_events WHERE pocket_code = ? AND player_id IS NOT NULL").bind(code).execute(&mut *tx).await?;
        for table in ["pocket_guest_keys", "pocket_players"] {
            sqlx::query(&format!("DELETE FROM {table} WHERE pocket_code = ?")).bind(code).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(ids.into_iter().map(|r| r.0).collect())
    }

    pub async fn pocket_counts(&self, code: &str) -> Result<PocketCounts, DbError> {
        let (players, removed): (i64, i64) = sqlx::query_as(
            "SELECT COALESCE(SUM(removed_at IS NULL), 0), COALESCE(SUM(removed_at IS NOT NULL), 0) \
             FROM pocket_players WHERE pocket_code = ?",
        )
        .bind(code)
        .fetch_one(&self.pool)
        .await?;
        Ok(PocketCounts { players, removed })
    }

    /// Saves the kit's state and its events, and bumps the version, in one transaction.
    pub async fn pocket_save_state(&self, code: &str, kit_state: &str, events: &[(Option<String>, String, String)], now: DateTime<Utc>) -> Result<i64, DbError> {
        let mut tx = self.pool.begin().await?;
        let (version,): (i64,) = sqlx::query_as("UPDATE pocket_apps SET kit_state = ?, version = version + 1 WHERE code = ? RETURNING version")
            .bind(kit_state)
            .bind(code)
            .fetch_one(&mut *tx)
            .await?;
        for (player, kind, payload) in events {
            sqlx::query("INSERT INTO pocket_events (pocket_code, player_id, kind, payload, at) VALUES (?, ?, ?, ?, ?)")
                .bind(code)
                .bind(player)
                .bind(kind)
                .bind(payload)
                .bind(now)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(version)
    }

    pub async fn pocket_bump(&self, code: &str) -> Result<i64, DbError> {
        let (v,): (i64,) = sqlx::query_as("UPDATE pocket_apps SET version = version + 1 WHERE code = ? RETURNING version")
            .bind(code)
            .fetch_one(&self.pool)
            .await?;
        Ok(v)
    }

    /// Ends an open pocket; `false` when it was already ended (or is gone).
    pub async fn pocket_end(&self, code: &str, now: DateTime<Utc>, expires_at: Option<DateTime<Utc>>) -> Result<bool, DbError> {
        let done = sqlx::query(
            "UPDATE pocket_apps SET state = 'ended', ended_at = ?, expires_at = ?, version = version + 1 \
             WHERE code = ? AND state = 'open'",
        )
        .bind(now)
        .bind(expires_at)
        .bind(code)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn pocket_set_host_key(&self, code: &str, host_key_hash: &str) -> Result<bool, DbError> {
        let done = sqlx::query("UPDATE pocket_apps SET host_key_hash = ? WHERE code = ?").bind(host_key_hash).bind(code).execute(&self.pool).await?;
        Ok(done.rows_affected() > 0)
    }

    /// Deletes the pocket, its players, keys, events and app versions. Final: there is no undo.
    pub async fn pocket_delete(&self, code: &str) -> Result<bool, DbError> {
        let mut tx = self.pool.begin().await?;
        for table in ["pocket_events", "pocket_guest_keys", "pocket_host_links", "pocket_players", "pocket_schedule", "pocket_app_versions"] {
            sqlx::query(&format!("DELETE FROM {table} WHERE pocket_code = ?")).bind(code).execute(&mut *tx).await?;
        }
        let done = sqlx::query("DELETE FROM pocket_apps WHERE code = ?").bind(code).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(done.rows_affected() > 0)
    }

    /// Codes of pockets whose data has expired by `now`.
    pub async fn pocket_expired(&self, now: DateTime<Utc>) -> Result<Vec<String>, DbError> {
        let rows: Vec<(String,)> = sqlx::query_as("SELECT code FROM pocket_apps WHERE expires_at IS NOT NULL AND expires_at <= ?")
            .bind(now)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().map(|r| r.0).collect())
    }

    /// Open pockets whose closing time has passed by `now`.
    pub async fn pocket_past_closing(&self, now: DateTime<Utc>) -> Result<Vec<String>, DbError> {
        let rows: Vec<(String,)> = sqlx::query_as("SELECT code FROM pocket_apps WHERE state = 'open' AND closes_at IS NOT NULL AND closes_at <= ?")
            .bind(now)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().map(|r| r.0).collect())
    }

    // Players

    pub async fn pocket_player_insert(&self, p: NewPlayer<'_>) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO pocket_players (pocket_code, id, name, name_key, avatar, team, pin_hash, pin_salt, joined_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(p.pocket_code)
        .bind(p.id)
        .bind(p.name)
        .bind(p.name_key)
        .bind(p.avatar)
        .bind(p.team)
        .bind(p.pin_hash)
        .bind(p.pin_salt)
        .bind(p.now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn pocket_player(&self, code: &str, id: &str) -> Result<Option<PlayerRow>, DbError> {
        Ok(sqlx::query_as(&format!("SELECT {PLAYER_COLS} FROM pocket_players WHERE pocket_code = ? AND id = ?"))
            .bind(code)
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    pub async fn pocket_player_by_name(&self, code: &str, name_key: &str) -> Result<Option<PlayerRow>, DbError> {
        Ok(sqlx::query_as(&format!("SELECT {PLAYER_COLS} FROM pocket_players WHERE pocket_code = ? AND name_key = ?"))
            .bind(code)
            .bind(name_key)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Players still in the pocket, in join order.
    pub async fn pocket_players(&self, code: &str) -> Result<Vec<PlayerRow>, DbError> {
        Ok(sqlx::query_as(&format!(
            "SELECT {PLAYER_COLS} FROM pocket_players WHERE pocket_code = ? AND removed_at IS NULL ORDER BY joined_at, id"
        ))
        .bind(code)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn pocket_player_remove(&self, code: &str, id: &str, now: DateTime<Utc>) -> Result<bool, DbError> {
        let mut tx = self.pool.begin().await?;
        let done = sqlx::query("UPDATE pocket_players SET removed_at = ? WHERE pocket_code = ? AND id = ? AND removed_at IS NULL")
            .bind(now)
            .bind(code)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM pocket_guest_keys WHERE pocket_code = ? AND player_id = ?").bind(code).bind(id).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn pocket_set_pin_counters(&self, code: &str, id: &str, c: &PinCounters) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE pocket_players SET wrong_tries = ?, total_wrong = ?, locked_until = ?, pin_locked = ?, last_wrong_at = ? \
             WHERE pocket_code = ? AND id = ?",
        )
        .bind(c.wrong_tries)
        .bind(c.total_wrong)
        .bind(c.locked_until)
        .bind(c.pin_locked)
        .bind(c.last_wrong_at)
        .bind(code)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// A right PIN (or reset code + new PIN): the short counter clears, the notices were told.
    pub async fn pocket_pin_ok(&self, code: &str, id: &str, new_pin: Option<(&str, &str)>) -> Result<(), DbError> {
        match new_pin {
            Some((hash, salt)) => {
                sqlx::query(
                    "UPDATE pocket_players SET pin_hash = ?, pin_salt = ?, reset_code_hash = NULL, reset_expires_at = NULL, \
                     wrong_tries = 0, locked_until = NULL, last_wrong_at = NULL, pin_reset_at = NULL WHERE pocket_code = ? AND id = ?",
                )
                .bind(hash)
                .bind(salt)
                .bind(code)
                .bind(id)
                .execute(&self.pool)
                .await?;
            }
            None => {
                sqlx::query(
                    "UPDATE pocket_players SET wrong_tries = 0, locked_until = NULL, last_wrong_at = NULL, pin_reset_at = NULL \
                     WHERE pocket_code = ? AND id = ?",
                )
                .bind(code)
                .bind(id)
                .execute(&self.pool)
                .await?;
            }
        }
        Ok(())
    }

    /// The player has seen their notices (a wrong PIN try, the host's reset); the counters stay.
    pub async fn pocket_notices_seen(&self, code: &str, id: &str) -> Result<(), DbError> {
        sqlx::query("UPDATE pocket_players SET last_wrong_at = NULL, pin_reset_at = NULL WHERE pocket_code = ? AND id = ?")
            .bind(code)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// The host's reset: the old PIN and every guest key of the player stop working, the locks
    /// and counters clear, and a one-time code (its hash) waits until `expires_at`. The salt is
    /// kept: the code is hashed with it.
    pub async fn pocket_pin_reset(&self, code: &str, id: &str, code_hash: &str, expires_at: DateTime<Utc>, now: DateTime<Utc>) -> Result<bool, DbError> {
        let mut tx = self.pool.begin().await?;
        let done = sqlx::query(
            "UPDATE pocket_players SET pin_hash = NULL, reset_code_hash = ?, reset_expires_at = ?, pin_reset_at = ?, \
             wrong_tries = 0, total_wrong = 0, locked_until = NULL, pin_locked = 0 \
             WHERE pocket_code = ? AND id = ? AND removed_at IS NULL",
        )
        .bind(code_hash)
        .bind(expires_at)
        .bind(now)
        .bind(code)
        .bind(id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM pocket_guest_keys WHERE pocket_code = ? AND player_id = ?").bind(code).bind(id).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(done.rows_affected() > 0)
    }

    /// Sets the per-player salt when the player has none yet (players of kits without a PIN).
    pub async fn pocket_set_salt(&self, code: &str, id: &str, salt: &str) -> Result<(), DbError> {
        sqlx::query("UPDATE pocket_players SET pin_salt = ? WHERE pocket_code = ? AND id = ? AND pin_salt IS NULL")
            .bind(salt)
            .bind(code)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // Guest keys

    /// Saves a new key for the player and drops the oldest past [`MAX_KEYS_PER_PLAYER`].
    pub async fn pocket_key_insert(&self, code: &str, player_id: &str, key_hash: &str, now: DateTime<Utc>) -> Result<(), DbError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("INSERT INTO pocket_guest_keys (key_hash, pocket_code, player_id, created_at) VALUES (?, ?, ?, ?)")
            .bind(key_hash)
            .bind(code)
            .bind(player_id)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "DELETE FROM pocket_guest_keys WHERE pocket_code = ? AND player_id = ? AND key_hash NOT IN \
             (SELECT key_hash FROM pocket_guest_keys WHERE pocket_code = ? AND player_id = ? ORDER BY created_at DESC, rowid DESC LIMIT ?)",
        )
        .bind(code)
        .bind(player_id)
        .bind(code)
        .bind(player_id)
        .bind(MAX_KEYS_PER_PLAYER)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// The player a key belongs to, only within `code` (a key for another pocket is nobody here).
    pub async fn pocket_key_player(&self, code: &str, key_hash: &str) -> Result<Option<PlayerRow>, DbError> {
        Ok(sqlx::query_as(&format!(
            "SELECT {} FROM pocket_players p JOIN pocket_guest_keys k ON k.pocket_code = p.pocket_code AND k.player_id = p.id \
             WHERE k.key_hash = ? AND k.pocket_code = ? AND p.removed_at IS NULL",
            PLAYER_COLS.split(", ").map(|c| format!("p.{c}")).collect::<Vec<_>>().join(", ")
        ))
        .bind(key_hash)
        .bind(code)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// A pocket's event log, oldest first: `(player_id, kind, payload JSON)`. What an export of
    /// the pocket would read; the privacy tests read it too.
    pub async fn pocket_events(&self, code: &str) -> Result<Vec<(Option<String>, String, String)>, DbError> {
        Ok(sqlx::query_as("SELECT player_id, kind, payload FROM pocket_events WHERE pocket_code = ? ORDER BY id").bind(code).fetch_all(&self.pool).await?)
    }

    /// Rows a pocket still has: `[pocket, players, keys, events]`, where keys are guest keys
    /// plus host-link tokens and sessions. For tests and the sweeper's checks.
    pub async fn pocket_row_counts(&self, code: &str) -> Result<[i64; 4], DbError> {
        let mut out = [0i64; 4];
        for (i, (table, col)) in [
            ("pocket_apps", "code"),
            ("pocket_players", "pocket_code"),
            ("pocket_guest_keys", "pocket_code"),
            ("pocket_events", "pocket_code"),
            ("pocket_host_links", "pocket_code"),
        ]
        .iter()
        .enumerate()
        {
            let (n,): (i64,) = sqlx::query_as(&format!("SELECT COUNT(*) FROM {table} WHERE {col} = ?")).bind(code).fetch_one(&self.pool).await?;
            // Host links count with the keys
            out[if i == 4 { 2 } else { i }] += n;
        }
        Ok(out)
    }

    // Host and screen links (pa1b)

    /// Saves a one-time link token for `role`, drops this pocket's expired tokens, and keeps only
    /// the newest [`MAX_LINK_TOKENS_PER_ROLE`] unspent ones of that role.
    pub async fn pocket_link_token_insert(&self, code: &str, role: &str, token_hash: &str, now: DateTime<Utc>, expires_at: DateTime<Utc>) -> Result<(), DbError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM pocket_host_links WHERE pocket_code = ? AND kind = 'token' AND expires_at <= ?")
            .bind(code)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO pocket_host_links (key_hash, pocket_code, kind, role, created_at, expires_at) VALUES (?, ?, 'token', ?, ?, ?)")
            .bind(token_hash)
            .bind(code)
            .bind(role)
            .bind(now)
            .bind(expires_at)
            .execute(&mut *tx)
            .await?;
        Self::keep_newest_links(&mut tx, code, "token", role, MAX_LINK_TOKENS_PER_ROLE).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Spends a token of `code` that is still good at `now` and saves `session_hash` as a session
    /// with the token's role, keeping the newest [`MAX_LINK_SESSIONS_PER_ROLE`] of that role.
    /// `None` for a spent, expired, unknown or other pocket's token. The `bool` is true when an
    /// older session was dropped to make room.
    pub async fn pocket_link_spend(&self, code: &str, token_hash: &str, session_hash: &str, now: DateTime<Utc>) -> Result<Option<(String, bool)>, DbError> {
        let mut tx = self.pool.begin().await?;
        let spent: Option<(String,)> =
            sqlx::query_as("DELETE FROM pocket_host_links WHERE key_hash = ? AND pocket_code = ? AND kind = 'token' AND expires_at > ? RETURNING role")
                .bind(token_hash)
                .bind(code)
                .bind(now)
                .fetch_optional(&mut *tx)
                .await?;
        let Some((role,)) = spent else {
            tx.commit().await?;
            return Ok(None);
        };
        sqlx::query("INSERT INTO pocket_host_links (key_hash, pocket_code, kind, role, created_at, expires_at) VALUES (?, ?, 'session', ?, ?, NULL)")
            .bind(session_hash)
            .bind(code)
            .bind(&role)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        let dropped = Self::keep_newest_links(&mut tx, code, "session", &role, MAX_LINK_SESSIONS_PER_ROLE).await?;
        tx.commit().await?;
        Ok(Some((role, dropped > 0)))
    }

    async fn keep_newest_links(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, code: &str, kind: &str, role: &str, keep: i64) -> Result<u64, DbError> {
        let done = sqlx::query(
            "DELETE FROM pocket_host_links WHERE pocket_code = ? AND kind = ? AND role = ? AND key_hash NOT IN \
             (SELECT key_hash FROM pocket_host_links WHERE pocket_code = ? AND kind = ? AND role = ? ORDER BY created_at DESC, rowid DESC LIMIT ?)",
        )
        .bind(code)
        .bind(kind)
        .bind(role)
        .bind(code)
        .bind(kind)
        .bind(role)
        .bind(keep)
        .execute(&mut **tx)
        .await?;
        Ok(done.rows_affected())
    }

    /// The role of a link session of `code` (`host` or `screen`), if `session_hash` is one.
    pub async fn pocket_link_session_role(&self, code: &str, session_hash: &str) -> Result<Option<String>, DbError> {
        let row: Option<(String,)> = sqlx::query_as("SELECT role FROM pocket_host_links WHERE key_hash = ? AND pocket_code = ? AND kind = 'session'")
            .bind(session_hash)
            .bind(code)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|r| r.0))
    }

    /// Drops every host-role link of `code`, spent or not (a rotated host key). Screen links stay.
    pub async fn pocket_link_drop_host(&self, code: &str) -> Result<u64, DbError> {
        let done = sqlx::query("DELETE FROM pocket_host_links WHERE pocket_code = ? AND role = 'host'").bind(code).execute(&self.pool).await?;
        Ok(done.rows_affected())
    }
}

/// pa7: a pocket's schedule row (see `crate::pocket::schedule`).
#[derive(Debug, Clone, FromRow, PartialEq)]
pub struct ScheduleRow {
    pub pocket_code: String,
    /// The chat the pocket came from, as JSON (`crate::pocket::Origin`); `None`: notifications only.
    pub origin: Option<String>,
    /// The spec's `when` (the event's start), when it was in the future at planning.
    pub starts_at: Option<DateTime<Utc>>,
    /// The zone the 19:00 reminder and the times in its words use: an IANA name or `+HH:MM`.
    pub zone: String,
    /// `opens_at` / `closes_at` came from `when` (so a new `when` moves them); explicit ones stay.
    pub opens_from_when: bool,
    pub closes_from_when: bool,
    pub remind_at: Option<DateTime<Utc>>,
    pub reminded_at: Option<DateTime<Utc>>,
    pub results_posted_at: Option<DateTime<Utc>>,
}

const SCHEDULE_COLS: &str =
    "pocket_code, origin, starts_at, zone, opens_from_when, closes_from_when, remind_at, reminded_at, results_posted_at";

impl Database {
    pub async fn pocket_schedule_insert(&self, r: &ScheduleRow) -> Result<(), DbError> {
        sqlx::query(&format!("INSERT OR REPLACE INTO pocket_schedule ({SCHEDULE_COLS}) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)"))
            .bind(&r.pocket_code)
            .bind(&r.origin)
            .bind(r.starts_at)
            .bind(&r.zone)
            .bind(r.opens_from_when)
            .bind(r.closes_from_when)
            .bind(r.remind_at)
            .bind(r.reminded_at)
            .bind(r.results_posted_at)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn pocket_schedule(&self, code: &str) -> Result<Option<ScheduleRow>, DbError> {
        Ok(sqlx::query_as(&format!("SELECT {SCHEDULE_COLS} FROM pocket_schedule WHERE pocket_code = ?"))
            .bind(code)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// A new `when`: the pocket's spec and times, and its schedule row (including which times
    /// come from `when`), in one transaction. A reminder whose time moved fires again at the new
    /// time; one already claimed at the same time stays claimed. `false`: the pocket isn't open.
    #[allow(clippy::too_many_arguments)]
    pub async fn pocket_reschedule(
        &self,
        code: &str,
        spec: &str,
        opens_at: Option<DateTime<Utc>>,
        closes_at: Option<DateTime<Utc>>,
        starts_at: Option<DateTime<Utc>>,
        zone: &str,
        remind_at: Option<DateTime<Utc>>,
        from_when: (bool, bool),
    ) -> Result<bool, DbError> {
        let mut tx = self.pool.begin().await?;
        let done = sqlx::query(
            "UPDATE pocket_apps SET spec = ?, opens_at = ?, closes_at = ?, version = version + 1 WHERE code = ? AND state = 'open'",
        )
        .bind(spec)
        .bind(opens_at)
        .bind(closes_at)
        .bind(code)
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() == 0 {
            return Ok(false);
        }
        sqlx::query(
            "UPDATE pocket_schedule SET starts_at = ?, zone = ?, opens_from_when = ?, closes_from_when = ?, \
             reminded_at = CASE WHEN remind_at IS ? THEN reminded_at ELSE NULL END, remind_at = ? WHERE pocket_code = ?",
        )
        .bind(starts_at)
        .bind(zone)
        .bind(from_when.0)
        .bind(from_when.1)
        .bind(remind_at)
        .bind(remind_at)
        .bind(code)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Open pockets whose reminder is due by `now` and hasn't fired: `(code, remind_at)`.
    pub async fn pocket_due_reminders(&self, now: DateTime<Utc>) -> Result<Vec<(String, DateTime<Utc>)>, DbError> {
        Ok(sqlx::query_as(
            "SELECT s.pocket_code, s.remind_at FROM pocket_schedule s JOIN pocket_apps p ON p.code = s.pocket_code \
             WHERE p.state = 'open' AND s.remind_at IS NOT NULL AND s.remind_at <= ? AND s.reminded_at IS NULL ORDER BY s.remind_at",
        )
        .bind(now)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Marks the reminder fired; `true` only for the one caller that did it (it is then sent once).
    pub async fn pocket_claim_reminder(&self, code: &str, remind_at: DateTime<Utc>, now: DateTime<Utc>) -> Result<bool, DbError> {
        let done = sqlx::query("UPDATE pocket_schedule SET reminded_at = ? WHERE pocket_code = ? AND remind_at = ? AND reminded_at IS NULL")
            .bind(now)
            .bind(code)
            .bind(remind_at)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Ended pockets whose results haven't been posted.
    pub async fn pocket_results_due(&self) -> Result<Vec<String>, DbError> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT s.pocket_code FROM pocket_schedule s JOIN pocket_apps p ON p.code = s.pocket_code \
             WHERE p.state = 'ended' AND s.results_posted_at IS NULL ORDER BY p.ended_at",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| r.0).collect())
    }

    /// pa4c: ended pockets whose results were posted, with when (Inbox › Done). Their window and
    /// expiry are read by the caller; this lists every one still kept.
    pub async fn pocket_results_posted(&self) -> Result<Vec<(String, DateTime<Utc>)>, DbError> {
        Ok(sqlx::query_as(
            "SELECT s.pocket_code, s.results_posted_at FROM pocket_schedule s JOIN pocket_apps p ON p.code = s.pocket_code \
             WHERE p.state = 'ended' AND s.results_posted_at IS NOT NULL ORDER BY s.results_posted_at DESC",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// pa4c: the results post a pocket left in its chat, while it is kept. The table also notes
    /// the bot's replies that carry the pocket's card (their names expire with it), so only the
    /// message pa7 posted as the results (`meta.kind` "pocket", `meta.reason` "results") counts,
    /// never a reply card that happens to sort first (party-card-and-results, Rigel's QA F5).
    pub async fn pocket_result_post_of(&self, code: &str) -> Result<Option<String>, DbError> {
        let row: Option<(String,)> = sqlx::query_as(
            "SELECT r.message_id FROM pocket_result_posts r JOIN messages m ON m.id = r.message_id \
             WHERE r.pocket_code = ? AND json_valid(m.meta) AND json_extract(m.meta, '$.kind') = 'pocket' \
             AND json_extract(m.meta, '$.reason') = 'results' ORDER BY m.created_at DESC, r.message_id LIMIT 1",
        )
        .bind(code)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| r.0))
    }

    /// Remembers a results message that still names guests.
    pub async fn pocket_result_post_insert(&self, message_id: &str, code: &str) -> Result<(), DbError> {
        sqlx::query("INSERT OR IGNORE INTO pocket_result_posts (message_id, pocket_code) VALUES (?, ?)")
            .bind(message_id)
            .bind(code)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Results messages whose pocket's data is gone or expires by `now`: their names go.
    pub async fn pocket_result_posts_expired(&self, now: DateTime<Utc>) -> Result<Vec<String>, DbError> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT r.message_id FROM pocket_result_posts r LEFT JOIN pocket_apps p ON p.code = r.pocket_code \
             WHERE p.code IS NULL OR (p.expires_at IS NOT NULL AND p.expires_at <= ?)",
        )
        .bind(now)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| r.0).collect())
    }

    pub async fn pocket_result_post_delete(&self, message_id: &str) -> Result<(), DbError> {
        sqlx::query("DELETE FROM pocket_result_posts WHERE message_id = ?").bind(message_id).execute(&self.pool).await?;
        Ok(())
    }

    /// Marks the results posted; `true` only for the one caller that did it.
    pub async fn pocket_claim_results(&self, code: &str, now: DateTime<Utc>) -> Result<bool, DbError> {
        let done = sqlx::query("UPDATE pocket_schedule SET results_posted_at = ? WHERE pocket_code = ? AND results_posted_at IS NULL")
            .bind(now)
            .bind(code)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    // pa12 L5: app versions (callers hold the pocket's lock)

    /// Adds a draft as the next version number and drops versions beyond [`MAX_APP_VERSIONS`]
    /// (failed and draft ones first, oldest first; never the live one, the new one or the newest
    /// rollback target), in one transaction. Returns the new version number.
    pub async fn pocket_app_version_insert(&self, v: NewAppVersion<'_>) -> Result<i64, DbError> {
        let mut tx = self.pool.begin().await?;
        let (version,): (i64,) = sqlx::query_as("SELECT COALESCE(MAX(version), 0) + 1 FROM pocket_app_versions WHERE pocket_code = ?")
            .bind(v.code)
            .fetch_one(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO pocket_app_versions (pocket_code, version, spec, phone_doc, screen_doc, hashes, state, made_by, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, 'draft', ?, ?)",
        )
        .bind(v.code)
        .bind(version)
        .bind(v.spec)
        .bind(v.phone_doc)
        .bind(v.screen_doc)
        .bind(v.hashes)
        .bind(v.made_by)
        .bind(v.now)
        .execute(&mut *tx)
        .await?;
        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM pocket_app_versions WHERE pocket_code = ?").bind(v.code).fetch_one(&mut *tx).await?;
        if count > MAX_APP_VERSIONS {
            // Never the live one, the one just made, or the newest passed/retired one below the
            // live one (what a rollback would pick; with nothing live, what go-live would): a bot
            // spamming drafts can't evict it (QA F4). Failed and draft ones go first, oldest first.
            sqlx::query(
                "DELETE FROM pocket_app_versions WHERE pocket_code = ?1 AND version IN \
                 (SELECT version FROM pocket_app_versions WHERE pocket_code = ?1 AND state != 'live' AND version != ?2 \
                    AND version IS NOT (SELECT MAX(version) FROM pocket_app_versions WHERE pocket_code = ?1 \
                      AND state IN ('passed', 'retired') AND version < COALESCE((SELECT version FROM pocket_app_versions \
                        WHERE pocket_code = ?1 AND state = 'live'), 9223372036854775807)) \
                  ORDER BY CASE WHEN state IN ('failed', 'draft') THEN 0 ELSE 1 END, version LIMIT ?3)",
            )
            .bind(v.code)
            .bind(version)
            .bind(count - MAX_APP_VERSIONS)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(version)
    }

    pub async fn pocket_app_version(&self, code: &str, version: i64) -> Result<Option<AppVersionRow>, DbError> {
        Ok(sqlx::query_as(&format!("SELECT {APP_VERSION_COLS} FROM pocket_app_versions WHERE pocket_code = ? AND version = ?"))
            .bind(code)
            .bind(version)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Newest first, without the documents.
    pub async fn pocket_app_versions(&self, code: &str) -> Result<Vec<AppVersionInfo>, DbError> {
        Ok(sqlx::query_as("SELECT version, state, report, made_by, created_at FROM pocket_app_versions WHERE pocket_code = ? ORDER BY version DESC")
            .bind(code)
            .fetch_all(&self.pool)
            .await?)
    }

    pub async fn pocket_app_live_version(&self, code: &str) -> Result<Option<i64>, DbError> {
        let row: Option<(i64,)> = sqlx::query_as("SELECT version FROM pocket_app_versions WHERE pocket_code = ? AND state = 'live'")
            .bind(code)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|r| r.0))
    }

    /// pa12 P1s: the live version and whether it has a phone and a screen document, without
    /// reading the documents. `None` when no version is live.
    pub async fn pocket_app_live_surfaces(&self, code: &str) -> Result<Option<LiveAppRow>, DbError> {
        Ok(sqlx::query_as(
            "SELECT version, phone_doc IS NOT NULL AS phone, screen_doc IS NOT NULL AS screen FROM pocket_app_versions WHERE pocket_code = ? AND state = 'live'",
        )
        .bind(code)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Moves a version that is still `draft` or `checking` to `to` (`checking`, `passed` or
    /// `failed`), with the check's report. `false` when it isn't there or has moved on.
    pub async fn pocket_app_version_set_state(&self, code: &str, version: i64, to: &str, report: Option<&str>) -> Result<bool, DbError> {
        let done = sqlx::query(
            "UPDATE pocket_app_versions SET state = ?, report = COALESCE(?, report) \
             WHERE pocket_code = ? AND version = ? AND state IN ('draft', 'checking')",
        )
        .bind(to)
        .bind(report)
        .bind(code)
        .bind(version)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Makes `version` the live one, if its state is one of `from`: the live one before it
    /// becomes `old_to` (with `old_report`, if given), and the pocket takes the version's spec and
    /// title and bumps its own version, in one transaction. `false` (nothing changed) when the
    /// version isn't in `from`.
    pub async fn pocket_app_make_live(
        &self,
        code: &str,
        version: i64,
        from: &[&str],
        (old_to, old_report): (&str, Option<&str>),
        spec: &str,
        title: &str,
    ) -> Result<bool, DbError> {
        let mut tx = self.pool.begin().await?;
        let (state,): (Option<String>,) = sqlx::query_as("SELECT (SELECT state FROM pocket_app_versions WHERE pocket_code = ? AND version = ?)")
            .bind(code)
            .bind(version)
            .fetch_one(&mut *tx)
            .await?;
        if !state.is_some_and(|s| from.contains(&s.as_str())) {
            return Ok(false);
        }
        sqlx::query("UPDATE pocket_app_versions SET state = ?, report = COALESCE(?, report) WHERE pocket_code = ? AND state = 'live'")
            .bind(old_to)
            .bind(old_report)
            .bind(code)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE pocket_app_versions SET state = 'live' WHERE pocket_code = ? AND version = ?").bind(code).bind(version).execute(&mut *tx).await?;
        let done = sqlx::query("UPDATE pocket_apps SET spec = ?, title = ?, version = version + 1 WHERE code = ?")
            .bind(spec)
            .bind(title)
            .bind(code)
            .execute(&mut *tx)
            .await?;
        if done.rows_affected() == 0 {
            return Ok(false);
        }
        tx.commit().await?;
        Ok(true)
    }
}
