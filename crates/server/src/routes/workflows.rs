use crate::error::{AppError, AppResult};
use crate::opencode::call_opencode_json;
use crate::routes::repos::fetch_repo_model;
use crate::routes::settings::load_merged_preferences;
use crate::state::AppState;
use axum::body::Body;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::Response;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::Utc;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{Row, SqlitePool};
use std::collections::VecDeque;
use std::path::PathBuf;
use tokio::sync::Mutex;
use uuid::Uuid;

// === LOG RING BUFFER ===

pub struct LogRingBuffer {
    instance_id: String,
    capacity: usize,
    inner: Mutex<LogInner>,
}

struct LogInner {
    next_seq: u64,
    dropped: u64,
    entries: VecDeque<Value>,
}

impl LogRingBuffer {
    pub fn new(capacity: usize) -> Self {
        Self {
            instance_id: Uuid::new_v4().to_string(),
            capacity,
            inner: Mutex::new(LogInner {
                next_seq: 1,
                dropped: 0,
                entries: VecDeque::with_capacity(capacity),
            }),
        }
    }

    pub async fn push(&self, level: &str, source: &str, message: impl Into<String>) {
        let mut g = self.inner.lock().await;
        let seq = g.next_seq;
        g.next_seq += 1;
        if g.entries.len() >= self.capacity {
            g.entries.pop_front();
            g.dropped += 1;
        }
        g.entries.push_back(json!({
            "seq": seq,
            "timestamp": Utc::now().to_rfc3339(),
            "level": level,
            "source": source,
            "message": message.into(),
        }));
    }

    pub async fn query(
        &self,
        after_seq: Option<u64>,
        limit: Option<usize>,
        level: Option<&str>,
        source: Option<&str>,
    ) -> Value {
        let g = self.inner.lock().await;
        let min_rank = level.map(severity_rank).unwrap_or(0);
        let lim = limit.unwrap_or(200).min(self.capacity);
        let after = after_seq.unwrap_or(0);

        let filtered: Vec<Value> = g
            .entries
            .iter()
            .filter(|e| {
                let seq = e.get("seq").and_then(|s| s.as_u64()).unwrap_or(0);
                if seq <= after {
                    return false;
                }
                if let Some(src) = source {
                    if e.get("source").and_then(|s| s.as_str()) != Some(src) {
                        return false;
                    }
                }
                let lvl = e.get("level").and_then(|s| s.as_str()).unwrap_or("info");
                severity_rank(lvl) >= min_rank
            })
            .rev()
            .take(lim)
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();

        let oldest_seq = g
            .entries
            .front()
            .and_then(|e| e.get("seq").and_then(|s| s.as_u64()))
            .unwrap_or(0);
        let latest_seq = g
            .entries
            .back()
            .and_then(|e| e.get("seq").and_then(|s| s.as_u64()))
            .unwrap_or(0);

        json!({
            "entries": filtered,
            "instanceId": self.instance_id,
            "latestSeq": latest_seq,
            "oldestSeq": oldest_seq,
            "dropped": g.dropped,
            "capacity": self.capacity,
        })
    }
}

fn severity_rank(lvl: &str) -> u8 {
    match lvl {
        "debug" => 0,
        "info" => 1,
        "warn" => 2,
        "error" => 3,
        _ => 1,
    }
}

// === ROUTE REGISTRATION ===

pub fn global_schedule_routes() -> Router<AppState> {
    Router::new()
        .route("/all", get(list_all_schedules))
        .route("/all/runs", get(list_all_schedule_runs))
        .route("/all/runs/unread", get(list_unread_schedule_runs))
        .route("/all/runs/viewed", post(mark_all_runs_viewed))
        .route("/all/runs/{run_id}/viewed", post(mark_run_viewed))
}

pub fn repo_schedule_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/{id}/schedules",
            get(list_repo_schedules).post(create_repo_schedule),
        )
        .route(
            "/{id}/schedules/{job_id}",
            get(get_repo_schedule)
                .patch(update_repo_schedule)
                .delete(delete_repo_schedule),
        )
        .route(
            "/{id}/schedules/{job_id}/worktrees",
            get(list_schedule_worktrees).delete(delete_schedule_worktrees),
        )
        .route("/{id}/schedules/{job_id}/run", post(trigger_schedule_run))
        .route(
            "/{id}/schedules/{job_id}/runs",
            get(list_job_runs).delete(clear_job_runs),
        )
        .route(
            "/{id}/schedules/{job_id}/runs/{run_id}",
            get(get_job_run).delete(delete_job_run),
        )
        .route(
            "/{id}/schedules/{job_id}/runs/{run_id}/cancel",
            post(cancel_job_run),
        )
}

pub fn prompt_template_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list_templates).post(create_template))
        .route(
            "/{id}",
            get(get_template)
                .patch(update_template)
                .delete(delete_template),
        )
}

pub fn session_pin_routes() -> Router<AppState> {
    Router::new().route("/", get(list_pins).put(put_pin))
}

pub fn session_permission_mode_routes() -> Router<AppState> {
    Router::new().route(
        "/{session_id}",
        get(get_permission_mode).put(set_permission_mode),
    )
}

pub fn session_goal_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(get_session_goal).post(create_session_goal))
        .route("/{id}/pause", post(pause_session_goal))
        .route("/{id}/resume", post(resume_session_goal))
        .route("/{id}/cancel", post(cancel_session_goal))
}

pub fn multi_run_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list_multi_runs).post(create_multi_run))
        .route(
            "/{id}/entries/{entry_id}/discard",
            post(discard_multi_run_entry),
        )
        .route("/{id}/fusions", post(create_multi_run_fusion))
}

pub fn change_walkthrough_routes() -> Router<AppState> {
    Router::new().route(
        "/{session_id}",
        get(get_walkthrough)
            .post(generate_walkthrough)
            .delete(delete_walkthrough),
    )
}

pub fn notification_routes() -> Router<AppState> {
    Router::new()
        .route("/vapid-public-key", get(get_vapid_key))
        .route(
            "/subscribe",
            post(subscribe_push).delete(unsubscribe_push),
        )
        .route("/subscriptions", get(list_push_subscriptions))
        .route("/subscriptions/{id}", delete(delete_push_subscription))
        .route("/test", post(test_push))
}

pub fn log_routes() -> Router<AppState> {
    Router::new().route("/", get(get_logs))
}

pub fn preview_routes() -> Router<AppState> {
    Router::new()
        .route("/ports", get(list_preview_ports))
        .route("/sessions", post(create_preview_session))
}

pub fn tts_routes() -> Router<AppState> {
    Router::new()
        .route("/synthesize", post(tts_synthesize))
        .route("/models", get(tts_models))
        .route("/voices", get(tts_voices))
        .route("/status", get(tts_status))
        .route("/cache", delete(tts_clear_cache))
}

pub fn stt_routes() -> Router<AppState> {
    Router::new()
        .route("/transcribe", post(stt_transcribe))
        .route("/models", get(stt_models))
        .route("/status", get(stt_status))
}

// === SCHEDULES IMPLEMENTATION ===

fn opencode_data_ref(val: &Value) -> &Value {
    val.get("data").unwrap_or(val)
}

