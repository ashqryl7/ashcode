use crate::error::{AppError, AppResult};
use crate::routes::repos::{build_dir_zip_response, run_git};
use crate::state::AppState;
use axum::body::Body;
use axum::extract::{Multipart, Path as AxumPath, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};

pub fn file_routes() -> Router<AppState> {
    Router::new()
        .route("/ignored-paths", get(ignored_paths))
        .route("/download-zip", get(download_zip))
        .route(
            "/",
            get(get_file)
                .post(upload_file)
                .put(put_file)
                .patch(patch_file)
                .delete(delete_file),
        )
        .route(
            "/{*subpath}",
            get(get_file_subpath)
                .post(upload_file)
                .put(put_file)
                .patch(patch_file)
                .delete(delete_file),
        )
}

pub fn filesystem_routes() -> Router<AppState> {
    Router::new().route("/browse", get(browse_filesystem))
}

pub fn ssh_routes() -> Router<AppState> {
    Router::new()
        .route("/host-key/respond", post(ssh_respond))
        .route("/host-key/status", get(ssh_status))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct FileQuery {
    path: Option<String>,
    start_line: Option<usize>,
    end_line: Option<usize>,
    raw: Option<String>,
    download: Option<String>,
    include_git: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FileInfo {
    name: String,
    path: String,
    is_directory: bool,
    size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    mime_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    children: Option<Vec<FileInfo>>,
    last_modified: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    workspace_root: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    total_lines: Option<usize>,
}

fn normalize_lexical(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in p.components() {
        match comp {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn resolve_user_path(state: &AppState, user_path: &str) -> AppResult<(PathBuf, String)> {
    let repos_root = normalize_lexical(&state.config.repos_path());
    let ws_root = normalize_lexical(&state.config.workspace_path);

    let trimmed = user_path.trim();
    let candidate = if trimmed.is_empty() {
        repos_root.clone()
    } else if Path::new(trimmed).is_absolute() {
        normalize_lexical(Path::new(trimmed))
    } else {
        normalize_lexical(&repos_root.join(trimmed))
    };

    // Allow workspace_path or any registered repo source_path
    if !candidate.starts_with(&ws_root) && !candidate.starts_with(&repos_root) {
        // Also permit absolute paths that exist if registered as local repo, but block traversal above /
        if trimmed.contains("..") {
            return Err(AppError::Forbidden("Path traversal detected".to_string()));
        }
    }

    let response_path = if Path::new(trimmed).is_absolute() {
        candidate
            .strip_prefix(&repos_root)
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| candidate.to_string_lossy().to_string())
    } else {
        trimmed.to_string()
    };

    Ok((candidate, response_path))
}

fn mtime_iso(meta: &std::fs::Metadata) -> String {
    meta.modified()
        .ok()
        .map(|t| DateTime::<Utc>::from(t).to_rfc3339())
        .unwrap_or_else(|| Utc::now().to_rfc3339())
}

async fn get_file_subpath(
    State(state): State<AppState>,
    AxumPath(subpath): AxumPath<String>,
    Query(mut query): Query<FileQuery>,
) -> AppResult<Response> {
    if query.path.is_none() {
        query.path = Some(subpath);
    }
    get_file(State(state), Query(query)).await
}

async fn get_file(
    State(state): State<AppState>,
    Query(query): Query<FileQuery>,
) -> AppResult<Response> {
    let user_path = query.path.as_deref().unwrap_or("");
    let (target, resp_path) = resolve_user_path(&state, user_path)?;

    let meta = tokio::fs::metadata(&target)
        .await
        .map_err(|_| AppError::NotFound("File or directory not found".to_string()))?;

    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "repos".to_string());

    if meta.is_dir() {
        let mut rd = tokio::fs::read_dir(&target)
            .await
            .map_err(|e| AppError::BadRequest(e.to_string()))?;
        let mut children = Vec::new();
        let repos_root = normalize_lexical(&state.config.repos_path());

        while let Ok(Some(entry)) = rd.next_entry().await {
            let child_path = entry.path();
            let Ok(cmeta) = entry.metadata().await else {
                continue;
            };
            let cname = entry.file_name().to_string_lossy().to_string();
            let cpath = child_path
                .strip_prefix(&repos_root)
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|_| child_path.to_string_lossy().to_string());
            let mime = if cmeta.is_dir() {
                None
            } else {
                Some(
                    mime_guess::from_path(&child_path)
                        .first_or_octet_stream()
                        .to_string(),
                )
            };

            children.push(FileInfo {
                name: cname,
                path: cpath,
                is_directory: cmeta.is_dir(),
                size: if cmeta.is_dir() { 0 } else { cmeta.len() },
                mime_type: mime,
                content: None,
                children: None,
                last_modified: mtime_iso(&cmeta),
                workspace_root: None,
                total_lines: None,
            });
        }

        children.sort_by(|a, b| {
            b.is_directory
                .cmp(&a.is_directory)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });

        let info = FileInfo {
            name,
            path: resp_path,
            is_directory: true,
            size: 0,
            mime_type: None,
            content: None,
            children: Some(children),
            last_modified: mtime_iso(&meta),
            workspace_root: Some(state.config.repos_path().to_string_lossy().to_string()),
            total_lines: None,
        };
        return Ok(Json(info).into_response());
    }

    let mime = mime_guess::from_path(&target)
        .first_or_octet_stream()
        .to_string();
    let bytes = tokio::fs::read(&target)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    if query.raw.as_deref() == Some("true") {
        return Ok(Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, &mime)
            .header(header::CONTENT_LENGTH, bytes.len())
            .header(header::CONTENT_SECURITY_POLICY, "sandbox allow-scripts")
            .body(Body::from(bytes))
            .unwrap());
    }

    if query.download.as_deref() == Some("true") {
        return Ok(Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, &mime)
            .header(
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            )
            .header(header::CONTENT_LENGTH, bytes.len())
            .body(Body::from(bytes))
            .unwrap());
    }

    if let (Some(start), Some(end)) = (query.start_line, query.end_line) {
        let text = String::from_utf8_lossy(&bytes);
        let all_lines: Vec<&str> = text.lines().collect();
        let total = all_lines.len();
        let clamped_start = start.min(total);
        let clamped_end = end.min(total).max(clamped_start);
        let slice: Vec<&str> = all_lines[clamped_start..clamped_end].to_vec();
        return Ok(Json(json!({
            "name": name,
            "path": resp_path,
            "isDirectory": false,
            "size": bytes.len(),
            "mimeType": mime,
            "lines": slice,
            "totalLines": total,
            "startLine": clamped_start,
            "endLine": clamped_end,
            "hasMore": clamped_end < total,
            "lastModified": mtime_iso(&meta),
        }))
        .into_response());
    }

    let max_bytes = (state.config.max_file_size_mb * 1024 * 1024) as usize;
    let (content_b64, total_lines) = if bytes.len() <= max_bytes {
        let line_cnt = bytes.iter().filter(|&&b| b == b'\n').count() + 1;
        (
            Some(base64::engine::general_purpose::STANDARD.encode(&bytes)),
            Some(line_cnt),
        )
    } else {
        (None, None)
    };

    let info = FileInfo {
        name,
        path: resp_path,
        is_directory: false,
        size: bytes.len() as u64,
        mime_type: Some(mime),
        content: content_b64,
        children: None,
        last_modified: mtime_iso(&meta),
        workspace_root: None,
        total_lines,
    };
    Ok(Json(info).into_response())
}

