use crate::error::{AppError, AppResult};
use crate::state::AppState;
use axum::body::{Body, Bytes};
use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::Response;
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::path::{Path as StdPath, PathBuf};
use tokio::process::Command;
use zip::write::SimpleFileOptions;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoModel {
    pub id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo_url: Option<String>,
    pub local_path: String,
    pub full_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_branch: Option<String>,
    pub default_branch: String,
    pub clone_status: String,
    pub cloned_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_pulled: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_accessed_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git_credential_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_worktree: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_local: Option<bool>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFileStatus {
    pub path: String,
    pub status: String,
    pub staged: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub additions: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deletions: Option<usize>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitStatusResponse {
    pub branch: String,
    pub ahead: i64,
    pub behind: i64,
    pub files: Vec<GitFileStatus>,
    pub has_changes: bool,
    pub operation: Option<Value>,
}

pub fn repo_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list_repos).post(create_repo))
        .route("/discover", post(discover_repos))
        .route("/order", put(update_repo_order))
        .route("/git-status-batch", post(git_status_batch))
        .route("/{id}", get(get_repo).patch(rename_repo).delete(delete_repo))
        .route("/{id}/siblings", get(list_siblings))
        .route("/{id}/workspaces", post(create_workspace).delete(delete_workspace))
        .route("/{id}/access", post(touch_repo_access))
        .route("/{id}/git-credential", patch(patch_git_credential))
        .route("/{id}/git-identity", get(get_git_identity).patch(patch_git_identity))
        .route("/{id}/pull", post(legacy_pull_repo))
        .route("/{id}/branch/switch", post(switch_branch))
        .route("/{id}/branch/create", post(create_branch))
        .route("/{id}/download", get(download_repo_zip))
        .route("/{id}/reset-permissions", post(reset_permissions))
        .route("/{id}/assistant-mode", get(get_assistant_mode).post(setup_assistant_mode))
        // Git subroutes
        .route("/{id}/git/status", get(git_status_handler))
        .route("/{id}/git/diff", get(git_diff_string))
        .route("/{id}/git/diff-full", get(git_diff_full))
        .route("/{id}/git/log", get(git_log))
        .route("/{id}/git/commit/{hash}", get(git_commit_details))
        .route("/{id}/git/commit/{hash}/diff", get(git_commit_file_diff))
        .route("/{id}/git/branches", get(git_branches).delete(git_delete_branch))
        .route("/{id}/git/branches/rename", post(git_rename_branch))
        .route("/{id}/git/integrate", post(git_integrate))
        .route("/{id}/git/fetch", post(git_fetch))
        .route("/{id}/git/pull", post(git_pull))
        .route("/{id}/git/push", post(git_push))
        .route("/{id}/git/commit", post(git_commit))
        .route("/{id}/git/commit-message", post(git_commit_message))
        .route("/{id}/git/stage", post(git_stage))
        .route("/{id}/git/unstage", post(git_unstage))
        .route("/{id}/git/discard", post(git_discard))
        .route("/{id}/git/reset", post(git_reset))
        .route("/{id}/git/stash", get(git_stash_list).post(git_stash_push))
        .route("/{id}/git/stash/{index}/apply", post(git_stash_apply))
        .route("/{id}/git/stash/{index}", delete(git_stash_drop))
        .route("/{id}/git/operation/continue", post(git_op_continue))
        .route("/{id}/git/operation/abort", post(git_op_abort))
        // Project Config
        .route("/{id}/project-config", get(get_project_config))
        .route("/{id}/project-config/actions", put(put_project_actions))
        .route("/{id}/project-config/worktree-setup", put(put_worktree_setup))
        .route("/{id}/project-config/trust", post(trust_project_config))
        .route("/{id}/project-config/move", post(move_project_item))
        .route("/{id}/project-config/actions/{action_id}/run", post(run_project_action))
}

pub fn resolve_full_path(state: &AppState, local_path: &str, source_path: Option<&str>) -> String {
    if let Some(sp) = source_path.filter(|s| !s.is_empty()) {
        return sp.to_string();
    }
    let p = PathBuf::from(local_path);
    if p.is_absolute() {
        local_path.to_string()
    } else {
        state.config.repos_path().join(local_path).to_string_lossy().to_string()
    }
}

