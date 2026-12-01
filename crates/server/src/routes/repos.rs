use crate::error::{AppError, AppResult};
use crate::state::AppState;
use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{FromRow, SqlitePool};
use std::path::{Path as StdPath, PathBuf};
use tokio::process::Command;

#[derive(Clone, Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct RepoRecord {
    pub id: i64,
    pub repo_url: Option<String>,
    pub local_path: String,
    pub branch: Option<String>,
    pub default_branch: Option<String>,
    pub clone_status: String,
    pub cloned_at: i64,
    pub last_pulled: Option<i64>,
    pub is_worktree: Option<bool>,
    pub is_local: Option<bool>,
    pub source_path: Option<String>,
    pub last_accessed_at: Option<i64>,
    pub name: Option<String>,
}

pub fn repo_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list_repos).post(create_repo))
        .route("/discover", post(discover_repos))
        .route("/{id}", get(get_repo).delete(delete_repo))
        .route("/{id}/access", post(touch_repo_access))
        .route("/{id}/pull", post(pull_repo))
        .route("/{id}/branch/switch", post(switch_branch))
        .route("/{id}/branch/create", post(create_branch))
        .route("/{id}/git/status", get(git_status))
        .route("/{id}/git/diff", get(git_diff))
        .route("/{id}/git/log", get(git_log))
        .route("/{id}/git/commit", post(git_commit))
        .route("/{id}/git/push", post(git_push))
}

async fn list_repos(State(state): State<AppState>) -> AppResult<Json<Vec<RepoRecord>>> {
    let repos = sqlx::query_as::<_, RepoRecord>(
        "SELECT * FROM repos ORDER BY COALESCE(last_accessed_at, cloned_at) DESC, id DESC",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(repos))
}

async fn get_repo(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<RepoRecord>> {
    let repo = fetch_repo(&state.db, id).await?;
    Ok(Json(repo))
}

pub async fn fetch_repo(db: &SqlitePool, id: i64) -> AppResult<RepoRecord> {
    sqlx::query_as::<_, RepoRecord>("SELECT * FROM repos WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Repo {id} not found")))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateRepoPayload {
    repo_url: Option<String>,
    local_path: Option<String>,
    branch: Option<String>,
    name: Option<String>,
}

async fn create_repo(
    State(state): State<AppState>,
    Json(payload): Json<CreateRepoPayload>,
) -> AppResult<Json<RepoRecord>> {
    let now = Utc::now().timestamp_millis();

    if let Some(local_path) = payload.local_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(local_path);
        if !p.exists() {
            tokio::fs::create_dir_all(&p)
                .await
                .map_err(|e| AppError::BadRequest(format!("Failed to create directory: {e}")))?;
        }
        let branch = current_git_branch(&p).await.ok();
        let name = payload
            .name
            .or_else(|| p.file_name().map(|n| n.to_string_lossy().to_string()));

        let res = sqlx::query(
            "INSERT INTO repos (repo_url, local_path, branch, default_branch, clone_status, cloned_at, is_local, last_accessed_at, name)
             VALUES (NULL, ?, ?, ?, 'ready', ?, 1, ?, ?)",
        )
        .bind(local_path)
        .bind(&branch)
        .bind(&branch)
        .bind(now)
        .bind(now)
        .bind(&name)
        .execute(&state.db)
        .await?;

        return Ok(Json(fetch_repo(&state.db, res.last_insert_rowid()).await?));
    }

    let repo_url = payload
        .repo_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::BadRequest("Either repoUrl or localPath is required".to_string()))?;

    let derived_name = payload.name.unwrap_or_else(|| {
        repo_url
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("repo")
            .trim_end_matches(".git")
            .to_string()
    });

    let target_dir = state.config.repos_path().join(&derived_name);
    tokio::fs::create_dir_all(state.config.repos_path())
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut cmd = Command::new("git");
    cmd.arg("clone");
    if let Some(ref br) = payload.branch {
        cmd.arg("-b").arg(br);
    }
    cmd.arg(repo_url).arg(&target_dir);

    let output = cmd
        .output()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AppError::BadRequest(format!("git clone failed: {stderr}")));
    }

    let branch = current_git_branch(&target_dir).await.ok();
    let local_str = target_dir.to_string_lossy().to_string();

    let res = sqlx::query(
        "INSERT INTO repos (repo_url, local_path, branch, default_branch, clone_status, cloned_at, last_pulled, is_local, last_accessed_at, name)
         VALUES (?, ?, ?, ?, 'ready', ?, ?, 0, ?, ?)",
    )
    .bind(repo_url)
    .bind(&local_str)
    .bind(&branch)
    .bind(&branch)
    .bind(now)
    .bind(now)
    .bind(now)
    .bind(&derived_name)
    .execute(&state.db)
    .await?;

    Ok(Json(fetch_repo(&state.db, res.last_insert_rowid()).await?))
}