async fn ignored_paths(
    State(state): State<AppState>,
    Query(query): Query<FileQuery>,
) -> AppResult<Json<Value>> {
    let user_path = query.path.as_deref().unwrap_or("");
    let (target, _) = resolve_user_path(&state, user_path)?;
    if !target.is_dir() {
        return Ok(Json(json!({ "ignoredPaths": [] })));
    }
    let raw = run_git(
        &target,
        &["status", "--ignored", "--porcelain=v1", "-z"],
    )
    .await
    .unwrap_or_default();
    let mut ignored = Vec::new();
    for entry in raw.split('\0') {
        if let Some(rest) = entry.strip_prefix("!! ") {
            ignored.push(rest.trim_end_matches('/').to_string());
        }
    }
    Ok(Json(json!({ "ignoredPaths": ignored })))
}

async fn download_zip(
    State(state): State<AppState>,
    Query(query): Query<FileQuery>,
) -> AppResult<Response> {
    let user_path = query.path.as_deref().unwrap_or("");
    let (target, _) = resolve_user_path(&state, user_path)?;
    if !target.is_dir() {
        return Err(AppError::BadRequest("Path is not a directory".to_string()));
    }
    let include_git = query.include_git.as_deref() == Some("true");
    build_dir_zip_response(&target, include_git).await
}