pub async fn fetch_repo_model(state: &AppState, id: i64) -> AppResult<RepoModel> {
    if id == 0 {
        let dir = state.config.repos_path().join("assistant");
        let _ = tokio::fs::create_dir_all(&dir).await;
        return Ok(RepoModel {
            id: 0,
            name: Some("Assistant".to_string()),
            repo_url: None,
            local_path: "assistant".to_string(),
            full_path: dir.to_string_lossy().to_string(),
            source_path: None,
            branch: Some("main".to_string()),
            current_branch: None,
            default_branch: "main".to_string(),
            clone_status: "ready".to_string(),
            cloned_at: 0,
            last_pulled: None,
            last_accessed_at: None,
            git_credential_id: None,
            is_worktree: None,
            is_local: Some(true),
        });
    }

    let row = sqlx::query("SELECT * FROM repos WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("Repo not found".to_string()))?;

    row_to_repo_model(state, &row, true).await
}

async fn row_to_repo_model(
    state: &AppState,
    row: &sqlx::sqlite::SqliteRow,
    with_live_branch: bool,
) -> AppResult<RepoModel> {
    let id: i64 = row.try_get("id")?;
    let local_path: String = row.try_get("local_path")?;
    let source_path: Option<String> = row.try_get("source_path").ok().flatten();
    let full_path = resolve_full_path(state, &local_path, source_path.as_deref());
    let branch: Option<String> = row.try_get("branch").ok().flatten();
    let default_branch: String = row
        .try_get::<Option<String>, _>("default_branch")
        .ok()
        .flatten()
        .or_else(|| branch.clone())
        .unwrap_or_else(|| "main".to_string());

    let current_branch = if with_live_branch && id != 0 {
        current_git_branch(StdPath::new(&full_path))
            .await
            .ok()
            .or_else(|| branch.clone())
    } else if id == 0 {
        None
    } else {
        branch.clone()
    };

    let is_wt: bool = row.try_get::<Option<bool>, _>("is_worktree").ok().flatten().unwrap_or(false);
    let is_loc: bool = row.try_get::<Option<bool>, _>("is_local").ok().flatten().unwrap_or(false);

    let cred_id: Option<String> = sqlx::query_scalar(
        "SELECT value FROM repo_settings WHERE repo_id = ? AND key = 'gitCredentialId' LIMIT 1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .filter(|s: &String| !s.is_empty());

    Ok(RepoModel {
        id,
        name: row.try_get::<Option<String>, _>("name").ok().flatten(),
        repo_url: row.try_get::<Option<String>, _>("repo_url").ok().flatten(),
        local_path,
        full_path,
        source_path,
        branch,
        current_branch,
        default_branch,
        clone_status: row.try_get("clone_status").unwrap_or_else(|_| "ready".to_string()),
        cloned_at: row.try_get("cloned_at").unwrap_or(0),
        last_pulled: row.try_get("last_pulled").ok().flatten(),
        last_accessed_at: row.try_get("last_accessed_at").ok().flatten(),
        git_credential_id: cred_id,
        is_worktree: if is_wt { Some(true) } else { None },
        is_local: if is_loc { Some(true) } else { None },
    })
}

async fn list_repos(State(state): State<AppState>) -> AppResult<Json<Vec<RepoModel>>> {
    let rows = sqlx::query("SELECT * FROM repos")
        .fetch_all(&state.db)
        .await?;

    let mut repos = Vec::with_capacity(rows.len());
    for r in &rows {
        if let Ok(m) = row_to_repo_model(&state, r, true).await {
            repos.push(m);
        }
    }

    // Apply user_preferences.repoOrder if present
    let pref_raw: Option<String> = sqlx::query_scalar(
        "SELECT preferences FROM user_preferences WHERE user_id = 'default' LIMIT 1",
    )
    .fetch_optional(&state.db)
    .await?;

    let order_ids: Vec<i64> = pref_raw
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("repoOrder").and_then(|o| o.as_array()).cloned())
        .map(|arr| arr.iter().filter_map(|x| x.as_i64()).collect())
        .unwrap_or_default();

    repos.sort_by(|a, b| {
        let pa = order_ids.iter().position(|&id| id == a.id);
        let pb = order_ids.iter().position(|&id| id == b.id);
        match (pa, pb) {
            (Some(ia), Some(ib)) => ia.cmp(&ib),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => {
                let na = a.name.as_deref().unwrap_or(&a.local_path).to_lowercase();
                let nb = b.name.as_deref().unwrap_or(&b.local_path).to_lowercase();
                na.cmp(&nb)
            }
        }
    });

    Ok(Json(repos))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateRepoBody {
    repo_url: Option<String>,
    local_path: Option<String>,
    branch: Option<String>,
    directory_name: Option<String>,
    #[serde(default)]
    use_worktree: bool,
    base_branch: Option<String>,
}

async fn create_repo(
    State(state): State<AppState>,
    Json(payload): Json<CreateRepoBody>,
) -> AppResult<Json<Value>> {
    let now = Utc::now().timestamp_millis();

    if let Some(local_input) = payload.local_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let path = if StdPath::new(local_input).is_absolute() {
            PathBuf::from(local_input)
        } else {
            state.config.repos_path().join(local_input)
        };
        if !path.exists() {
            tokio::fs::create_dir_all(&path)
                .await
                .map_err(|e| AppError::BadRequest(format!("Failed to create directory: {e}")))?;
        }
        if !path.join(".git").exists() {
            let _ = run_git(&path, &["init", "-b", "main"]).await;
        }
        let branch = current_git_branch(&path).await.ok().or_else(|| Some("main".to_string()));
        let name = path.file_name().map(|n| n.to_string_lossy().to_string());
        let rel = path
            .strip_prefix(state.config.repos_path())
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| path.to_string_lossy().to_string());
        let source_path = if StdPath::new(local_input).is_absolute() {
            Some(path.to_string_lossy().to_string())
        } else {
            None
        };

        let res = sqlx::query(
            "INSERT INTO repos (repo_url, local_path, branch, default_branch, clone_status, cloned_at, is_worktree, is_local, source_path, last_accessed_at, name)
             VALUES (NULL, ?, ?, ?, 'ready', ?, ?, 1, ?, ?, ?)",
        )
        .bind(&rel)
        .bind(&branch)
        .bind(&branch)
        .bind(now)
        .bind(payload.use_worktree)
        .bind(&source_path)
        .bind(now)
        .bind(&name)
        .execute(&state.db)
        .await?;

        let model = fetch_repo_model(&state, res.last_insert_rowid()).await?;
        let mut val = serde_json::to_value(&model).unwrap();
        if payload.use_worktree {
            val["worktreeSetup"] = json!({ "status": "none" });
        }
        return Ok(Json(val));
    }

    let repo_url = payload
        .repo_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::BadRequest("Either repoUrl or localPath is required".to_string()))?;

    let dir_name = payload.directory_name.unwrap_or_else(|| {
        repo_url
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("repo")
            .trim_end_matches(".git")
            .to_string()
    });

    tokio::fs::create_dir_all(state.config.repos_path())
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let target_dir = state.config.repos_path().join(&dir_name);

    let mut cmd = Command::new("git");
    cmd.arg("clone");
    if let Some(ref br) = payload.branch.as_ref().or(payload.base_branch.as_ref()) {
        cmd.arg("-b").arg(br);
    }
    cmd.arg(repo_url).arg(&target_dir);

    let out = cmd.output().await.map_err(|e| AppError::Internal(e.into()))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(AppError::BadRequest(format!("git clone failed: {stderr}")));
    }

    let branch = current_git_branch(&target_dir).await.ok().or_else(|| Some("main".to_string()));
    let res = sqlx::query(
        "INSERT INTO repos (repo_url, local_path, branch, default_branch, clone_status, cloned_at, last_pulled, is_worktree, is_local, last_accessed_at, name)
         VALUES (?, ?, ?, ?, 'ready', ?, ?, ?, 0, ?, ?)",
    )
    .bind(repo_url)
    .bind(&dir_name)
    .bind(&branch)
    .bind(&branch)
    .bind(now)
    .bind(now)
    .bind(payload.use_worktree)
    .bind(now)
    .bind(&dir_name)
    .execute(&state.db)
    .await?;

    let model = fetch_repo_model(&state, res.last_insert_rowid()).await?;
    let mut val = serde_json::to_value(&model).unwrap();
    if payload.use_worktree {
        val["worktreeSetup"] = json!({ "status": "none" });
    }
    Ok(Json(val))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiscoverBody {
    root_path: Option<String>,
    max_depth: Option<usize>,
}