fn row_to_schedule_job(r: &sqlx::sqlite::SqliteRow) -> AppResult<Value> {
    let skill_raw: Option<String> = r.try_get("skill_metadata").ok().flatten();
    let perm_raw: Option<String> = r.try_get("permission_config").ok().flatten();
    let mcp_raw: Option<String> = r.try_get("mcp_servers").ok().flatten();

    Ok(json!({
        "id": r.try_get::<i64, _>("id")?,
        "repoId": r.try_get::<i64, _>("repo_id")?,
        "name": r.try_get::<String, _>("name")?,
        "description": r.try_get::<Option<String>, _>("description").ok().flatten(),
        "enabled": r.try_get::<bool, _>("enabled").unwrap_or(true),
        "scheduleMode": r.try_get::<String, _>("schedule_mode").unwrap_or_else(|_| "interval".to_string()),
        "intervalMinutes": r.try_get::<Option<i64>, _>("interval_minutes").ok().flatten(),
        "cronExpression": r.try_get::<Option<String>, _>("cron_expression").ok().flatten(),
        "timezone": r.try_get::<Option<String>, _>("timezone").ok().flatten(),
        "agentSlug": r.try_get::<Option<String>, _>("agent_slug").ok().flatten(),
        "prompt": r.try_get::<String, _>("prompt")?,
        "model": r.try_get::<Option<String>, _>("model").ok().flatten(),
        "skillMetadata": skill_raw.and_then(|s| serde_json::from_str::<Value>(&s).ok()),
        "permissionConfig": perm_raw.and_then(|s| serde_json::from_str::<Value>(&s).ok()),
        "mcpServers": mcp_raw.and_then(|s| serde_json::from_str::<Value>(&s).ok()).unwrap_or_else(|| json!([])),
        "branch": r.try_get::<Option<String>, _>("branch").ok().flatten(),
        "workspaceMode": r.try_get::<String, _>("workspace_mode").unwrap_or_else(|_| "worktree".to_string()),
        "createdAt": r.try_get::<i64, _>("created_at").unwrap_or(0),
        "updatedAt": r.try_get::<i64, _>("updated_at").unwrap_or(0),
        "lastRunAt": r.try_get::<Option<i64>, _>("last_run_at").ok().flatten(),
        "nextRunAt": r.try_get::<Option<i64>, _>("next_run_at").ok().flatten(),
    }))
}

fn row_to_schedule_run(r: &sqlx::sqlite::SqliteRow) -> AppResult<Value> {
    Ok(json!({
        "id": r.try_get::<i64, _>("id")?,
        "jobId": r.try_get::<i64, _>("job_id")?,
        "repoId": r.try_get::<i64, _>("repo_id")?,
        "triggerSource": r.try_get::<String, _>("trigger_source")?,
        "status": r.try_get::<String, _>("status")?,
        "startedAt": r.try_get::<i64, _>("started_at")?,
        "finishedAt": r.try_get::<Option<i64>, _>("finished_at").ok().flatten(),
        "viewedAt": r.try_get::<Option<i64>, _>("viewed_at").ok().flatten(),
        "createdAt": r.try_get::<i64, _>("created_at")?,
        "sessionId": r.try_get::<Option<String>, _>("session_id").ok().flatten(),
        "sessionTitle": r.try_get::<Option<String>, _>("session_title").ok().flatten(),
        "logText": r.try_get::<Option<String>, _>("log_text").ok().flatten(),
        "responseText": r.try_get::<Option<String>, _>("response_text").ok().flatten(),
        "errorText": r.try_get::<Option<String>, _>("error_text").ok().flatten(),
        "runBranch": r.try_get::<Option<String>, _>("run_branch").ok().flatten(),
        "commitHash": r.try_get::<Option<String>, _>("commit_hash").ok().flatten(),
        "worktreePath": r.try_get::<Option<String>, _>("worktree_path").ok().flatten(),
    }))
}

async fn list_all_schedules(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let rows = sqlx::query(
        "SELECT j.*, r.name as repo_name, r.local_path as repo_path, r.repo_url as repo_url
         FROM schedule_jobs j
         JOIN repos r ON r.id = j.repo_id
         ORDER BY j.id DESC",
    )
    .fetch_all(&state.db)
    .await?;

    let mut jobs = Vec::with_capacity(rows.len());
    for r in rows {
        let mut j = row_to_schedule_job(&r)?;
        let job_id = j["id"].as_i64().unwrap_or(0);
        let rpath: String = r.try_get("repo_path").unwrap_or_default();
        let rname: String = r
            .try_get::<Option<String>, _>("repo_name")
            .ok()
            .flatten()
            .unwrap_or_else(|| rpath.clone());
        let rurl: String = r
            .try_get::<Option<String>, _>("repo_url")
            .ok()
            .flatten()
            .unwrap_or_default();

        let last_run_row = sqlx::query(
            "SELECT id, status, started_at, finished_at, viewed_at, response_text, error_text
             FROM schedule_runs WHERE job_id = ? ORDER BY started_at DESC LIMIT 1",
        )
        .bind(job_id)
        .fetch_optional(&state.db)
        .await?;

        let last_run = last_run_row.map(|lr| {
            let preview = lr
                .try_get::<Option<String>, _>("response_text")
                .ok()
                .flatten()
                .or_else(|| lr.try_get::<Option<String>, _>("error_text").ok().flatten())
                .map(|s| s.chars().take(160).collect::<String>());
            json!({
                "id": lr.try_get::<i64, _>("id").unwrap_or(0),
                "status": lr.try_get::<String, _>("status").unwrap_or_default(),
                "startedAt": lr.try_get::<i64, _>("started_at").unwrap_or(0),
                "finishedAt": lr.try_get::<Option<i64>, _>("finished_at").ok().flatten(),
                "viewedAt": lr.try_get::<Option<i64>, _>("viewed_at").ok().flatten(),
                "preview": preview,
            })
        });

        j["repoName"] = json!(rname);
        j["repoPath"] = json!(rpath);
        j["repoUrl"] = json!(rurl);
        j["lastRun"] = last_run.unwrap_or(Value::Null);
        j["retainedWorktreeCount"] = json!(0);
        jobs.push(j);
    }

    Ok(Json(json!({ "jobs": jobs })))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct AllRunsQuery {
    limit: Option<i64>,
    offset: Option<i64>,
    status: Option<String>,
    repo_id: Option<i64>,
    job_id: Option<i64>,
}

async fn list_all_schedule_runs(
    State(state): State<AppState>,
    Query(q): Query<AllRunsQuery>,
) -> AppResult<Json<Value>> {
    let limit = q.limit.unwrap_or(20).clamp(1, 100);
    let offset = q.offset.unwrap_or(0).max(0);
    let rows = sqlx::query(
        "SELECT sr.*, sj.name as job_name, r.name as repo_name, r.local_path as repo_path
         FROM schedule_runs sr
         JOIN schedule_jobs sj ON sj.id = sr.job_id
         JOIN repos r ON r.id = sr.repo_id
         WHERE (? IS NULL OR sr.status = ?)
           AND (? IS NULL OR sr.repo_id = ?)
           AND (? IS NULL OR sr.job_id = ?)
         ORDER BY sr.started_at DESC
         LIMIT ? OFFSET ?",
    )
    .bind(&q.status)
    .bind(&q.status)
    .bind(q.repo_id)
    .bind(q.repo_id)
    .bind(q.job_id)
    .bind(q.job_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(&state.db)
    .await?;

    let mut runs = Vec::with_capacity(rows.len());
    for r in rows {
        let mut run = row_to_schedule_run(&r)?;
        let rpath: String = r.try_get("repo_path").unwrap_or_default();
        run["jobName"] = json!(r.try_get::<String, _>("job_name").unwrap_or_default());
        run["repoName"] = json!(r
            .try_get::<Option<String>, _>("repo_name")
            .ok()
            .flatten()
            .unwrap_or_else(|| rpath.clone()));
        run["repoPath"] = json!(rpath);
        runs.push(run);
    }
    Ok(Json(json!({ "runs": runs })))
}

async fn list_unread_schedule_runs(
    State(state): State<AppState>,
    Query(q): Query<AllRunsQuery>,
) -> AppResult<Json<Value>> {
    let limit = q.limit.unwrap_or(20).clamp(1, 100);
    let rows = sqlx::query(
        "SELECT sr.*, sj.name as job_name, r.name as repo_name, r.local_path as repo_path
         FROM schedule_runs sr
         JOIN schedule_jobs sj ON sj.id = sr.job_id
         JOIN repos r ON r.id = sr.repo_id
         WHERE sr.finished_at IS NOT NULL AND sr.viewed_at IS NULL
         ORDER BY sr.finished_at DESC
         LIMIT ?",
    )
    .bind(limit)
    .fetch_all(&state.db)
    .await?;

    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM schedule_runs WHERE finished_at IS NOT NULL AND viewed_at IS NULL",
    )
    .fetch_one(&state.db)
    .await?;
    let failed: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM schedule_runs WHERE finished_at IS NOT NULL AND viewed_at IS NULL AND status = 'failed'",
    )
    .fetch_one(&state.db)
    .await?;

    let mut runs = Vec::with_capacity(rows.len());
    for r in rows {
        let mut run = row_to_schedule_run(&r)?;
        let rpath: String = r.try_get("repo_path").unwrap_or_default();
        let preview = run["responseText"]
            .as_str()
            .or_else(|| run["errorText"].as_str())
            .map(|s| s.chars().take(160).collect::<String>());
        run["jobName"] = json!(r.try_get::<String, _>("job_name").unwrap_or_default());
        run["repoName"] = json!(r
            .try_get::<Option<String>, _>("repo_name")
            .ok()
            .flatten()
            .unwrap_or_else(|| rpath.clone()));
        run["repoPath"] = json!(rpath);
        run["preview"] = json!(preview);
        runs.push(run);
    }

    Ok(Json(json!({
        "runs": runs,
        "total": total,
        "failed": failed,
    })))
}

