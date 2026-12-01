use crate::error::{AppError, AppResult};
use crate::state::AppState;
use axum::extract::{Path, State};
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::FromRow;

pub fn settings_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(get_preferences).patch(update_preferences))
        .route("/opencode-config", get(get_opencode_config).put(update_opencode_config))
        .route("/agents-md", get(get_agents_md).put(update_agents_md))
        .route("/providers", get(list_providers))
        .route("/prompt-templates", get(list_prompt_templates).post(create_prompt_template))
        .route("/prompt-templates/{id}", delete(delete_prompt_template))
        .route("/session-pins", get(list_session_pins).post(pin_session))
        .route("/session-pins/{session_id}", delete(unpin_session))
        .route("/session-permission-modes/{session_id}", get(get_permission_mode).put(set_permission_mode))
        .route("/schedules", get(list_schedules).post(create_schedule))
        .route("/schedules/{id}", delete(delete_schedule))
        .route("/schedules/{id}/toggle", post(toggle_schedule))
}

async fn get_preferences(State(state): State<AppState>) -> AppResult<Json<serde_json::Value>> {
    let row: Option<String> =
        sqlx::query_scalar("SELECT preferences FROM user_preferences WHERE user_id = 'default' LIMIT 1")
            .fetch_optional(&state.db)
            .await?;

    let prefs = row
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .unwrap_or_else(|| json!({}));
    Ok(Json(json!({ "preferences": prefs })))
}

async fn update_preferences(
    State(state): State<AppState>,
    Json(payload): Json<serde_json::Value>,
) -> AppResult<Json<serde_json::Value>> {
    let now = Utc::now().timestamp_millis();
    let existing: Option<String> =
        sqlx::query_scalar("SELECT preferences FROM user_preferences WHERE user_id = 'default' LIMIT 1")
            .fetch_optional(&state.db)
            .await?;

    let mut merged = existing
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .unwrap_or_else(|| json!({}));

    if let (Some(base_obj), Some(patch_obj)) = (merged.as_object_mut(), payload.as_object()) {
        for (k, v) in patch_obj {
            base_obj.insert(k.clone(), v.clone());
        }
    }

    let serialized = serde_json::to_string(&merged).unwrap_or_else(|_| "{}".to_string());
    sqlx::query(
        "INSERT INTO user_preferences (user_id, preferences, updated_at)
         VALUES ('default', ?, ?)
         ON CONFLICT(user_id) DO UPDATE SET preferences = excluded.preferences, updated_at = excluded.updated_at",
    )
    .bind(&serialized)
    .bind(now)
    .execute(&state.db)
    .await?;

    Ok(Json(json!({ "preferences": merged })))
}

async fn get_opencode_config(State(state): State<AppState>) -> AppResult<Json<serde_json::Value>> {
    let cfg_path = state.config.config_path().join("opencode.json");
    if cfg_path.exists() {
        let raw = tokio::fs::read_to_string(&cfg_path)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap_or_else(|_| json!({}));
        return Ok(Json(json!({ "path": cfg_path.to_string_lossy(), "config": parsed })));
    }
    Ok(Json(json!({ "path": cfg_path.to_string_lossy(), "config": {} })))
}

async fn update_opencode_config(
    State(state): State<AppState>,
    Json(payload): Json<serde_json::Value>,
) -> AppResult<Json<serde_json::Value>> {
    let cfg_dir = state.config.config_path();
    tokio::fs::create_dir_all(&cfg_dir)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let cfg_path = cfg_dir.join("opencode.json");
    let formatted = serde_json::to_string_pretty(&payload)
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    tokio::fs::write(&cfg_path, formatted.as_bytes())
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(json!({ "success": true, "config": payload })))
}

async fn get_agents_md(State(state): State<AppState>) -> AppResult<Json<serde_json::Value>> {
    let path = state.config.config_path().join("AGENTS.md");
    let content = if path.exists() {
        tokio::fs::read_to_string(&path).await.unwrap_or_default()
    } else {
        String::new()
    };
    Ok(Json(json!({ "content": content })))
}

#[derive(Deserialize)]
struct AgentsMdPayload {
    content: String,
}

async fn update_agents_md(
    State(state): State<AppState>,
    Json(payload): Json<AgentsMdPayload>,
) -> AppResult<Json<serde_json::Value>> {
    let cfg_dir = state.config.config_path();
    tokio::fs::create_dir_all(&cfg_dir)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let path = cfg_dir.join("AGENTS.md");
    tokio::fs::write(&path, payload.content.as_bytes())
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(json!({ "success": true })))
}

