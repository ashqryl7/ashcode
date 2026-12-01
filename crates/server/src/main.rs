mod auth;
mod config;
mod db;
mod error;
mod frontend;
mod opencode;
mod routes;
mod state;

use crate::auth::{auth_info_routes, auth_routes, require_auth};
use crate::config::AppConfig;
use crate::opencode::{proxy_opencode, spawn_sse_aggregator, sse_routes, OpenCodeSupervisor};
use crate::routes::files::{file_routes, filesystem_routes};
use crate::routes::health::health_routes;
use crate::routes::repos::repo_routes;
use crate::routes::settings::settings_routes;
use crate::routes::terminal::{terminal_routes, TerminalManager};
use crate::state::{AppState, SseBroadcastEvent};
use axum::http::{header, HeaderValue, Method};
use axum::middleware;
use axum::routing::any;
use axum::Router;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, Mutex};
use tower_http::compression::CompressionLayer;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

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
    tokio::fs::create_dir_all(config.config_path()).await?;

    let db = db::init_pool(&config.database_path).await?;
    tracing::info!("SQLite initialized at {}", config.database_path.display());

    let http = reqwest::Client::builder()
        .pool_max_idle_per_host(32)
        .tcp_keepalive(Duration::from_secs(30))
        .build()?;

    let supervisor = Arc::new(OpenCodeSupervisor::new(config.clone(), http.clone()));
    supervisor.start().await;

    let (sse_tx, _) = broadcast::channel::<SseBroadcastEvent>(512);
    spawn_sse_aggregator(config.clone(), http.clone(), sse_tx.clone());

    let state = AppState {
        config: config.clone(),
        db,
        http,
        supervisor,
        sse_tx,
        terminals: Arc::new(TerminalManager::new()),
        auth_rate_limit: Arc::new(Mutex::new(HashMap::new())),
    };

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
        .allow_headers([header::CONTENT_TYPE, header::AUTHORIZATION])
        .allow_credentials(true);

    let protected_api = Router::new()
        .nest("/repos", repo_routes().merge(terminal_routes()))
        .nest("/files", file_routes())
        .nest("/filesystem", filesystem_routes())
        .nest("/settings", settings_routes())
        .nest("/sse", sse_routes())
        .route("/opencode", any(proxy_opencode))
        .route("/opencode/{*path}", any(proxy_opencode))
        .layer(middleware::from_fn_with_state(state.clone(), require_auth));

    let app = Router::new()
        .nest("/api/auth", auth_routes())
        .nest("/api/auth-info", auth_info_routes())
        .nest("/api/health", health_routes())
        .nest("/api", protected_api)
        .fallback(frontend::static_handler)
        .layer(CompressionLayer::new())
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
        .with_state(state);

    let addr: SocketAddr = format!("{}:{}", config.host, config.port).parse()?;
    tracing::info!("OpenCode Manager (Rust) listening on http://{addr}");

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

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