async fn mark_all_runs_viewed(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let now = Utc::now().timestamp_millis();
    let res = sqlx::query(
        "UPDATE schedule_runs SET viewed_at = ? WHERE finished_at IS NOT NULL AND viewed_at IS NULL",
    )
    .bind(now)
    .execute(&state.db)
    .await?;
    Ok(Json(json!({ "updated": res.rows_affected() })))
}

async fn mark_run_viewed(
    State(state): State<AppState>,
    Path(run_id): Path<i64>,
) -> AppResult<Json<Value>> {
    let now = Utc::now().timestamp_millis();
    let res = sqlx::query(
        "UPDATE schedule_runs SET viewed_at = ? WHERE id = ? AND viewed_at IS NULL",
    )
    .bind(now)
    .bind(run_id)
    .execute(&state.db)
    .await?;
    Ok(Json(json!({ "updated": res.rows_affected() > 0 })))
}

async fn list_repo_schedules(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let rows = sqlx::query("SELECT * FROM schedule_jobs WHERE repo_id = ? ORDER BY id DESC")
        .bind(id)
        .fetch_all(&state.db)
        .await?;
    let mut jobs = Vec::with_capacity(rows.len());
    for r in rows {
        jobs.push(row_to_schedule_job(&r)?);
    }
    Ok(Json(json!({ "jobs": jobs })))
}

async fn create_repo_schedule(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let _ = fetch_repo_model(&state, id).await?;
    let now = Utc::now().timestamp_millis();
    let name = body
        .get("name")
        .and_then(|s| s.as_str())
        .ok_or_else(|| AppError::BadRequest("name is required".to_string()))?;
    let prompt = body
        .get("prompt")
        .and_then(|s| s.as_str())
        .ok_or_else(|| AppError::BadRequest("prompt is required".to_string()))?;
    let schedule_mode = body
        .get("scheduleMode")
        .and_then(|s| s.as_str())
        .unwrap_or("interval");
    let interval_minutes = body.get("intervalMinutes").and_then(|n| n.as_i64());
    let next_run_at = interval_minutes.map(|m| now + m * 60_000);

    let res = sqlx::query(
        "INSERT INTO schedule_jobs (repo_id, name, description, enabled, interval_minutes, schedule_mode, cron_expression, timezone, agent_slug, prompt, model, skill_metadata, permission_config, mcp_servers, branch, workspace_mode, created_at, updated_at, next_run_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(name)
    .bind(body.get("description").and_then(|s| s.as_str()))
    .bind(body.get("enabled").and_then(|b| b.as_bool()).unwrap_or(true))
    .bind(interval_minutes)
    .bind(schedule_mode)
    .bind(body.get("cronExpression").and_then(|s| s.as_str()))
    .bind(body.get("timezone").and_then(|s| s.as_str()))
    .bind(body.get("agentSlug").and_then(|s| s.as_str()))
    .bind(prompt)
    .bind(body.get("model").and_then(|s| s.as_str()))
    .bind(body.get("skillMetadata").map(|v| v.to_string()))
    .bind(body.get("permissionConfig").map(|v| v.to_string()))
    .bind(body.get("mcpServers").map(|v| v.to_string()))
    .bind(body.get("branch").and_then(|s| s.as_str()))
    .bind(body.get("workspaceMode").and_then(|s| s.as_str()).unwrap_or("worktree"))
    .bind(now)
    .bind(now)
    .bind(next_run_at)
    .execute(&state.db)
    .await?;

    let row = sqlx::query("SELECT * FROM schedule_jobs WHERE id = ?")
        .bind(res.last_insert_rowid())
        .fetch_one(&state.db)
        .await?;
    Ok((StatusCode::CREATED, Json(json!({ "job": row_to_schedule_job(&row)? }))))
}

async fn get_repo_schedule(
    State(state): State<AppState>,
    Path((id, job_id)): Path<(i64, i64)>,
) -> AppResult<Json<Value>> {
    let row = sqlx::query("SELECT * FROM schedule_jobs WHERE id = ? AND repo_id = ?")
        .bind(job_id)
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Schedule not found".to_string()))?;
    Ok(Json(json!({ "job": row_to_schedule_job(&row)? })))
}

async fn update_repo_schedule(
    State(state): State<AppState>,
    Path((id, job_id)): Path<(i64, i64)>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let existing = sqlx::query("SELECT * FROM schedule_jobs WHERE id = ? AND repo_id = ?")
        .bind(job_id)
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Schedule not found".to_string()))?;

    let now = Utc::now().timestamp_millis();
    let get_str = |key: &str, col: &str| -> Option<String> {
        body.get(key)
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .or_else(|| existing.try_get::<Option<String>, _>(col).ok().flatten())
    };
    let get_bool = |key: &str, col: &str, default: bool| -> bool {
        body.get(key)
            .and_then(|v| v.as_bool())
            .or_else(|| existing.try_get::<bool, _>(col).ok())
            .unwrap_or(default)
    };
    let get_i64 = |key: &str, col: &str| -> Option<i64> {
        body.get(key)
            .and_then(|v| v.as_i64())
            .or_else(|| existing.try_get::<Option<i64>, _>(col).ok().flatten())
    };
    let get_json_str = |key: &str, col: &str| -> Option<String> {
        body.get(key)
            .filter(|v| !v.is_null())
            .map(|v| v.to_string())
            .or_else(|| existing.try_get::<Option<String>, _>(col).ok().flatten())
    };

    let name = get_str("name", "name").unwrap_or_default();
    let prompt = get_str("prompt", "prompt").unwrap_or_default();
    let description = get_str("description", "description");
    let enabled = get_bool("enabled", "enabled", true);
    let schedule_mode = get_str("scheduleMode", "schedule_mode")
        .unwrap_or_else(|| "interval".to_string());
    let interval = get_i64("intervalMinutes", "interval_minutes").or_else(|| {
        body.get("intervalMinutes").and_then(|v| v.as_i64())
    });
    let cron_expression = get_str("cronExpression", "cron_expression");
    let timezone = get_str("timezone", "timezone");
    let agent_slug = get_str("agentSlug", "agent_slug");
    let model = get_str("model", "model");
    let skill_metadata = get_json_str("skillMetadata", "skill_metadata");
    let permission_config = get_json_str("permissionConfig", "permission_config");
    let mcp_servers = get_json_str("mcpServers", "mcp_servers");
    let branch = get_str("branch", "branch");
    let workspace_mode = get_str("workspaceMode", "workspace_mode")
        .unwrap_or_else(|| "worktree".to_string());
    let next_run_at = if schedule_mode == "interval" {
        interval.map(|m| now + m * 60_000)
    } else {
        existing.try_get::<Option<i64>, _>("next_run_at").ok().flatten()
    };

    sqlx::query(
        "UPDATE schedule_jobs SET name = ?, description = ?, prompt = ?, enabled = ?, schedule_mode = ?, interval_minutes = ?, cron_expression = ?, timezone = ?, agent_slug = ?, model = ?, skill_metadata = ?, permission_config = ?, mcp_servers = ?, branch = ?, workspace_mode = ?, next_run_at = ?, updated_at = ? WHERE id = ? AND repo_id = ?",
    )
    .bind(name)
    .bind(description)
    .bind(prompt)
    .bind(enabled)
    .bind(schedule_mode)
    .bind(interval)
    .bind(cron_expression)
    .bind(timezone)
    .bind(agent_slug)
    .bind(model)
    .bind(skill_metadata)
    .bind(permission_config)
    .bind(mcp_servers)
    .bind(branch)
    .bind(workspace_mode)
    .bind(next_run_at)
    .bind(now)
    .bind(job_id)
    .bind(id)
    .execute(&state.db)
    .await?;

    get_repo_schedule(State(state), Path((id, job_id))).await
}

async fn delete_repo_schedule(
    State(state): State<AppState>,
    Path((id, job_id)): Path<(i64, i64)>,
) -> AppResult<Json<Value>> {
    sqlx::query("DELETE FROM schedule_jobs WHERE id = ? AND repo_id = ?")
        .bind(job_id)
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "success": true })))
}

