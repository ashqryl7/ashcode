use crate::error::{AppError, AppResult};
use crate::state::AppState;
use axum::extract::Query;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};

pub fn file_routes() -> Router<AppState> {
    Router::new()
        .route("/tree", get(list_tree))
        .route("/content", get(read_file).put(write_file).delete(delete_file))
        .route("/mkdir", post(create_dir))
}

pub fn filesystem_routes() -> Router<AppState> {
    Router::new().route("/browse", get(browse_filesystem))
}

#[derive(Deserialize)]
struct TreeQuery {
    root: String,
    #[serde(default = "default_depth")]
    depth: usize,
}

fn default_depth() -> usize {
    3
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FileNode {
    name: String,
    path: String,
    is_dir: bool,
    size: u64,
    children: Option<Vec<FileNode>>,
}

async fn list_tree(Query(query): Query<TreeQuery>) -> AppResult<Json<Vec<FileNode>>> {
    let root = PathBuf::from(&query.root);
    if !root.exists() || !root.is_dir() {
        return Err(AppError::NotFound("Directory not found".to_string()));
    }
    let depth = query.depth.min(6);
    let nodes = read_dir_recursive(&root, depth).await?;
    Ok(Json(nodes))
}

async fn read_dir_recursive(dir: &Path, depth: usize) -> AppResult<Vec<FileNode>> {
    let mut entries = tokio::fs::read_dir(dir)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    let mut nodes = Vec::new();

    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name().to_string_lossy().to_string();
        if matches!(name.as_str(), ".git" | "node_modules" | "target" | ".next" | "dist") {
            continue;
        }
        let path = entry.path();
        let meta = match entry.metadata().await {
            Ok(m) => m,
            Err(_) => continue,
        };
        let is_dir = meta.is_dir();
        let children = if is_dir && depth > 1 {
            Box::pin(read_dir_recursive(&path, depth - 1)).await.ok()
        } else {
            None
        };
        nodes.push(FileNode {
            name,
            path: path.to_string_lossy().to_string(),
            is_dir,
            size: if is_dir { 0 } else { meta.len() },
            children,
        });
    }

    nodes.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
    Ok(nodes)
}

#[derive(Deserialize)]
struct FilePathQuery {
    path: String,
    root: Option<String>,
}

fn validate_path(path: &str, root: Option<&str>) -> AppResult<PathBuf> {
    let target = PathBuf::from(path);
    if let Some(root_str) = root {
        let root_path = std::fs::canonicalize(root_str)
            .map_err(|_| AppError::BadRequest("Invalid root directory".to_string()))?;
        let resolved = if target.exists() {
            std::fs::canonicalize(&target)
                .map_err(|_| AppError::BadRequest("Invalid target path".to_string()))?
        } else if let Some(parent) = target.parent() {
            let canon_parent = std::fs::canonicalize(parent)
                .map_err(|_| AppError::BadRequest("Invalid parent directory".to_string()))?;
            canon_parent.join(target.file_name().unwrap_or_default())
        } else {
            return Err(AppError::BadRequest("Invalid path".to_string()));
        };
        if !resolved.starts_with(&root_path) {
            return Err(AppError::Forbidden("Path escapes repository root".to_string()));
        }
        return Ok(resolved);
    }
    Ok(target)
}

async fn read_file(Query(query): Query<FilePathQuery>) -> AppResult<Json<serde_json::Value>> {
    let path = validate_path(&query.path, query.root.as_deref())?;
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|e| AppError::NotFound(format!("Cannot read file: {e}")))?;
    let content = String::from_utf8_lossy(&bytes).to_string();
    Ok(Json(json!({
        "path": path.to_string_lossy(),
        "content": content,
        "size": bytes.len(),
    })))
}

#[derive(Deserialize)]
struct WriteFilePayload {
    path: String,
    content: String,
    root: Option<String>,
}

async fn write_file(Json(payload): Json<WriteFilePayload>) -> AppResult<Json<serde_json::Value>> {
    let path = validate_path(&payload.path, payload.root.as_deref())?;
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
    }
    tokio::fs::write(&path, payload.content.as_bytes())
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(json!({ "success": true, "path": path.to_string_lossy() })))
}

async fn delete_file(Query(query): Query<FilePathQuery>) -> AppResult<Json<serde_json::Value>> {
    let path = validate_path(&query.path, query.root.as_deref())?;
    if path.is_dir() {
        tokio::fs::remove_dir_all(&path)
            .await
            .map_err(|e| AppError::BadRequest(e.to_string()))?;
    } else {
        tokio::fs::remove_file(&path)
            .await
            .map_err(|e| AppError::BadRequest(e.to_string()))?;
    }
    Ok(Json(json!({ "success": true })))
}

#[derive(Deserialize)]
struct MkdirPayload {
    path: String,
    root: Option<String>,
}

async fn create_dir(Json(payload): Json<MkdirPayload>) -> AppResult<Json<serde_json::Value>> {
    let path = validate_path(&payload.path, payload.root.as_deref())?;
    tokio::fs::create_dir_all(&path)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;
    Ok(Json(json!({ "success": true, "path": path.to_string_lossy() })))
}

#[derive(Deserialize)]
struct BrowseQuery {
    path: Option<String>,
}

async fn browse_filesystem(Query(query): Query<BrowseQuery>) -> AppResult<Json<serde_json::Value>> {
    let dir = PathBuf::from(query.path.as_deref().unwrap_or("/root"));
    if !dir.exists() || !dir.is_dir() {
        return Err(AppError::NotFound("Directory not found".to_string()));
    }
    let mut dirs = Vec::new();
    let mut entries = tokio::fs::read_dir(&dir)
        .await
        .map_err(|e| AppError::BadRequest(e.to_string()))?;

    while let Ok(Some(entry)) = entries.next_entry().await {
        if let Ok(meta) = entry.metadata().await {
            if meta.is_dir() {
                let name = entry.file_name().to_string_lossy().to_string();
                dirs.push(json!({
                    "name": name,
                    "path": entry.path().to_string_lossy(),
                    "isGit": entry.path().join(".git").exists(),
                }));
            }
        }
    }
    dirs.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(Json(json!({
        "path": dir.to_string_lossy(),
        "parent": dir.parent().map(|p| p.to_string_lossy().to_string()),
        "directories": dirs,
    })))
}
