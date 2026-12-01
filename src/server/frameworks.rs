//! Frameworks (df2) over HTTP: the list the picker shows, each team's Framework and stop choice,
//! and each space's default for new teams.
//!
//! - `GET /api/frameworks`: every built-in Framework as a card (kwant default first; the ones not
//!   available yet are name-only, for the "Coming later" line). Open to bots.
//! - `PUT /api/teams/:id/framework {framework_id?, stop_mode?}`: the person only. Returns the team
//!   as `GET /api/teams/:id` does, plus `previous` for Undo.
//! - `GET`/`PUT /api/spaces/:id/framework {default_framework_id}`: the PUT is the person's.
//!
//! Every team payload carries `framework_id`, `stop_mode`, `hats` and `missing_roles` ([`TeamView`]).
//! Changing a Framework writes only the team's setting: nothing a team already started changes.

use super::spaces::active_space;
use super::AppState;
use crate::db::frameworks::TeamFramework;
use crate::db::models::Team;
use crate::db::spaces::SpaceId;
use crate::teams::methods::{self, Card, Hat, MissingRole};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

/// Said to a bot's turn token on the PUTs (the auth layer refuses it first, in the same words).
pub const REFUSAL: &str = "only the person picks a team's or a space's Framework";

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

fn internal() -> Response {
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

/// A team as the API shows it: its row, plus its Framework, stop choice and who wears which hat.
#[derive(Debug, Serialize)]
pub struct TeamView {
    #[serde(flatten)]
    pub team: Team,
    pub framework_id: String,
    pub stop_mode: String,
    /// Every bot of the team, the lead first, with the roles it wears under the team's Framework.
    /// Empty when the team's Framework isn't one this build has or isn't available.
    pub hats: Vec<Hat>,
    /// Roles no bot of the team was made for; the lead covers them.
    pub missing_roles: Vec<MissingRole>,
}

fn member_ids(team: &Team) -> Vec<String> {
    let mut ids = vec![team.lead_kwant_id.clone()];
    for id in serde_json::from_str::<Vec<String>>(&team.member_kwants).unwrap_or_default() {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

/// Decorates teams with their Framework settings and hats, with one read of each kind.
#[allow(clippy::result_large_err)]
pub async fn views(state: &AppState, teams: Vec<Team>, settings: &HashMap<String, TeamFramework>) -> Result<Vec<TeamView>, Response> {
    let mut all_ids: Vec<String> = Vec::new();
    for t in &teams {
        for id in member_ids(t) {
            if !all_ids.contains(&id) {
                all_ids.push(id);
            }
        }
    }
    let titles: HashMap<String, String> = state.db.bot_titles(&all_ids).await.map_err(|_| internal())?.into_iter().collect();
    Ok(teams
        .into_iter()
        .map(|team| {
            let setting = settings.get(&team.id).cloned().unwrap_or_default();
            let (hats, missing_roles) = match methods::get(&setting.framework_id).filter(|m| m.available) {
                Some(method) => {
                    let members: Vec<(String, String)> =
                        member_ids(&team).into_iter().filter_map(|id| titles.get(&id).map(|t| (id, t.clone()))).collect();
                    methods::hats(method, &team.lead_kwant_id, &members)
                }
                None => (Vec::new(), Vec::new()),
            };
            TeamView { team, framework_id: setting.framework_id, stop_mode: setting.stop_mode, hats, missing_roles }
        })
        .collect())
}

/// One team, decorated.
#[allow(clippy::result_large_err)]
pub async fn view(state: &AppState, team: Team) -> Result<TeamView, Response> {
    let setting = state.db.team_framework(&team.id).await.map_err(|_| internal())?.unwrap_or_default();
    let settings = HashMap::from([(team.id.clone(), setting)]);
    Ok(views(state, vec![team], &settings).await?.pop().expect("one team in, one out"))
}

/// `GET /api/frameworks`: `[{id, name, available, best_for, steps, short_steps, roles,
/// files_line, source_line, cost_line}]`, kwant default first.
pub async fn list() -> Json<Vec<Card>> {
    Json(methods::builtin().iter().map(methods::Method::card).collect())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TeamFrameworkBody {
    pub framework_id: Option<String>,
    pub stop_mode: Option<String>,
}

/// `PUT /api/teams/:id/framework {framework_id?, stop_mode?}`: the person only. 400 with a plain
/// message for a Framework this build doesn't have (or that isn't available yet) and for a stop
/// choice that isn't one of the three; 404 for a team that isn't there.
pub async fn put_team(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>, body: axum::body::Bytes) -> Response {
    if let Err(r) = super::mcp_suggest::refuse_agent_tokens(&state, &headers, REFUSAL).await {
        return r;
    }
    let body: TeamFrameworkBody = match serde_json::from_slice(&body) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, &format!("Send {{\"framework_id\": \"kwant\"}} and/or {{\"stop_mode\": \"before_build\"}} ({e}).")),
    };
    let framework_id = body.framework_id.as_deref().map(str::trim);
    let stop_mode = body.stop_mode.as_deref().map(str::trim);
    if framework_id.is_none() && stop_mode.is_none() {
        return error(StatusCode::BAD_REQUEST, "Send a framework_id, a stop_mode, or both.");
    }
    if let Some(why) = framework_id.and_then(methods::refuse_id) {
        return error(StatusCode::BAD_REQUEST, &why);
    }
    if let Some(why) = stop_mode.and_then(methods::refuse_stop_mode) {
        return error(StatusCode::BAD_REQUEST, &why);
    }
    let previous = match state.db.set_team_framework(&id, framework_id, stop_mode).await {
        Ok(Some(p)) => p,
        Ok(None) => return error(StatusCode::NOT_FOUND, "no such team"),
        Err(_) => return internal(),
    };
    let team = match state.db.get_team(&id).await {
        Ok(Some(t)) => t,
        Ok(None) => return error(StatusCode::NOT_FOUND, "no such team"),
        Err(_) => return internal(),
    };
    match view(&state, team).await {
        Ok(v) => {
            let mut out = serde_json::to_value(v).unwrap_or(Value::Null);
            out["previous"] = json!({ "framework_id": previous.framework_id, "stop_mode": previous.stop_mode });
            Json(out).into_response()
        }
        Err(r) => r,
    }
}

fn space_json(space: &SpaceId, default_framework_id: &str) -> Value {
    json!({ "space_id": space.as_str(), "default_framework_id": default_framework_id })
}

/// `GET /api/spaces/:id/framework`: `{space_id, default_framework_id}`.
pub async fn get_space(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    let space = SpaceId::new(id.trim());
    match state.db.get_space(&space).await {
        Ok(Some(_)) => {}
        Ok(None) => return error(StatusCode::NOT_FOUND, "no such space"),
        Err(_) => return internal(),
    }
    match state.db.space_default_framework(&space).await {
        Ok(d) => Json(space_json(&space, &d)).into_response(),
        Err(_) => internal(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpaceFrameworkBody {
    pub default_framework_id: String,
}

/// `PUT /api/spaces/:id/framework {default_framework_id}`: the person only. New teams in the space
/// start on it; teams already made keep theirs.
pub async fn put_space(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>, body: axum::body::Bytes) -> Response {
    if let Err(r) = super::mcp_suggest::refuse_agent_tokens(&state, &headers, REFUSAL).await {
        return r;
    }
    let space = match active_space(&state, &id).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    let body: SpaceFrameworkBody = match serde_json::from_slice(&body) {
        Ok(b) => b,
        Err(e) => return error(StatusCode::BAD_REQUEST, &format!("Send {{\"default_framework_id\": \"kwant\"}} ({e}).")),
    };
    let framework_id = body.default_framework_id.trim();
    if let Some(why) = methods::refuse_id(framework_id) {
        return error(StatusCode::BAD_REQUEST, &why);
    }
    match state.db.set_space_default_framework(&space, framework_id).await {
        Ok(()) => Json(space_json(&space, framework_id)).into_response(),
        Err(_) => internal(),
    }
}