async fn list_providers(State(state): State<AppState>) -> AppResult<Json<serde_json::Value>> {
    let url = format!("{}/provider", state.config.opencode_base_url());
    match state.http.get(&url).send().await {
        Ok(resp) if resp.status().is_success() => {
            let val = resp.json::<serde_json::Value>().await.unwrap_or_else(|_| json!({}));
            Ok(Json(val))
        }
        _ => Ok(Json(json!({ "all": [], "connected": [] }))),
    }
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct PromptTemplate {
    id: i64,
    name: String,
    description: Option<String>,
    prompt: String,
    category: Option<String>,
    created_at: i64,
    updated_at: i64,
}

async fn list_prompt_templates(State(state): State<AppState>) -> AppResult<Json<Vec<PromptTemplate>>> {
    let rows = sqlx::query_as::<_, PromptTemplate>("SELECT * FROM prompt_templates ORDER BY id DESC")
        .fetch_all(&state.db)
        .await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
struct CreatePromptTemplate {
    name: String,
    description: Option<String>,
    prompt: String,
    category: Option<String>,
}

async fn create_prompt_template(
    State(state): State<AppState>,
    Json(payload): Json<CreatePromptTemplate>,
) -> AppResult<Json<serde_json::Value>> {
    let now = Utc::now().timestamp_millis();
    let res = sqlx::query(
        "INSERT INTO prompt_templates (name, description, prompt, category, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(&payload.name)
    .bind(&payload.description)
    .bind(&payload.prompt)
    .bind(&payload.category)
    .bind(now)
    .bind(now)
    .execute(&state.db)
    .await?;
    Ok(Json(json!({ "id": res.last_insert_rowid() })))
}

async fn delete_prompt_template(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    sqlx::query("DELETE FROM prompt_templates WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "success": true })))
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct SessionPin {
    session_id: String,
    directory: String,
    pinned_at: i64,
}

async fn list_session_pins(State(state): State<AppState>) -> AppResult<Json<Vec<SessionPin>>> {
    let pins = sqlx::query_as::<_, SessionPin>(
        "SELECT session_id, directory, pinned_at FROM session_pins ORDER BY pinned_at DESC",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(pins))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PinPayload {
    session_id: String,
    directory: String,
}

async fn pin_session(
    State(state): State<AppState>,
    Json(payload): Json<PinPayload>,
) -> AppResult<Json<serde_json::Value>> {
    let now = Utc::now().timestamp_millis();
    sqlx::query(
        "INSERT OR REPLACE INTO session_pins (session_id, directory, pinned_at) VALUES (?, ?, ?)",
    )
    .bind(&payload.session_id)
    .bind(&payload.directory)
    .bind(now)
    .execute(&state.db)
    .await?;
    Ok(Json(json!({ "success": true })))
}

async fn unpin_session(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
) -> AppResult<Json<serde_json::Value>> {
    sqlx::query("DELETE FROM session_pins WHERE session_id = ?")
        .bind(&session_id)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "success": true })))
}

async fn get_permission_mode(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
) -> AppResult<Json<serde_json::Value>> {
    let mode: Option<String> = sqlx::query_scalar(
        "SELECT mode FROM session_permission_modes WHERE session_id = ?",
    )
    .bind(&session_id)
    .fetch_optional(&state.db)
    .await?;
    Ok(Json(json!({ "mode": mode.unwrap_or_else(|| "ask".to_string()) })))
}

#[derive(Deserialize)]
struct ModePayload {
    mode: String,
}

async fn set_permission_mode(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
    Json(payload): Json<ModePayload>,
) -> AppResult<Json<serde_json::Value>> {
    if payload.mode != "ask" && payload.mode != "auto" {
        return Err(AppError::BadRequest("mode must be 'ask' or 'auto'".to_string()));
    }
    let now = Utc::now().timestamp_millis();
    sqlx::query(
        "INSERT OR REPLACE INTO session_permission_modes (session_id, mode, updated_at) VALUES (?, ?, ?)",
    )
    .bind(&session_id)
    .bind(&payload.mode)
    .bind(now)
    .execute(&state.db)
    .await?;
    Ok(Json(json!({ "success": true, "mode": payload.mode })))
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct ScheduleJob {
    id: i64,
    repo_id: i64,
    name: String,
    description: Option<String>,
    enabled: bool,
    interval_minutes: Option<i64>,
    schedule_mode: String,
    cron_expression: Option<String>,
    prompt: String,
    model: Option<String>,
    last_run_at: Option<i64>,
    next_run_at: Option<i64>,
}

async fn list_schedules(State(state): State<AppState>) -> AppResult<Json<Vec<ScheduleJob>>> {
    let jobs = sqlx::query_as::<_, ScheduleJob>(
        "SELECT id, repo_id, name, description, enabled, interval_minutes, schedule_mode, cron_expression, prompt, model, last_run_at, next_run_at
         FROM schedule_jobs ORDER BY id DESC",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(jobs))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateSchedulePayload {
    repo_id: i64,
    name: String,
    description: Option<String>,
    interval_minutes: Option<i64>,
    cron_expression: Option<String>,
    prompt: String,
    model: Option<String>,
}

async fn create_schedule(
    State(state): State<AppState>,
    Json(payload): Json<CreateSchedulePayload>,
) -> AppResult<Json<serde_json::Value>> {
    let now = Utc::now().timestamp_millis();
    let mode = if payload.cron_expression.is_some() {
        "cron"
    } else {
        "interval"
    };
    let next_run = payload.interval_minutes.map(|m| now + m * 60_000);
    let res = sqlx::query(
        "INSERT INTO schedule_jobs (repo_id, name, description, enabled, interval_minutes, schedule_mode, cron_expression, prompt, model, created_at, updated_at, next_run_at)
         VALUES (?, ?, ?, 1, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(payload.repo_id)
    .bind(&payload.name)
    .bind(&payload.description)
    .bind(payload.interval_minutes)
    .bind(mode)
    .bind(&payload.cron_expression)
    .bind(&payload.prompt)
    .bind(&payload.model)
    .bind(now)
    .bind(now)
    .bind(next_run)
    .execute(&state.db)
    .await?;
    Ok(Json(json!({ "id": res.last_insert_rowid() })))
}

async fn delete_schedule(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    sqlx::query("DELETE FROM schedule_jobs WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "success": true })))
}

async fn toggle_schedule(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    let now = Utc::now().timestamp_millis();
    sqlx::query("UPDATE schedule_jobs SET enabled = NOT enabled, updated_at = ? WHERE id = ?")
        .bind(now)
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "success": true })))
}
