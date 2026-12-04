use crate::auth::{extract_token, resolve_session_and_user};
use crate::error::{AppError, AppResult};
use crate::routes::settings::get_or_create_internal_token;
use crate::state::AppState;
use axum::body::Body;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use base64::Engine;
use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use rand::RngCore;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, RwLock};
use uuid::Uuid;

struct ConnectedNode {
    conn_id: u64,
    tx: mpsc::Sender<String>,
    metrics: Option<Value>,
}

struct PendingDownload {
    meta_tx: Option<oneshot::Sender<Result<Value, String>>>,
    chunk_tx: mpsc::Sender<Result<Vec<u8>, String>>,
}

pub struct MeshHub {
    next_conn_id: AtomicU64,
    nodes: RwLock<HashMap<String, ConnectedNode>>,
    pending_rpc: RwLock<HashMap<String, oneshot::Sender<Value>>>,
    pending_downloads: RwLock<HashMap<String, PendingDownload>>,
    pty_browsers: RwLock<HashMap<String, mpsc::Sender<String>>>,
}

impl MeshHub {
    pub fn new() -> Self {
        Self {
            next_conn_id: AtomicU64::new(1),
            nodes: RwLock::new(HashMap::new()),
            pending_rpc: RwLock::new(HashMap::new()),
            pending_downloads: RwLock::new(HashMap::new()),
            pty_browsers: RwLock::new(HashMap::new()),
        }
    }

    pub async fn is_online(&self, node_id: &str) -> bool {
        self.nodes.read().await.contains_key(node_id)
    }

    pub async fn metrics_for(&self, node_id: &str) -> Option<Value> {
        self.nodes
            .read()
            .await
            .get(node_id)
            .and_then(|n| n.metrics.clone())
    }

    async fn send_to_node(&self, node_id: &str, msg: &Value) -> AppResult<()> {
        let guard = self.nodes.read().await;
        let node = guard
            .get(node_id)
            .ok_or_else(|| AppError::Conflict("VPS node is offline".to_string()))?;
        node.tx
            .try_send(msg.to_string())
            .map_err(|_| AppError::BadGateway("Failed to send frame to VPS agent".to_string()))?;
        Ok(())
    }

    async fn rpc(
        &self,
        node_id: &str,
        mut payload: Value,
        timeout_ms: u64,
    ) -> AppResult<Value> {
        let req_id = Uuid::new_v4().to_string();
        payload["id"] = json!(req_id);
        let (tx, rx) = oneshot::channel();
        self.pending_rpc.write().await.insert(req_id.clone(), tx);

        if let Err(e) = self.send_to_node(node_id, &payload).await {
            self.pending_rpc.write().await.remove(&req_id);
            return Err(e);
        }

        match tokio::time::timeout(std::time::Duration::from_millis(timeout_ms), rx).await {
            Ok(Ok(val)) => Ok(val),
            Ok(Err(_)) => Err(AppError::BadGateway("Agent disconnected".to_string())),
            Err(_) => {
                self.pending_rpc.write().await.remove(&req_id);
                Err(AppError::BadGateway("Agent request timed out".to_string()))
            }
        }
    }
}

pub fn mesh_node_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(list_nodes))
        .route("/enroll-code", post(create_enroll_code))
        .route("/{id}/rename", patch(rename_node))
        .route("/{id}/exec", post(exec_node))
        .route("/{id}/fs/list", post(fs_list_node))
        .route("/{id}/fs/mkdir", post(fs_mkdir_node))
        .route("/{id}/fs/delete", post(fs_delete_node))
        .route("/{id}/upload", post(upload_node))
        .route("/{id}/download", get(download_node))
        .route("/{id}/revoke", post(revoke_node))
        .route("/{id}/terminal", get(terminal_node_ws))
}

pub fn mesh_agent_routes() -> Router<AppState> {
    Router::new()
        .route("/install.sh", get(serve_install_sh))
        .route("/download/{slug}", get(serve_agent_binary))
        .route("/ws", get(agent_ws))
}

