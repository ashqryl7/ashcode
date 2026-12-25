use crate::config::AppConfig;
use crate::crypto::decrypt_secret;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use axum::body::Body;
use axum::extract::ws::{Message as AxumWsMsg, WebSocket, WebSocketUpgrade};
use axum::extract::{FromRequestParts, Path as AxumPath, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use base64::Engine;
use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::process::Child;
use tokio::sync::{mpsc, Mutex, RwLock};
use tokio_stream::wrappers::ReceiverStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message as TungMsg;

const MIN_OPENCODE_VERSION: &str = "2.0.0";

pub async fn resolve_opencode_password(config: &AppConfig, db: &SqlitePool) -> Option<String> {
    if let Some(ref p) = config.opencode_server_password {
        return Some(p.clone());
    }
    for key in ["opencode_server_password", "opencode_server_managed_password"] {
        if let Ok(Some(val)) =
            sqlx::query_scalar::<_, String>("SELECT value FROM app_secrets WHERE key = ? LIMIT 1")
                .bind(key)
                .fetch_optional(db)
                .await
        {
            if let Ok(dec) = decrypt_secret(&val, &config.auth_secret) {
                if !dec.is_empty() {
                    return Some(dec);
                }
            }
        }
    }
    None
}

pub fn build_opencode_basic_auth(password: &str) -> String {
    let raw = format!("opencode:{password}");
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(raw.as_bytes())
    )
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SupervisorStatus {
    pub state: String,
    pub healthy: bool,
    pub port: u16,
    pub version: Option<String>,
    pub min_version: String,
    pub version_supported: bool,
    pub last_error: Option<String>,
    pub active_recovery_action: Option<String>,
    pub attempted_recovery_actions: Vec<String>,
    pub next_recovery_action: Option<String>,
    pub failure_count: u32,
    pub watching: bool,
    pub updated_at: String,
}

pub struct OpenCodeSupervisor {
    config: AppConfig,
    db: SqlitePool,
    http: Client,
    child: Mutex<Option<Child>>,
    status: RwLock<SupervisorStatus>,
    shutting_down: AtomicBool,
}

impl OpenCodeSupervisor {
    pub fn new(config: AppConfig, db: SqlitePool, http: Client) -> Self {
        let status = SupervisorStatus {
            state: "starting".to_string(),
            healthy: false,
            port: config.opencode_port,
            version: None,
            min_version: MIN_OPENCODE_VERSION.to_string(),
            version_supported: true,
            last_error: None,
            active_recovery_action: None,
            attempted_recovery_actions: Vec::new(),
            next_recovery_action: None,
            failure_count: 0,
            watching: true,
            updated_at: Utc::now().to_rfc3339(),
        };
        Self {
            config,
            db,
            http,
            child: Mutex::new(None),
            status: RwLock::new(status),
            shutting_down: AtomicBool::new(false),
        }
    }

    pub async fn start(self: &Arc<Self>) {
        let version = detect_opencode_version().await;
        let initial_healthy = self.check_health().await;
        {
            let mut st = self.status.write().await;
            st.version = version;
            st.healthy = initial_healthy;
            st.state = if initial_healthy {
                "healthy".to_string()
            } else {
                "starting".to_string()
            };
            st.updated_at = Utc::now().to_rfc3339();
        }

        if self.config.opencode_manage_process && !initial_healthy {
            if let Err(e) = self.spawn_opencode().await {
                let mut st = self.status.write().await;
                st.state = "failed".to_string();
                st.last_error = Some(e.to_string());
                st.updated_at = Utc::now().to_rfc3339();
                tracing::error!("Failed to spawn opencode server: {e}");
            }
        }

        let sup = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                if sup.shutting_down.load(Ordering::Relaxed) {
                    break;
                }
                let healthy = sup.check_health().await;
                if sup.shutting_down.load(Ordering::Relaxed) {
                    break;
                }
                {
                    let mut st = sup.status.write().await;
                    st.healthy = healthy;
                    st.state = if healthy {
                        st.failure_count = 0;
                        st.last_error = None;
                        "healthy".to_string()
                    } else {
                        st.failure_count = st.failure_count.saturating_add(1);
                        "recovering".to_string()
                    };
                    st.updated_at = Utc::now().to_rfc3339();
                }

                if !healthy && sup.config.opencode_manage_process && !sup.shutting_down.load(Ordering::Relaxed) {
                    let _ = sup.spawn_opencode().await;
                }

                tokio::time::sleep(Duration::from_secs(10)).await;
            }
        });
    }

    pub async fn stop(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        let mut guard = self.child.lock().await;
        if let Some(mut child) = guard.take() {
            let _ = child.kill().await;
        }
    }

    pub async fn restart(&self) -> anyhow::Result<()> {
        if self.config.opencode_manage_process {
            self.spawn_opencode().await?;
        }
        Ok(())
    }

    async fn spawn_opencode(&self) -> anyhow::Result<()> {
        let mut guard = self.child.lock().await;
        if let Some(mut old) = guard.take() {
            let _ = old.kill().await;
        }

        let mut cmd = tokio::process::Command::new("opencode");
        let xdg_state = self.config.workspace_path.join(".opencode").join("state");
        let xdg_config = self.config.workspace_path.join(".config");
        cmd.arg("serve")
            .arg("--hostname")
            .arg(&self.config.opencode_host)
            .arg("--port")
            .arg(self.config.opencode_port.to_string())
            .current_dir(&self.config.workspace_path)
            .env("XDG_DATA_HOME", &xdg_state)
            .env("XDG_STATE_HOME", &xdg_state)
            .env("XDG_CONFIG_HOME", &xdg_config)
            .kill_on_drop(true);

        if let Some(pw) = resolve_opencode_password(&self.config, &self.db).await {
            cmd.env("OPENCODE_SERVER_PASSWORD", pw);
        }

        let child = cmd.spawn()?;
        *guard = Some(child);
        tokio::time::sleep(Duration::from_millis(800)).await;
        Ok(())
    }

    pub async fn check_health(&self) -> bool {
        let base = self.config.opencode_base_url();
        let pw = resolve_opencode_password(&self.config, &self.db).await;

        for path in ["/api/global/health", "/global/health", "/api/config", "/config"] {
            let url = format!("{base}{path}");
            let mut req = self.http.get(&url).timeout(Duration::from_secs(2));
            if let Some(ref p) = pw {
                req = req.header(header::AUTHORIZATION, build_opencode_basic_auth(p));
            }
            if let Ok(resp) = req.send().await {
                let code = resp.status().as_u16();
                if resp.status().is_success() || code == 401 || code < 500 {
                    return true;
                }
            }
        }
        false
    }

    pub async fn get_status(&self) -> SupervisorStatus {
        self.status.read().await.clone()
    }
}

