//! Frameworks (df2): which Framework each team builds with and when it stops for the person, and
//! each space's default for new teams. Add-only: two columns on `teams` with defaults that mean
//! "as today" (kwant default, stop before building) and a `space_frameworks` table with no row
//! until the person picks a default. [`FRAMEWORKS_DOWN`] takes it all back out.
//!
//! The values are checked by the routes against `crate::teams::methods` (this layer stores what
//! it is given, so a build that knows fewer Frameworks still reads the database). Changing a
//! team's Framework writes only these two columns: no work already started is rewritten (design
//! item 8; df3 records the Framework on each request when it adds requests).

use super::spaces::SpaceId;
use super::{Database, DbError};
use crate::teams::methods::{DEFAULT_ID, DEFAULT_STOP_MODE};
use std::collections::HashMap;

/// Undoes [`Database::migrate_frameworks`]: the new-team rule, the space defaults and the two
/// team columns. The trigger goes first (SQLite refuses to drop a column a trigger reads).
pub const FRAMEWORKS_DOWN: &str = "DROP TRIGGER IF EXISTS teams_framework_default; \
    DROP TABLE IF EXISTS space_frameworks; \
    ALTER TABLE teams DROP COLUMN stop_mode; \
    ALTER TABLE teams DROP COLUMN framework_id;";

/// A new team starts on its space's default Framework, whichever path made it (the team form,
/// a pack, an import): one rule here rather than one in each of the three inserts.
const NEW_TEAM_DEFAULT: &str = "CREATE TRIGGER IF NOT EXISTS teams_framework_default AFTER INSERT ON teams \
    WHEN EXISTS (SELECT 1 FROM space_frameworks WHERE space_id = NEW.space_id) \
    BEGIN \
      UPDATE teams SET framework_id = (SELECT default_framework_id FROM space_frameworks WHERE space_id = NEW.space_id) \
      WHERE id = NEW.id; \
    END";

/// A team's Framework setting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamFramework {
    pub framework_id: String,
    pub stop_mode: String,
}

impl Default for TeamFramework {
    fn default() -> Self {
        Self { framework_id: DEFAULT_ID.into(), stop_mode: DEFAULT_STOP_MODE.into() }
    }
}