async fn require_node_auth(state: &AppState, headers: &HeaderMap) -> AppResult<()> {
    if let Ok(Some(_)) = resolve_session_and_user(state, headers).await {
        return Ok(());
    }
    if let Some(tok) = extract_token(headers) {
        let internal = get_or_create_internal_token(state).await?;
        if tok == internal {
            return Ok(());
        }
    }
    Err(AppError::Unauthorized)
}

async fn list_nodes(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    require_node_auth(&state, &headers).await?;
    let rows = sqlx::query("SELECT * FROM mesh_nodes ORDER BY created_at DESC")
        .fetch_all(&state.db)
        .await?;

    let mut nodes = Vec::with_capacity(rows.len());
    for r in rows {
        let id: String = r.try_get("id")?;
        let online = state.mesh_hub.is_online(&id).await;
        let metrics = state.mesh_hub.metrics_for(&id).await;
        nodes.push(json!({
            "id": id,
            "name": r.try_get::<String, _>("name")?,
            "hostname": r.try_get::<String, _>("hostname").unwrap_or_default(),
            "platform": r.try_get::<String, _>("platform").unwrap_or_default(),
            "arch": r.try_get::<String, _>("arch").unwrap_or_default(),
            "agentVersion": r.try_get::<String, _>("agent_version").unwrap_or_default(),
            "status": if online { "online" } else { "offline" },
            "lastSeen": r.try_get::<i64, _>("last_seen").unwrap_or(0),
            "createdAt": r.try_get::<i64, _>("created_at").unwrap_or(0),
            "metrics": metrics,
        }));
    }
    Ok(Json(json!({ "success": true, "nodes": nodes })))
}

async fn create_enroll_code(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    require_node_auth(&state, &headers).await?;
    let mut rnd = [0u8; 4];
    rand::thread_rng().fill_bytes(&mut rnd);
    let raw_hex = hex::encode_upper(rnd);
    let code = format!("{}-{}", &raw_hex[..4], &raw_hex[4..8]);
    let code_hash = hex::encode(Sha256::digest(code.as_bytes()));
    let now = Utc::now().timestamp_millis();
    let expires_at = now + 15 * 60 * 1000;

    sqlx::query(
        "INSERT INTO mesh_enroll_codes (code_hash, created_at, expires_at) VALUES (?, ?, ?)",
    )
    .bind(&code_hash)
    .bind(now)
    .bind(expires_at)
    .execute(&state.db)
    .await?;

    let server = state
        .config
        .mesh_public_url
        .clone()
        .or_else(|| {
            headers
                .get("origin")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
        })
        .unwrap_or_else(|| {
            let host = headers
                .get(header::HOST)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("localhost:3001");
            format!("http://{host}")
        });

    let cmd = format!(
        "curl -fsSL {server}/agent/install.sh | bash -s -- --server {server} --code {code}"
    );
    Ok(Json(json!({
        "success": true,
        "code": code,
        "expiresAt": expires_at,
        "server": server,
        "command": cmd,
    })))
}

#[derive(Deserialize)]
struct RenameNodeBody {
    name: String,
}

