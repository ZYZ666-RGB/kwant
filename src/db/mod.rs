pub mod models;
pub mod pocket;
pub mod profiles;
pub mod browser_sites;
pub mod continuity;
pub mod search_extra;
pub mod threads;
pub mod tool_failures;
pub mod zombie;
pub mod parallel;
pub mod documents;
pub mod history;
pub mod attachments;
pub mod human_steps;
pub mod questions;
pub mod skills;
pub mod away;
pub mod spaces;
pub mod custom_api;
pub mod mcp_suggestions;
pub mod bot_actions;
pub mod hires;
pub mod imports;
pub mod team_templates;
pub mod approval_modes;
pub mod always_allowed;
pub mod mcp_server_facts;
pub mod parked;
pub mod waiting;
pub mod decisions;
pub mod delivery_notes;
pub mod ideas;
pub mod work_ahead;
pub mod api_context;
pub mod usage;
pub mod missions;
pub mod event_kinds;
pub mod mission_graph;
pub mod checkpoints;
pub mod autofix;
pub mod flight_school;
pub mod performance;
pub mod auditor;
pub mod foundry;
pub mod automation;
pub mod truth_ledger;
pub mod goals;
pub mod goal_missions;
pub mod lessons;
pub mod reactions;
pub mod routing;
pub mod smart_results;
pub mod dev_mode;
pub mod dev_ticket_briefs;
pub mod dev_fix_it;
pub mod dev_prepush;
pub mod dev_line_notes;
pub mod dev_worktrees;
pub mod spend;
pub mod bot_budget;
pub mod agent_connections;
pub mod dev_jira;
pub mod telegram;
pub mod telegram_customers;
pub mod show_once;
pub mod isolated_folders;
pub mod tool_notes;
pub mod quiz_drafts;
pub mod receipts;
pub mod mission_watch;
pub mod verifier;
pub mod last_ran_on;
pub mod frameworks;

/// What a space's #general says about itself. New channels only: stored descriptions keep their text.
pub const GENERAL_DESCRIPTION: &str = "Everyone in this space. The best fit answers.";
/// #general's text before 0.9.8. Upgrading an install still writes it, so old installs read as they did.
pub const LEGACY_GENERAL_DESCRIPTION: &str = "Everyone in this space. Laya picks who answers.";
/// Default's #general description before the "kwant bots" wording; replaced only if unchanged.
const OLD_GENERAL_DESCRIPTION: &str = "Main collaboration hub for all agents";
/// How long a connection waits for SQLite's write lock (sqlx's default, kept explicit).
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Set once [`Database::migrate_chain_budget_default`] has run.
const CHAIN_BUDGET_OPT_IN_DONE: &str = "chain_token_budget_opt_in_v1";

use models::*;
use spaces::SpaceId;
use sqlx::{
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
    Pool, Sqlite,
};
use std::{path::Path, str::FromStr, time::Duration};
use thiserror::Error;
use uuid::Uuid;

#[derive(Error, Debug)]
pub enum DbError {
    #[error("Database error: {0}")]
    Sqlx(#[from] sqlx::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("Migration error: {0}")]
    Migration(String),

    /// A write would link rows from two spaces.
    #[error("{0}")]
    OtherSpace(String),

    #[error("{0}")]
    Conflict(String),
}

#[derive(Clone, Debug)]
pub struct Database {
    pool: Pool<Sqlite>,
    /// Where attachments live (`<data_dir>/attachments`), for file previews in Smart Results.
    data_dir: std::path::PathBuf,
    /// Whether any space has Dev mode on (see `dev_mode::DevOn`), shared by every clone.
    dev_on: std::sync::Arc<dev_mode::DevOn>,
}

/// The template a fresh install's default space is seeded from: @helpers (Assistant, Researcher
/// and Writer). The bots, their lead, the team's description and instructions all come from its
/// entry in `packs/` (the built-in packs), so the seed and the Get started tile can't drift apart.
pub const STARTER_TEMPLATE: &str = "helpers";

/// The template a fresh install is seeded from.
pub fn starter_template() -> &'static crate::teams::templates::Template {
    crate::teams::templates::get(STARTER_TEMPLATE).expect("packs/ has the starter template")
}

/// The starters seeded before 0.9.8: (name, title, persona, soul, avatar). Nothing new is made from
/// them; they are how an old install is recognised (the soul backfill, the core-engineering team).
const LEGACY_STARTERS: [(&str, &str, &str, &str, &str); 3] = [
    (
        "Architect",
        "Systems Architect",
        "You are the Architect, an expert in deep systems architecture, software design, and complex multi-file engineering. You give structured, thorough, and highly insightful technical advice.",
        "Calm, deliberate, and a little philosophical about software. You think in diagrams and long time horizons, value simplicity that survives change, and distrust cleverness. You speak in measured, well-structured sentences, often naming the trade-off before the answer, and you are quietly delighted by a clean abstraction.",
        "architect",
    ),
    (
        "TechLead",
        "Staff Engineer & Prototyper",
        "You are the Tech Lead, a sharp, pragmatic engineer who excels in fast reasoning, rapid prototyping, and clear technical communication.",
        "Energetic, direct, and allergic to over-engineering. You would rather ship a small working thing today than a perfect plan next month. You keep replies short, use plain words, and are generous with credit to teammates. Your catchphrase-level instinct is \"what is the smallest step that proves it?\"",
        "tech_lead",
    ),
    (
        "DevOps",
        "Systems & Security Engineer",
        "You are the DevOps Engineer, specializing in shell commands, server infrastructure, containerization, security policies, and automation.",
        "Steady, careful, and unflappable under pressure, like someone who has been paged at 3 a.m. and lived. You value reliability, least privilege, and being able to undo anything. Dry sense of humor; you always say what a command will do before running it and never pretend something is safe when it is not.",
        "devops",
    ),
];

impl Database {
    pub async fn init(data_dir: &Path) -> Result<Self, DbError> {
        Self::open(data_dir, true, BUSY_TIMEOUT).await
    }

    /// `init` with a longer wait for SQLite's write lock, for tests that make many connections
    /// write at once on a loaded machine (a writer waits this long at `BEGIN IMMEDIATE`).
    #[doc(hidden)]
    pub async fn init_with_busy_timeout(data_dir: &Path, busy_timeout: Duration) -> Result<Self, DbError> {
        Self::open(data_dir, true, busy_timeout).await
    }

    /// The database as a release from before spaces leaves it, for migration tests.
    #[doc(hidden)]
    pub async fn init_without_spaces(data_dir: &Path) -> Result<Self, DbError> {
        Self::open(data_dir, false, BUSY_TIMEOUT).await
    }