async fn list_schedule_worktrees() -> Json<Value> {
    Json(json!({ "worktrees": [] }))
}

async fn delete_schedule_worktrees() -> Json<Value> {
    Json(json!({ "removed": 0 }))
}

async fn trigger_schedule_run(
    State(state): State<AppState>,
    Path((id, job_id)): Path<(i64, i64)>,
) -> AppResult<Json<Value>> {
    let repo = fetch_repo_model(&state, id).await?;
    let job_row = sqlx::query("SELECT * FROM schedule_jobs WHERE id = ? AND repo_id = ?")
        .bind(job_id)
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Schedule not found".to_string()))?;

    let job_name: String = job_row.try_get("name")?;
    let prompt: String = job_row.try_get("prompt")?;
    let now = Utc::now().timestamp_millis();

    let sess = call_opencode_json(
        &state,
        Method::POST,
        "/api/session",
        Some(json!({ "title": format!("[Schedule] {job_name}"), "location": { "directory": repo.full_path } })),
    )
    .await
    .ok();
    let sess_id = sess.as_ref().and_then(|v| {
        opencode_data_ref(v)
            .get("id")
            .and_then(|s| s.as_str())
            .map(str::to_string)
    });

    if let Some(ref sid) = sess_id {
        let _ = call_opencode_json(
            &state,
            Method::POST,
            &format!("/api/session/{sid}/prompt_async"),
            Some(json!({ "parts": [{ "type": "text", "text": prompt }], "location": { "directory": repo.full_path } })),
        )
        .await;
    }

    let res = sqlx::query(
        "INSERT INTO schedule_runs (job_id, repo_id, trigger_source, status, started_at, created_at, session_id, session_title)
         VALUES (?, ?, 'manual', 'running', ?, ?, ?, ?)",
    )
    .bind(job_id)
    .bind(id)
    .bind(now)
    .bind(now)
    .bind(&sess_id)
    .bind(format!("[Schedule] {job_name}"))
    .execute(&state.db)
    .await?;

    let row = sqlx::query("SELECT * FROM schedule_runs WHERE id = ?")
        .bind(res.last_insert_rowid())
        .fetch_one(&state.db)
        .await?;
    Ok(Json(json!({ "run": row_to_schedule_run(&row)? })))
}

async fn list_job_runs(
    State(state): State<AppState>,
    Path((id, job_id)): Path<(i64, i64)>,
) -> AppResult<Json<Value>> {
    let rows = sqlx::query(
        "SELECT * FROM schedule_runs WHERE job_id = ? AND repo_id = ? ORDER BY started_at DESC LIMIT 50",
    )
    .bind(job_id)
    .bind(id)
    .fetch_all(&state.db)
    .await?;
    let mut runs = Vec::with_capacity(rows.len());
    for r in rows {
        runs.push(row_to_schedule_run(&r)?);
    }
    Ok(Json(json!({ "runs": runs })))
}

async fn get_job_run(
    State(state): State<AppState>,
    Path((id, job_id, run_id)): Path<(i64, i64, i64)>,
) -> AppResult<Json<Value>> {
    let row = sqlx::query(
        "SELECT * FROM schedule_runs WHERE id = ? AND job_id = ? AND repo_id = ?",
    )
    .bind(run_id)
    .bind(job_id)
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Schedule run not found".to_string()))?;
    Ok(Json(json!({ "run": row_to_schedule_run(&row)? })))
}

async fn cancel_job_run(
    State(state): State<AppState>,
    Path((id, job_id, run_id)): Path<(i64, i64, i64)>,
) -> AppResult<Json<Value>> {
    let now = Utc::now().timestamp_millis();
    sqlx::query(
        "UPDATE schedule_runs SET status = 'cancelled', finished_at = ? WHERE id = ? AND job_id = ? AND repo_id = ?",
    )
    .bind(now)
    .bind(run_id)
    .bind(job_id)
    .bind(id)
    .execute(&state.db)
    .await?;
    get_job_run(State(state), Path((id, job_id, run_id))).await
}

async fn clear_job_runs(
    State(state): State<AppState>,
    Path((id, job_id)): Path<(i64, i64)>,
) -> AppResult<Json<Value>> {
    let res = sqlx::query("DELETE FROM schedule_runs WHERE job_id = ? AND repo_id = ?")
        .bind(job_id)
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "cleared": res.rows_affected() })))
}

async fn delete_job_run(
    State(state): State<AppState>,
    Path((id, job_id, run_id)): Path<(i64, i64, i64)>,
) -> AppResult<Json<Value>> {
    sqlx::query("DELETE FROM schedule_runs WHERE id = ? AND job_id = ? AND repo_id = ?")
        .bind(run_id)
        .bind(job_id)
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "success": true })))
}

// === PROMPT TEMPLATES ===

fn row_to_template(r: &sqlx::sqlite::SqliteRow) -> AppResult<Value> {
    Ok(json!({
        "id": r.try_get::<i64, _>("id")?,
        "title": r.try_get::<String, _>("title")?,
        "category": r.try_get::<String, _>("category")?,
        "cadenceHint": r.try_get::<String, _>("cadence_hint")?,
        "suggestedName": r.try_get::<String, _>("suggested_name")?,
        "suggestedDescription": r.try_get::<String, _>("suggested_description").unwrap_or_default(),
        "description": r.try_get::<String, _>("description").unwrap_or_default(),
        "prompt": r.try_get::<String, _>("prompt")?,
        "createdAt": r.try_get::<i64, _>("created_at")?,
        "updatedAt": r.try_get::<i64, _>("updated_at")?,
    }))
}

async fn list_templates(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let rows = sqlx::query("SELECT * FROM prompt_templates ORDER BY id DESC")
        .fetch_all(&state.db)
        .await?;
    let mut templates = Vec::with_capacity(rows.len());
    for r in rows {
        templates.push(row_to_template(&r)?);
    }
    Ok(Json(json!({ "templates": templates })))
}

async fn create_template(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let now = Utc::now().timestamp_millis();
    let res = sqlx::query(
        "INSERT INTO prompt_templates (title, category, cadence_hint, suggested_name, suggested_description, description, prompt, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(body.get("title").and_then(|s| s.as_str()).unwrap_or("Template"))
    .bind(body.get("category").and_then(|s| s.as_str()).unwrap_or("general"))
    .bind(body.get("cadenceHint").and_then(|s| s.as_str()).unwrap_or("daily"))
    .bind(body.get("suggestedName").and_then(|s| s.as_str()).unwrap_or("Job"))
    .bind(body.get("suggestedDescription").and_then(|s| s.as_str()).unwrap_or(""))
    .bind(body.get("description").and_then(|s| s.as_str()).unwrap_or(""))
    .bind(body.get("prompt").and_then(|s| s.as_str()).unwrap_or(""))
    .bind(now)
    .bind(now)
    .execute(&state.db)
    .await?;

    let row = sqlx::query("SELECT * FROM prompt_templates WHERE id = ?")
        .bind(res.last_insert_rowid())
        .fetch_one(&state.db)
        .await?;
    Ok((StatusCode::CREATED, Json(json!({ "template": row_to_template(&row)? }))))
}

async fn get_template(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let row = sqlx::query("SELECT * FROM prompt_templates WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Template not found".to_string()))?;
    Ok(Json(json!({ "template": row_to_template(&row)? })))
}