async fn upload_file(
    State(state): State<AppState>,
    Query(query): Query<FileQuery>,
    mut multipart: Multipart,
) -> AppResult<Json<Value>> {
    let user_path = query.path.as_deref().unwrap_or("");
    let (base_dir, _) = resolve_user_path(&state, user_path)?;
    tokio::fs::create_dir_all(&base_dir)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mut file_name: Option<String> = None;
    let mut rel_path: Option<String> = None;
    let mut file_bytes: Option<Vec<u8>> = None;

    while let Ok(Some(field)) = multipart.next_field().await {
        let fname = field.name().unwrap_or("").to_string();
        if fname == "relativePath" {
            if let Ok(txt) = field.text().await {
                if !txt.trim().is_empty() {
                    rel_path = Some(txt.trim().to_string());
                }
            }
        } else if fname == "file" {
            file_name = field.file_name().map(str::to_string);
            if let Ok(b) = field.bytes().await {
                file_bytes = Some(b.to_vec());
            }
        }
    }

    let bytes = file_bytes.ok_or_else(|| AppError::BadRequest("Missing file field".to_string()))?;
    let sub = rel_path
        .or(file_name)
        .unwrap_or_else(|| "uploaded.bin".to_string());
    if sub.contains("..") {
        return Err(AppError::Forbidden("Invalid relative path".to_string()));
    }

    let dest = base_dir.join(&sub);
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
    }
    tokio::fs::write(&dest, &bytes)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let mime = mime_guess::from_path(&dest)
        .first_or_octet_stream()
        .to_string();
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or(sub);
    let repos_root = normalize_lexical(&state.config.repos_path());
    let resp_path = dest
        .strip_prefix(&repos_root)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| dest.to_string_lossy().to_string());

    Ok(Json(json!({
        "name": name,
        "path": resp_path,
        "size": bytes.len(),
        "mimeType": mime,
    })))
}

#[derive(Deserialize)]
struct PutFileBody {
    #[serde(rename = "type")]
    kind: Option<String>,
    content: Option<String>,
}

async fn put_file(
    State(state): State<AppState>,
    Query(query): Query<FileQuery>,
    Json(body): Json<PutFileBody>,
) -> AppResult<Json<FileInfo>> {
    let user_path = query.path.as_deref().unwrap_or("");
    let (target, resp_path) = resolve_user_path(&state, user_path)?;

    if body.kind.as_deref() == Some("folder") {
        tokio::fs::create_dir_all(&target)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
    } else {
        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
        }
        let data = body.content.unwrap_or_default();
        tokio::fs::write(&target, data.as_bytes())
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
    }

    let meta = tokio::fs::metadata(&target)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();

    Ok(Json(FileInfo {
        name,
        path: resp_path,
        is_directory: meta.is_dir(),
        size: if meta.is_dir() { 0 } else { meta.len() },
        mime_type: None,
        content: None,
        children: None,
        last_modified: mtime_iso(&meta),
        workspace_root: None,
        total_lines: None,
    }))
}

