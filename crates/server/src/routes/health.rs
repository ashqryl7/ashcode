use crate::error::AppResult;
use crate::state::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use chrono::Utc;
use serde_json::json;

pub fn health_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(get_health))
        .route("/processes", get(get_processes))
        .route("/version", get(get_version))
}

async fn get_health(State(state): State<AppState>) -> AppResult<impl IntoResponse> {
    let db_ok = sqlx::query_scalar::<_, i64>("SELECT 1")
        .fetch_one(&state.db)
        .await
        .is_ok();

    let sup = state.supervisor.get_status().await;
    let status = if db_ok && sup.healthy {
        "healthy"
    } else if db_ok {
        "degraded"
    } else {
        "unhealthy"
    };

    let code = if status == "unhealthy" {
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        StatusCode::OK
    };

    Ok((
        code,
        Json(json!({
            "status": status,
            "timestamp": Utc::now().to_rfc3339(),
            "database": if db_ok { "connected" } else { "disconnected" },
            "opencode": if sup.healthy { "healthy" } else { "unhealthy" },
            "opencodePort": sup.port,
            "opencodeVersion": sup.version,
            "opencodeMinVersion": sup.min_version,
            "opencodeVersionSupported": sup.version_supported,
            "opencodeManagerVersion": env!("CARGO_PKG_VERSION"),
            "opencodeRestartPending": false,
            "sandbox": {
                "available": false,
                "enabled": false,
                "enforced": false,
            },
            "opencodeLifecycle": sup,
            "runtime": "rust",
        })),
    ))
}

async fn get_processes(State(state): State<AppState>) -> Json<serde_json::Value> {
    let sup = state.supervisor.get_status().await;
    Json(json!({
        "opencode": {
            "port": sup.port,
            "healthy": sup.healthy,
            "lifecycle": sup,
        },
        "timestamp": Utc::now().to_rfc3339(),
    }))
}

async fn get_version() -> Json<serde_json::Value> {
    let ver = env!("CARGO_PKG_VERSION");
    Json(json!({
        "currentVersion": ver,
        "latestVersion": ver,
        "updateAvailable": false,
        "releaseUrl": null,
        "releaseName": null,
    }))
}