async fn discover_repos(
    State(state): State<AppState>,
    Json(body): Json<DiscoverBody>,
) -> AppResult<Json<Value>> {
    let root = body
        .root_path
        .map(PathBuf::from)
        .unwrap_or_else(|| state.config.repos_path());
    let max_depth = body.max_depth.unwrap_or(3).min(8);

    let mut found_git_dirs = Vec::new();
    collect_git_dirs(&root, max_depth, &mut found_git_dirs).await;

    let mut created = Vec::new();
    let mut existing_count = 0usize;
    let errors: Vec<Value> = Vec::new();
    let now = Utc::now().timestamp_millis();

    for path in found_git_dirs {
        let full_str = path.to_string_lossy().to_string();
        let rel = path
            .strip_prefix(state.config.repos_path())
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| full_str.clone());

        let exists: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM repos WHERE local_path = ? OR source_path = ? LIMIT 1",
        )
        .bind(&rel)
        .bind(&full_str)
        .fetch_optional(&state.db)
        .await?;

        if exists.is_some() {
            existing_count += 1;
            continue;
        }

        let branch = current_git_branch(&path).await.ok().or_else(|| Some("main".to_string()));
        let name = path.file_name().map(|n| n.to_string_lossy().to_string());
        let source_path = if path.starts_with(state.config.repos_path()) {
            None
        } else {
            Some(full_str.clone())
        };

        if let Ok(res) = sqlx::query(
            "INSERT INTO repos (local_path, branch, default_branch, clone_status, cloned_at, is_local, source_path, last_accessed_at, name)
             VALUES (?, ?, ?, 'ready', ?, 1, ?, ?, ?)",
        )
        .bind(&rel)
        .bind(&branch)
        .bind(&branch)
        .bind(now)
        .bind(&source_path)
        .bind(now)
        .bind(&name)
        .execute(&state.db)
        .await
        {
            if let Ok(m) = fetch_repo_model(&state, res.last_insert_rowid()).await {
                created.push(m);
            }
        }
    }

    Ok(Json(json!({
        "repos": created,
        "discoveredCount": created.len(),
        "existingCount": existing_count,
        "errors": errors,
    })))
}

async fn collect_git_dirs(dir: &StdPath, depth: usize, out: &mut Vec<PathBuf>) {
    if dir.join(".git").exists() {
        out.push(dir.to_path_buf());
        return;
    }
    if depth == 0 {
        return;
    }
    let Ok(mut rd) = tokio::fs::read_dir(dir).await else {
        return;
    };
    while let Ok(Some(entry)) = rd.next_entry().await {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if matches!(name.as_str(), "node_modules" | "target" | ".git") {
            continue;
        }
        if p.is_dir() {
            Box::pin(collect_git_dirs(&p, depth - 1, out)).await;
        }
    }
}

#[derive(Deserialize)]
struct OrderBody {
    order: Vec<i64>,
}

async fn update_repo_order(
    State(state): State<AppState>,
    Json(body): Json<OrderBody>,
) -> AppResult<Json<Value>> {
    let now = Utc::now().timestamp_millis();
    let existing: Option<String> = sqlx::query_scalar(
        "SELECT preferences FROM user_preferences WHERE user_id = 'default' LIMIT 1",
    )
    .fetch_optional(&state.db)
    .await?;

    let mut prefs = existing
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or_else(|| json!({}));
    prefs["repoOrder"] = json!(body.order);

    sqlx::query(
        "INSERT INTO user_preferences (user_id, preferences, updated_at)
         VALUES ('default', ?, ?)
         ON CONFLICT(user_id) DO UPDATE SET preferences = excluded.preferences, updated_at = excluded.updated_at",
    )
    .bind(serde_json::to_string(&prefs).unwrap_or_else(|_| "{}".to_string()))
    .bind(now)
    .execute(&state.db)
    .await?;

    Ok(Json(json!({ "success": true })))
}

async fn get_repo(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<RepoModel>> {
    Ok(Json(fetch_repo_model(&state, id).await?))
}

#[derive(Deserialize)]
struct RenameBody {
    name: Option<String>,
}

async fn rename_repo(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<RenameBody>,
) -> AppResult<Json<RepoModel>> {
    if id == 0 {
        return Err(AppError::BadRequest("Cannot rename assistant workspace".to_string()));
    }
    let cleaned = body
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    sqlx::query("UPDATE repos SET name = ? WHERE id = ?")
        .bind(&cleaned)
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(Json(fetch_repo_model(&state, id).await?))
}

async fn delete_repo(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    body_bytes: Bytes,
) -> AppResult<Json<Value>> {
    if id == 0 {
        return Err(AppError::Forbidden("Cannot delete assistant workspace".to_string()));
    }
    let _ = fetch_repo_model(&state, id).await?;
    let _opts: Value = if body_bytes.is_empty() {
        json!({})
    } else {
        serde_json::from_slice(&body_bytes).unwrap_or_else(|_| json!({}))
    };

    sqlx::query("DELETE FROM repos WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "success": true })))
}

async fn list_siblings(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Vec<Value>>> {
    let repo = fetch_repo_model(&state, id).await?;
    let mut out = Vec::new();

    if let Ok(wt_raw) = run_git(StdPath::new(&repo.full_path), &["worktree", "list", "--porcelain"]).await {
        let mut cur_path: Option<String> = None;
        let mut cur_branch: Option<String> = None;
        for line in wt_raw.lines().chain(std::iter::once("")) {
            if let Some(p) = line.strip_prefix("worktree ") {
                cur_path = Some(p.trim().to_string());
            } else if let Some(b) = line.strip_prefix("branch refs/heads/") {
                cur_branch = Some(b.trim().to_string());
            } else if line.is_empty() {
                if let Some(p) = cur_path.take() {
                    let br = cur_branch.take();
                    if p != repo.full_path {
                        let name = StdPath::new(&p)
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string());
                        out.push(json!({
                            "id": repo.id,
                            "name": name,
                            "localPath": p,
                            "fullPath": p,
                            "branch": br,
                            "currentBranch": br,
                            "defaultBranch": repo.default_branch,
                            "cloneStatus": "ready",
                            "clonedAt": repo.cloned_at,
                            "isWorktree": true,
                            "worktreeSource": "git",
                        }));
                    }
                }
            }
        }
    }

    Ok(Json(out))
}

#[derive(Deserialize)]
struct CreateWorkspaceBody {
    name: Option<String>,
}

async fn create_workspace(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<CreateWorkspaceBody>,
) -> AppResult<Json<Value>> {
    let repo = fetch_repo_model(&state, id).await?;
    let wt_name = body
        .name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("wt-{}", &uuid::Uuid::new_v4().simple().to_string()[..6]));
    let wt_dir = state
        .config
        .workspace_path
        .join("worktrees")
        .join(format!("{}-{}", repo.id, wt_name));
    if let Some(parent) = wt_dir.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }

    let wt_str = wt_dir.to_string_lossy().to_string();
    run_git(
        StdPath::new(&repo.full_path),
        &["worktree", "add", "-b", &wt_name, &wt_str],
    )
    .await?;

    Ok(Json(json!({
        "directory": wt_str,
        "worktreeSetup": { "status": "none" },
    })))
}

#[derive(Deserialize)]
struct DeleteWorkspaceBody {
    directory: String,
}

async fn delete_workspace(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<DeleteWorkspaceBody>,
) -> AppResult<Json<Value>> {
    let repo = fetch_repo_model(&state, id).await?;
    let _ = run_git(
        StdPath::new(&repo.full_path),
        &["worktree", "remove", "--force", &body.directory],
    )
    .await;
    Ok(Json(json!({ "success": true })))
}