async fn rename_node(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<RenameNodeBody>,
) -> AppResult<Json<Value>> {
    require_node_auth(&state, &headers).await?;
    let res = sqlx::query("UPDATE mesh_nodes SET name = ? WHERE id = ?")
        .bind(body.name.trim())
        .bind(&id)
        .execute(&state.db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("vps not found".to_string()));
    }
    Ok(Json(json!({ "success": true })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExecBody {
    command: String,
    timeout_ms: Option<u64>,
}

async fn exec_node(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<ExecBody>,
) -> AppResult<Json<Value>> {
    require_node_auth(&state, &headers).await?;
    let timeout = body.timeout_ms.unwrap_or(120_000).clamp(1000, 600_000);
    let res = state
        .mesh_hub
        .rpc(
            &id,
            json!({
                "t": "exec",
                "cmd": body.command,
                "timeoutMs": timeout,
            }),
            timeout + 5000,
        )
        .await?;

    Ok(Json(json!({
        "success": true,
        "result": {
            "id": res.get("id").and_then(|v| v.as_str()).unwrap_or(""),
            "code": res.get("code").and_then(|v| v.as_i64()),
            "stdout": res.get("stdout").and_then(|v| v.as_str()).unwrap_or(""),
            "stderr": res.get("stderr").and_then(|v| v.as_str()).unwrap_or(""),
            "durationMs": res.get("durationMs").and_then(|v| v.as_u64()).unwrap_or(0),
            "timedOut": res.get("timedOut").and_then(|v| v.as_bool()).unwrap_or(false),
        }
    })))
}

#[derive(Deserialize)]
struct FsPathBody {
    path: String,
}

async fn fs_list_node(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<FsPathBody>,
) -> AppResult<Json<Value>> {
    require_node_auth(&state, &headers).await?;
    let res = state
        .mesh_hub
        .rpc(&id, json!({ "t": "fs_list", "path": body.path }), 30_000)
        .await?;
    if res.get("t").and_then(|s| s.as_str()) == Some("fs_error") {
        let msg = res.get("error").and_then(|s| s.as_str()).unwrap_or("fs error");
        return Err(AppError::BadGateway(msg.to_string()));
    }
    Ok(Json(json!({
        "success": true,
        "path": res.get("path").and_then(|s| s.as_str()).unwrap_or(&body.path),
        "entries": res.get("entries").cloned().unwrap_or_else(|| json!([])),
    })))
}

async fn fs_mkdir_node(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<FsPathBody>,
) -> AppResult<Json<Value>> {
    require_node_auth(&state, &headers).await?;
    let res = state
        .mesh_hub
        .rpc(&id, json!({ "t": "fs_mkdir", "path": body.path }), 30_000)
        .await?;
    if res.get("t").and_then(|s| s.as_str()) == Some("fs_error") {
        let msg = res.get("error").and_then(|s| s.as_str()).unwrap_or("mkdir error");
        return Err(AppError::BadGateway(msg.to_string()));
    }
    Ok(Json(json!({ "success": true })))
}

async fn fs_delete_node(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<FsPathBody>,
) -> AppResult<Json<Value>> {
    require_node_auth(&state, &headers).await?;
    if body.path == "/" {
        return Err(AppError::BadRequest("Cannot delete /".to_string()));
    }
    let res = state
        .mesh_hub
        .rpc(&id, json!({ "t": "fs_delete", "path": body.path }), 30_000)
        .await?;
    if res.get("t").and_then(|s| s.as_str()) == Some("fs_error") {
        let msg = res.get("error").and_then(|s| s.as_str()).unwrap_or("delete error");
        return Err(AppError::BadGateway(msg.to_string()));
    }
    Ok(Json(json!({ "success": true })))
}

async fn upload_node(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    mut multipart: Multipart,
) -> AppResult<Json<Value>> {
    require_node_auth(&state, &headers).await?;
    let mut dest_dir = String::new();
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();

    while let Ok(Some(field)) = multipart.next_field().await {
        let name = field.name().unwrap_or("").to_string();
        if name == "path" {
            if let Ok(t) = field.text().await {
                dest_dir = t;
            }
        } else if name == "files" || name == "file" {
            let fname = field.file_name().unwrap_or("file").to_string();
            if let Ok(b) = field.bytes().await {
                files.push((fname, b.to_vec()));
            }
        }
    }

    if !dest_dir.starts_with('/') {
        return Err(AppError::BadRequest("Invalid destination path".to_string()));
    }

    let mut results = Vec::new();
    for (fname, bytes) in files {
        let target_path = format!("{}/{}", dest_dir.trim_end_matches('/'), fname);
        let req_id = Uuid::new_v4().to_string();
        let (tx, rx) = oneshot::channel();
        state.mesh_hub.pending_rpc.write().await.insert(req_id.clone(), tx);

        state
            .mesh_hub
            .send_to_node(
                &id,
                &json!({
                    "t": "upload_begin",
                    "id": req_id,
                    "path": target_path,
                    "size": bytes.len(),
                }),
            )
            .await?;

        for chunk in bytes.chunks(128 * 1024) {
            let b64 = base64::engine::general_purpose::STANDARD.encode(chunk);
            state
                .mesh_hub
                .send_to_node(
                    &id,
                    &json!({ "t": "upload_chunk", "id": req_id, "d": b64 }),
                )
                .await?;
        }

        state
            .mesh_hub
            .send_to_node(&id, &json!({ "t": "upload_end", "id": req_id }))
            .await?;

        let ok = tokio::time::timeout(std::time::Duration::from_secs(60), rx)
            .await
            .ok()
            .and_then(|r| r.ok())
            .is_some_and(|v| v.get("t").and_then(|s| s.as_str()) == Some("upload_done"));

        results.push(json!({
            "name": fname,
            "path": target_path,
            "ok": ok,
            "size": bytes.len(),
        }));
    }

    Ok(Json(json!({ "success": true, "results": results })))
}

#[derive(Deserialize)]
struct DownloadQuery {
    path: String,
}

async fn download_node(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<DownloadQuery>,
) -> AppResult<Response> {
    require_node_auth(&state, &headers).await?;
    let req_id = Uuid::new_v4().to_string();
    let (meta_tx, meta_rx) = oneshot::channel();
    let (chunk_tx, mut chunk_rx) = mpsc::channel(64);

    state.mesh_hub.pending_downloads.write().await.insert(
        req_id.clone(),
        PendingDownload {
            meta_tx: Some(meta_tx),
            chunk_tx,
        },
    );

    if let Err(e) = state
        .mesh_hub
        .send_to_node(
            &id,
            &json!({ "t": "download_begin", "id": req_id, "path": q.path }),
        )
        .await
    {
        state.mesh_hub.pending_downloads.write().await.remove(&req_id);
        return Err(e);
    }

    let meta = tokio::time::timeout(std::time::Duration::from_secs(15), meta_rx)
        .await
        .map_err(|_| AppError::BadGateway("Download timed out".to_string()))?
        .map_err(|_| AppError::BadGateway("Agent disconnected".to_string()))?
        .map_err(AppError::BadGateway)?;

    let filename = meta
        .get("name")
        .and_then(|s| s.as_str())
        .unwrap_or("download.bin")
        .to_string();

    let stream = async_stream_chunks(&mut chunk_rx).await;
    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{filename}\""),
        )
        .body(Body::from(stream))
        .unwrap())
}