async fn discover_repos(State(state): State<AppState>) -> AppResult<Json<serde_json::Value>> {
    let repos_dir = state.config.repos_path();
    let mut added = 0usize;

    if let Ok(mut entries) = tokio::fs::read_dir(&repos_dir).await {
        while let Ok(Some(entry)) = entries.next_entry().await {
            let path = entry.path();
            if !path.is_dir() || !path.join(".git").exists() {
                continue;
            }
            let path_str = path.to_string_lossy().to_string();
            let exists: Option<i64> =
                sqlx::query_scalar("SELECT id FROM repos WHERE local_path = ?")
                    .bind(&path_str)
                    .fetch_optional(&state.db)
                    .await?;
            if exists.is_some() {
                continue;
            }
            let branch = current_git_branch(&path).await.ok();
            let name = path.file_name().map(|n| n.to_string_lossy().to_string());
            let now = Utc::now().timestamp_millis();
            sqlx::query(
                "INSERT INTO repos (local_path, branch, default_branch, clone_status, cloned_at, is_local, last_accessed_at, name)
                 VALUES (?, ?, ?, 'ready', ?, 1, ?, ?)",
            )
            .bind(&path_str)
            .bind(&branch)
            .bind(&branch)
            .bind(now)
            .bind(now)
            .bind(&name)
            .execute(&state.db)
            .await?;
            added += 1;
        }
    }

    Ok(Json(json!({ "discovered": added })))
}

async fn delete_repo(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    let _ = fetch_repo(&state.db, id).await?;
    sqlx::query("DELETE FROM repos WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "success": true })))
}

async fn touch_repo_access(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    let now = Utc::now().timestamp_millis();
    sqlx::query("UPDATE repos SET last_accessed_at = ? WHERE id = ?")
        .bind(now)
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "success": true })))
}

async fn pull_repo(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    let repo = fetch_repo(&state.db, id).await?;
    let out = run_git(StdPath::new(&repo.local_path), &["pull", "--ff-only"]).await?;
    let now = Utc::now().timestamp_millis();
    sqlx::query("UPDATE repos SET last_pulled = ? WHERE id = ?")
        .bind(now)
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "success": true, "output": out })))
}

#[derive(Deserialize)]
struct BranchPayload {
    branch: String,
}

async fn switch_branch(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<BranchPayload>,
) -> AppResult<Json<serde_json::Value>> {
    let repo = fetch_repo(&state.db, id).await?;
    run_git(StdPath::new(&repo.local_path), &["checkout", &payload.branch]).await?;
    sqlx::query("UPDATE repos SET branch = ? WHERE id = ?")
        .bind(&payload.branch)
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "success": true, "branch": payload.branch })))
}