async fn touch_repo_access(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    if id != 0 {
        let now = Utc::now().timestamp_millis();
        sqlx::query("UPDATE repos SET last_accessed_at = ? WHERE id = ?")
            .bind(now)
            .bind(id)
            .execute(&state.db)
            .await?;
    }
    Ok(Json(json!({ "success": true })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CredentialPatch {
    credential_id: Option<String>,
}

async fn patch_git_credential(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<CredentialPatch>,
) -> AppResult<Json<RepoModel>> {
    let now = Utc::now().timestamp_millis();
    match body.credential_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(cid) => {
            sqlx::query(
                "INSERT INTO repo_settings (repo_id, key, value, updated_at) VALUES (?, 'gitCredentialId', ?, ?)
                 ON CONFLICT(repo_id, key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            )
            .bind(id)
            .bind(cid)
            .bind(now)
            .execute(&state.db)
            .await?;
        }
        None => {
            sqlx::query("DELETE FROM repo_settings WHERE repo_id = ? AND key = 'gitCredentialId'")
                .bind(id)
                .execute(&state.db)
                .await?;
        }
    }
    Ok(Json(fetch_repo_model(&state, id).await?))
}

async fn get_git_identity(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let repo = fetch_repo_model(&state, id).await?;
    let name = run_git(StdPath::new(&repo.full_path), &["config", "user.name"])
        .await
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let email = run_git(StdPath::new(&repo.full_path), &["config", "user.email"])
        .await
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let scope = if name.is_some() || email.is_some() {
        "repository"
    } else {
        "none"
    };
    Ok(Json(json!({
        "name": name,
        "email": email,
        "scope": scope,
        "presetId": null,
    })))
}

async fn patch_git_identity(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let preset_id = body.get("identityId").and_then(|v| v.as_str());
    if preset_id.is_none() {
        let repo = fetch_repo_model(&state, id).await?;
        let _ = run_git(StdPath::new(&repo.full_path), &["config", "--unset", "user.name"]).await;
        let _ = run_git(StdPath::new(&repo.full_path), &["config", "--unset", "user.email"]).await;
    }
    get_git_identity(State(state), Path(id)).await
}

async fn legacy_pull_repo(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<RepoModel>> {
    let repo = fetch_repo_model(&state, id).await?;
    run_git(StdPath::new(&repo.full_path), &["pull"]).await?;
    let now = Utc::now().timestamp_millis();
    sqlx::query("UPDATE repos SET last_pulled = ? WHERE id = ?")
        .bind(now)
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(Json(fetch_repo_model(&state, id).await?))
}

#[derive(Deserialize)]
struct BranchBody {
    branch: String,
}

async fn switch_branch(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<BranchBody>,
) -> AppResult<Json<RepoModel>> {
    let repo = fetch_repo_model(&state, id).await?;
    run_git(StdPath::new(&repo.full_path), &["checkout", &body.branch]).await?;
    sqlx::query("UPDATE repos SET branch = ? WHERE id = ?")
        .bind(&body.branch)
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(Json(fetch_repo_model(&state, id).await?))
}

async fn create_branch(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<BranchBody>,
) -> AppResult<Json<RepoModel>> {
    let repo = fetch_repo_model(&state, id).await?;
    run_git(StdPath::new(&repo.full_path), &["checkout", "-b", &body.branch]).await?;
    sqlx::query("UPDATE repos SET branch = ? WHERE id = ?")
        .bind(&body.branch)
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(Json(fetch_repo_model(&state, id).await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZipQuery {
    pub include_git: Option<String>,
}

async fn download_repo_zip(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<ZipQuery>,
) -> AppResult<Response> {
    let repo = fetch_repo_model(&state, id).await?;
    let include_git = query.include_git.as_deref() == Some("true");
    build_dir_zip_response(StdPath::new(&repo.full_path), include_git).await
}

pub async fn build_dir_zip_response(root: &StdPath, include_git: bool) -> AppResult<Response> {
    let root_buf = root.to_path_buf();
    let zip_bytes = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<u8>> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            add_dir_to_zip(&mut zw, &root_buf, &root_buf, include_git, opts)?;
            zw.finish()?;
        }
        Ok(cursor.into_inner())
    })
    .await
    .map_err(|e| AppError::Internal(e.into()))?
    .map_err(AppError::Internal)?;

    let basename = root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "workspace".to_string());

    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/zip")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{basename}.zip\""),
        )
        .header(header::CONTENT_LENGTH, zip_bytes.len())
        .body(Body::from(zip_bytes))
        .unwrap())
}

fn add_dir_to_zip<W: Write + std::io::Seek>(
    zw: &mut zip::ZipWriter<W>,
    base: &StdPath,
    dir: &StdPath,
    include_git: bool,
    opts: SimpleFileOptions,
) -> anyhow::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name == "node_modules" || name == "target" || (!include_git && name == ".git") {
            continue;
        }
        let rel = path.strip_prefix(base)?.to_string_lossy().replace('\\', "/");
        if path.is_dir() {
            add_dir_to_zip(zw, base, &path, include_git, opts)?;
        } else if path.is_file() {
            zw.start_file(rel, opts)?;
            let bytes = std::fs::read(&path)?;
            zw.write_all(&bytes)?;
        }
    }
    Ok(())
}

async fn reset_permissions() -> Json<Value> {
    Json(json!({ "removed": 0 }))
}

async fn get_assistant_mode(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let dir = state.config.repos_path().join("assistant");
    let agents_md = dir.join("AGENTS.md");
    let opencode_json = dir.join("opencode.json");
    Ok(Json(json!({
        "repoId": id,
        "directory": dir.to_string_lossy(),
        "relativePath": "repos/assistant",
        "files": {
            "agentsMd": { "path": agents_md.to_string_lossy(), "exists": agents_md.exists(), "created": false },
            "opencodeJson": { "path": opencode_json.to_string_lossy(), "exists": opencode_json.exists(), "created": false },
        }
    })))
}

async fn setup_assistant_mode(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let dir = state.config.repos_path().join("assistant");
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let agents_md = dir.join("AGENTS.md");
    let mut created_agents = false;
    if !agents_md.exists() {
        let _ = tokio::fs::write(&agents_md, "# Assistant Workspace\n").await;
        created_agents = true;
    }
    let opencode_json = dir.join("opencode.json");
    let mut created_cfg = false;
    if !opencode_json.exists() {
        let _ = tokio::fs::write(&opencode_json, "{\n  \"$schema\": \"https://opencode.ai/config.json\"\n}\n").await;
        created_cfg = true;
    }
    Ok(Json(json!({
        "repoId": id,
        "directory": dir.to_string_lossy(),
        "relativePath": "repos/assistant",
        "files": {
            "agentsMd": { "path": agents_md.to_string_lossy(), "exists": true, "created": created_agents },
            "opencodeJson": { "path": opencode_json.to_string_lossy(), "exists": true, "created": created_cfg },
        }
    })))
}

// === GIT HANDLERS ===

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BatchStatusBody {
    repo_ids: Vec<i64>,
}