impl Database {
    pub(crate) async fn migrate_frameworks(&self) -> Result<(), DbError> {
        let mut conn = self.pool.acquire().await?;
        let cols: Vec<(String,)> =
            sqlx::query_as("SELECT name FROM pragma_table_info('teams') WHERE name IN ('framework_id', 'stop_mode')").fetch_all(&mut *conn).await?;
        let has = |c: &str| cols.iter().any(|(n,)| n == c);
        if !has("framework_id") {
            sqlx::query("ALTER TABLE teams ADD COLUMN framework_id TEXT NOT NULL DEFAULT 'kwant'").execute(&mut *conn).await?;
        }
        if !has("stop_mode") {
            sqlx::query(
                "ALTER TABLE teams ADD COLUMN stop_mode TEXT NOT NULL DEFAULT 'before_build' \
                 CHECK (stop_mode IN ('every', 'before_build', 'never'))",
            )
            .execute(&mut *conn)
            .await?;
        }
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS space_frameworks (
                space_id TEXT PRIMARY KEY,
                default_framework_id TEXT NOT NULL,
                updated_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP
            )",
        )
        .execute(&mut *conn)
        .await?;
        sqlx::query(NEW_TEAM_DEFAULT).execute(&mut *conn).await?;
        Ok(())
    }

    /// A team's Framework setting; `None` for a team that isn't there.
    pub async fn team_framework(&self, team_id: &str) -> Result<Option<TeamFramework>, DbError> {
        let row: Option<(String, String)> =
            sqlx::query_as("SELECT framework_id, stop_mode FROM teams WHERE id = ?").bind(team_id).fetch_optional(&self.pool).await?;
        Ok(row.map(|(framework_id, stop_mode)| TeamFramework { framework_id, stop_mode }))
    }

    /// Every team's Framework setting in a space, by team id.
    pub async fn team_frameworks(&self, space: &SpaceId) -> Result<HashMap<String, TeamFramework>, DbError> {
        let rows: Vec<(String, String, String)> = sqlx::query_as("SELECT id, framework_id, stop_mode FROM teams WHERE space_id = ?")
            .bind(space.as_str())
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().map(|(id, framework_id, stop_mode)| (id, TeamFramework { framework_id, stop_mode })).collect())
    }

    /// Sets what is given of a team's Framework setting and returns the one it replaced (for
    /// Undo); `None` for a team that isn't there. Writes nothing else.
    pub async fn set_team_framework(&self, team_id: &str, framework_id: Option<&str>, stop_mode: Option<&str>) -> Result<Option<TeamFramework>, DbError> {
        let mut tx = self.begin_write().await?;
        let row: Option<(String, String)> = sqlx::query_as("SELECT framework_id, stop_mode FROM teams WHERE id = ?").bind(team_id).fetch_optional(&mut *tx).await?;
        let Some((framework, stop)) = row else {
            tx.rollback().await?;
            return Ok(None);
        };
        sqlx::query("UPDATE teams SET framework_id = ?, stop_mode = ? WHERE id = ?")
            .bind(framework_id.unwrap_or(&framework))
            .bind(stop_mode.unwrap_or(&stop))
            .bind(team_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(Some(TeamFramework { framework_id: framework, stop_mode: stop }))
    }

    /// The Framework a space's new teams start on: kwant default until the person picks one.
    pub async fn space_default_framework(&self, space: &SpaceId) -> Result<String, DbError> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT default_framework_id FROM space_frameworks WHERE space_id = ?").bind(space.as_str()).fetch_optional(&self.pool).await?;
        Ok(row.map_or_else(|| DEFAULT_ID.to_string(), |r| r.0))
    }

    /// Sets a space's default for new teams. Teams already made keep theirs.
    pub async fn set_space_default_framework(&self, space: &SpaceId, framework_id: &str) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO space_frameworks (space_id, default_framework_id) VALUES (?, ?) \
             ON CONFLICT(space_id) DO UPDATE SET default_framework_id = excluded.default_framework_id, updated_at = CURRENT_TIMESTAMP",
        )
        .bind(space.as_str())
        .bind(framework_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// (bot id, title) for each of the given bots that exists, in the order given.
    pub async fn bot_titles(&self, ids: &[String]) -> Result<Vec<(String, String)>, DbError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let marks = vec!["?"; ids.len()].join(", ");
        let sql = format!("SELECT id, title FROM kwants WHERE id IN ({marks})");
        let mut q = sqlx::query_as::<_, (String, String)>(&sql);
        for id in ids {
            q = q.bind(id);
        }
        let found: HashMap<String, String> = q.fetch_all(&self.pool).await?.into_iter().collect();
        Ok(ids.iter().filter_map(|id| found.get(id).map(|t| (id.clone(), t.clone()))).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::models::NewTeam;

    async fn db() -> (tempfile::TempDir, Database) {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        (tmp, db)
    }

    /// A team of one new bot (a team needs a lead that exists in its space).
    async fn team(db: &Database, name: &str) -> crate::db::models::Team {
        let space = SpaceId::default_space();
        let bot = crate::db::models::NewKwant {
            name: format!("{name} lead"),
            title: String::new(),
            persona_prompt: String::new(),
            soul: String::new(),
            avatar_sprite: String::new(),
            driver_type: "api".into(),
            preferred_model: "auto".into(),
        };
        let lead = db.create_kwant(&space, &bot).await.unwrap();
        let input = NewTeam {
            name: name.into(),
            description: None,
            icon: None,
            lead_kwant_id: lead.id.clone(),
            member_kwants: vec![lead.id],
            workspace_path: None,
            repo_url: None,
        };
        db.create_team(&space, &input).await.unwrap()
    }

    #[tokio::test]
    async fn teams_start_on_kwant_default_and_stop_before_building() {
        let (_tmp, db) = db().await;
        let space = SpaceId::default_space();
        let t = team(&db, "Core").await;
        assert_eq!(db.team_framework(&t.id).await.unwrap().unwrap(), TeamFramework::default());
        assert_eq!(db.space_default_framework(&space).await.unwrap(), "kwant");
        assert_eq!(db.team_framework("missing").await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_new_team_takes_the_space_default_and_old_teams_keep_theirs() {
        let (_tmp, db) = db().await;
        let space = SpaceId::default_space();
        // A fresh database already has the starter team (@helpers) in the default space.
        let seeded = db.team_frameworks(&space).await.unwrap();
        let old = team(&db, "Old").await;
        db.set_space_default_framework(&space, "bmad").await.unwrap();
        let new = team(&db, "New").await;
        assert_eq!(db.team_framework(&new.id).await.unwrap().unwrap().framework_id, "bmad");
        assert_eq!(db.team_framework(&old.id).await.unwrap().unwrap().framework_id, "kwant", "an existing team is not rewritten");
        let all = db.team_frameworks(&space).await.unwrap();
        assert_eq!(all.len(), seeded.len() + 2, "one row per team, the new-team rule adds none");
        assert_eq!(all[&old.id].framework_id, "kwant");
        assert_eq!(all[&new.id].framework_id, "bmad");
        for id in seeded.keys() {
            assert_eq!(all[id].framework_id, "kwant", "a seeded team is not rewritten either");
        }
    }

    #[tokio::test]
    async fn setting_a_team_returns_what_it_replaced_and_rejects_a_bad_stop_mode() {
        let (_tmp, db) = db().await;
        let t = team(&db, "Core").await;
        let before = db.set_team_framework(&t.id, None, Some("never")).await.unwrap().unwrap();
        assert_eq!(before, TeamFramework::default());
        let now = db.team_framework(&t.id).await.unwrap().unwrap();
        assert_eq!((now.framework_id.as_str(), now.stop_mode.as_str()), ("kwant", "never"));
        assert!(db.set_team_framework(&t.id, None, Some("sometimes")).await.is_err(), "the column's CHECK holds");
        assert_eq!(db.set_team_framework("missing", Some("kwant"), None).await.unwrap(), None);
    }

    #[tokio::test]
    async fn the_down_migration_removes_it_all_and_up_runs_again() {
        let (_tmp, db) = db().await;
        let space = SpaceId::default_space();
        db.set_space_default_framework(&space, "bmad").await.unwrap();
        let t = team(&db, "Kept").await;
        sqlx::raw_sql(FRAMEWORKS_DOWN).execute(&db.pool).await.unwrap();
        let left: Vec<(String,)> = sqlx::query_as(
            "SELECT name FROM pragma_table_info('teams') WHERE name IN ('framework_id', 'stop_mode') \
             UNION ALL SELECT name FROM sqlite_master WHERE name IN ('space_frameworks', 'teams_framework_default')",
        )
        .fetch_all(&db.pool)
        .await
        .unwrap();
        assert!(left.is_empty(), "{left:?}");
        assert!(db.get_team(&t.id).await.unwrap().is_some(), "the team itself stays");
        db.migrate_frameworks().await.unwrap();
        db.migrate_frameworks().await.unwrap();
        assert_eq!(db.team_framework(&t.id).await.unwrap().unwrap(), TeamFramework::default());
        assert_eq!(db.space_default_framework(&space).await.unwrap(), "kwant");
    }
}