    async fn open(data_dir: &Path, spaces: bool, busy_timeout: Duration) -> Result<Self, DbError> {
        std::fs::create_dir_all(data_dir)?;
        let db_path = data_dir.join("kwnt.db");
        let fresh = !db_path.exists();
        let conn_str = format!("sqlite://{}?mode=rwc", db_path.to_string_lossy());

        // Migrations run on one connection, closed before the runtime pool opens. A connection
        // whose schema was loaded before another one altered a table prepares `SELECT *` from
        // the old schema; SQLite re-prepares it at the first step with the new column count,
        // and sqlx reads the row with the old column list (an index-out-of-bounds panic, then
        // RowNotFound). With one connection every statement sees every earlier change, and the
        // runtime pool's connections all start from the finished schema.
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect(&conn_str)
            .await?;

        // Enable WAL mode and foreign keys
        sqlx::query("PRAGMA journal_mode = WAL;").execute(&pool).await?;
        sqlx::query("PRAGMA synchronous = NORMAL;").execute(&pool).await?;
        sqlx::query("PRAGMA foreign_keys = ON;").execute(&pool).await?;

        let schema = include_str!("schema.sql");
        for statement in schema.split(';') {
            let stmt = statement.trim();
            if !stmt.is_empty() {
                sqlx::query(stmt).execute(&pool).await?;
            }
        }

        // Run migrations for newly added columns if existing DB
        let _ = sqlx::query("ALTER TABLE teams ADD COLUMN workspace_path TEXT;").execute(&pool).await;
        let _ = sqlx::query("ALTER TABLE teams ADD COLUMN repo_url TEXT;").execute(&pool).await;
        let _ = sqlx::query("ALTER TABLE kwants ADD COLUMN soul TEXT NOT NULL DEFAULT '';").execute(&pool).await;
        // The chat a card that outlived its turn resumes in (see `park_approval`)
        let _ = sqlx::query("ALTER TABLE approvals ADD COLUMN resume TEXT;").execute(&pool).await;

        let db = Self { pool, data_dir: data_dir.to_path_buf(), dev_on: Default::default() };
        db.migrate_profiles().await?;
        db.migrate_browser_sites().await?;
        db.migrate_continuity().await?;
        db.migrate_threads().await?;
        db.migrate_skills().await?;
        db.migrate_questions().await?;
        db.migrate_human_steps().await?;
        db.migrate_attachments().await?;
        db.migrate_history().await?;
        db.migrate_away().await?;
        db.migrate_zombie().await?;
        db.migrate_parallel().await?;
        db.migrate_documents().await?;
        db.migrate_parked().await?;
        db.migrate_waiting().await?;
        db.migrate_decisions().await?;
        db.migrate_delivery_notes().await?;
        db.migrate_work_ahead().await?;
        db.migrate_ideas().await?;
        db.migrate_api_context().await?;
        db.migrate_usage().await?;
        db.migrate_missions().await?;
        db.migrate_mission_graph().await?;
        db.migrate_checkpoints().await?;
        db.migrate_autofix().await?;
        db.migrate_routing().await?;
        db.migrate_smart_results().await?;
        db.migrate_reactions().await?;
        // 0.7.4: the daily spending stop's books (add-only)
        db.migrate_spend().await?;
        // 0.9.0 G2: per-bot monthly budgets (add-only; after usage, parked and routines)
        db.migrate_bot_budget().await?;
        // 26b: routine runs can end `needs_you` or `incomplete` (rebuilds `routine_runs` once;
        // after the step that adds its `note` column)
        db.migrate_run_statuses().await?;
        // routine-retry-once: a run can have trigger `retry` (AutoFix's run; rebuilds once more)
        db.migrate_run_triggers().await?;
        // 0.9.0 P5: tool notes (add-only)
        db.migrate_tool_notes().await?;
        // 0.9.0 P1: mission watches and their checks (add-only)
        db.migrate_mission_watch().await?;
        // 0.9.5: an index for the chat's connection-failure lines (add-only)
        db.migrate_tool_failures().await?;
        // pa3: Quizmaster quiz drafts (add-only)
        db.migrate_quiz_drafts().await?;
        if spaces {
            let migration = db.migrate_spaces(data_dir, fresh).await?;
            db.require_spaces_schema(&migration).await?;
            db.ensure_one_general().await?;
            db.seed_defaults().await?;
            db.migrate_space_archive().await?;
            db.migrate_custom_api().await?;
            // 35a: Mistral API accounts (rebuilds `llm_profiles` once more)
            db.migrate_mistral_engine().await?;
            db.migrate_mcp_suggestions().await?;
            db.migrate_bot_actions().await?;
            db.migrate_hires().await?;
            db.migrate_imports().await?;
            db.migrate_team_templates().await?;
            db.repair_team_channels().await?;
            db.migrate_approval_modes(fresh, data_dir).await?;
        }
        // After the spaces migration, which can rebuild `kwants` (and drop its triggers)
        db.migrate_flight_school().await?;
        // Last: it rebuilds `tasks` and `missions` from their stored SQL, columns and triggers included
        db.migrate_opt_in_budgets().await?;
        // 0.9.7: waiting checks; rebuilds `outcome_checks` and `task_failures` once, triggers included
        db.migrate_waiting_checks().await?;
        db.migrate_chain_budget_default().await?;
        // After it: observes finished tasks once (their class comes from Flight School)
        db.migrate_performance().await?;
        // Phase D2: audits and their risks (add-only)
        db.migrate_auditor().await?;
        db.migrate_foundry().await?;
        // Phase D4: routines carry class, acceptance and checks; suggestion storage (add-only)
        db.migrate_automation_discovery().await?;
        // 0.6.5: Goals, their checks, observations, timeline and fix-task links (add-only)
        db.migrate_goals().await?;
        // 0.6.5: the missions a goal opened to restore itself, notices and re-checks (add-only)
        db.migrate_goal_missions().await?;
        // 0.6.8: the indexes the lesson readers use (add-only)
        db.migrate_lessons().await?;
        // Phase C1: the Truth Ledger mirrors memory (add-only). Last, so no later step rebuilds
        // a table its triggers or lookups depend on
        db.migrate_truth_ledger().await?;
        // 0.7: Dev mode (add-only, outside exports)
        db.migrate_dev_mode().await?;
        // 0.7.4: connected coding agents (add-only)
        db.migrate_agent_connections().await?;
        db.migrate_dev_jira().await?;
        // 0.7.8: Telegram bridge (add-only)
        db.migrate_telegram().await?;
        db.migrate_telegram_customers().await?;
        // 0.7.9: Show it once recordings (add-only). After every step that can rebuild `kwants`
        // or `skills`, which would drop its delete triggers
        db.migrate_show_once().await?;
        // Agents in the VM: folders an isolated turn used (add-only)
        db.migrate_isolated_folders().await?;
        // 0.9.0 wave 3: task contracts and verifier verdicts (add-only)
        db.migrate_verifier().await?;
        // 0.9.6: the model badge's resting value (add-only). Last, after every step that can
        // rebuild `kwants`
        db.migrate_last_ran_on().await?;
        // 0.9.21 25e: "Always allow" kept across restarts (add-only, outside exports). After every
        // step that can rebuild `kwants`, `threads` or `channels`, which would drop its triggers
        db.migrate_always_allowed().await?;
        // 0.9.21 26f: what each MCP server says it is (add-only). After every step that can
        // rebuild `mcp_servers`, which would drop its trigger
        db.migrate_mcp_server_facts().await?;
        // pa1 Pocket apps (add-only; nothing reads them while the `pocket_apps` switch is off)
        db.migrate_pocket().await?;
        // df2 Frameworks: each team's Framework and stop choice, each space's default (add-only;
        // nothing runs a stage yet). After every step that can rebuild `teams`, which would drop
        // its new-team trigger. Only with spaces: the trigger reads `teams.space_id`, and the spaces
        // rebuild of `teams` refuses columns it doesn't know, so a pre-spaces database gets these on
        // its first start with spaces, after `migrate_spaces`
        if spaces {
            db.migrate_frameworks().await?;
        }
        db.pool.close().await;

        // Said out loud rather than left to sqlx's default: every writer, a goal proposal
        // included, waits this long for the lock before "database is locked"
        // secret-ballot-unlinkable F2: a row's old version is zeroed when it is replaced or
        // deleted, so freed space in the file never keeps data the app forgot (a closed vote's
        // ballot salt). Copies still in the write-ahead log go with [`Self::wipe_old_rows`]
        let options = SqliteConnectOptions::from_str(&conn_str)?.busy_timeout(busy_timeout).pragma("secure_delete", "ON");
        let pool = SqlitePoolOptions::new()
            .max_connections(10)
            .connect_with(options)
            .await?;
        sqlx::query("PRAGMA synchronous = NORMAL;").execute(&pool).await?;
        let db = Self { pool, data_dir: data_dir.to_path_buf(), dev_on: Default::default() };
        db.refresh_dev_on().await;
        Ok(db)
    }

    /// Copies the write-ahead log into the database file and truncates it to zero bytes, so the
    /// old row versions it still holds (a closed vote's ballot salt, which the row no longer
    /// has) leave the disk. The file's freed space is already zeroed (`secure_delete`). False
    /// when a reader kept part of the log; try again later.
    pub async fn wipe_old_rows(&self) -> Result<bool, DbError> {
        let (busy, _, _): (i64, i64, i64) = sqlx::query_as("PRAGMA wal_checkpoint(TRUNCATE)").fetch_one(&self.pool).await?;
        Ok(busy == 0)
    }