async fn git_status_batch(
    State(state): State<AppState>,
    Json(body): Json<BatchStatusBody>,
) -> Json<HashMap<String, GitStatusResponse>> {
    let mut out = HashMap::new();
    for id in body.repo_ids {
        if id == 0 {
            continue;
        }
        if let Ok(repo) = fetch_repo_model(&state, id).await {
            if let Ok(st) = compute_git_status(StdPath::new(&repo.full_path)).await {
                out.insert(id.to_string(), st);
            }
        }
    }
    Json(out)
}

async fn git_status_handler(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<GitStatusResponse>> {
    let repo = fetch_repo_model(&state, id).await?;
    let st = compute_git_status(StdPath::new(&repo.full_path)).await?;
    Ok(Json(st))
}

pub async fn compute_git_status(dir: &StdPath) -> AppResult<GitStatusResponse> {
    let branch = current_git_branch(dir).await.unwrap_or_else(|_| "HEAD".to_string());
    let (ahead, behind) = git_ahead_behind(dir).await;
    let porcelain = run_git(dir, &["status", "--porcelain=v1", "-uall"])
        .await
        .unwrap_or_default();

    let mut files = Vec::new();
    for line in porcelain.lines() {
        if line.len() < 4 {
            continue;
        }
        let x = line.chars().next().unwrap_or(' ');
        let y = line.chars().nth(1).unwrap_or(' ');
        let raw_path = &line[3..];
        let (old_path, path) = if let Some((o, n)) = raw_path.split_once(" -> ") {
            (Some(o.to_string()), n.to_string())
        } else {
            (None, raw_path.to_string())
        };

        if x == '?' && y == '?' {
            files.push(GitFileStatus {
                path,
                status: "untracked".to_string(),
                staged: false,
                old_path: None,
                additions: None,
                deletions: None,
            });
            continue;
        }

        if x != ' ' && x != '?' {
            files.push(GitFileStatus {
                path: path.clone(),
                status: map_git_code(x),
                staged: true,
                old_path: old_path.clone(),
                additions: None,
                deletions: None,
            });
        }
        if y != ' ' && y != '?' {
            files.push(GitFileStatus {
                path,
                status: map_git_code(y),
                staged: false,
                old_path,
                additions: None,
                deletions: None,
            });
        }
    }

    let git_dir = dir.join(".git");
    let operation = if git_dir.join("MERGE_HEAD").exists() {
        Some(json!({ "kind": "merge", "conflictedFiles": [] }))
    } else if git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists() {
        Some(json!({ "kind": "rebase", "conflictedFiles": [] }))
    } else if git_dir.join("CHERRY_PICK_HEAD").exists() {
        Some(json!({ "kind": "cherry-pick", "conflictedFiles": [] }))
    } else {
        None
    };

    Ok(GitStatusResponse {
        branch,
        ahead,
        behind,
        has_changes: !files.is_empty(),
        files,
        operation,
    })
}

fn map_git_code(c: char) -> String {
    match c {
        'A' => "added",
        'D' => "deleted",
        'R' => "renamed",
        'C' => "copied",
        _ => "modified",
    }
    .to_string()
}

async fn git_ahead_behind(dir: &StdPath) -> (i64, i64) {
    if let Ok(raw) = run_git(dir, &["rev-list", "--left-right", "--count", "HEAD...@{upstream}"]).await {
        let mut parts = raw.split_whitespace();
        let ahead = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let behind = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        return (ahead, behind);
    }
    (0, 0)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiffQuery {
    path: String,
    include_staged: Option<String>,
}

async fn git_diff_string(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<DiffQuery>,
) -> AppResult<Json<String>> {
    let repo = fetch_repo_model(&state, id).await?;
    let diff = run_git(StdPath::new(&repo.full_path), &["diff", "HEAD", "--", &query.path])
        .await
        .unwrap_or_default();
    Ok(Json(diff))
}

async fn git_diff_full(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<DiffQuery>,
) -> AppResult<Json<Value>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = StdPath::new(&repo.full_path);
    let args = if query.include_staged.as_deref() == Some("true") {
        vec!["diff", "--cached", "--", &query.path]
    } else {
        vec!["diff", "HEAD", "--", &query.path]
    };
    let mut diff = run_git(dir, &args).await.unwrap_or_default();
    if diff.is_empty() {
        let target = dir.join(&query.path);
        if target.is_file() {
            if let Ok(content) = tokio::fs::read_to_string(&target).await {
                let lines: Vec<String> = content.lines().map(|l| format!("+{l}")).collect();
                diff = format!(
                    "--- /dev/null\n+++ b/{}\n@@ -0,0 +1,{} @@\n{}",
                    query.path,
                    lines.len(),
                    lines.join("\n")
                );
            }
        }
    }
    let (adds, dels) = count_diff_lines(&diff);
    Ok(Json(json!({
        "path": query.path,
        "status": "modified",
        "diff": diff,
        "additions": adds,
        "deletions": dels,
        "isBinary": false,
    })))
}

fn count_diff_lines(diff: &str) -> (usize, usize) {
    let mut a = 0;
    let mut d = 0;
    for l in diff.lines() {
        if l.starts_with('+') && !l.starts_with("+++") {
            a += 1;
        } else if l.starts_with('-') && !l.starts_with("---") {
            d += 1;
        }
    }
    (a, d)
}

#[derive(Deserialize)]
struct LogQuery {
    limit: Option<usize>,
    branch: Option<String>,
}

async fn git_log(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<LogQuery>,
) -> AppResult<Json<Value>> {
    let repo = fetch_repo_model(&state, id).await?;
    let limit = query.limit.unwrap_or(15).min(200).to_string();
    let mut args = vec![
        "log",
        "-n",
        &limit,
        "--format=%H%x1f%an%x1f%ae%x1f%at%x1f%s",
    ];
    if let Some(ref b) = query.branch {
        args.push(b);
    }
    let raw = run_git(StdPath::new(&repo.full_path), &args)
        .await
        .unwrap_or_default();

    let commits: Vec<Value> = raw
        .lines()
        .filter_map(|line| {
            let p: Vec<&str> = line.split('\x1f').collect();
            if p.len() >= 5 {
                Some(json!({
                    "hash": p[0],
                    "authorName": p[1],
                    "authorEmail": p[2],
                    "date": p[3],
                    "message": p[4],
                }))
            } else {
                None
            }
        })
        .collect();

    Ok(Json(json!({ "commits": commits })))
}

async fn git_commit_details(
    State(state): State<AppState>,
    Path((id, hash)): Path<(i64, String)>,
) -> AppResult<Json<Value>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = StdPath::new(&repo.full_path);
    let meta = run_git(dir, &["show", "-s", "--format=%H%x1f%an%x1f%ae%x1f%at%x1f%B", &hash]).await?;
    let parts: Vec<&str> = meta.splitn(5, '\x1f').collect();
    if parts.len() < 5 {
        return Err(AppError::NotFound("Commit not found".to_string()));
    }

    let numstat = run_git(dir, &["show", "--numstat", "--format=", &hash])
        .await
        .unwrap_or_default();
    let files: Vec<Value> = numstat
        .lines()
        .filter_map(|l| {
            let cols: Vec<&str> = l.split('\t').collect();
            if cols.len() >= 3 {
                Some(json!({
                    "path": cols[2],
                    "status": "modified",
                    "additions": cols[0].parse::<usize>().unwrap_or(0),
                    "deletions": cols[1].parse::<usize>().unwrap_or(0),
                }))
            } else {
                None
            }
        })
        .collect();

    Ok(Json(json!({
        "hash": parts[0],
        "authorName": parts[1],
        "authorEmail": parts[2],
        "date": parts[3],
        "message": parts[4].trim(),
        "files": files,
    })))
}

