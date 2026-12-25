mod auth;
mod config;
mod crypto;
mod db;
mod error;
mod frontend;
mod opencode;
mod routes;
mod state;
mod updater;

use crate::auth::{auth_info_routes, auth_routes, require_auth, resolve_session_and_user};
use crate::config::AppConfig;
use crate::opencode::{opencode_proxy_routes, sse_routes, OpenCodeSupervisor, SseAggregator};
use crate::routes::files::{file_routes, filesystem_routes, ssh_routes};
use crate::routes::health::health_routes;
use crate::routes::mesh::{mesh_agent_routes, mesh_node_routes, MeshHub};
use crate::routes::repos::repo_routes;
use crate::routes::settings::{
    get_or_create_internal_token, mcp_oauth_protected_routes, mcp_oauth_public_routes,
    oauth_routes, providers_routes, settings_routes,
};
use crate::routes::terminal::{terminal_routes, TerminalManager};
use crate::routes::workflows::{
    change_walkthrough_routes, global_schedule_routes, log_routes, multi_run_routes,
    notification_routes, preview_routes, prompt_template_routes, repo_schedule_routes,
    session_goal_routes, session_permission_mode_routes, session_pin_routes, stt_routes,
    tts_routes, LogRingBuffer,
};
use crate::state::AppState;
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::Router;
use base64::Engine;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tower_http::compression::predicate::NotForContentType;
use tower_http::compression::CompressionLayer;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

fn constant_time_eq(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn internal_token_from_headers(headers: &HeaderMap) -> Option<String> {
    let raw = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())?
        .trim();
    if let Some(bearer) = raw.strip_prefix("Bearer ") {
        let tok = bearer.trim();
        return (!tok.is_empty()).then(|| tok.to_string());
    }
    if let Some(basic) = raw.strip_prefix("Basic ") {
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(basic.trim())
            .ok()?;
        let text = String::from_utf8(decoded).ok()?;
        let (_, password) = text.split_once(':')?;
        return (!password.is_empty()).then(|| password.to_string());
    }
    None
}

async fn require_opencode_proxy_auth(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    if let Ok(Some(_)) = resolve_session_and_user(&state, req.headers()).await {
        return Ok(next.run(req).await);
    }
    if let Some(tok) = internal_token_from_headers(req.headers()) {
        if let Ok(expected) = get_or_create_internal_token(&state).await {
            if constant_time_eq(&tok, &expected) {
                return Ok(next.run(req).await);
            }
        }
    }
    Err(StatusCode::UNAUTHORIZED)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let config = AppConfig::from_env();
    tokio::fs::create_dir_all(&config.workspace_path).await?;
    tokio::fs::create_dir_all(config.repos_path()).await?;
    tokio::fs::create_dir_all(config.opencode_config_dir()).await?;
    tokio::fs::create_dir_all(config.opencode_state_dir()).await?;

    let db = db::init_pool(&config.database_path).await?;
    tracing::info!("SQLite initialized at {}", config.database_path.display());

    let http = reqwest::Client::builder()
        .pool_max_idle_per_host(64)
        .tcp_keepalive(Duration::from_secs(30))
        .build()?;

    let supervisor = Arc::new(OpenCodeSupervisor::new(
        config.clone(),
        db.clone(),
        http.clone(),
    ));
    supervisor.start().await;

    let sse_hub = Arc::new(SseAggregator::new());
    sse_hub.spawn_upstream(config.clone(), db.clone(), http.clone());

    let logs = Arc::new(LogRingBuffer::new(2000));
    logs.push("info", "manager", "OpenCode Manager (Rust) started")
        .await;

    let state = AppState {
        config: config.clone(),
        db,
        http,
        supervisor,
        sse_hub,
        terminals: Arc::new(TerminalManager::new()),
        mesh_hub: Arc::new(MeshHub::new()),
        logs,
        auth_rate_limit: Arc::new(Mutex::new(HashMap::new())),
    };

    updater::spawn_auto_updater(state.clone());

    let trusted_origins: Vec<HeaderValue> = config
        .trusted_origins
        .iter()
        .filter_map(|o| HeaderValue::from_str(o).ok())
        .collect();

    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(trusted_origins))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::CONTENT_TYPE,
            header::AUTHORIZATION,
            header::HeaderName::from_static("x-opencode-directory"),
        ])
        .allow_credentials(true);

    let protected_api = Router::new()
        .nest(
            "/repos",
            repo_routes()
                .merge(terminal_routes())
                .merge(repo_schedule_routes()),
        )
        .nest("/settings", settings_routes())
        .nest("/files", file_routes())
        .nest("/filesystem", filesystem_routes())
        .nest("/providers", providers_routes())
        .nest("/oauth", oauth_routes())
        .nest("/tts", tts_routes())
        .nest("/stt", stt_routes())
        .nest("/sse", sse_routes())
        .nest("/ssh", ssh_routes())
        .nest("/notifications", notification_routes())
        .nest("/prompt-templates", prompt_template_routes())
        .nest("/session-pins", session_pin_routes())
        .nest("/session-permission-modes", session_permission_mode_routes())
        .nest("/session-goals", session_goal_routes())
        .nest("/multi-runs", multi_run_routes())
        .nest("/change-walkthroughs", change_walkthrough_routes())
        .nest("/schedules", global_schedule_routes())
        .nest("/logs", log_routes())
        .nest("/preview", preview_routes())
        .nest("/mcp-oauth-proxy", mcp_oauth_protected_routes())
        .nest("/opencode", opencode_proxy_routes())
        .layer(middleware::from_fn_with_state(state.clone(), require_auth));

    let app = Router::new()
        .nest("/api/auth", auth_routes())
        .nest("/api/auth-info", auth_info_routes())
        .nest("/api/health", health_routes())
        .nest("/api/mcp-oauth-proxy", mcp_oauth_public_routes())
        .nest(
            "/api/opencode-proxy",
            opencode_proxy_routes().layer(middleware::from_fn_with_state(
                state.clone(),
                require_opencode_proxy_auth,
            )),
        )
        .nest("/api/nodes", mesh_node_routes())
        .nest("/agent", mesh_agent_routes())
        .nest("/api", protected_api)
        .fallback(frontend::static_handler)
        .layer(CompressionLayer::new().compress_when(NotForContentType::new("text/event-stream")))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("DENY"),
        ))
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .with_state(state.clone());

    let addr: SocketAddr = format!("{}:{}", config.host, config.port).parse()?;
    tracing::info!("OpenCode Manager (Rust) listening on http://{addr}");

    let (shutdown_tx, mut shutdown_rx) = tokio::sync::watch::channel(false);
    let mut graceful_rx = shutdown_rx.clone();
    tokio::spawn(async move {
        shutdown_signal().await;
        let _ = shutdown_tx.send(true);
    });

    let listener = tokio::net::TcpListener::bind(addr).await?;
    let server = axum::serve(listener, app).with_graceful_shutdown(async move {
        let _ = graceful_rx.changed().await;
    });

    tokio::select! {
        res = server => {
            res?;
        }
        _ = async {
            let _ = shutdown_rx.changed().await;
            // Give normal HTTP requests a brief grace window, then force-exit open SSE/WS streams.
            tokio::time::sleep(std::time::Duration::from_millis(800)).await;
        } => {
            tracing::info!("Graceful shutdown window elapsed; stopping supervisor");
        }
    }

    state.supervisor.stop().await;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("Shutdown signal received");
}