async fn update_template(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let existing = sqlx::query("SELECT * FROM prompt_templates WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Template not found".to_string()))?;
    let cur = row_to_template(&existing)?;
    let now = Utc::now().timestamp_millis();

    sqlx::query(
        "UPDATE prompt_templates SET title = ?, category = ?, cadence_hint = ?, suggested_name = ?, suggested_description = ?, description = ?, prompt = ?, updated_at = ? WHERE id = ?",
    )
    .bind(body.get("title").and_then(|s| s.as_str()).unwrap_or_else(|| cur["title"].as_str().unwrap_or("")))
    .bind(body.get("category").and_then(|s| s.as_str()).unwrap_or_else(|| cur["category"].as_str().unwrap_or("")))
    .bind(body.get("cadenceHint").and_then(|s| s.as_str()).unwrap_or_else(|| cur["cadenceHint"].as_str().unwrap_or("")))
    .bind(body.get("suggestedName").and_then(|s| s.as_str()).unwrap_or_else(|| cur["suggestedName"].as_str().unwrap_or("")))
    .bind(body.get("suggestedDescription").and_then(|s| s.as_str()).unwrap_or_else(|| cur["suggestedDescription"].as_str().unwrap_or("")))
    .bind(body.get("description").and_then(|s| s.as_str()).unwrap_or_else(|| cur["description"].as_str().unwrap_or("")))
    .bind(body.get("prompt").and_then(|s| s.as_str()).unwrap_or_else(|| cur["prompt"].as_str().unwrap_or("")))
    .bind(now)
    .bind(id)
    .execute(&state.db)
    .await?;

    get_template(State(state), Path(id)).await
}