async fn git_commit_file_diff(
    State(state): State<AppState>,
    Path((id, hash)): Path<(i64, String)>,
    Query(query): Query<DiffQuery>,
) -> AppResult<Json<Value>> {
    let repo = fetch_repo_model(&state, id).await?;
    let diff = run_git(
        StdPath::new(&repo.full_path),
        &["show", "--format=", &hash, "--", &query.path],
    )
    .await
    .unwrap_or_default();
    let (adds, dels) = count_diff_lines(&diff);
    Ok(Json(json!({
        "path": query.path,
        "status": "modified",
        "diff": diff,
        "additions": adds,
        "deletions": dels,
        "isBinary": false,
    })))
}

async fn git_branches(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = StdPath::new(&repo.full_path);
    let current = current_git_branch(dir).await.unwrap_or_default();
    let (ahead, behind) = git_ahead_behind(dir).await;

    let local_raw = run_git(dir, &["for-each-ref", "--format=%(refname:short)\t%(upstream:short)", "refs/heads"])
        .await
        .unwrap_or_default();
    let mut branches = Vec::new();
    for line in local_raw.lines() {
        let mut sp = line.split('\t');
        let name = sp.next().unwrap_or_default().trim();
        if name.is_empty() {
            continue;
        }
        let upstream = sp.next().map(str::trim).filter(|s| !s.is_empty());
        branches.push(json!({
            "name": name,
            "type": "local",
            "current": name == current,
            "upstream": upstream,
        }));
    }

    let remote_raw = run_git(dir, &["for-each-ref", "--format=%(refname:short)", "refs/remotes"])
        .await
        .unwrap_or_default();
    for line in remote_raw.lines() {
        let name = line.trim();
        if name.is_empty() || name.ends_with("/HEAD") {
            continue;
        }
        branches.push(json!({
            "name": format!("remotes/{name}"),
            "type": "remote",
            "current": false,
        }));
    }

    Ok(Json(json!({
        "branches": branches,
        "status": { "ahead": ahead, "behind": behind },
    })))
}

#[derive(Deserialize)]
struct RenameBranchBody {
    from: String,
    to: String,
}