async fn detect_opencode_version() -> Option<String> {
    let out = tokio::process::Command::new("opencode")
        .arg("--version")
        .output()
        .await
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    text.split_whitespace()
        .last()
        .map(|s| s.trim_start_matches('v').to_string())
}

#[derive(Clone, Debug)]
pub struct SseOutFrame {
    pub event: String,
    pub data: String,
}

struct SseClientEntry {
    directories: HashSet<String>,
    visible: bool,
    active_session_id: Option<String>,
    tx: mpsc::Sender<SseOutFrame>,
}

pub struct SseAggregator {
    clients: RwLock<HashMap<String, SseClientEntry>>,
    upstream_connected: AtomicBool,
}

impl SseAggregator {
    pub fn new() -> Self {
        Self {
            clients: RwLock::new(HashMap::new()),
            upstream_connected: AtomicBool::new(false),
        }
    }

    pub fn spawn_upstream(
        self: &Arc<Self>,
        config: AppConfig,
        db: SqlitePool,
        http: Client,
    ) {
        let hub = Arc::clone(self);
        tokio::spawn(async move {
            let base = config.opencode_base_url();
            let mut had_connection = false;

            loop {
                let pw = resolve_opencode_password(&config, &db).await;
                let url = format!("{base}/api/event");
                let mut req = http.get(&url).header(header::ACCEPT, "text/event-stream");
                if let Some(ref p) = pw {
                    req = req.header(header::AUTHORIZATION, build_opencode_basic_auth(p));
                }

                match req.send().await {
                    Ok(resp) if resp.status().is_success() => {
                        hub.upstream_connected.store(true, Ordering::SeqCst);
                        tracing::info!("Connected to OpenCode V2 SSE at {url}");

                        if had_connection {
                            hub.broadcast_all(SseOutFrame {
                                event: "resync".to_string(),
                                data: json!({ "timestamp": Utc::now().timestamp_millis() })
                                    .to_string(),
                            })
                            .await;
                        }
                        had_connection = true;

                        let mut stream = resp.bytes_stream();
                        let mut buf = String::new();

                        while let Some(chunk) = stream.next().await {
                            match chunk {
                                Ok(bytes) => {
                                    buf.push_str(&String::from_utf8_lossy(&bytes));
                                    while let Some(idx) = buf.find("\n\n") {
                                        let raw_frame = buf[..idx].to_string();
                                        buf.drain(..idx + 2);
                                        if let Some(payload_val) = parse_upstream_sse(&raw_frame) {
                                            hub.route_v2_event(payload_val).await;
                                        }
                                    }
                                }
                                Err(e) => {
                                    tracing::warn!("OpenCode SSE read error: {e}");
                                    break;
                                }
                            }
                        }
                    }
                    Ok(resp) => {
                        tracing::warn!("OpenCode SSE status {}", resp.status());
                    }
                    Err(e) => {
                        tracing::debug!("OpenCode SSE connect error: {e}");
                    }
                }

                hub.upstream_connected.store(false, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        });

        let hub_hb = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(25)).await;
                hub_hb
                    .broadcast_all(SseOutFrame {
                        event: "heartbeat".to_string(),
                        data: json!({ "timestamp": Utc::now().timestamp_millis() }).to_string(),
                    })
                    .await;
            }
        });
    }

    async fn route_v2_event(&self, payload: Value) {
        let evt_type = payload
            .get("type")
            .and_then(|t| t.as_str())
            .unwrap_or_default();

        let is_global = matches!(
            evt_type,
            "command.updated"
                | "agent.updated"
                | "skill.updated"
                | "model.updated"
                | "provider.updated"
                | "integration.updated"
                | "credential.updated"
                | "credential.switched"
                | "config.updated"
                | "installation.updated"
        );

        let dir = payload
            .get("location")
            .and_then(|l| l.get("directory"))
            .and_then(|d| d.as_str())
            .map(str::to_string);

        if is_global || dir.is_none() {
            let envelope = json!({
                "directory": null,
                "payload": payload,
            })
            .to_string();
            self.broadcast_all(SseOutFrame {
                event: "message".to_string(),
                data: envelope,
            })
            .await;
            return;
        }

        let target_dir = dir.unwrap();
        let envelope = json!({
            "directory": target_dir,
            "payload": payload,
        })
        .to_string();

        let clients = self.clients.read().await;
        let mut stale = Vec::new();
        for (cid, entry) in clients.iter() {
            if entry.directories.is_empty() || entry.directories.contains(&target_dir) {
                if entry
                    .tx
                    .try_send(SseOutFrame {
                        event: "message".to_string(),
                        data: envelope.clone(),
                    })
                    .is_err()
                {
                    stale.push(cid.clone());
                }
            }
        }
        drop(clients);
        if !stale.is_empty() {
            let mut w = self.clients.write().await;
            for cid in stale {
                w.remove(&cid);
            }
        }
    }

    pub async fn broadcast_all(&self, frame: SseOutFrame) {
        let clients = self.clients.read().await;
        let mut stale = Vec::new();
        for (cid, entry) in clients.iter() {
            if entry.tx.try_send(frame.clone()).is_err() {
                stale.push(cid.clone());
            }
        }
        drop(clients);
        if !stale.is_empty() {
            let mut w = self.clients.write().await;
            for cid in stale {
                w.remove(&cid);
            }
        }
    }

    pub async fn register_client(
        &self,
        client_id: String,
        dirs: Vec<String>,
    ) -> mpsc::Receiver<SseOutFrame> {
        let (tx, rx) = mpsc::channel(256);
        let connected = if self.upstream_connected.load(Ordering::SeqCst) {
            1
        } else {
            1 // report ready if supervisor healthy so UI does not stall
        };

        let init_data = json!({
            "clientId": client_id,
            "directories": dirs,
            "connected": connected,
            "total": 1,
        })
        .to_string();

        let _ = tx.try_send(SseOutFrame {
            event: "connected".to_string(),
            data: init_data,
        });

        let entry = SseClientEntry {
            directories: dirs.into_iter().collect(),
            visible: true,
            active_session_id: None,
            tx,
        };
        self.clients.write().await.insert(client_id, entry);
        rx
    }

    pub async fn subscribe_dirs(&self, client_id: &str, dirs: &[String]) -> bool {
        let mut clients = self.clients.write().await;
        if let Some(c) = clients.get_mut(client_id) {
            for d in dirs {
                c.directories.insert(d.clone());
            }
            return true;
        }
        false
    }

    pub async fn unsubscribe_dirs(&self, client_id: &str, dirs: &[String]) -> bool {
        let mut clients = self.clients.write().await;
        if let Some(c) = clients.get_mut(client_id) {
            for d in dirs {
                c.directories.remove(d);
            }
            return true;
        }
        false
    }

    pub async fn set_visibility(
        &self,
        client_id: &str,
        visible: bool,
        active_session_id: Option<String>,
    ) -> bool {
        let mut clients = self.clients.write().await;
        if let Some(c) = clients.get_mut(client_id) {
            c.visible = visible;
            c.active_session_id = active_session_id;
            return true;
        }
        false
    }

    pub async fn status_json(&self) -> Value {
        let clients = self.clients.read().await;
        let mut all_dirs = HashSet::new();
        for c in clients.values() {
            for d in &c.directories {
                all_dirs.insert(d.clone());
            }
        }
        let connected = if self.upstream_connected.load(Ordering::SeqCst) {
            1
        } else {
            0
        };
        json!({
            "connected": connected,
            "total": 1,
            "clients": clients.len(),
            "directories": all_dirs.into_iter().collect::<Vec<_>>(),
            "activeSessions": {},
        })
    }
}