async fn async_stream_chunks(rx: &mut mpsc::Receiver<Result<Vec<u8>, String>>) -> Vec<u8> {
    let mut all = Vec::new();
    while let Some(Ok(chunk)) = rx.recv().await {
        all.extend_from_slice(&chunk);
    }
    all
}

async fn revoke_node(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    require_node_auth(&state, &headers).await?;
    state.mesh_hub.nodes.write().await.remove(&id);
    sqlx::query("DELETE FROM mesh_nodes WHERE id = ?")
        .bind(&id)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "success": true })))
}

#[derive(Deserialize)]
struct MeshTermQuery {
    cols: Option<u16>,
    rows: Option<u16>,
}

async fn terminal_node_ws(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<MeshTermQuery>,
    ws: WebSocketUpgrade,
) -> AppResult<impl IntoResponse> {
    require_node_auth(&state, &headers).await?;
    let cols = q.cols.unwrap_or(120).clamp(40, 400);
    let rows = q.rows.unwrap_or(30).clamp(10, 200);
    Ok(ws.on_upgrade(move |socket| handle_mesh_terminal(socket, state, id, cols, rows)))
}

async fn handle_mesh_terminal(
    socket: WebSocket,
    state: AppState,
    node_id: String,
    cols: u16,
    rows: u16,
) {
    let (mut b_sink, mut b_stream) = socket.split();
    if !state.mesh_hub.is_online(&node_id).await {
        let _ = b_sink
            .send(Message::Close(Some(CloseFrame {
                code: 4404,
                reason: "vps offline".into(),
            })))
            .await;
        return;
    }

    let pty_id = Uuid::new_v4().to_string();
    let (tx, mut rx) = mpsc::channel::<String>(256);
    state
        .mesh_hub
        .pty_browsers
        .write()
        .await
        .insert(pty_id.clone(), tx);

    let _ = state
        .mesh_hub
        .send_to_node(
            &node_id,
            &json!({ "t": "pty_open", "ptyId": pty_id, "cols": cols, "rows": rows }),
        )
        .await;

    let forward_to_browser = tokio::spawn(async move {
        while let Some(frame) = rx.recv().await {
            if b_sink.send(Message::Text(frame.into())).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(msg)) = b_stream.next().await {
        if matches!(msg, Message::Close(_)) {
            break;
        }
        let Message::Text(txt) = msg else {
            continue;
        };
        if let Ok(mut val) = serde_json::from_str::<Value>(&txt) {
            if let Some(obj) = val.as_object_mut() {
                obj.entry("ptyId").or_insert_with(|| json!(pty_id));
            }
            let _ = state.mesh_hub.send_to_node(&node_id, &val).await;
        }
    }

    forward_to_browser.abort();
    state.mesh_hub.pty_browsers.write().await.remove(&pty_id);
    let _ = state
        .mesh_hub
        .send_to_node(&node_id, &json!({ "t": "pty_close", "ptyId": pty_id }))
        .await;
}

// === PUBLIC AGENT ROUTES ===

const DEFAULT_INSTALL_SH: &str = include_str!("../../assets/mesh-install.sh");

async fn serve_install_sh(State(state): State<AppState>) -> Response {
    let path = state.config.data_dir.join("mesh-agent").join("install.sh");
    let content = tokio::fs::read_to_string(&path)
        .await
        .unwrap_or_else(|_| DEFAULT_INSTALL_SH.to_string());
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/x-shellscript; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(content))
        .unwrap()
}

async fn serve_agent_binary(
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> Response {
    if !slug
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
    {
        return (StatusCode::BAD_REQUEST, "Invalid slug").into_response();
    }
    let path = state.config.data_dir.join("mesh-agent").join(&slug);
    let Ok(file) = tokio::fs::File::open(&path).await else {
        return (StatusCode::NOT_FOUND, "Not found").into_response();
    };
    let len = file.metadata().await.map(|m| m.len()).ok();
    let stream = futures_util::stream::try_unfold(file, |mut f| async move {
        use tokio::io::AsyncReadExt;
        let mut buf = vec![0u8; 64 * 1024];
        let n = f.read(&mut buf).await?;
        if n == 0 {
            Ok::<_, std::io::Error>(None)
        } else {
            buf.truncate(n);
            Ok(Some((bytes::Bytes::from(buf), f)))
        }
    });
    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/octet-stream");
    if let Some(len) = len {
        builder = builder.header(header::CONTENT_LENGTH, len);
    }
    builder.body(Body::from_stream(stream)).unwrap()
}

async fn agent_ws(State(state): State<AppState>, ws: WebSocketUpgrade) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_agent_socket(socket, state))
}