async fn git_rename_branch(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<RenameBranchBody>,
) -> AppResult<Json<GitStatusResponse>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = StdPath::new(&repo.full_path);
    run_git(dir, &["branch", "-m", &body.from, &body.to]).await?;
    Ok(Json(compute_git_status(dir).await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeleteBranchBody {
    name: String,
    #[serde(default)]
    force: bool,
    #[serde(default)]
    delete_remote: bool,
}

async fn git_delete_branch(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<DeleteBranchBody>,
) -> AppResult<Json<Value>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = StdPath::new(&repo.full_path);
    let flag = if body.force { "-D" } else { "-d" };
    run_git(dir, &["branch", flag, &body.name]).await?;
    let mut remote_deleted = false;
    if body.delete_remote {
        remote_deleted = run_git(dir, &["push", "origin", "--delete", &body.name])
            .await
            .is_ok();
    }
    let st = compute_git_status(dir).await?;
    Ok(Json(json!({ "remoteDeleted": remote_deleted, "status": st })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IntegrateBody {
    target_branch: String,
}

async fn git_integrate(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<IntegrateBody>,
) -> AppResult<Json<Value>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = StdPath::new(&repo.full_path);
    run_git(dir, &["merge", &body.target_branch]).await?;
    let st = compute_git_status(dir).await?;
    Ok(Json(json!({
        "targetRepoId": id,
        "integratedCommits": 1,
        "targetStatus": st,
    })))
}

async fn git_fetch(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<GitStatusResponse>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = StdPath::new(&repo.full_path);
    run_git(dir, &["fetch", "--all", "--prune"]).await?;
    Ok(Json(compute_git_status(dir).await?))
}

async fn git_pull(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<GitStatusResponse>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = StdPath::new(&repo.full_path);
    run_git(dir, &["pull"]).await?;
    let now = Utc::now().timestamp_millis();
    let _ = sqlx::query("UPDATE repos SET last_pulled = ? WHERE id = ?")
        .bind(now)
        .bind(id)
        .execute(&state.db)
        .await;
    Ok(Json(compute_git_status(dir).await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PushBody {
    #[serde(default)]
    set_upstream: bool,
}

async fn git_push(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    body_bytes: Bytes,
) -> AppResult<Json<GitStatusResponse>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = StdPath::new(&repo.full_path);
    let body: PushBody = serde_json::from_slice(&body_bytes).unwrap_or(PushBody { set_upstream: false });
    if body.set_upstream {
        let br = current_git_branch(dir).await.unwrap_or_else(|_| "main".to_string());
        run_git(dir, &["push", "-u", "origin", &br]).await?;
    } else {
        run_git(dir, &["push"]).await?;
    }
    Ok(Json(compute_git_status(dir).await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitBody {
    message: String,
    staged_paths: Option<Vec<String>>,
}

async fn git_commit(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<CommitBody>,
) -> AppResult<Json<GitStatusResponse>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = StdPath::new(&repo.full_path);
    if let Some(ref paths) = body.staged_paths {
        if !paths.is_empty() {
            let mut args = vec!["add", "--"];
            for p in paths {
                args.push(p.as_str());
            }
            run_git(dir, &args).await?;
        }
    } else {
        // If nothing staged yet, stage tracked/modified or let git commit run on staged
        let staged_check = run_git(dir, &["diff", "--cached", "--name-only"])
            .await
            .unwrap_or_default();
        if staged_check.trim().is_empty() {
            run_git(dir, &["add", "-A"]).await?;
        }
    }
    run_git(dir, &["commit", "-m", &body.message]).await?;
    Ok(Json(compute_git_status(dir).await?))
}

async fn git_commit_message(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = StdPath::new(&repo.full_path);
    let names = run_git(dir, &["diff", "--cached", "--name-only"])
        .await
        .unwrap_or_default();
    let files: Vec<&str> = names.lines().filter(|s| !s.is_empty()).collect();
    if files.is_empty() {
        return Err(AppError::BadRequest("No staged changes to summarize".to_string()));
    }
    let summary = if files.len() == 1 {
        format!("chore: update {}", files[0])
    } else {
        format!("chore: update {} files ({}, ...)", files.len(), files[0])
    };
    Ok(Json(json!({ "message": summary })))
}

#[derive(Deserialize)]
struct PathsBody {
    paths: Vec<String>,
    #[serde(default)]
    staged: bool,
}

async fn git_stage(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<PathsBody>,
) -> AppResult<Json<GitStatusResponse>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = StdPath::new(&repo.full_path);
    if body.paths.is_empty() {
        run_git(dir, &["add", "-A"]).await?;
    } else {
        let mut args = vec!["add", "--"];
        for p in &body.paths {
            args.push(p.as_str());
        }
        run_git(dir, &args).await?;
    }
    Ok(Json(compute_git_status(dir).await?))
}

async fn git_unstage(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<PathsBody>,
) -> AppResult<Json<GitStatusResponse>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = StdPath::new(&repo.full_path);
    if body.paths.is_empty() {
        run_git(dir, &["reset", "HEAD"]).await?;
    } else {
        let mut args = vec!["reset", "HEAD", "--"];
        for p in &body.paths {
            args.push(p.as_str());
        }
        run_git(dir, &args).await?;
    }
    Ok(Json(compute_git_status(dir).await?))
}

async fn git_discard(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<PathsBody>,
) -> AppResult<Json<GitStatusResponse>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = StdPath::new(&repo.full_path);
    for p in &body.paths {
        if body.staged {
            let _ = run_git(dir, &["checkout", "HEAD", "--", p]).await;
        } else if run_git(dir, &["checkout", "--", p]).await.is_err() {
            let target = dir.join(p);
            if target.exists() {
                let _ = tokio::fs::remove_file(&target).await;
            }
        }
    }
    Ok(Json(compute_git_status(dir).await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResetBody {
    commit_hash: String,
}

async fn git_reset(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<ResetBody>,
) -> AppResult<Json<GitStatusResponse>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = StdPath::new(&repo.full_path);
    run_git(dir, &["reset", "--hard", &body.commit_hash]).await?;
    Ok(Json(compute_git_status(dir).await?))
}

async fn git_stash_list(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let repo = fetch_repo_model(&state, id).await?;
    let raw = run_git(
        StdPath::new(&repo.full_path),
        &["stash", "list", "--format=%gd%x1f%H%x1f%at%x1f%gs"],
    )
    .await
    .unwrap_or_default();

    let stashes: Vec<Value> = raw
        .lines()
        .enumerate()
        .filter_map(|(idx, line)| {
            let p: Vec<&str> = line.split('\x1f').collect();
            if p.len() >= 4 {
                Some(json!({
                    "index": idx,
                    "ref": p[0],
                    "hash": p[1],
                    "date": p[2],
                    "message": p[3],
                    "branch": null,
                }))
            } else {
                None
            }
        })
        .collect();

    Ok(Json(json!({ "stashes": stashes })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StashPushBody {
    message: Option<String>,
    include_untracked: Option<bool>,
}

async fn git_stash_push(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<StashPushBody>,
) -> AppResult<Json<GitStatusResponse>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = StdPath::new(&repo.full_path);
    let mut args = vec!["stash", "push"];
    if body.include_untracked.unwrap_or(true) {
        args.push("-u");
    }
    if let Some(ref m) = body.message {
        args.push("-m");
        args.push(m.as_str());
    }
    run_git(dir, &args).await?;
    Ok(Json(compute_git_status(dir).await?))
}

#[derive(Deserialize)]
struct StashApplyBody {
    #[serde(default)]
    pop: bool,
}

async fn git_stash_apply(
    State(state): State<AppState>,
    Path((id, index)): Path<(i64, usize)>,
    Json(body): Json<StashApplyBody>,
) -> AppResult<Json<GitStatusResponse>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = StdPath::new(&repo.full_path);
    let sref = format!("stash@{{{index}}}");
    let sub = if body.pop { "pop" } else { "apply" };
    run_git(dir, &["stash", sub, &sref]).await?;
    Ok(Json(compute_git_status(dir).await?))
}

async fn git_stash_drop(
    State(state): State<AppState>,
    Path((id, index)): Path<(i64, usize)>,
) -> AppResult<Json<GitStatusResponse>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = StdPath::new(&repo.full_path);
    let sref = format!("stash@{{{index}}}");
    run_git(dir, &["stash", "drop", &sref]).await?;
    Ok(Json(compute_git_status(dir).await?))
}

async fn git_op_continue(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<GitStatusResponse>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = StdPath::new(&repo.full_path);
    if dir.join(".git/MERGE_HEAD").exists() {
        run_git(dir, &["commit", "--no-edit"]).await?;
    } else if dir.join(".git/rebase-merge").exists() || dir.join(".git/rebase-apply").exists() {
        run_git(dir, &["rebase", "--continue"]).await?;
    } else if dir.join(".git/CHERRY_PICK_HEAD").exists() {
        run_git(dir, &["cherry-pick", "--continue"]).await?;
    }
    Ok(Json(compute_git_status(dir).await?))
}

async fn git_op_abort(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<GitStatusResponse>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = StdPath::new(&repo.full_path);
    if dir.join(".git/MERGE_HEAD").exists() {
        run_git(dir, &["merge", "--abort"]).await?;
    } else if dir.join(".git/rebase-merge").exists() || dir.join(".git/rebase-apply").exists() {
        run_git(dir, &["rebase", "--abort"]).await?;
    } else if dir.join(".git/CHERRY_PICK_HEAD").exists() {
        run_git(dir, &["cherry-pick", "--abort"]).await?;
    }
    Ok(Json(compute_git_status(dir).await?))
}

// === PROJECT CONFIG ===

async fn build_project_config_json(state: &AppState, repo_id: i64, dir: &StdPath) -> AppResult<Value> {
    let personal_actions_raw: Option<String> = sqlx::query_scalar(
        "SELECT value FROM repo_settings WHERE repo_id = ? AND key = 'projectActions' LIMIT 1",
    )
    .bind(repo_id)
    .fetch_optional(&state.db)
    .await?;

    let personal_setup_raw: Option<String> = sqlx::query_scalar(
        "SELECT value FROM repo_settings WHERE repo_id = ? AND key = 'worktreeSetup' LIMIT 1",
    )
    .bind(repo_id)
    .fetch_optional(&state.db)
    .await?;

    let trusted_hash: Option<String> = sqlx::query_scalar(
        "SELECT value FROM repo_settings WHERE repo_id = ? AND key = 'trustedProjectConfigHash' LIMIT 1",
    )
    .bind(repo_id)
    .fetch_optional(&state.db)
    .await?;

    let mut actions: Vec<Value> = personal_actions_raw
        .and_then(|s| serde_json::from_str::<Vec<Value>>(&s).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|mut a| {
            a["source"] = json!("personal");
            a
        })
        .collect();

    let mut worktree_setup: Vec<Value> = personal_setup_raw
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|cmd| json!({ "command": cmd, "source": "personal" }))
        .collect();

    let repo_cfg_file = dir.join(".ocm").join("project.json");
    let mut exists = false;
    let mut hash: Option<String> = None;
    let mut trusted = false;
    let mut executable: Option<Value> = None;

    if repo_cfg_file.is_file() {
        if let Ok(bytes) = tokio::fs::read(&repo_cfg_file).await {
            exists = true;
            let h = hex::encode(Sha256::digest(&bytes));
            trusted = trusted_hash.as_deref() == Some(h.as_str());
            hash = Some(h);
            if let Ok(parsed) = serde_json::from_slice::<Value>(&bytes) {
                let r_actions = parsed
                    .get("projectActions")
                    .or_else(|| parsed.get("actions"))
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                let r_setup = parsed
                    .get("setupWorktree")
                    .or_else(|| parsed.get("worktreeSetup"))
                    .or_else(|| parsed.get("setup"))
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                if trusted {
                    for mut ra in r_actions.clone() {
                        ra["source"] = json!("repo");
                        actions.push(ra);
                    }
                    for rs in &r_setup {
                        if let Some(cmd) = rs.as_str() {
                            worktree_setup.push(json!({ "command": cmd, "source": "repo" }));
                        }
                    }
                }
                executable = Some(json!({
                    "actions": r_actions,
                    "setup": r_setup,
                }));
            }
        }
    }

    Ok(json!({
        "actions": actions,
        "worktreeSetup": worktree_setup,
        "repoFile": {
            "path": ".ocm/project.json",
            "exists": exists,
            "trusted": trusted,
            "hash": hash,
            "executable": executable,
            "warnings": [],
        }
    }))
}

#[derive(Deserialize)]
struct DirQuery {
    directory: Option<String>,
}

async fn get_project_config(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(q): Query<DirQuery>,
) -> AppResult<Json<Value>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = q.directory.unwrap_or(repo.full_path);
    Ok(Json(build_project_config_json(&state, id, StdPath::new(&dir)).await?))
}

#[derive(Deserialize)]
struct PutActionsBody {
    actions: Vec<Value>,
}

async fn put_project_actions(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(q): Query<DirQuery>,
    Json(body): Json<PutActionsBody>,
) -> AppResult<Json<Value>> {
    let repo = fetch_repo_model(&state, id).await?;
    let now = Utc::now().timestamp_millis();
    sqlx::query(
        "INSERT INTO repo_settings (repo_id, key, value, updated_at) VALUES (?, 'projectActions', ?, ?)
         ON CONFLICT(repo_id, key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
    )
    .bind(id)
    .bind(serde_json::to_string(&body.actions).unwrap_or_else(|_| "[]".to_string()))
    .bind(now)
    .execute(&state.db)
    .await?;
    let dir = q.directory.unwrap_or(repo.full_path);
    Ok(Json(build_project_config_json(&state, id, StdPath::new(&dir)).await?))
}

#[derive(Deserialize)]
struct PutSetupBody {
    commands: Vec<String>,
}

async fn put_worktree_setup(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(q): Query<DirQuery>,
    Json(body): Json<PutSetupBody>,
) -> AppResult<Json<Value>> {
    let repo = fetch_repo_model(&state, id).await?;
    let now = Utc::now().timestamp_millis();
    sqlx::query(
        "INSERT INTO repo_settings (repo_id, key, value, updated_at) VALUES (?, 'worktreeSetup', ?, ?)
         ON CONFLICT(repo_id, key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
    )
    .bind(id)
    .bind(serde_json::to_string(&body.commands).unwrap_or_else(|_| "[]".to_string()))
    .bind(now)
    .execute(&state.db)
    .await?;
    let dir = q.directory.unwrap_or(repo.full_path);
    Ok(Json(build_project_config_json(&state, id, StdPath::new(&dir)).await?))
}

#[derive(Deserialize)]
struct TrustBody {
    directory: Option<String>,
    hash: String,
}

async fn trust_project_config(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<TrustBody>,
) -> AppResult<Json<Value>> {
    let repo = fetch_repo_model(&state, id).await?;
    let now = Utc::now().timestamp_millis();
    sqlx::query(
        "INSERT INTO repo_settings (repo_id, key, value, updated_at) VALUES (?, 'trustedProjectConfigHash', ?, ?)
         ON CONFLICT(repo_id, key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
    )
    .bind(id)
    .bind(&body.hash)
    .bind(now)
    .execute(&state.db)
    .await?;
    let dir = body.directory.unwrap_or(repo.full_path);
    Ok(Json(build_project_config_json(&state, id, StdPath::new(&dir)).await?))
}

async fn move_project_item(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = body
        .get("directory")
        .and_then(|d| d.as_str())
        .map(str::to_string)
        .unwrap_or(repo.full_path);
    Ok(Json(build_project_config_json(&state, id, StdPath::new(&dir)).await?))
}

async fn run_project_action(
    State(state): State<AppState>,
    Path((id, action_id)): Path<(i64, String)>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let repo = fetch_repo_model(&state, id).await?;
    let dir = body
        .get("directory")
        .and_then(|d| d.as_str())
        .map(str::to_string)
        .unwrap_or(repo.full_path);

    let cfg = build_project_config_json(&state, id, StdPath::new(&dir)).await?;
    let action = cfg["actions"]
        .as_array()
        .and_then(|arr| arr.iter().find(|a| a["id"].as_str() == Some(&action_id)).cloned())
        .ok_or_else(|| AppError::NotFound("Action not found".to_string()))?;

    let name = action["name"].as_str().unwrap_or(&action_id);
    let command = action["command"].as_str().unwrap_or("");
    let raw_title = format!("ocm:action:{action_id}:{name}");

    let session = state
        .terminals
        .create_session(id, dir, raw_title, Some(command))
        .await?;

    Ok(Json(json!({
        "terminal": session.to_info(),
        "alreadyRunning": false,
        "resolvedUrl": action.get("url").and_then(|u| u.as_str()),
        "autoOpenUrl": action.get("autoOpenUrl").and_then(|b| b.as_bool()).unwrap_or(false),
    })))
}

pub async fn current_git_branch(dir: &StdPath) -> AppResult<String> {
    let out = run_git(dir, &["rev-parse", "--abbrev-ref", "HEAD"]).await?;
    Ok(out.trim().to_string())
}

pub async fn run_git(dir: &StdPath, args: &[&str]) -> AppResult<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let lower = stderr.to_lowercase();
        if lower.contains("conflict") || lower.contains("unmerged") {
            return Err(AppError::Conflict(stderr));
        }
        if lower.contains("authentication failed") || lower.contains("permission denied (publickey)") {
            return Err(AppError::AuthFailed(stderr));
        }
        return Err(AppError::BadRequest(format!(
            "git {} failed: {}",
            args.first().unwrap_or(&""),
            stderr
        )));
    }

    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}