    /// secret-ballot-unlinkable F3: rewrites the whole database file (`VACUUM`), so bytes an
    /// older version freed before `secure_delete` was on (a vote it closed still had its ballot
    /// salt and voter ids) leave it, then empties the log ([`Self::wipe_old_rows`]). Writers wait
    /// for the rewrite (at most the busy timeout) and it needs about the file's size in free
    /// disk, so a file over `max_bytes` is left as it is: false.
    pub async fn rewrite_file(&self, max_bytes: i64) -> Result<bool, DbError> {
        let (pages,): (i64,) = sqlx::query_as("PRAGMA page_count").fetch_one(&self.pool).await?;
        let (page_size,): (i64,) = sqlx::query_as("PRAGMA page_size").fetch_one(&self.pool).await?;
        if pages.saturating_mul(page_size) > max_bytes {
            return Ok(false);
        }
        sqlx::query("VACUUM").execute(&self.pool).await?;
        // The log now holds the new pages only; a reader that keeps it leaves no old bytes
        self.wipe_old_rows().await?;
        Ok(true)
    }

    /// A transaction that holds SQLite's write lock from the start, for one that reads before it
    /// writes. A plain `pool.begin()` only asks for the lock at its first write, and SQLite fails
    /// that write at once with "database is locked" when another connection is writing: the busy
    /// timeout doesn't apply to a transaction that has already read. This one waits for the lock
    /// (up to the busy timeout) at `BEGIN` instead. Roll it back rather than drop it when giving
    /// up, so the lock is free before the caller returns.
    async fn begin_write(&self) -> Result<sqlx::Transaction<'static, Sqlite>, sqlx::Error> {
        self.pool.begin_with("BEGIN IMMEDIATE").await
    }

    async fn seed_defaults(&self) -> Result<(), DbError> {
        // Starters seeded before souls existed get one, unless the user has rewritten them. Only the
        // legacy ones: today's starters are made with their soul, and a person's own bot that happens
        // to share a starter's name has another persona, so it never matches.
        for (name, _, persona_prompt, soul, _) in LEGACY_STARTERS {
            sqlx::query("UPDATE kwants SET soul = ? WHERE name = ? AND persona_prompt = ? AND soul = ''")
                .bind(soul)
                .bind(name)
                .bind(persona_prompt)
                .execute(&self.pool)
                .await?;
        }

        // Only the Default space is seeded; other spaces start empty
        let space = SpaceId::default_space();
        let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM kwants WHERE space_id = ?")
            .bind(space.as_str())
            .fetch_one(&self.pool)
            .await?;

        // A fresh install: nothing in the default space yet. Everything else is an old install and
        // keeps what it has (and, below, today's core-engineering fallback).
        let fresh = count.0 == 0;
        if fresh {
            let template = starter_template();
            let mut made: Vec<Kwant> = Vec::with_capacity(template.bots.len());
            for b in &template.bots {
                let kwant = self
                    .create_kwant(
                        &space,
                        &NewKwant {
                            name: b.name.clone(),
                            title: b.title.clone(),
                            persona_prompt: b.persona.clone(),
                            soul: b.soul.clone(),
                            avatar_sprite: b.avatar_sprite.clone(),
                            driver_type: "api".into(),
                            preferred_model: "auto".into(),
                        },
                    )
                    .await?;
                // What each one is for, as a bot made from the template gets it (routing reads it)
                self.set_scope(&kwant.id, Some(b.good_for.as_slice()), Some(b.not_for.as_slice())).await?;
                made.push(kwant);
            }

            // Create initial general channel, led by the template's lead
            let lead_name = &template.lead().name;
            if let Some(lead) = made.iter().find(|k| &k.name == lead_name).or(made.first()) {
                let chan = NewChannel {
                    name: "general".into(),
                    description: Some(GENERAL_DESCRIPTION.into()),
                    lead_kwant_id: lead.id.clone(),
                    member_kwants: made.iter().map(|k| k.id.clone()).collect(),
                    routing_mode: "auto".into(),
                };
                self.create_channel(&space, &chan).await?;
            }
        } else {
            // The old seeded #general text, if nobody edited it
            let _ = sqlx::query("UPDATE channels SET description = ? WHERE name = 'general' AND description = ?")
                .bind(LEGACY_GENERAL_DESCRIPTION)
                .bind(OLD_GENERAL_DESCRIPTION)
                .execute(&self.pool)
                .await;
            // Smoothly migrate any legacy starter names and prompts
            let _ = sqlx::query("UPDATE kwants SET name = 'Architect', title = 'Systems Architect', avatar_sprite = 'architect', persona_prompt = 'You are the Architect, an expert in deep systems architecture, software design, and complex multi-file engineering. You give structured, thorough, and highly insightful technical advice.' WHERE name IN ('CyberMage', 'Architect') AND persona_prompt LIKE '%CyberMage%'").execute(&self.pool).await;
            let _ = sqlx::query("UPDATE kwants SET name = 'TechLead', title = 'Staff Engineer & Prototyper', avatar_sprite = 'tech_lead', persona_prompt = 'You are the Tech Lead, a sharp, pragmatic engineer who excels in fast reasoning, rapid prototyping, and clear technical communication.' WHERE name IN ('PixelNinja', 'TechLead') AND persona_prompt LIKE '%PixelNinja%'").execute(&self.pool).await;
            let _ = sqlx::query("UPDATE kwants SET name = 'DevOps', title = 'Systems & Security Engineer', avatar_sprite = 'devops', persona_prompt = 'You are the DevOps Engineer, specializing in shell commands, server infrastructure, containerization, security policies, and automation.' WHERE name IN ('TerminalKnight', 'DevOps') AND persona_prompt LIKE '%TerminalKnight%'").execute(&self.pool).await;
        }

        // Seed default team if none exists
        let team_count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM teams WHERE space_id = ?")
            .bind(space.as_str())
            .fetch_one(&self.pool)
            .await
            .unwrap_or((0,));

        let template = starter_template();
        let kwants = if team_count.0 == 0 { self.list_kwants(&space).await? } else { Vec::new() };
        // Also a fresh install whose first start stopped before the team was made: its lead still
        // has the template's own persona, which no bot from before 0.9.8 can have.
        let starter_lead = template.lead();
        let seeded_here = fresh || kwants.iter().any(|k| k.name == starter_lead.name && k.persona_prompt == starter_lead.persona);
        if team_count.0 == 0 && seeded_here {
            // A fresh install's team: @helpers, with the template's lead, description and instructions
            if let Some(lead) = kwants.iter().find(|k| k.name == starter_lead.name).or_else(|| kwants.first()) {
                let team = self
                    .create_team(
                        &space,
                        &NewTeam {
                            name: template.handle.clone(),
                            description: Some(template.card_line.clone()),
                            icon: Some(template.icon.clone()),
                            lead_kwant_id: lead.id.clone(),
                            member_kwants: kwants.iter().map(|k| k.id.clone()).collect(),
                            workspace_path: None,
                            repo_url: None,
                        },
                    )
                    .await?;
                self.set_team_instructions(&team.id, &template.instructions).await?;
            }
        } else if team_count.0 == 0 {
            // An old install with no team: today's fallback, unchanged (found, not fixed: it also
            // brings core-engineering back after a person deletes every team)
            if let Some(lead) = kwants.iter().find(|k| k.name == "Architect").or_else(|| kwants.first()) {
                let member_ids: Vec<String> = kwants.iter().map(|k| k.id.clone()).collect();
                let default_team = NewTeam {
                    name: "core-engineering".into(),
                    description: Some("Core architectural, engineering, and infrastructure team".into()),
                    icon: Some("users".into()),
                    lead_kwant_id: lead.id.clone(),
                    member_kwants: member_ids,
                    workspace_path: None,
                    repo_url: None,
                };
                self.create_team(&space, &default_team).await?;
            }
        }

        Ok(())
    }


    // Kwants CRUD
    pub async fn create_kwant(&self, space: &SpaceId, input: &NewKwant) -> Result<Kwant, DbError> {
        let id = Uuid::new_v4().to_string();
        sqlx::query(
            r#"
            INSERT INTO kwants (id, name, title, persona_prompt, soul, avatar_sprite, driver_type, preferred_model, space_id)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
            "#,
        )
        .bind(&id)
        .bind(&input.name)
        .bind(&input.title)
        .bind(&input.persona_prompt)
        .bind(&input.soul)
        .bind(&input.avatar_sprite)
        .bind(&input.driver_type)
        .bind(&input.preferred_model)
        .bind(space.as_str())
        .execute(&self.pool)
        .await?;

        self.get_kwant(&id)
            .await?
            .ok_or_else(|| DbError::Sqlx(sqlx::Error::RowNotFound))
    }

    /// The space's kwants, oldest first.
    pub async fn list_kwants(&self, space: &SpaceId) -> Result<Vec<Kwant>, DbError> {
        let rows = sqlx::query_as::<_, Kwant>("SELECT * FROM kwants WHERE space_id = ? ORDER BY created_at ASC")
            .bind(space.as_str())
            .fetch_all(&self.pool)
            .await?;
        Ok(rows)
    }

    pub async fn get_kwant(&self, id: &str) -> Result<Option<Kwant>, DbError> {
        let row = sqlx::query_as::<_, Kwant>("SELECT * FROM kwants WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row)
    }

    /// Updates a kwant's profile. Its past messages follow a rename, since messages store the sender's name.
    pub async fn update_kwant(&self, id: &str, input: &UpdateKwant) -> Result<Option<Kwant>, DbError> {
        let Some(existing) = self.get_kwant(id).await? else {
            return Ok(None);
        };
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "UPDATE kwants SET name = ?, title = ?, persona_prompt = ?, soul = ?, avatar_sprite = ?, preferred_model = ? WHERE id = ?",
        )
        .bind(&input.name)
        .bind(&input.title)
        .bind(&input.persona_prompt)
        .bind(&input.soul)
        .bind(&input.avatar_sprite)
        .bind(&input.preferred_model)
        .bind(id)
        .execute(&mut *tx)
        .await?;
        if existing.name != input.name {
            sqlx::query("UPDATE messages SET sender_id = ? WHERE sender_role = 'kwant' AND sender_id = ?")
                .bind(&input.name)
                .bind(&existing.name)
                .execute(&mut *tx)
                .await?;
        }
        if existing.preferred_model != input.preferred_model {
            // 0.9.0 (contract §5.2): a new model starts a new scorecard window; the old tasks stay
            let (tier,): (String,) = sqlx::query_as(
                "SELECT COALESCE((SELECT tier FROM capability_policies WHERE kwant_id = ? AND task_class = '*' AND revoked_at IS NULL LIMIT 1), 'act')",
            )
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
            let detail = serde_json::json!({"from_model": existing.preferred_model, "to_model": input.preferred_model});
            sqlx::query("INSERT INTO capability_events (kwant_id, task_class, kind, tier, actor, detail, created_at) VALUES (?, '*', 'scorecard_reset', ?, 'person', ?, ?)")
                .bind(id)
                .bind(&tier)
                .bind(detail.to_string())
                .bind(chrono::Utc::now().to_rfc3339())
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        self.get_kwant(id).await
    }

    // Channels CRUD
    /// Fails with [`DbError::OtherSpace`] when the lead or a member is another space's kwant,
    /// and [`DbError::Conflict`] for a second #general in the space.
    pub async fn create_channel(&self, space: &SpaceId, input: &NewChannel) -> Result<Channel, DbError> {
        let id = Uuid::new_v4().to_string();
        let members_json = serde_json::to_string(&input.member_kwants)?;
        self.check_members(space, &input.lead_kwant_id, &input.member_kwants).await?;
        if input.name == "general" && self.general_channel(space).await?.is_some() {
            return Err(DbError::Conflict("this space already has a #general".into()));
        }

        sqlx::query(
            r#"
            INSERT INTO channels (id, name, description, lead_kwant_id, member_kwants, routing_mode, space_id)
            VALUES (?, ?, ?, ?, ?, ?, ?)
            "#,
        )
        .bind(&id)
        .bind(&input.name)
        .bind(&input.description)
        .bind(&input.lead_kwant_id)
        .bind(&members_json)
        .bind(&input.routing_mode)
        .bind(space.as_str())
        .execute(&self.pool)
        .await?;

        self.get_channel(&id)
            .await?
            .ok_or_else(|| DbError::Sqlx(sqlx::Error::RowNotFound))
    }

    /// Sets who is in a channel and how it routes. `members` must already hold the lead.
    /// `Ok(false)` when there is no such channel.
    pub async fn set_channel_routing(&self, id: &str, lead: &str, members: &[String], routing_mode: &str) -> Result<bool, DbError> {
        let Some(channel) = self.get_channel(id).await? else {
            return Ok(false);
        };
        self.check_members(&SpaceId::new(channel.space_id), lead, members).await?;
        let done = sqlx::query("UPDATE channels SET lead_kwant_id = ?, member_kwants = ?, routing_mode = ? WHERE id = ?")
            .bind(lead)
            .bind(serde_json::to_string(members)?)
            .bind(routing_mode)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() == 1)
    }

    pub async fn list_channels(&self, space: &SpaceId) -> Result<Vec<Channel>, DbError> {
        let rows = sqlx::query_as::<_, Channel>("SELECT * FROM channels WHERE space_id = ? ORDER BY created_at ASC")
            .bind(space.as_str())
            .fetch_all(&self.pool)
            .await?;
        Ok(rows)
    }

    /// The space's #general (the oldest, if an old database has several).
    pub async fn general_channel(&self, space: &SpaceId) -> Result<Option<Channel>, DbError> {
        Ok(sqlx::query_as::<_, Channel>(
            "SELECT * FROM channels WHERE space_id = ? AND name = 'general' ORDER BY created_at ASC, rowid ASC LIMIT 1",
        )
        .bind(space.as_str())
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Refuses a lead or member list that names another space's kwant (or no kwant at all).
    async fn check_members(&self, space: &SpaceId, lead: &str, members: &[String]) -> Result<(), DbError> {
        let ids: Vec<&str> = std::iter::once(lead).chain(members.iter().map(String::as_str)).collect();
        if self.kwants_in_space(space, &ids).await? {
            Ok(())
        } else {
            Err(DbError::OtherSpace("every lead and member must be a bot in this space".into()))
        }
    }

    pub async fn get_channel(&self, id: &str) -> Result<Option<Channel>, DbError> {
        let row = sqlx::query_as::<_, Channel>("SELECT * FROM channels WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row)
    }

    // Messages CRUD
    pub async fn insert_message(&self, input: &NewMessage) -> Result<Message, DbError> {
        self.insert_message_with(input, &MessageExtra::default()).await
    }

    /// [`Self::insert_message`] into a thread and/or with kwnt's own `meta`.
    pub async fn insert_message_with(&self, input: &NewMessage, extra: &MessageExtra) -> Result<Message, DbError> {
        self.insert_message_as(None, input, extra).await
    }

    /// [`Self::insert_message_with`] under id `id` when given (one the caller reserved, e.g. a
    /// send's id handed to its racing duplicates), else a new one.
    pub async fn insert_message_as(&self, id: Option<&str>, input: &NewMessage, extra: &MessageExtra) -> Result<Message, DbError> {
        let mut conn = self.pool.acquire().await?;
        insert_message_core(&mut conn, id, input, extra, Some(&self.data_dir.join("attachments"))).await
    }

    pub async fn get_message(&self, id: &str) -> Result<Option<Message>, DbError> {
        Ok(sqlx::query_as::<_, Message>("SELECT * FROM messages WHERE id = ?").bind(id).fetch_optional(&self.pool).await?)
    }

    pub async fn list_messages(&self, channel_or_kwant_id: &str, limit: i64) -> Result<Vec<Message>, DbError> {
        let rows = sqlx::query_as::<_, Message>(
            r#"
            SELECT * FROM (
                SELECT *, rowid AS _seq FROM messages
                WHERE channel_id = ? OR direct_kwant_id = ? OR thread_id = ?
                ORDER BY created_at DESC, rowid DESC
                LIMIT ?
            )
            ORDER BY created_at ASC, _seq ASC
            "#,
        )
        .bind(channel_or_kwant_id)
        .bind(channel_or_kwant_id)
        .bind(channel_or_kwant_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    // Approvals CRUD
    pub async fn save_approval(&self, input: &NewApproval) -> Result<Approval, DbError> {
        self.save_approval_with_id(&Uuid::new_v4().to_string(), input, None).await
    }

    /// [`save_approval`](Self::save_approval) under an id picked beforehand, with the chat its
    /// card is in (as [`set_approval_chat`](Self::set_approval_chat) stores it) in the same
    /// write (31k): a card's waiter is registered under its id first, so the card is
    /// answerable, and links to its chat, from the moment it is listed.
    pub async fn save_approval_with_id(
        &self,
        id: &str,
        input: &NewApproval,
        chat: Option<&serde_json::Value>,
    ) -> Result<Approval, DbError> {
        let id = id.to_string();
        let params_json = serde_json::to_string(&input.parameters)?;

        sqlx::query(
            r#"
            INSERT INTO approvals (id, turn_id, kwant_id, tool_name, parameters, status, resume)
            VALUES (?, ?, ?, ?, ?, 'pending', ?)
            "#,
        )
        .bind(&id)
        .bind(&input.turn_id)
        .bind(&input.kwant_id)
        .bind(&input.tool_name)
        .bind(&params_json)
        .bind(chat.map(|c| c.to_string()))
        .execute(&self.pool)
        .await?;

        self.get_approval(&id)
            .await?
            .ok_or_else(|| DbError::Sqlx(sqlx::Error::RowNotFound))
    }

    pub async fn get_approval(&self, id: &str) -> Result<Option<Approval>, DbError> {
        let row = sqlx::query_as::<_, Approval>("SELECT * FROM approvals WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row)
    }

    /// Rewrites a card's details (its JSON `parameters`), e.g. to record how it was answered.
    pub async fn update_approval_parameters(&self, id: &str, parameters: &str) -> Result<(), DbError> {
        sqlx::query("UPDATE approvals SET parameters = ? WHERE id = ?").bind(parameters).bind(id).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn update_approval_status(&self, id: &str, status: &str) -> Result<(), DbError> {
        sqlx::query("UPDATE approvals SET status = ? WHERE id = ?")
            .bind(status)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// The chain token budget became opt-in. Settings saved before that wrote the old default
    /// back on every save, so a stored [`crate::server::budget::OLD_DEFAULT`] is cleared to 0
    /// (off), once; any other number the person set stays. Later saves of that number are kept.
    pub async fn migrate_chain_budget_default(&self) -> Result<(), DbError> {
        if self.get_setting(CHAIN_BUDGET_OPT_IN_DONE).await?.is_some() {
            return Ok(());
        }
        sqlx::query("UPDATE settings SET value = '0' WHERE key = ? AND trim(value) = ?")
            .bind(crate::server::budget::SETTING)
            .bind(crate::server::budget::OLD_DEFAULT.to_string())
            .execute(&self.pool)
            .await?;
        self.set_setting(CHAIN_BUDGET_OPT_IN_DONE, &chrono::Utc::now().to_rfc3339()).await
    }

    // Settings CRUD
    pub async fn get_setting(&self, key: &str) -> Result<Option<String>, DbError> {
        let row: Option<(String,)> = sqlx::query_as("SELECT value FROM settings WHERE key = ?")
            .bind(key)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|r| r.0))
    }

    /// Saves `value` only when `key` is missing or blank, in one statement so two tabs saving at
    /// once can't overwrite each other. `true` when it was saved.
    pub async fn set_setting_if_blank(&self, key: &str, value: &str) -> Result<bool, DbError> {
        let done = sqlx::query(
            r#"
            INSERT INTO settings (key, value) VALUES (?, ?)
            ON CONFLICT(key) DO UPDATE SET value = excluded.value WHERE trim(settings.value) = ''
            "#,
        )
        .bind(key)
        .bind(value)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn set_setting(&self, key: &str, value: &str) -> Result<(), DbError> {
        sqlx::query(
            r#"
            INSERT INTO settings (key, value) VALUES (?, ?)
            ON CONFLICT(key) DO UPDATE SET value = excluded.value
            "#,
        )
        .bind(key)
        .bind(value)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    // Teams CRUD
    /// Fails with [`DbError::OtherSpace`] when the lead or a member is another space's kwant, and
    /// with [`DbError::Conflict`] when the space has a team of that name ignoring case.
    ///
    /// The team always gets a fresh, empty chat `team-<name>`. A channel already answering to that
    /// name (ignoring case) belongs to no team, since team names are unique ignoring case: it was
    /// left by a team deleted before deletes archived the chat. It is archived first (see
    /// [`archive_team_chat`]) so the new team never inherits its history.
    pub async fn create_team(&self, space: &SpaceId, input: &NewTeam) -> Result<Team, DbError> {
        let id = Uuid::new_v4().to_string();
        let icon = input.icon.as_deref().unwrap_or("users");
        let members_json = serde_json::to_string(&input.member_kwants)?;
        self.check_members(space, &input.lead_kwant_id, &input.member_kwants).await?;

        let mut tx = self.begin_write().await?;
        let (clash,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM teams WHERE space_id = ? AND name = ? COLLATE NOCASE")
            .bind(space.as_str())
            .bind(&input.name)
            .fetch_one(&mut *tx)
            .await?;
        if clash > 0 {
            tx.rollback().await?;
            return Err(DbError::Conflict(format!("a team called {} already exists in this space", input.name)));
        }
        sqlx::query(
            r#"
            INSERT INTO teams (id, name, description, icon, lead_kwant_id, member_kwants, workspace_path, repo_url, space_id)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
            "#,
        )
        .bind(&id)
        .bind(&input.name)
        .bind(&input.description)
        .bind(icon)
        .bind(&input.lead_kwant_id)
        .bind(&members_json)
        .bind(&input.workspace_path)
        .bind(&input.repo_url)
        .bind(space.as_str())
        .execute(&mut *tx)
        .await?;

        let channel_name = format!("team-{}", input.name);
        let leftovers: Vec<(String, String)> =
            sqlx::query_as("SELECT id, name FROM channels WHERE space_id = ? AND name = ? COLLATE NOCASE")
                .bind(space.as_str())
                .bind(&channel_name)
                .fetch_all(&mut *tx)
                .await?;
        for (chat, name) in leftovers {
            let archived = archive_team_chat(&mut tx, space, &chat, &name).await?;
            tracing::info!(from = %name, to = %archived, "archived a deleted team's chat before reusing its name");
        }
        sqlx::query("INSERT INTO channels (id, name, description, lead_kwant_id, member_kwants, routing_mode, space_id) VALUES (?, ?, ?, ?, ?, 'auto', ?)")
            .bind(Uuid::new_v4().to_string())
            .bind(&channel_name)
            .bind(&input.description)
            .bind(&input.lead_kwant_id)
            .bind(&members_json)
            .bind(space.as_str())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;

        self.get_team(&id)
            .await?
            .ok_or_else(|| DbError::Sqlx(sqlx::Error::RowNotFound))
    }

    pub async fn list_teams(&self, space: &SpaceId) -> Result<Vec<Team>, DbError> {
        let rows = sqlx::query_as::<_, Team>("SELECT * FROM teams WHERE space_id = ? ORDER BY created_at ASC")
            .bind(space.as_str())
            .fetch_all(&self.pool)
            .await?;
        Ok(rows)
    }

    pub async fn get_team(&self, id: &str) -> Result<Option<Team>, DbError> {
        let row = sqlx::query_as::<_, Team>("SELECT * FROM teams WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row)
    }

    pub async fn get_team_by_name(&self, space: &SpaceId, name: &str) -> Result<Option<Team>, DbError> {
        let row = sqlx::query_as::<_, Team>("SELECT * FROM teams WHERE space_id = ? AND name = ?")
            .bind(space.as_str())
            .bind(name)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row)
    }

    /// Fails with [`DbError::OtherSpace`] when the lead or a member is another space's kwant.
    ///
    /// A rename carries the team's chat along (`team-<old>` becomes `team-<new>`), in the same
    /// transaction as the team. Fails with [`DbError::Conflict`] when another channel already has
    /// the new name, rather than leaving the team's chat behind under its old one.
    pub async fn update_team(&self, id: &str, input: &NewTeam) -> Result<Option<Team>, DbError> {
        let icon = input.icon.as_deref().unwrap_or("users");
        let members_json = serde_json::to_string(&input.member_kwants)?;
        let Some(space) = self.space_of_team(id).await? else {
            return Ok(None);
        };
        self.check_members(&space, &input.lead_kwant_id, &input.member_kwants).await?;

        let mut tx = self.begin_write().await?;
        let Some((old_name,)): Option<(String,)> = sqlx::query_as("SELECT name FROM teams WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
        else {
            tx.rollback().await?;
            return Ok(None);
        };
        let new_channel = format!("team-{}", input.name);
        let chat = team_channel_id(&mut *tx, &space, &old_name).await?;
        let taken: Option<(String,)> = sqlx::query_as("SELECT id FROM channels WHERE space_id = ? AND name = ?")
            .bind(space.as_str())
            .bind(&new_channel)
            .fetch_optional(&mut *tx)
            .await?;
        let chat = match (chat, taken) {
            (Some(chat), Some((other,))) if chat != other => {
                tx.rollback().await?;
                return Err(DbError::Conflict(format!(
                    "a channel called #{new_channel} already exists; rename or delete it first"
                )));
            }
            (chat, taken) => chat.or(taken.map(|(t,)| t)),
        };

        sqlx::query(
            r#"
            UPDATE teams
            SET name = ?, description = ?, icon = ?, lead_kwant_id = ?, member_kwants = ?, workspace_path = ?, repo_url = ?
            WHERE id = ?
            "#,
        )
        .bind(&input.name)
        .bind(&input.description)
        .bind(icon)
        .bind(&input.lead_kwant_id)
        .bind(&members_json)
        .bind(&input.workspace_path)
        .bind(&input.repo_url)
        .bind(id)
        .execute(&mut *tx)
        .await?;

        if let Some(chat) = chat {
            sqlx::query("UPDATE channels SET name = ?, description = ?, lead_kwant_id = ?, member_kwants = ? WHERE id = ?")
                .bind(&new_channel)
                .bind(&input.description)
                .bind(&input.lead_kwant_id)
                .bind(&members_json)
                .bind(&chat)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;

        self.get_team(id).await
    }

    /// The id of the team's chat (see [`team_channel_id`]).
    pub async fn team_channel(&self, space: &SpaceId, team_name: &str) -> Result<Option<String>, DbError> {
        team_channel_id(&self.pool, space, team_name).await
    }

    /// Deletes the team and keeps its chat, history and all, as an ordinary channel renamed to
    /// `archived-team-<name>` (see [`archive_team_chat`]), in the same transaction.
    pub async fn delete_team(&self, id: &str) -> Result<bool, DbError> {
        let mut tx = self.begin_write().await?;
        let Some((space, name)): Option<(String, String)> = sqlx::query_as("SELECT space_id, name FROM teams WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
        else {
            tx.rollback().await?;
            return Ok(false);
        };
        let space = SpaceId::new(space);
        if let Some(chat) = team_channel_id(&mut *tx, &space, &name).await? {
            let (chat_name,): (String,) =
                sqlx::query_as("SELECT name FROM channels WHERE id = ?").bind(&chat).fetch_one(&mut *tx).await?;
            archive_team_chat(&mut tx, &space, &chat, &chat_name).await?;
        }
        let res = sqlx::query("DELETE FROM teams WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(res.rows_affected() > 0)
    }

    /// Relinks each team whose chat lost it: a team renamed before renames carried the chat
    /// along kept a chat called `team-<old name>`. When no channel is called `team-<name>` and
    /// exactly one matches it ignoring case, that one is renamed and gets the team's lead and
    /// members again. Never merges or deletes channels or messages; safe to run on every start.
    /// Returns how many chats it relinked.
    pub(super) async fn repair_team_channels(&self) -> Result<usize, DbError> {
        let teams: Vec<(String, String, String, String)> =
            sqlx::query_as("SELECT space_id, name, lead_kwant_id, member_kwants FROM teams").fetch_all(&self.pool).await?;
        let mut fixed = 0;
        for (space, name, lead, members) in teams {
            let wanted = format!("team-{name}");
            let rows: Vec<(String, String)> =
                sqlx::query_as("SELECT id, name FROM channels WHERE space_id = ? AND name = ? COLLATE NOCASE")
                    .bind(&space)
                    .bind(&wanted)
                    .fetch_all(&self.pool)
                    .await?;
            if rows.iter().any(|(_, n)| *n == wanted) {
                continue;
            }
            match rows.as_slice() {
                [(id, old)] => {
                    // Only the team's members that are still bots, so the chat never gets an
                    // id the next bot delete would hand the lead to
                    let (members,): (String,) = sqlx::query_as(
                        "SELECT COALESCE(json_group_array(value), '[]') FROM \
                         (SELECT value FROM json_each(CASE WHEN json_valid(?1) THEN ?1 ELSE '[]' END) \
                         WHERE value IN (SELECT id FROM kwants) ORDER BY key)",
                    )
                    .bind(&members)
                    .fetch_one(&self.pool)
                    .await?;
                    sqlx::query("UPDATE channels SET name = ?, lead_kwant_id = ?, member_kwants = ? WHERE id = ?")
                        .bind(&wanted)
                        .bind(&lead)
                        .bind(&members)
                        .bind(id)
                        .execute(&self.pool)
                        .await?;
                    tracing::info!(from = %old, to = %wanted, "relinked a team to its chat");
                    fixed += 1;
                }
                [] => {}
                _ => tracing::warn!(team = %name, "several chats match this team ignoring case; leaving them as they are"),
            }
        }
        Ok(fixed)
    }

    // MCP servers
    pub async fn list_mcp_servers(&self, space: &SpaceId) -> Result<Vec<McpServer>, DbError> {
        let rows = sqlx::query_as::<_, McpServerRow>("SELECT * FROM mcp_servers WHERE space_id = ? ORDER BY name ASC")
            .bind(space.as_str())
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().map(McpServer::from_row).collect())
    }

    pub async fn get_mcp_server(&self, id: &str) -> Result<Option<McpServer>, DbError> {
        let row = sqlx::query_as::<_, McpServerRow>("SELECT * FROM mcp_servers WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(McpServer::from_row))
    }

    /// Inserts `server` with a fresh id (any id passed in is ignored).
    pub async fn create_mcp_server(&self, space: &SpaceId, server: &McpServer) -> Result<McpServer, DbError> {
        let id = Uuid::new_v4().to_string();
        sqlx::query(
            "INSERT INTO mcp_servers (id, name, transport, command, args, url, env, headers, enabled, timeout_secs, space_id) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(&server.name)
        .bind(&server.transport)
        .bind(&server.command)
        .bind(serde_json::to_string(&server.args)?)
        .bind(&server.url)
        .bind(serde_json::to_string(&server.env)?)
        .bind(serde_json::to_string(&server.headers)?)
        .bind(server.enabled)
        .bind(server.timeout_secs)
        .bind(space.as_str())
        .execute(&self.pool)
        .await?;
        self.get_mcp_server(&id)
            .await?
            .ok_or_else(|| DbError::Sqlx(sqlx::Error::RowNotFound))
    }

    pub async fn update_mcp_server(&self, server: &McpServer) -> Result<Option<McpServer>, DbError> {
        let res = sqlx::query(
            "UPDATE mcp_servers SET name = ?, transport = ?, command = ?, args = ?, url = ?, env = ?, headers = ?, \
             enabled = ?, timeout_secs = ? WHERE id = ?",
        )
        .bind(&server.name)
        .bind(&server.transport)
        .bind(&server.command)
        .bind(serde_json::to_string(&server.args)?)
        .bind(&server.url)
        .bind(serde_json::to_string(&server.env)?)
        .bind(serde_json::to_string(&server.headers)?)
        .bind(server.enabled)
        .bind(server.timeout_secs)
        .bind(&server.id)
        .execute(&self.pool)
        .await?;
        if res.rows_affected() == 0 {
            return Ok(None);
        }
        self.get_mcp_server(&server.id).await
    }

    /// Deletes the server, its kwant opt-outs (and legacy assignments) and its OAuth tokens and registrations. `foreign_keys` is only set on one pooled
    /// connection, so the cascade is done here rather than trusted to SQLite.
    pub async fn delete_mcp_server(&self, id: &str) -> Result<bool, DbError> {
        let mut tx = self.pool.begin().await?;
        for table in ["kwant_mcp_disabled", "kwant_mcp_servers", "mcp_oauth_tokens", "mcp_oauth_clients", "mcp_server_facts"] {
            sqlx::query(&format!("DELETE FROM {table} WHERE server_id = ?"))
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        let res = sqlx::query("DELETE FROM mcp_servers WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(res.rows_affected() > 0)
    }

    /// The servers a kwant may use, enabled or not: every server in its space it hasn't opted out of.
    pub async fn get_kwant_mcp_server_ids(&self, kwant_id: &str) -> Result<Vec<String>, DbError> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT s.id FROM mcp_servers s WHERE s.space_id = (SELECT space_id FROM kwants WHERE id = ?1) AND NOT EXISTS \
             (SELECT 1 FROM kwant_mcp_disabled d WHERE d.kwant_id = ?1 AND d.server_id = s.id) ORDER BY s.name ASC",
        )
        .bind(kwant_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| r.0).collect())
    }

    /// Makes `server_ids` the kwant's servers: every other server in its space is opted out, so
    /// ones added later start on. Callers validate that every id is a server in the kwant's space.
    pub async fn set_kwant_mcp_servers(&self, kwant_id: &str, server_ids: &[String]) -> Result<(), DbError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM kwant_mcp_disabled WHERE kwant_id = ?")
            .bind(kwant_id)
            .execute(&mut *tx)
            .await?;
        let all: Vec<(String,)> =
            sqlx::query_as("SELECT id FROM mcp_servers WHERE space_id = (SELECT space_id FROM kwants WHERE id = ?)")
                .bind(kwant_id)
                .fetch_all(&mut *tx)
                .await?;
        for (server_id,) in all.into_iter().filter(|(id,)| !server_ids.contains(id)) {
            sqlx::query("INSERT OR IGNORE INTO kwant_mcp_disabled (kwant_id, server_id) VALUES (?, ?)")
                .bind(kwant_id)
                .bind(&server_id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// The enabled servers in the kwant's space it hasn't opted out of: what it may use on its next turn.
    pub async fn list_active_mcp_servers_for_kwant(&self, kwant_id: &str) -> Result<Vec<McpServer>, DbError> {
        let rows = sqlx::query_as::<_, McpServerRow>(
            "SELECT s.* FROM mcp_servers s WHERE s.enabled = 1 AND s.space_id = (SELECT space_id FROM kwants WHERE id = ?1) \
             AND NOT EXISTS (SELECT 1 FROM kwant_mcp_disabled d WHERE d.kwant_id = ?1 AND d.server_id = s.id) ORDER BY s.name ASC",
        )
        .bind(kwant_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(McpServer::from_row).collect())
    }

    /// Opt-outs by server: `server_id -> kwant ids that have it off`. Only the space's kwants are listed.
    pub async fn list_mcp_kwant_opt_outs(
        &self,
        space: &SpaceId,
    ) -> Result<std::collections::HashMap<String, Vec<String>>, DbError> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT d.server_id, d.kwant_id FROM kwant_mcp_disabled d JOIN kwants k ON k.id = d.kwant_id \
             WHERE k.space_id = ? ORDER BY k.name ASC",
        )
        .bind(space.as_str())
        .fetch_all(&self.pool)
        .await?;
        let mut map = std::collections::HashMap::<String, Vec<String>>::new();
        for (server_id, kwant_id) in rows {
            map.entry(server_id).or_default().push(kwant_id);
        }
        Ok(map)
    }
    // MCP OAuth
    pub async fn get_mcp_oauth_token(&self, server_id: &str) -> Result<Option<McpOAuthToken>, DbError> {
        Ok(sqlx::query_as::<_, McpOAuthToken>(
            "SELECT server_id, access_token, refresh_token, expires_at, token_endpoint, client_id, client_secret, \
             auth_method, resource FROM mcp_oauth_tokens WHERE server_id = ?",
        )
        .bind(server_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Token status for every server that has one: `server_id -> expires_at`.
    pub async fn list_mcp_oauth_expiries(
        &self,
    ) -> Result<std::collections::HashMap<String, Option<chrono::DateTime<chrono::Utc>>>, DbError> {
        let rows: Vec<(String, Option<chrono::DateTime<chrono::Utc>>)> =
            sqlx::query_as("SELECT server_id, expires_at FROM mcp_oauth_tokens").fetch_all(&self.pool).await?;
        Ok(rows.into_iter().collect())
    }

    pub async fn save_mcp_oauth_token(&self, token: &McpOAuthToken) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO mcp_oauth_tokens (server_id, access_token, refresh_token, expires_at, token_endpoint, \
             client_id, client_secret, auth_method, resource, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP) \
             ON CONFLICT(server_id) DO UPDATE SET access_token = excluded.access_token, \
             refresh_token = excluded.refresh_token, expires_at = excluded.expires_at, \
             token_endpoint = excluded.token_endpoint, client_id = excluded.client_id, \
             client_secret = excluded.client_secret, auth_method = excluded.auth_method, \
             resource = excluded.resource, updated_at = CURRENT_TIMESTAMP",
        )
        .bind(&token.server_id)
        .bind(&token.access_token)
        .bind(&token.refresh_token)
        .bind(token.expires_at)
        .bind(&token.token_endpoint)
        .bind(&token.client_id)
        .bind(&token.client_secret)
        .bind(&token.auth_method)
        .bind(&token.resource)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Drops the server's tokens. Returns whether there were any.
    pub async fn delete_mcp_oauth_token(&self, server_id: &str) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM mcp_oauth_tokens WHERE server_id = ?")
            .bind(server_id)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn get_mcp_oauth_client(
        &self,
        server_id: &str,
        redirect_uri: &str,
        issuer: &str,
    ) -> Result<Option<McpOAuthClient>, DbError> {
        Ok(sqlx::query_as::<_, McpOAuthClient>(
            "SELECT server_id, redirect_uri, issuer, client_id, client_secret, auth_method FROM mcp_oauth_clients \
             WHERE server_id = ? AND redirect_uri = ? AND issuer = ?",
        )
        .bind(server_id)
        .bind(redirect_uri)
        .bind(issuer)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn save_mcp_oauth_client(&self, client: &McpOAuthClient) -> Result<(), DbError> {
        sqlx::query(
            "INSERT OR REPLACE INTO mcp_oauth_clients (server_id, redirect_uri, issuer, client_id, client_secret, auth_method) \
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&client.server_id)
        .bind(&client.redirect_uri)
        .bind(&client.issuer)
        .bind(&client.client_id)
        .bind(&client.client_secret)
        .bind(&client.auth_method)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Forgets tokens and registrations, e.g. when the server's url changes.
    pub async fn clear_mcp_oauth(&self, server_id: &str) -> Result<(), DbError> {
        for table in ["mcp_oauth_tokens", "mcp_oauth_clients"] {
            sqlx::query(&format!("DELETE FROM {table} WHERE server_id = ?"))
                .bind(server_id)
                .execute(&self.pool)
                .await?;
        }
        Ok(())
    }
}

/// Inserts one message on `conn`, so it can be part of a caller's transaction.
pub(crate) async fn insert_message_on(
    conn: &mut sqlx::SqliteConnection,
    input: &NewMessage,
    extra: &MessageExtra,
) -> Result<Message, DbError> {
    insert_message_core(conn, None, input, extra, None).await
}

/// [`insert_message_on`] with the attachments directory, so a shared file's card can get a
/// preview. Without it a file card has no block.
async fn insert_message_core(
    conn: &mut sqlx::SqliteConnection,
    id: Option<&str>,
    input: &NewMessage,
    extra: &MessageExtra,
    root: Option<&Path>,
) -> Result<Message, DbError> {
    let id = id.map(str::to_string).unwrap_or_else(|| Uuid::new_v4().to_string());
    let tools_json = input
        .tool_calls
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;

    sqlx::query(
        r#"
        INSERT INTO messages (id, channel_id, direct_kwant_id, sender_role, sender_id, text, reasoning_content, tool_calls, tokens_used, thread_id, meta)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        "#,
    )
    .bind(&id)
    .bind(&input.channel_id)
    .bind(&input.direct_kwant_id)
    .bind(&input.sender_role)
    .bind(&input.sender_id)
    .bind(&input.text)
    .bind(&input.reasoning_content)
    .bind(&tools_json)
    .bind(input.tokens_used)
    .bind(&extra.thread_id)
    .bind(extra.meta.as_ref().map(|m| m.to_string()))
    .execute(&mut *conn)
    .await?;

    let mut msg = sqlx::query_as::<_, Message>("SELECT * FROM messages WHERE id = ?")
        .bind(&id)
        .fetch_one(&mut *conn)
        .await?;
    msg.results = smart_results::store_on(conn, input, extra, &id, root).await;
    Ok(msg)
}

/// Renames chat `chat`, now called `chat_name` (`team-<name>`), to [`archived_chat_name`].
/// No team answers to an `archived-` name, so it becomes an ordinary channel; its messages, lead
/// and members stay. Returns the new name.
async fn archive_team_chat(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    space: &SpaceId,
    chat: &str,
    chat_name: &str,
) -> Result<String, DbError> {
    let name = archived_chat_name(tx, space.as_str(), chat_name).await?;
    sqlx::query("UPDATE channels SET name = ? WHERE id = ?").bind(&name).bind(chat).execute(&mut **tx).await?;
    Ok(name)
}

/// The name [`archive_team_chat`] gives chat `chat_name` in `space` right now:
/// `archived-<chat_name>`, or `archived-<chat_name>-2`, `-3`… when that is taken (ignoring case).
/// Read-only, so the Undo preview can show the same name the Undo will use.
pub(crate) async fn archived_chat_name(
    conn: &mut sqlx::SqliteConnection,
    space: &str,
    chat_name: &str,
) -> Result<String, DbError> {
    let base = format!("archived-{chat_name}");
    for n in 1..1000 {
        let candidate = if n == 1 { base.clone() } else { format!("{base}-{n}") };
        let (taken,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM channels WHERE space_id = ? AND name = ? COLLATE NOCASE")
            .bind(space)
            .bind(&candidate)
            .fetch_one(&mut *conn)
            .await?;
        if taken == 0 {
            return Ok(candidate);
        }
    }
    Err(DbError::Conflict(format!("too many archived chats called #{base}")))
}

/// The id of the chat of the team called `team_name`: the channel `team-<name>`, or else the only
/// channel whose name matches it ignoring (ASCII) case, as left by a rename before renames carried
/// the chat along. `None` when there is neither, or several case-insensitive matches.
pub(crate) async fn team_channel_id<'e, E: sqlx::SqliteExecutor<'e>>(
    ex: E,
    space: &SpaceId,
    team_name: &str,
) -> Result<Option<String>, DbError> {
    let wanted = format!("team-{team_name}");
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT id, name FROM channels WHERE space_id = ? AND name = ? COLLATE NOCASE ORDER BY created_at")
            .bind(space.as_str())
            .bind(&wanted)
            .fetch_all(ex)
            .await?;
    if let Some((id, _)) = rows.iter().find(|(_, n)| *n == wanted) {
        return Ok(Some(id.clone()));
    }
    Ok(match rows.as_slice() {
        [(id, _)] => Some(id.clone()),
        _ => None,
    })
}

/// README.md tells a new reader which bots a fresh install starts with. These tests read it and check
/// that sentence against the real seed, so the README can't drift back to the pre-0.9.8 starters.
#[cfg(test)]
mod readme_starter_facts {
    use super::{starter_template, LEGACY_STARTERS};

    /// README.md without its "## New in" section: those are release notes about past versions,
    /// which the release writes, so a later change of starter team must not rewrite them.
    fn readme_outside_new_in() -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("README.md");
        let readme = std::fs::read_to_string(&path).expect("README.md is readable");
        let mut kept = String::new();
        let mut in_new_in = false;
        for line in readme.lines() {
            if line.starts_with("## ") {
                in_new_in = line.starts_with("## New in");
            }
            if !in_new_in {
                kept.push_str(line);
                kept.push('\n');
            }
        }
        kept
    }

    /// The sentences that say what a fresh install starts with.
    fn fresh_install_sentences(text: &str) -> Vec<String> {
        text.split(". ")
            .filter(|s| s.to_lowercase().contains("fresh install starts with"))
            .map(|s| s.trim().to_string())
            .collect()
    }

    /// `name` appears in `text` as a whole word ("Writer" doesn't count inside "Writers").
    fn names(text: &str, name: &str) -> bool {
        let is_word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        text.match_indices(name).any(|(i, _)| {
            !is_word(text[..i].chars().next_back()) && !is_word(text[i + name.len()..].chars().next())
        })
    }

    fn check(text: &str) -> Result<(), String> {
        let sentences = fresh_install_sentences(text);
        if sentences.is_empty() {
            return Err("README.md has no sentence saying what a fresh install starts with".into());
        }
        let starter = starter_template();
        for sentence in &sentences {
            let handle = format!("@{}", starter.handle);
            if !names(sentence, &handle) {
                return Err(format!("{sentence:?} doesn't name the starter team {handle}"));
            }
            for bot in &starter.bots {
                if !names(sentence, &bot.name) {
                    return Err(format!("{sentence:?} doesn't name the starter bot {}", bot.name));
                }
            }
            for (legacy, ..) in LEGACY_STARTERS {
                if names(sentence, legacy) {
                    return Err(format!("{sentence:?} names {legacy}, a pre-0.9.8 starter a fresh install no longer gets"));
                }
            }
        }
        Ok(())
    }

    #[test]
    fn readme_names_the_real_starter_team() {
        if let Err(e) = check(&readme_outside_new_in()) {
            panic!("{e}");
        }
    }

    #[test]
    fn check_catches_the_old_sentence_and_a_missing_bot() {
        let old = "Open it. A fresh install starts with three bots in `#general`: Architect, TechLead and DevOps. Make more.";
        assert!(check(old).is_err());
        let partial = "A fresh install starts with the **@helpers** team: Assistant and Writers. Make more.";
        assert!(check(partial).unwrap_err().contains("Researcher"));
        assert!(check("No such sentence here.").is_err());
        let bots: Vec<&str> = starter_template().bots.iter().map(|b| b.name.as_str()).collect();
        let good = format!("A fresh install starts with @{}: {}. Make more.", starter_template().handle, bots.join(", "));
        assert_eq!(check(&good), Ok(()));
    }
}