async fn handle_agent_socket(socket: WebSocket, state: AppState) {
    let (mut sink, mut stream) = socket.split();

    let hello_msg = tokio::time::timeout(std::time::Duration::from_secs(10), stream.next()).await;
    let Ok(Some(Ok(Message::Text(hello_txt)))) = hello_msg else {
        let _ = sink
            .send(Message::Close(Some(CloseFrame {
                code: 4400,
                reason: "hello timeout".into(),
            })))
            .await;
        return;
    };

    let Ok(hello) = serde_json::from_str::<Value>(&hello_txt) else {
        return;
    };
    if hello.get("t").and_then(|s| s.as_str()) != Some("hello") {
        return;
    }

    let now = Utc::now().timestamp_millis();
    let info = hello.get("info").cloned().unwrap_or_else(|| json!({}));
    let hostname = info.get("hostname").and_then(|s| s.as_str()).unwrap_or("");
    let platform = info.get("platform").and_then(|s| s.as_str()).unwrap_or("");
    let arch = info.get("arch").and_then(|s| s.as_str()).unwrap_or("");
    let version = info.get("version").and_then(|s| s.as_str()).unwrap_or("");
    let info_name = info
        .get("name")
        .and_then(|s| s.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(if hostname.is_empty() { "VPS Node" } else { hostname });

    let node_id: String;

    if let Some(code) = hello.get("code").and_then(|s| s.as_str()) {
        let chash = hex::encode(Sha256::digest(code.as_bytes()));
        let valid: Option<String> = sqlx::query_scalar(
            "SELECT code_hash FROM mesh_enroll_codes WHERE code_hash = ? AND used_at IS NULL AND expires_at > ?",
        )
        .bind(&chash)
        .bind(now)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten();

        let Some(_) = valid else {
            let _ = sink
                .send(Message::Close(Some(CloseFrame {
                    code: 4401,
                    reason: "invalid enroll code".into(),
                })))
                .await;
            return;
        };

        let _ = sqlx::query("UPDATE mesh_enroll_codes SET used_at = ? WHERE code_hash = ?")
            .bind(now)
            .bind(&chash)
            .execute(&state.db)
            .await;

        let mut rnd = [0u8; 24];
        rand::thread_rng().fill_bytes(&mut rnd);
        let token = hex::encode(rnd);
        let token_hash = hex::encode(Sha256::digest(token.as_bytes()));
        let mut nid_rnd = [0u8; 8];
        rand::thread_rng().fill_bytes(&mut nid_rnd);
        node_id = format!("vps_{}", hex::encode(nid_rnd));

        let _ = sqlx::query(
            "INSERT INTO mesh_nodes (id, name, hostname, platform, arch, agent_version, token_hash, status, last_seen, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, 'online', ?, ?)",
        )
        .bind(&node_id)
        .bind(info_name)
        .bind(hostname)
        .bind(platform)
        .bind(arch)
        .bind(version)
        .bind(&token_hash)
        .bind(now)
        .bind(now)
        .execute(&state.db)
        .await;

        let _ = sink
            .send(Message::Text(
                json!({ "t": "enroll_ok", "nodeId": node_id, "token": token })
                    .to_string()
                    .into(),
            ))
            .await;
    } else if let (Some(nid), Some(tok)) = (
        hello.get("nodeId").and_then(|s| s.as_str()),
        hello.get("token").and_then(|s| s.as_str()),
    ) {
        let thash = hex::encode(Sha256::digest(tok.as_bytes()));
        let exists: Option<String> = sqlx::query_scalar(
            "SELECT id FROM mesh_nodes WHERE id = ? AND token_hash = ? LIMIT 1",
        )
        .bind(nid)
        .bind(&thash)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten();

        let Some(_) = exists else {
            let _ = sink
                .send(Message::Close(Some(CloseFrame {
                    code: 4401,
                    reason: "invalid token".into(),
                })))
                .await;
            return;
        };

        node_id = nid.to_string();
        let _ = sqlx::query(
            "UPDATE mesh_nodes SET hostname = ?, platform = ?, arch = ?, agent_version = ?, status = 'online', last_seen = ? WHERE id = ?",
        )
        .bind(hostname)
        .bind(platform)
        .bind(arch)
        .bind(version)
        .bind(now)
        .bind(&node_id)
        .execute(&state.db)
        .await;

        let _ = sink
            .send(Message::Text(
                json!({ "t": "ok", "nodeId": node_id }).to_string().into(),
            ))
            .await;
    } else {
        let _ = sink
            .send(Message::Close(Some(CloseFrame {
                code: 4401,
                reason: "unauthorized".into(),
            })))
            .await;
        return;
    }

    let conn_id = state.mesh_hub.next_conn_id.fetch_add(1, Ordering::Relaxed);
    let (tx, mut rx) = mpsc::channel::<String>(256);
    state.mesh_hub.nodes.write().await.insert(
        node_id.clone(),
        ConnectedNode {
            conn_id,
            tx: tx.clone(),
            metrics: None,
        },
    );

    let send_task = tokio::spawn(async move {
        let mut ping_interval = tokio::time::interval(Duration::from_secs(25));
        ping_interval.tick().await;
        loop {
            tokio::select! {
                maybe_msg = rx.recv() => {
                    match maybe_msg {
                        Some(msg) => {
                            if sink.send(Message::Text(msg.into())).await.is_err() {
                                break;
                            }
                        }
                        None => break,
                    }
                }
                _ = ping_interval.tick() => {
                    if sink.send(Message::Ping(Vec::new().into())).await.is_err() {
                        break;
                    }
                }
            }
        }
    });

    while let Some(Ok(msg)) = stream.next().await {
        if matches!(msg, Message::Close(_)) {
            break;
        }
        let Message::Text(txt) = msg else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<Value>(&txt) else {
            continue;
        };
        let t = val.get("t").and_then(|s| s.as_str()).unwrap_or("");
        match t {
            "stat" => {
                let metrics = val.get("metrics").cloned().unwrap_or(val.clone());
                {
                    let mut nodes = state.mesh_hub.nodes.write().await;
                    if let Some(node) = nodes.get_mut(&node_id) {
                        if node.conn_id == conn_id {
                            node.metrics = Some(metrics);
                        }
                    } else {
                        nodes.insert(
                            node_id.clone(),
                            ConnectedNode {
                                conn_id,
                                tx: tx.clone(),
                                metrics: Some(metrics),
                            },
                        );
                    }
                }
                let _ = sqlx::query("UPDATE mesh_nodes SET status = 'online', last_seen = ? WHERE id = ?")
                    .bind(Utc::now().timestamp_millis())
                    .bind(&node_id)
                    .execute(&state.db)
                    .await;
            }
            "exec_result" | "fs_result" | "fs_ok" | "fs_error" | "upload_done" | "upload_error" => {
                if let Some(req_id) = val.get("id").and_then(|s| s.as_str()) {
                    if let Some(tx) = state.mesh_hub.pending_rpc.write().await.remove(req_id) {
                        let _ = tx.send(val);
                    }
                }
            }
            "download_meta" => {
                if let Some(req_id) = val.get("id").and_then(|s| s.as_str()) {
                    if let Some(dl) = state.mesh_hub.pending_downloads.write().await.get_mut(req_id) {
                        if let Some(mtx) = dl.meta_tx.take() {
                            let _ = mtx.send(Ok(val));
                        }
                    }
                }
            }
            "download_chunk" => {
                if let (Some(req_id), Some(d)) = (
                    val.get("id").and_then(|s| s.as_str()),
                    val.get("d").and_then(|s| s.as_str()),
                ) {
                    if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(d) {
                        if let Some(dl) = state.mesh_hub.pending_downloads.read().await.get(req_id) {
                            let _ = dl.chunk_tx.send(Ok(bytes)).await;
                        }
                    }
                }
            }
            "download_end" | "download_error" => {
                if let Some(req_id) = val.get("id").and_then(|s| s.as_str()) {
                    if let Some(mut dl) = state.mesh_hub.pending_downloads.write().await.remove(req_id) {
                        if t == "download_error" {
                            let msg = val.get("error").and_then(|s| s.as_str()).unwrap_or("download error").to_string();
                            if let Some(mtx) = dl.meta_tx.take() {
                                let _ = mtx.send(Err(msg));
                            }
                        }
                    }
                }
            }
            "pty_started" | "pty_out" | "pty_exit" => {
                if let Some(pty_id) = val.get("ptyId").and_then(|s| s.as_str()) {
                    if let Some(btx) = state.mesh_hub.pty_browsers.read().await.get(pty_id) {
                        let _ = btx.try_send(txt.to_string());
                    }
                }
            }
            _ => {}
        }
    }

    send_task.abort();
    let removed_current = {
        let mut nodes = state.mesh_hub.nodes.write().await;
        if nodes.get(&node_id).map(|n| n.conn_id) == Some(conn_id) {
            nodes.remove(&node_id);
            true
        } else {
            false
        }
    };
    if removed_current {
        let _ = sqlx::query("UPDATE mesh_nodes SET status = 'offline', last_seen = ? WHERE id = ?")
            .bind(Utc::now().timestamp_millis())
            .bind(&node_id)
            .execute(&state.db)
            .await;
    }
}