async fn create_branch(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<BranchPayload>,
) -> AppResult<Json<serde_json::Value>> {
    let repo = fetch_repo(&state.db, id).await?;
    run_git(
        StdPath::new(&repo.local_path),
        &["checkout", "-b", &payload.branch],
    )
    .await?;
    sqlx::query("UPDATE repos SET branch = ? WHERE id = ?")
        .bind(&payload.branch)
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "success": true, "branch": payload.branch })))
}

async fn git_status(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    let repo = fetch_repo(&state.db, id).await?;
    let path = StdPath::new(&repo.local_path);
    let branch = current_git_branch(path).await.unwrap_or_default();
    let porcelain = run_git(path, &["status", "--porcelain=v1"]).await.unwrap_or_default();
    let branches_raw = run_git(path, &["branch", "--format=%(refname:short)"])
        .await
        .unwrap_or_default();

    let files: Vec<serde_json::Value> = porcelain
        .lines()
        .filter(|l| l.len() >= 4)
        .map(|l| {
            let status = l[..2].trim().to_string();
            let file = l[3..].to_string();
            json!({ "status": status, "path": file })
        })
        .collect();

    let branches: Vec<&str> = branches_raw.lines().filter(|s| !s.is_empty()).collect();

    Ok(Json(json!({
        "branch": branch,
        "branches": branches,
        "files": files,
        "clean": files.is_empty(),
    })))
}

#[derive(Deserialize)]
struct DiffQuery {
    path: Option<String>,
    staged: Option<bool>,
}

async fn git_diff(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<DiffQuery>,
) -> AppResult<Json<serde_json::Value>> {
    let repo = fetch_repo(&state.db, id).await?;
    let mut args = vec!["diff"];
    if query.staged.unwrap_or(false) {
        args.push("--cached");
    }
    if let Some(ref p) = query.path {
        args.push("--");
        args.push(p);
    }
    let diff = run_git(StdPath::new(&repo.local_path), &args).await.unwrap_or_default();
    Ok(Json(json!({ "diff": diff })))
}

async fn git_log(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    let repo = fetch_repo(&state.db, id).await?;
    let raw = run_git(
        StdPath::new(&repo.local_path),
        &["log", "-n", "30", "--format=%H%x1f%h%x1f%an%x1f%ar%x1f%s"],
    )
    .await
    .unwrap_or_default();

    let commits: Vec<serde_json::Value> = raw
        .lines()
        .filter_map(|line| {
            let parts: Vec<&str> = line.split('\x1f').collect();
            if parts.len() == 5 {
                Some(json!({
                    "hash": parts[0],
                    "shortHash": parts[1],
                    "author": parts[2],
                    "relativeDate": parts[3],
                    "subject": parts[4],
                }))
            } else {
                None
            }
        })
        .collect();

    Ok(Json(json!({ "commits": commits })))
}

#[derive(Deserialize)]
struct CommitPayload {
    message: String,
    #[serde(default)]
    add_all: bool,
}

async fn git_commit(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(payload): Json<CommitPayload>,
) -> AppResult<Json<serde_json::Value>> {
    let repo = fetch_repo(&state.db, id).await?;
    let path = StdPath::new(&repo.local_path);
    if payload.add_all {
        run_git(path, &["add", "-A"]).await?;
    }
    let out = run_git(path, &["commit", "-m", &payload.message]).await?;
    Ok(Json(json!({ "success": true, "output": out })))
}

async fn git_push(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    let repo = fetch_repo(&state.db, id).await?;
    let out = run_git(StdPath::new(&repo.local_path), &["push"]).await?;
    Ok(Json(json!({ "success": true, "output": out })))
}

async fn current_git_branch(dir: &StdPath) -> AppResult<String> {
    let out = run_git(dir, &["rev-parse", "--abbrev-ref", "HEAD"]).await?;
    Ok(out.trim().to_string())
}

async fn run_git(dir: &StdPath, args: &[&str]) -> AppResult<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AppError::BadRequest(format!("git {} failed: {stderr}", args.join(" "))));
    }

    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}