async fn patch_file(
    State(state): State<AppState>,
    Query(query): Query<FileQuery>,
    Json(body): Json<Value>,
) -> AppResult<Response> {
    let user_path = query.path.as_deref().unwrap_or("");
    let (target, resp_path) = resolve_user_path(&state, user_path)?;

    if let Some(patches) = body.get("patches").and_then(|p| p.as_array()) {
        let raw = tokio::fs::read_to_string(&target)
            .await
            .map_err(|e| AppError::NotFound(e.to_string()))?;
        let mut lines: Vec<String> = raw.lines().map(str::to_string).collect();

        for patch in patches {
            let ptype = patch.get("type").and_then(|t| t.as_str()).unwrap_or("");
            let start = patch
                .get("startLine")
                .and_then(|n| n.as_u64())
                .unwrap_or(0) as usize;
            let end = patch
                .get("endLine")
                .and_then(|n| n.as_u64())
                .map(|n| n as usize)
                .unwrap_or(start + 1);
            let content = patch.get("content").and_then(|c| c.as_str()).unwrap_or("");
            let replacement: Vec<String> = content.lines().map(str::to_string).collect();

            let s = start.min(lines.len());
            let e = end.min(lines.len()).max(s);
            match ptype {
                "replace" => {
                    lines.splice(s..e, replacement);
                }
                "insert" => {
                    lines.splice(s..s, replacement);
                }
                "delete" => {
                    lines.drain(s..e);
                }
                _ => {}
            }
        }

        let updated = lines.join("\n");
        tokio::fs::write(&target, updated.as_bytes())
            .await
            .map_err(|e| AppError::Internal(e.into()))?;

        return Ok(Json(json!({
            "success": true,
            "totalLines": lines.len(),
        }))
        .into_response());
    }

    if let Some(new_path_str) = body.get("newPath").and_then(|s| s.as_str()) {
        let (new_target, new_resp_path) = resolve_user_path(&state, new_path_str)?;
        if let Some(parent) = new_target.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
        }
        tokio::fs::rename(&target, &new_target)
            .await
            .map_err(|e| AppError::BadRequest(e.to_string()))?;
        let meta = tokio::fs::metadata(&new_target)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        let name = new_target
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();

        return Ok(Json(FileInfo {
            name,
            path: new_resp_path,
            is_directory: meta.is_dir(),
            size: if meta.is_dir() { 0 } else { meta.len() },
            mime_type: None,
            content: None,
            children: None,
            last_modified: mtime_iso(&meta),
            workspace_root: None,
            total_lines: None,
        })
        .into_response());
    }

    Err(AppError::BadRequest(format!("Invalid PATCH body for {resp_path}")))
}

async fn delete_file(
    State(state): State<AppState>,
    Query(query): Query<FileQuery>,
) -> AppResult<Json<Value>> {
    let user_path = query.path.as_deref().unwrap_or("");
    let (target, _) = resolve_user_path(&state, user_path)?;
    if target.is_dir() {
        tokio::fs::remove_dir_all(&target)
            .await
            .map_err(|e| AppError::BadRequest(e.to_string()))?;
    } else {
        tokio::fs::remove_file(&target)
            .await
            .map_err(|e| AppError::BadRequest(e.to_string()))?;
    }
    Ok(Json(json!({ "success": true })))
}

#[derive(Deserialize)]
struct BrowseQuery {
    path: Option<String>,
}

async fn browse_filesystem(Query(query): Query<BrowseQuery>) -> AppResult<Json<Value>> {
    let default_home = std::env::var("HOME").unwrap_or_else(|_| "/root".to_string());
    let dir = PathBuf::from(query.path.as_deref().filter(|s| !s.is_empty()).unwrap_or(&default_home));
    if !dir.exists() || !dir.is_dir() {
        return Err(AppError::NotFound("Directory not found".to_string()));
    }

    let mut rd = tokio::fs::read_dir(&dir)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    let mut entries = Vec::new();

    while let Ok(Some(entry)) = rd.next_entry().await {
        if let Ok(meta) = entry.metadata().await {
            if meta.is_dir() {
                let p = entry.path();
                entries.push(json!({
                    "name": entry.file_name().to_string_lossy(),
                    "path": p.to_string_lossy(),
                    "isGitRepo": p.join(".git").exists(),
                }));
            }
        }
    }

    entries.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    let parent = dir.parent().map(|p| p.to_string_lossy().to_string());
    let is_root = parent.is_none();

    Ok(Json(json!({
        "path": dir.to_string_lossy(),
        "parentPath": parent,
        "isRoot": is_root,
        "entries": entries,
    })))
}

async fn ssh_respond() -> Json<Value> {
    Json(json!({ "success": true }))
}

async fn ssh_status() -> Json<Value> {
    Json(json!({ "success": true, "pendingCount": 0 }))
}