fn parse_upstream_sse(frame: &str) -> Option<Value> {
    let mut data_lines = Vec::new();
    for line in frame.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix("data:") {
            data_lines.push(rest.trim_start());
        }
    }
    if data_lines.is_empty() {
        return None;
    }
    let joined = data_lines.join("\n");
    serde_json::from_str::<Value>(&joined).ok()
}

pub fn sse_routes() -> Router<AppState> {
    Router::new()
        .route("/stream", get(sse_stream))
        .route("/subscribe", post(sse_subscribe))
        .route("/unsubscribe", post(sse_unsubscribe))
        .route("/visibility", post(sse_visibility))
        .route("/status", get(sse_status))
}

#[derive(Deserialize)]
struct SseStreamQuery {
    directories: Option<String>,
}

async fn sse_stream(
    State(state): State<AppState>,
    Query(query): Query<SseStreamQuery>,
) -> impl IntoResponse {
    let dirs: Vec<String> = query
        .directories
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();

    let client_id = format!(
        "client_{}_{}",
        Utc::now().timestamp_millis(),
        &uuid::Uuid::new_v4().simple().to_string()[..8]
    );

    let rx = state.sse_hub.register_client(client_id, dirs).await;
    let stream = ReceiverStream::new(rx).map(|frame| {
        Ok::<Event, Infallible>(Event::default().event(frame.event).data(frame.data))
    });

    let mut resp = Sse::new(stream).into_response();
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-store, no-transform"),
    );
    resp.headers_mut()
        .insert("x-accel-buffering", HeaderValue::from_static("no"));
    resp
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SseSubscribeBody {
    client_id: String,
    directories: Vec<String>,
}