async fn delete_template(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    sqlx::query("DELETE FROM prompt_templates WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// === SESSION PINS & PERMISSION MODES ===

async fn fetch_all_pins(db: &SqlitePool) -> AppResult<Vec<Value>> {
    let rows = sqlx::query(
        "SELECT session_id, directory, pinned_at FROM session_pins ORDER BY pinned_at DESC",
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| {
            Some(json!({
                "sessionId": r.try_get::<String, _>("session_id").ok()?,
                "directory": r.try_get::<String, _>("directory").ok()?,
                "pinnedAt": r.try_get::<i64, _>("pinned_at").unwrap_or(0),
            }))
        })
        .collect())
}

async fn list_pins(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let pins = fetch_all_pins(&state.db).await?;
    Ok(Json(json!({ "pins": pins })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PutPinBody {
    session_id: String,
    directory: String,
    pinned: bool,
}

async fn put_pin(
    State(state): State<AppState>,
    Json(body): Json<PutPinBody>,
) -> AppResult<Json<Value>> {
    if body.pinned {
        let now = Utc::now().timestamp_millis();
        sqlx::query(
            "INSERT OR REPLACE INTO session_pins (session_id, directory, pinned_at) VALUES (?, ?, ?)",
        )
        .bind(&body.session_id)
        .bind(&body.directory)
        .bind(now)
        .execute(&state.db)
        .await?;
    } else {
        sqlx::query("DELETE FROM session_pins WHERE session_id = ? AND directory = ?")
            .bind(&body.session_id)
            .bind(&body.directory)
            .execute(&state.db)
            .await?;
    }
    let pins = fetch_all_pins(&state.db).await?;
    Ok(Json(json!({ "pins": pins })))
}

async fn get_permission_mode(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
) -> AppResult<Json<Value>> {
    let mode: Option<String> = sqlx::query_scalar(
        "SELECT mode FROM session_permission_modes WHERE session_id = ? LIMIT 1",
    )
    .bind(&session_id)
    .fetch_optional(&state.db)
    .await?;

    Ok(Json(json!({
        "sessionId": session_id,
        "rootSessionId": session_id,
        "mode": mode.unwrap_or_else(|| "ask".to_string()),
        "lockedReason": null,
    })))
}

#[derive(Deserialize)]
struct SetPermBody {
    mode: String,
}

async fn set_permission_mode(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
    Json(body): Json<SetPermBody>,
) -> AppResult<Json<Value>> {
    if body.mode != "ask" && body.mode != "auto" {
        return Err(AppError::BadRequest("mode must be 'ask' or 'auto'".to_string()));
    }
    let now = Utc::now().timestamp_millis();
    sqlx::query(
        "INSERT OR REPLACE INTO session_permission_modes (session_id, mode, updated_at) VALUES (?, ?, ?)",
    )
    .bind(&session_id)
    .bind(&body.mode)
    .bind(now)
    .execute(&state.db)
    .await?;

    get_permission_mode(State(state), Path(session_id)).await
}

// === SESSION GOALS ===

fn row_to_goal(r: &sqlx::sqlite::SqliteRow) -> AppResult<Value> {
    Ok(json!({
        "id": r.try_get::<i64, _>("id")?,
        "sessionId": r.try_get::<String, _>("session_id")?,
        "directory": r.try_get::<String, _>("directory")?,
        "objective": r.try_get::<String, _>("objective")?,
        "status": r.try_get::<String, _>("status")?,
        "stopReason": r.try_get::<Option<String>, _>("stop_reason").ok().flatten(),
        "turnState": r.try_get::<String, _>("turn_state").unwrap_or_else(|_| "waiting".to_string()),
        "continuationCount": r.try_get::<i64, _>("continuation_count").unwrap_or(0),
        "maxContinuations": r.try_get::<i64, _>("max_continuations").unwrap_or(10),
        "tokenBudget": r.try_get::<Option<i64>, _>("token_budget").ok().flatten(),
        "tokensUsed": r.try_get::<i64, _>("tokens_used").unwrap_or(0),
        "consecutiveBlocked": r.try_get::<i64, _>("consecutive_blocked").unwrap_or(0),
        "lastVerdict": r.try_get::<Option<String>, _>("last_verdict").ok().flatten(),
        "lastReason": r.try_get::<Option<String>, _>("last_reason").ok().flatten(),
        "createdAt": r.try_get::<i64, _>("created_at")?,
        "updatedAt": r.try_get::<i64, _>("updated_at")?,
        "finishedAt": r.try_get::<Option<i64>, _>("finished_at").ok().flatten(),
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoalQuery {
    session_id: String,
}

async fn get_session_goal(
    State(state): State<AppState>,
    Query(q): Query<GoalQuery>,
) -> AppResult<Json<Value>> {
    let row = sqlx::query(
        "SELECT * FROM session_goals WHERE session_id = ? ORDER BY created_at DESC LIMIT 1",
    )
    .bind(&q.session_id)
    .fetch_optional(&state.db)
    .await?;

    let goal = match row {
        Some(r) => Some(row_to_goal(&r)?),
        None => None,
    };
    Ok(Json(json!({ "goal": goal })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateGoalBody {
    session_id: String,
    directory: String,
    objective: String,
    max_continuations: Option<i64>,
    token_budget: Option<i64>,
}

async fn create_session_goal(
    State(state): State<AppState>,
    Json(body): Json<CreateGoalBody>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let now = Utc::now().timestamp_millis();
    let max_c = body.max_continuations.unwrap_or(10);
    let res = sqlx::query(
        "INSERT INTO session_goals (session_id, directory, objective, status, turn_state, continuation_count, max_continuations, token_budget, tokens_at_start, tokens_used, consecutive_blocked, created_at, updated_at)
         VALUES (?, ?, ?, 'active', 'waiting', 0, ?, ?, 0, 0, 0, ?, ?)",
    )
    .bind(&body.session_id)
    .bind(&body.directory)
    .bind(&body.objective)
    .bind(max_c)
    .bind(body.token_budget)
    .bind(now)
    .bind(now)
    .execute(&state.db)
    .await?;

    let row = sqlx::query("SELECT * FROM session_goals WHERE id = ?")
        .bind(res.last_insert_rowid())
        .fetch_one(&state.db)
        .await?;
    Ok((StatusCode::CREATED, Json(json!({ "goal": row_to_goal(&row)? }))))
}

async fn pause_session_goal(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let now = Utc::now().timestamp_millis();
    sqlx::query("UPDATE session_goals SET status = 'paused', stop_reason = 'user_paused', updated_at = ? WHERE id = ?")
        .bind(now)
        .bind(id)
        .execute(&state.db)
        .await?;
    let row = sqlx::query("SELECT * FROM session_goals WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await?;
    Ok(Json(json!({ "goal": row_to_goal(&row)? })))
}

async fn resume_session_goal(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let now = Utc::now().timestamp_millis();
    sqlx::query("UPDATE session_goals SET status = 'active', stop_reason = NULL, updated_at = ? WHERE id = ?")
        .bind(now)
        .bind(id)
        .execute(&state.db)
        .await?;
    let row = sqlx::query("SELECT * FROM session_goals WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await?;
    Ok(Json(json!({ "goal": row_to_goal(&row)? })))
}

async fn cancel_session_goal(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let now = Utc::now().timestamp_millis();
    sqlx::query("UPDATE session_goals SET status = 'stopped', stop_reason = 'cancelled', finished_at = ?, updated_at = ? WHERE id = ?")
        .bind(now)
        .bind(now)
        .bind(id)
        .execute(&state.db)
        .await?;
    let row = sqlx::query("SELECT * FROM session_goals WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await?;
    Ok(Json(json!({ "goal": row_to_goal(&row)? })))
}

// === MULTI-RUNS ===

async fn build_multi_run_json(db: &SqlitePool, run_row: &sqlx::sqlite::SqliteRow) -> AppResult<Value> {
    let run_id: i64 = run_row.try_get("id")?;
    let isolated: bool = run_row.try_get::<i64, _>("isolated").unwrap_or(0) != 0;

    let entry_rows = sqlx::query("SELECT * FROM multi_run_entries WHERE multi_run_id = ? ORDER BY id ASC")
        .bind(run_id)
        .fetch_all(db)
        .await?;
    let entries: Vec<Value> = entry_rows
        .into_iter()
        .filter_map(|e| {
            Some(json!({
                "id": e.try_get::<i64, _>("id").ok()?,
                "model": e.try_get::<String, _>("model").ok()?,
                "status": e.try_get::<String, _>("status").ok()?,
                "sessionId": e.try_get::<Option<String>, _>("session_id").ok().flatten(),
                "directory": e.try_get::<Option<String>, _>("directory").ok().flatten(),
                "isolated": isolated,
                "error": e.try_get::<Option<String>, _>("error").ok().flatten(),
                "createdAt": e.try_get::<i64, _>("created_at").unwrap_or(0),
                "updatedAt": e.try_get::<i64, _>("updated_at").unwrap_or(0),
            }))
        })
        .collect();

    let fusion_rows = sqlx::query("SELECT * FROM multi_run_fusions WHERE multi_run_id = ? ORDER BY id ASC")
        .bind(run_id)
        .fetch_all(db)
        .await?;
    let fusions: Vec<Value> = fusion_rows
        .into_iter()
        .filter_map(|f| {
            let sources_str: String = f.try_get("sources").unwrap_or_else(|_| "[]".to_string());
            let sources: Value = serde_json::from_str(&sources_str).unwrap_or_else(|_| json!([]));
            Some(json!({
                "id": f.try_get::<i64, _>("id").ok()?,
                "requestId": f.try_get::<String, _>("request_id").ok()?,
                "model": f.try_get::<String, _>("model").ok()?,
                "instructions": f.try_get::<Option<String>, _>("instructions").ok().flatten(),
                "isolated": f.try_get::<i64, _>("isolated").unwrap_or(0) != 0,
                "baseRef": f.try_get::<Option<String>, _>("base_ref").ok().flatten(),
                "sources": sources,
                "status": f.try_get::<String, _>("status").ok()?,
                "sessionId": f.try_get::<Option<String>, _>("session_id").ok().flatten(),
                "directory": f.try_get::<Option<String>, _>("directory").ok().flatten(),
                "error": f.try_get::<Option<String>, _>("error").ok().flatten(),
                "createdAt": f.try_get::<i64, _>("created_at").unwrap_or(0),
                "updatedAt": f.try_get::<i64, _>("updated_at").unwrap_or(0),
            }))
        })
        .collect();

    Ok(json!({
        "id": run_id,
        "repoId": run_row.try_get::<i64, _>("repo_id")?,
        "name": run_row.try_get::<String, _>("name")?,
        "prompt": run_row.try_get::<String, _>("prompt")?,
        "isolated": isolated,
        "baseRef": run_row.try_get::<Option<String>, _>("base_ref").ok().flatten(),
        "createdAt": run_row.try_get::<i64, _>("created_at")?,
        "entries": entries,
        "fusions": fusions,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MultiRunQuery {
    repo_id: i64,
}

async fn list_multi_runs(
    State(state): State<AppState>,
    Query(q): Query<MultiRunQuery>,
) -> AppResult<Json<Value>> {
    let rows = sqlx::query("SELECT * FROM multi_runs WHERE repo_id = ? ORDER BY created_at DESC")
        .bind(q.repo_id)
        .fetch_all(&state.db)
        .await?;
    let mut runs = Vec::with_capacity(rows.len());
    for r in rows {
        runs.push(build_multi_run_json(&state.db, &r).await?);
    }
    Ok(Json(json!({ "runs": runs })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateMultiRunBody {
    repo_id: i64,
    name: String,
    prompt: String,
    models: Vec<String>,
    isolate: bool,
    base_ref: Option<String>,
}

async fn create_multi_run(
    State(state): State<AppState>,
    Json(body): Json<CreateMultiRunBody>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let repo = fetch_repo_model(&state, body.repo_id).await?;
    let now = Utc::now().timestamp_millis();

    let res = sqlx::query(
        "INSERT INTO multi_runs (repo_id, name, prompt, isolated, base_ref, created_at) VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(body.repo_id)
    .bind(&body.name)
    .bind(&body.prompt)
    .bind(if body.isolate { 1 } else { 0 })
    .bind(&body.base_ref)
    .bind(now)
    .execute(&state.db)
    .await?;
    let run_id = res.last_insert_rowid();

    for model in &body.models {
        let sess = call_opencode_json(
            &state,
            Method::POST,
            "/api/session",
            Some(json!({ "title": format!("{} ({model})", body.name), "location": { "directory": repo.full_path } })),
        )
        .await;

        match sess {
            Ok(s) => {
                let sid = opencode_data_ref(&s)
                    .get("id")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                if let Some(ref session_id) = sid {
                    let _ = call_opencode_json(
                        &state,
                        Method::POST,
                        &format!("/api/session/{session_id}/prompt_async"),
                        Some(json!({ "parts": [{ "type": "text", "text": body.prompt }], "location": { "directory": repo.full_path } })),
                    )
                    .await;
                }
                sqlx::query(
                    "INSERT INTO multi_run_entries (multi_run_id, model, status, session_id, directory, created_at, updated_at)
                     VALUES (?, ?, 'started', ?, ?, ?, ?)",
                )
                .bind(run_id)
                .bind(model)
                .bind(&sid)
                .bind(&repo.full_path)
                .bind(now)
                .bind(now)
                .execute(&state.db)
                .await?;
            }
            Err(e) => {
                sqlx::query(
                    "INSERT INTO multi_run_entries (multi_run_id, model, status, error, created_at, updated_at)
                     VALUES (?, ?, 'failed', ?, ?, ?)",
                )
                .bind(run_id)
                .bind(model)
                .bind(e.to_string())
                .bind(now)
                .bind(now)
                .execute(&state.db)
                .await?;
            }
        }
    }

    let row = sqlx::query("SELECT * FROM multi_runs WHERE id = ?")
        .bind(run_id)
        .fetch_one(&state.db)
        .await?;
    Ok((StatusCode::CREATED, Json(json!({ "run": build_multi_run_json(&state.db, &row).await? }))))
}

async fn discard_multi_run_entry(
    State(state): State<AppState>,
    Path((id, entry_id)): Path<(i64, i64)>,
) -> AppResult<Json<Value>> {
    let now = Utc::now().timestamp_millis();
    sqlx::query("UPDATE multi_run_entries SET status = 'discarded', updated_at = ? WHERE id = ? AND multi_run_id = ?")
        .bind(now)
        .bind(entry_id)
        .bind(id)
        .execute(&state.db)
        .await?;
    let row = sqlx::query("SELECT * FROM multi_runs WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await?;
    Ok(Json(json!({ "run": build_multi_run_json(&state.db, &row).await? })))
}

async fn create_multi_run_fusion(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(_body): Json<Value>,
) -> AppResult<Json<Value>> {
    let row = sqlx::query("SELECT * FROM multi_runs WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await?;
    Ok(Json(json!({ "run": build_multi_run_json(&state.db, &row).await? })))
}

// === CHANGE WALKTHROUGHS ===

#[derive(Deserialize, Default)]
struct WalkthroughQuery {
    source: Option<String>,
}

async fn get_walkthrough(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
    Query(q): Query<WalkthroughQuery>,
) -> AppResult<Json<Value>> {
    let skey = q.source.as_deref().unwrap_or("session");
    let row = sqlx::query(
        "SELECT payload FROM change_walkthroughs WHERE session_id = ? AND source_key = ? LIMIT 1",
    )
    .bind(&session_id)
    .bind(skey)
    .fetch_optional(&state.db)
    .await?;

    let wt = row
        .and_then(|r| r.try_get::<String, _>("payload").ok())
        .and_then(|s| serde_json::from_str::<Value>(&s).ok());

    Ok(Json(json!({
        "walkthrough": wt,
        "currentDiffHash": null,
        "stale": false,
        "generating": false,
        "error": null,
    })))
}

async fn generate_walkthrough(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
) -> AppResult<Json<Value>> {
    get_walkthrough(State(state), Path(session_id), Query(WalkthroughQuery::default())).await
}

async fn delete_walkthrough(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
    Query(q): Query<WalkthroughQuery>,
) -> AppResult<StatusCode> {
    let skey = q.source.as_deref().unwrap_or("session");
    sqlx::query("DELETE FROM change_walkthroughs WHERE session_id = ? AND source_key = ?")
        .bind(&session_id)
        .bind(skey)
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// === NOTIFICATIONS ===

async fn get_vapid_key(State(state): State<AppState>) -> AppResult<Json<Value>> {
    match state.config.vapid_public_key {
        Some(ref k) => Ok(Json(json!({ "publicKey": k }))),
        None => Err(AppError::ServiceUnavailable(
            "Push notifications are not configured".to_string(),
        )),
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct NotifUserQuery {
    user_id: Option<String>,
}

async fn subscribe_push(
    State(state): State<AppState>,
    Query(q): Query<NotifUserQuery>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let uid = q.user_id.as_deref().unwrap_or("default");
    let endpoint = body
        .get("endpoint")
        .and_then(|s| s.as_str())
        .ok_or_else(|| AppError::BadRequest("endpoint required".to_string()))?;
    let p256dh = body
        .get("keys")
        .and_then(|k| k.get("p256dh"))
        .and_then(|s| s.as_str())
        .unwrap_or("");
    let auth = body
        .get("keys")
        .and_then(|k| k.get("auth"))
        .and_then(|s| s.as_str())
        .unwrap_or("");
    let device = body.get("deviceName").and_then(|s| s.as_str());
    let now = Utc::now().timestamp_millis();

    sqlx::query(
        "INSERT INTO push_subscriptions (user_id, endpoint, p256dh, auth, device_name, created_at)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT(endpoint) DO UPDATE SET p256dh = excluded.p256dh, auth = excluded.auth, device_name = excluded.device_name",
    )
    .bind(uid)
    .bind(endpoint)
    .bind(p256dh)
    .bind(auth)
    .bind(device)
    .bind(now)
    .execute(&state.db)
    .await?;

    let row = sqlx::query("SELECT * FROM push_subscriptions WHERE endpoint = ? LIMIT 1")
        .bind(endpoint)
        .fetch_one(&state.db)
        .await?;

    Ok(Json(json!({
        "subscription": {
            "id": row.try_get::<i64, _>("id")?,
            "userId": row.try_get::<String, _>("user_id")?,
            "endpoint": row.try_get::<String, _>("endpoint")?,
            "p256dh": row.try_get::<String, _>("p256dh")?,
            "auth": row.try_get::<String, _>("auth")?,
            "deviceName": row.try_get::<Option<String>, _>("device_name").ok().flatten(),
            "createdAt": row.try_get::<i64, _>("created_at")?,
            "lastUsedAt": row.try_get::<Option<i64>, _>("last_used_at").ok().flatten(),
        }
    })))
}

async fn unsubscribe_push(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    if let Some(ep) = body.get("endpoint").and_then(|s| s.as_str()) {
        sqlx::query("DELETE FROM push_subscriptions WHERE endpoint = ?")
            .bind(ep)
            .execute(&state.db)
            .await?;
    }
    Ok(Json(json!({ "success": true })))
}

async fn list_push_subscriptions(
    State(state): State<AppState>,
    Query(q): Query<NotifUserQuery>,
) -> AppResult<Json<Value>> {
    let uid = q.user_id.as_deref().unwrap_or("default");
    let rows = sqlx::query("SELECT * FROM push_subscriptions WHERE user_id = ? ORDER BY id DESC")
        .bind(uid)
        .fetch_all(&state.db)
        .await?;
    let subs: Vec<Value> = rows
        .into_iter()
        .filter_map(|row| {
            Some(json!({
                "id": row.try_get::<i64, _>("id").ok()?,
                "userId": row.try_get::<String, _>("user_id").ok()?,
                "endpoint": row.try_get::<String, _>("endpoint").ok()?,
                "p256dh": row.try_get::<String, _>("p256dh").ok()?,
                "auth": row.try_get::<String, _>("auth").ok()?,
                "deviceName": row.try_get::<Option<String>, _>("device_name").ok().flatten(),
                "createdAt": row.try_get::<i64, _>("created_at").unwrap_or(0),
                "lastUsedAt": row.try_get::<Option<i64>, _>("last_used_at").ok().flatten(),
            }))
        })
        .collect();
    Ok(Json(json!({ "subscriptions": subs })))
}

async fn delete_push_subscription(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    sqlx::query("DELETE FROM push_subscriptions WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "success": true })))
}

async fn test_push() -> AppResult<Json<Value>> {
    Err(AppError::ServiceUnavailable(
        "Push notifications are not configured".to_string(),
    ))
}

// === LOGS & PREVIEW ===

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct LogsQuery {
    after_seq: Option<u64>,
    limit: Option<usize>,
    level: Option<String>,
    source: Option<String>,
}

async fn get_logs(
    State(state): State<AppState>,
    Query(q): Query<LogsQuery>,
) -> Json<Value> {
    Json(
        state
            .logs
            .query(
                q.after_seq,
                q.limit,
                q.level.as_deref(),
                q.source.as_deref(),
            )
            .await,
    )
}

async fn list_preview_ports() -> Json<Value> {
    Json(json!({ "enabled": false, "ports": [] }))
}

async fn create_preview_session() -> AppResult<Json<Value>> {
    Err(AppError::ServiceUnavailable(
        "Preview gateway is not enabled".to_string(),
    ))
}

// === TTS & STT ===

async fn tts_synthesize(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> AppResult<Response> {
    let text = body
        .get("text")
        .and_then(|s| s.as_str())
        .ok_or_else(|| AppError::BadRequest("text is required".to_string()))?;

    let (prefs, _) = load_merged_preferences(&state, "default").await?;
    let tts = &prefs["tts"];
    let endpoint = tts
        .get("endpoint")
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .trim_end_matches('/');
    if endpoint.is_empty() {
        return Err(AppError::BadRequest("TTS endpoint is not configured".to_string()));
    }

    let cache_dir = state.config.workspace_path.join("cache").join("tts");
    let _ = tokio::fs::create_dir_all(&cache_dir).await;
    let voice = tts.get("voice").and_then(|s| s.as_str()).unwrap_or("alloy");
    let model = tts.get("model").and_then(|s| s.as_str()).unwrap_or("tts-1");
    let speed = tts.get("speed").and_then(|n| n.as_f64()).unwrap_or(1.0);

    let key_hash = hex::encode(Sha256::digest(
        format!("{endpoint}|{model}|{voice}|{speed}|{text}").as_bytes(),
    ));
    let cache_file = cache_dir.join(format!("{key_hash}.mp3"));

    if cache_file.exists() {
        if let Ok(bytes) = tokio::fs::read(&cache_file).await {
            return Ok(Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "audio/mpeg")
                .header("X-Cache", "HIT")
                .body(Body::from(bytes))
                .unwrap());
        }
    }

    let mut req = state
        .http
        .post(format!("{endpoint}/v1/audio/speech"))
        .json(&json!({
            "model": model,
            "voice": voice,
            "input": text,
            "speed": speed,
            "response_format": "mp3",
        }));

    if let Some(key) = tts.get("apiKey").and_then(|s| s.as_str()).filter(|s| !s.is_empty()) {
        req = req.bearer_auth(key);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| AppError::BadGateway(format!("TTS upstream error: {e}")))?;
    if !resp.status().is_success() {
        let msg = resp.text().await.unwrap_or_default();
        return Err(AppError::BadGateway(format!("TTS failed: {msg}")));
    }

    let bytes = resp.bytes().await.map_err(|e| AppError::BadGateway(e.to_string()))?;
    let _ = tokio::fs::write(&cache_file, &bytes).await;

    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "audio/mpeg")
        .header("X-Cache", "MISS")
        .body(Body::from(bytes))
        .unwrap())
}

async fn tts_models(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let (prefs, _) = load_merged_preferences(&state, "default").await?;
    let endpoint = prefs["tts"]
        .get("endpoint")
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .trim_end_matches('/');
    if endpoint.is_empty() {
        return Ok(Json(json!({ "models": [], "cached": false })));
    }
    let models = fetch_openai_id_list(&state, endpoint, prefs["tts"].get("apiKey").and_then(|s| s.as_str()), "/v1/models").await;
    Ok(Json(json!({ "models": models, "cached": false })))
}

async fn tts_voices(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let (prefs, _) = load_merged_preferences(&state, "default").await?;
    let endpoint = prefs["tts"]
        .get("endpoint")
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .trim_end_matches('/');
    if endpoint.is_empty() {
        return Ok(Json(json!({ "voices": ["alloy", "echo", "fable", "onyx", "nova", "shimmer"], "cached": false })));
    }
    let voices = fetch_openai_id_list(&state, endpoint, prefs["tts"].get("apiKey").and_then(|s| s.as_str()), "/v1/audio/voices").await;
    Ok(Json(json!({ "voices": voices, "cached": false })))
}

async fn tts_status(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let (prefs, _) = load_merged_preferences(&state, "default").await?;
    let tts = &prefs["tts"];
    let enabled = tts.get("enabled").and_then(|b| b.as_bool()).unwrap_or(false);
    let endpoint = tts.get("endpoint").and_then(|s| s.as_str()).unwrap_or("");
    let cache_dir = state.config.workspace_path.join("cache").join("tts");
    let (count, size_bytes) = dir_cache_stats(&cache_dir).await;
    Ok(Json(json!({
        "enabled": enabled,
        "configured": !endpoint.is_empty(),
        "cache": {
            "count": count,
            "sizeBytes": size_bytes,
            "sizeMB": (size_bytes as f64) / (1024.0 * 1024.0),
            "maxSizeMB": 200,
            "ttlHours": 24,
        }
    })))
}

async fn tts_clear_cache(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let cache_dir = state.config.workspace_path.join("cache").join("tts");
    let mut cleared = 0usize;
    if let Ok(mut rd) = tokio::fs::read_dir(&cache_dir).await {
        while let Ok(Some(entry)) = rd.next_entry().await {
            if tokio::fs::remove_file(entry.path()).await.is_ok() {
                cleared += 1;
            }
        }
    }
    Ok(Json(json!({ "cleared": cleared })))
}

async fn stt_transcribe(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> AppResult<Json<Value>> {
    let (prefs, _) = load_merged_preferences(&state, "default").await?;
    let stt = &prefs["stt"];
    let endpoint = stt
        .get("endpoint")
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .trim_end_matches('/');
    if endpoint.is_empty() {
        return Err(AppError::BadRequest("STT endpoint is not configured".to_string()));
    }

    let mut audio_bytes: Option<Vec<u8>> = None;
    let mut filename = "audio.webm".to_string();
    while let Ok(Some(field)) = multipart.next_field().await {
        if field.name() == Some("audio") {
            if let Some(fnm) = field.file_name() {
                filename = fnm.to_string();
            }
            if let Ok(b) = field.bytes().await {
                audio_bytes = Some(b.to_vec());
            }
        }
    }
    let bytes = audio_bytes.ok_or_else(|| AppError::BadRequest("Missing audio field".to_string()))?;
    let model = stt.get("model").and_then(|s| s.as_str()).unwrap_or("whisper-1").to_string();

    let part = reqwest::multipart::Part::bytes(bytes).file_name(filename);
    let form = reqwest::multipart::Form::new()
        .part("file", part)
        .text("model", model);

    let mut req = state
        .http
        .post(format!("{endpoint}/v1/audio/transcriptions"))
        .multipart(form);
    if let Some(key) = stt.get("apiKey").and_then(|s| s.as_str()).filter(|s| !s.is_empty()) {
        req = req.bearer_auth(key);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| AppError::BadGateway(format!("STT upstream error: {e}")))?;
    let val = resp.json::<Value>().await.unwrap_or_else(|_| json!({ "text": "" }));
    Ok(Json(json!({ "text": val.get("text").and_then(|s| s.as_str()).unwrap_or("") })))
}

async fn stt_models(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let (prefs, _) = load_merged_preferences(&state, "default").await?;
    let endpoint = prefs["stt"]
        .get("endpoint")
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .trim_end_matches('/');
    if endpoint.is_empty() {
        return Ok(Json(json!({ "models": [], "cached": false })));
    }
    let models = fetch_openai_id_list(&state, endpoint, prefs["stt"].get("apiKey").and_then(|s| s.as_str()), "/v1/models").await;
    Ok(Json(json!({ "models": models, "cached": false })))
}

async fn stt_status(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let (prefs, _) = load_merged_preferences(&state, "default").await?;
    let stt = &prefs["stt"];
    let enabled = stt.get("enabled").and_then(|b| b.as_bool()).unwrap_or(false);
    let provider = stt.get("provider").and_then(|s| s.as_str()).unwrap_or("builtin");
    let model = stt.get("model").and_then(|s| s.as_str()).unwrap_or("whisper-1");
    let endpoint = stt.get("endpoint").and_then(|s| s.as_str()).unwrap_or("");
    Ok(Json(json!({
        "enabled": enabled,
        "configured": provider == "builtin" || !endpoint.is_empty(),
        "provider": provider,
        "model": model,
    })))
}

async fn fetch_openai_id_list(
    state: &AppState,
    endpoint: &str,
    api_key: Option<&str>,
    path: &str,
) -> Vec<String> {
    let mut req = state.http.get(format!("{endpoint}{path}"));
    if let Some(k) = api_key.filter(|s| !s.is_empty()) {
        req = req.bearer_auth(k);
    }
    let Ok(resp) = req.send().await else {
        return Vec::new();
    };
    let Ok(val) = resp.json::<Value>().await else {
        return Vec::new();
    };
    val.get("data")
        .or_else(|| val.get("voices"))
        .and_then(|d| d.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| {
                    x.as_str()
                        .map(str::to_string)
                        .or_else(|| x.get("id").and_then(|s| s.as_str()).map(str::to_string))
                })
                .collect()
        })
        .unwrap_or_default()
}

async fn dir_cache_stats(dir: &PathBuf) -> (usize, u64) {
    let mut count = 0usize;
    let mut size = 0u64;
    if let Ok(mut rd) = tokio::fs::read_dir(dir).await {
        while let Ok(Some(entry)) = rd.next_entry().await {
            if let Ok(m) = entry.metadata().await {
                if m.is_file() {
                    count += 1;
                    size += m.len();
                }
            }
        }
    }
    (count, size)
}
