use crate::config::AppConfig;
use crate::error::AppError;
use crate::state::{AppState, SseBroadcastEvent};
use axum::body::Body;
use axum::extract::{Query, Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use futures_util::StreamExt;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;
use tokio::process::Child;
use tokio::sync::{broadcast, Mutex, RwLock};
use tokio_stream::wrappers::BroadcastStream;

#[derive(Clone, Debug, Serialize)]
pub struct SupervisorStatus {
    pub state: String,
    pub healthy: bool,
    pub port: u16,
    pub host: String,
    pub version: Option<String>,
    pub last_error: Option<String>,
}

pub struct OpenCodeSupervisor {
    config: AppConfig,
    http: Client,
    child: Mutex<Option<Child>>,
    status: RwLock<SupervisorStatus>,
}

impl OpenCodeSupervisor {
    pub fn new(config: AppConfig, http: Client) -> Self {
        let status = SupervisorStatus {
            state: "starting".to_string(),
            healthy: false,
            port: config.opencode_port,
            host: config.opencode_host.clone(),
            version: None,
            last_error: None,
        };
        Self {
            config,
            http,
            child: Mutex::new(None),
            status: RwLock::new(status),
        }
    }

    pub async fn start(self: &Arc<Self>) {
        let version = detect_opencode_version().await;
        {
            let mut st = self.status.write().await;
            st.version = version;
        }

        if self.config.opencode_manage_process && !self.check_health().await {
            if let Err(e) = self.spawn_opencode().await {
                let mut st = self.status.write().await;
                st.state = "error".to_string();
                st.last_error = Some(e.to_string());
                tracing::error!("Failed to spawn opencode server: {e}");
            }
        }

        let sup = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                let healthy = sup.check_health().await;
                {
                    let mut st = sup.status.write().await;
                    st.healthy = healthy;
                    st.state = if healthy {
                        "running".to_string()
                    } else {
                        "recovering".to_string()
                    };
                }

                if !healthy && sup.config.opencode_manage_process {
                    tracing::warn!("OpenCode upstream unhealthy; attempting restart");
                    let _ = sup.spawn_opencode().await;
                }

                tokio::time::sleep(Duration::from_secs(10)).await;
            }
        });
    }

    async fn spawn_opencode(&self) -> anyhow::Result<()> {
        let mut guard = self.child.lock().await;
        if let Some(mut old) = guard.take() {
            let _ = old.kill().await;
        }

        let child = tokio::process::Command::new("opencode")
            .arg("serve")
            .arg("--hostname")
            .arg(&self.config.opencode_host)
            .arg("--port")
            .arg(self.config.opencode_port.to_string())
            .current_dir(&self.config.workspace_path)
            .kill_on_drop(true)
            .spawn()?;

        *guard = Some(child);
        tokio::time::sleep(Duration::from_millis(800)).await;
        Ok(())
    }

    pub async fn check_health(&self) -> bool {
        let base = self.config.opencode_base_url();
        for path in ["/global/health", "/config", "/session"] {
            let url = format!("{base}{path}");
            if let Ok(resp) = self
                .http
                .get(&url)
                .timeout(Duration::from_secs(2))
                .send()
                .await
            {
                if resp.status().is_success() || resp.status().as_u16() < 500 {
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
    text.split_whitespace().last().map(|s| s.trim_start_matches('v').to_string())
}

pub fn spawn_sse_aggregator(config: AppConfig, http: Client, tx: broadcast::Sender<SseBroadcastEvent>) {
    tokio::spawn(async move {
        let base = config.opencode_base_url();
        loop {
            let url = format!("{base}/event");
            match http.get(&url).send().await {
                Ok(resp) if resp.status().is_success() => {
                    tracing::info!("Connected to OpenCode upstream SSE at {url}");
                    let mut stream = resp.bytes_stream();
                    let mut buf = String::new();

                    while let Some(chunk) = stream.next().await {
                        match chunk {
                            Ok(bytes) => {
                                buf.push_str(&String::from_utf8_lossy(&bytes));
                                while let Some(idx) = buf.find("\n\n") {
                                    let frame = buf[..idx].to_string();
                                    buf.drain(..idx + 2);
                                    if let Some(evt) = parse_sse_frame(&frame) {
                                        let _ = tx.send(evt);
                                    }
                                }
                            }
                            Err(e) => {
                                tracing::warn!("OpenCode SSE stream error: {e}");
                                break;
                            }
                        }
                    }
                }
                Ok(resp) => {
                    tracing::warn!("OpenCode SSE returned status {}", resp.status());
                }
                Err(e) => {
                    tracing::debug!("OpenCode SSE connect failed: {e}");
                }
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    });
}

fn parse_sse_frame(frame: &str) -> Option<SseBroadcastEvent> {
    let mut event_name = "message".to_string();
    let mut data_lines = Vec::new();

    for line in frame.lines() {
        if let Some(rest) = line.strip_prefix("event:") {
            event_name = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("data:") {
            data_lines.push(rest.trim_start());
        }
    }

    if data_lines.is_empty() {
        return None;
    }

    let data = data_lines.join("\n");
    let directory = serde_json::from_str::<serde_json::Value>(&data)
        .ok()
        .and_then(|v| {
            v.get("properties")
                .and_then(|p| p.get("directory"))
                .and_then(|d| d.as_str())
                .map(str::to_string)
                .or_else(|| v.get("directory").and_then(|d| d.as_str()).map(str::to_string))
        });

    Some(SseBroadcastEvent {
        directory,
        event: event_name,
        data,
    })
}

pub async fn proxy_opencode(State(state): State<AppState>, req: Request<Body>) -> Result<Response, AppError> {
    let uri = req.uri();
    let path_and_query = uri
        .path_and_query()
        .map(|pq| pq.as_str())
        .unwrap_or("/");

    let upstream_path = path_and_query
        .strip_prefix("/api/opencode")
        .or_else(|| path_and_query.strip_prefix("/api/opencode-proxy"))
        .unwrap_or(path_and_query);

    let upstream_path = if upstream_path.is_empty() { "/" } else { upstream_path };
    let target_url = format!("{}{}", state.config.opencode_base_url(), upstream_path);

    let method = reqwest::Method::from_bytes(req.method().as_str().as_bytes())
        .map_err(|e| AppError::BadRequest(e.to_string()))?;

    let mut upstream_req = state.http.request(method, &target_url);

    for (name, value) in req.headers() {
        if matches!(
            name.as_str().to_ascii_lowercase().as_str(),
            "host" | "connection" | "content-length" | "cookie"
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

    let body_stream = req.into_body().into_data_stream();
    let reqwest_body = reqwest::Body::wrap_stream(body_stream);
    upstream_req = upstream_req.body(reqwest_body);

    let upstream_resp = upstream_req
        .send()
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("OpenCode upstream error: {e}")))?;

    let status = StatusCode::from_u16(upstream_resp.status().as_u16())
        .unwrap_or(StatusCode::BAD_GATEWAY);

    let mut resp_headers = HeaderMap::new();
    for (name, value) in upstream_resp.headers() {
        if matches!(
            name.as_str().to_ascii_lowercase().as_str(),
            "transfer-encoding" | "connection"
        ) {
            continue;
        }
        if let (Ok(hname), Ok(hval)) = (
            HeaderName::from_bytes(name.as_str().as_bytes()),
            HeaderValue::from_bytes(value.as_bytes()),
        ) {
            resp_headers.insert(hname, hval);
        }
    }

    if resp_headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.contains("text/event-stream"))
    {
        resp_headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
    }

    let stream = upstream_resp.bytes_stream();
    let mut response = Response::new(Body::from_stream(stream));
    *response.status_mut() = status;
    *response.headers_mut() = resp_headers;
    Ok(response)
}

#[derive(Deserialize)]
pub struct SseStreamQuery {
    directories: Option<String>,
}

pub fn sse_routes() -> Router<AppState> {
    Router::new()
        .route("/stream", get(sse_stream))
        .route("/status", get(sse_status))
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

    let rx = state.sse_tx.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(move |item| {
        let dirs = dirs.clone();
        async move {
            match item {
                Ok(evt) => {
                    if !dirs.is_empty() {
                        if let Some(ref d) = evt.directory {
                            if !dirs.iter().any(|allowed| allowed == d) {
                                return None;
                            }
                        }
                    }
                    Some(Ok::<Event, Infallible>(
                        Event::default().event(evt.event).data(evt.data),
                    ))
                }
                Err(_) => None,
            }
        }
    });

    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("heartbeat"),
    )
}

async fn sse_status(State(state): State<AppState>) -> Json<serde_json::Value> {
    let status = state.supervisor.get_status().await;
    Json(json!({
        "connected": status.healthy,
        "clients": state.sse_tx.receiver_count(),
        "opencodePort": status.port,
    }))
}