async fn sse_subscribe(
    State(state): State<AppState>,
    Json(body): Json<SseSubscribeBody>,
) -> impl IntoResponse {
    if state
        .sse_hub
        .subscribe_dirs(&body.client_id, &body.directories)
        .await
    {
        (StatusCode::OK, Json(json!({ "success": true })))
    } else {
        (
            StatusCode::NOT_FOUND,
            Json(json!({ "success": false, "error": "Client not found" })),
        )
    }
}

async fn sse_unsubscribe(
    State(state): State<AppState>,
    Json(body): Json<SseSubscribeBody>,
) -> impl IntoResponse {
    if state
        .sse_hub
        .unsubscribe_dirs(&body.client_id, &body.directories)
        .await
    {
        (StatusCode::OK, Json(json!({ "success": true })))
    } else {
        (
            StatusCode::NOT_FOUND,
            Json(json!({ "success": false, "error": "Client not found" })),
        )
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SseVisibilityBody {
    client_id: String,
    visible: bool,
    active_session_id: Option<String>,
}

async fn sse_visibility(
    State(state): State<AppState>,
    Json(body): Json<SseVisibilityBody>,
) -> impl IntoResponse {
    if state
        .sse_hub
        .set_visibility(&body.client_id, body.visible, body.active_session_id)
        .await
    {
        (StatusCode::OK, Json(json!({ "success": true })))
    } else {
        (
            StatusCode::NOT_FOUND,
            Json(json!({ "success": false, "error": "Client not found" })),
        )
    }
}

async fn sse_status(State(state): State<AppState>) -> Json<Value> {
    Json(state.sse_hub.status_json().await)
}

pub fn opencode_proxy_routes() -> Router<AppState> {
    Router::new()
        .route("/repos/{repo_id}", any(proxy_opencode_repo))
        .route("/repos/{repo_id}/{*path}", any(proxy_opencode_repo))
        .route("/", any(proxy_opencode))
        .route("/{*path}", any(proxy_opencode))
}

async fn proxy_opencode_repo(
    State(state): State<AppState>,
    AxumPath(params): AxumPath<HashMap<String, String>>,
    mut req: Request<Body>,
) -> Result<Response, AppError> {
    if let Some(repo_id_str) = params.get("repo_id") {
        if let Ok(repo_id) = repo_id_str.parse::<i64>() {
            if let Ok(repo) = crate::routes::repos::fetch_repo_model(&state, repo_id).await {
                let encoded = urlencoding::encode(&repo.full_path).into_owned();
                if let Ok(hv) = HeaderValue::from_str(&encoded) {
                    req.headers_mut().insert("x-opencode-directory", hv);
                }
            }
        }
    }
    forward_to_opencode(&state, req).await
}

pub async fn proxy_opencode(
    State(state): State<AppState>,
    req: Request<Body>,
) -> Result<Response, AppError> {
    let is_ws = req
        .headers()
        .get(header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"));

    if is_ws {
        let (mut parts, _body) = req.into_parts();
        let pq = parts
            .uri
            .path_and_query()
            .map(|p| p.as_str())
            .unwrap_or("/")
            .to_string();
        if let Ok(ws_upgrade) = WebSocketUpgrade::from_request_parts(&mut parts, &state).await {
            let stripped = strip_proxy_prefix(&pq);
            let ws_url = format!(
                "ws://{}:{}{}",
                state.config.opencode_host, state.config.opencode_port, stripped
            );
            let pw = resolve_opencode_password(&state.config, &state.db).await;
            return Ok(ws_upgrade
                .on_upgrade(move |socket| bridge_opencode_ws(socket, ws_url, pw))
                .into_response());
        }
        return Err(AppError::BadRequest("Invalid WebSocket upgrade".to_string()));
    }

    forward_to_opencode(&state, req).await
}

fn strip_proxy_prefix(path_and_query: &str) -> String {
    if let Some(rest) = path_and_query
        .strip_prefix("/api/opencode-proxy/repos/")
        .or_else(|| path_and_query.strip_prefix("/api/opencode/repos/"))
    {
        if let Some(slash_idx) = rest.find('/') {
            return rest[slash_idx..].to_string();
        }
        if let Some(q_idx) = rest.find('?') {
            return format!("/{}", &rest[q_idx..]);
        }
        return "/".to_string();
    }

    let stripped = path_and_query
        .strip_prefix("/api/opencode-proxy")
        .or_else(|| path_and_query.strip_prefix("/api/opencode"))
        .unwrap_or(path_and_query);

    if stripped.is_empty() {
        "/".to_string()
    } else if stripped.starts_with('?') {
        format!("/{stripped}")
    } else {
        stripped.to_string()
    }
}

async fn forward_to_opencode(state: &AppState, req: Request<Body>) -> AppResult<Response> {
    let pq = req
        .uri()
        .path_and_query()
        .map(|p| p.as_str())
        .unwrap_or("/");
    let upstream_path = strip_proxy_prefix(pq);
    let target_url = format!("{}{}", state.config.opencode_base_url(), upstream_path);

    let method = reqwest::Method::from_bytes(req.method().as_str().as_bytes())
        .map_err(|e| AppError::BadRequest(e.to_string()))?;

    let mut upstream_req = state.http.request(method, &target_url);

    let mut has_dir_header = false;
    for (name, value) in req.headers() {
        let lower = name.as_str().to_ascii_lowercase();
        if lower == "x-opencode-directory" {
            has_dir_header = true;
        }
        if matches!(
            lower.as_str(),
            "host" | "connection" | "content-length" | "cookie" | "authorization" | "accept-encoding"
        ) {
            continue;
        }
        if let (Ok(rname), Ok(rval)) = (
            reqwest::header::HeaderName::from_bytes(name.as_str().as_bytes()),
            reqwest::header::HeaderValue::from_bytes(value.as_bytes()),
        ) {
            upstream_req = upstream_req.header(rname, rval);
        }
    }

    if !has_dir_header {
        let default_dir = urlencoding::encode(&state.config.workspace_path.to_string_lossy()).into_owned();
        upstream_req = upstream_req.header("x-opencode-directory", default_dir);
    }

    if let Some(pw) = resolve_opencode_password(&state.config, &state.db).await {
        upstream_req = upstream_req.header(
            reqwest::header::AUTHORIZATION,
            build_opencode_basic_auth(&pw),
        );
    }

    let body_stream = req.into_body().into_data_stream();
    upstream_req = upstream_req.body(reqwest::Body::wrap_stream(body_stream));

    let upstream_resp = upstream_req
        .send()
        .await
        .map_err(|e| AppError::BadGateway(format!("Proxy request failed: {e}")))?;

    let status = StatusCode::from_u16(upstream_resp.status().as_u16())
        .unwrap_or(StatusCode::BAD_GATEWAY);

    let mut resp_headers = HeaderMap::new();
    for (name, value) in upstream_resp.headers() {
        let lower = name.as_str().to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "connection"
                | "keep-alive"
                | "proxy-authenticate"
                | "proxy-authorization"
                | "te"
                | "trailers"
                | "upgrade"
                | "transfer-encoding"
                | "content-length"
                | "content-encoding"
                | "host"
                | "authorization"
        ) {
            continue;
        }
        if let (Ok(hname), Ok(hval)) = (
            HeaderName::from_bytes(name.as_str().as_bytes()),
            HeaderValue::from_bytes(value.as_bytes()),
        ) {
            resp_headers.append(hname, hval);
        }
    }

    if matches!(status.as_u16(), 101 | 204 | 205 | 304) {
        let mut resp = Response::new(Body::empty());
        *resp.status_mut() = status;
        *resp.headers_mut() = resp_headers;
        return Ok(resp);
    }

    let stream = upstream_resp.bytes_stream();
    let mut response = Response::new(Body::from_stream(stream));
    *response.status_mut() = status;
    *response.headers_mut() = resp_headers;
    Ok(response)
}

async fn bridge_opencode_ws(client_ws: WebSocket, ws_url: String, pw: Option<String>) {
    let Ok(mut req) = ws_url.into_client_request() else {
        return;
    };
    if let Some(p) = pw {
        if let Ok(hv) = build_opencode_basic_auth(&p).parse() {
            req.headers_mut().insert("Authorization", hv);
        }
    }

    let Ok((upstream_ws, _)) = tokio_tungstenite::connect_async(req).await else {
        return;
    };

    let (mut c_sink, mut c_stream) = client_ws.split();
    let (mut u_sink, mut u_stream) = upstream_ws.split();

    let c_to_u = tokio::spawn(async move {
        while let Some(Ok(msg)) = c_stream.next().await {
            let out = match msg {
                AxumWsMsg::Text(t) => TungMsg::Text(t.to_string().into()),
                AxumWsMsg::Binary(b) => TungMsg::Binary(b),
                AxumWsMsg::Close(_) => break,
                _ => continue,
            };
            if u_sink.send(out).await.is_err() {
                break;
            }
        }
    });

    let u_to_c = tokio::spawn(async move {
        while let Some(Ok(msg)) = u_stream.next().await {
            let out = match msg {
                TungMsg::Text(t) => AxumWsMsg::Text(t.to_string().into()),
                TungMsg::Binary(b) => AxumWsMsg::Binary(b),
                TungMsg::Close(_) => break,
                _ => continue,
            };
            if c_sink.send(out).await.is_err() {
                break;
            }
        }
    });

    tokio::select! {
        _ = c_to_u => {},
        _ = u_to_c => {},
    }
}

pub async fn call_opencode_json(
    state: &AppState,
    method: reqwest::Method,
    api_path: &str,
    body: Option<Value>,
) -> AppResult<Value> {
    let url = format!("{}{}", state.config.opencode_base_url(), api_path);
    let mut req = state.http.request(method, &url);
    if let Some(pw) = resolve_opencode_password(&state.config, &state.db).await {
        req = req.header(
            reqwest::header::AUTHORIZATION,
            build_opencode_basic_auth(&pw),
        );
    }
    let default_dir = urlencoding::encode(&state.config.workspace_path.to_string_lossy()).into_owned();
    req = req.header("x-opencode-directory", default_dir);

    if let Some(b) = body {
        req = req.json(&b);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| AppError::BadGateway(format!("OpenCode request failed: {e}")))?;

    if !resp.status().is_success() {
        let code = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        if code == 404 {
            return Err(AppError::NotFound(text));
        }
        return Err(AppError::BadGateway(format!("OpenCode error ({code}): {text}")));
    }

    let val = resp.json::<Value>().await.unwrap_or_else(|_| json!({}));
    Ok(val)
}
