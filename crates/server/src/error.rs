use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    NotFound(String),

    #[error("{0}")]
    BadRequest(String),

    #[error("Unauthorized")]
    Unauthorized,

    #[error("{0}")]
    AuthFailed(String),

    #[error("{0}")]
    Forbidden(String),

    #[error("{0}")]
    Conflict(String),

    #[error("Too many attempts, try later")]
    TooManyRequests,

    #[error("{0}")]
    BadGateway(String),

    #[error("{0}")]
    ServiceUnavailable(String),

    #[error("Database error: {0}")]
    Database(#[from] sqlx::Error),

    #[error("Internal error: {0}")]
    Internal(#[from] anyhow::Error),
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, message, code) = match &self {
            AppError::NotFound(m) => (StatusCode::NOT_FOUND, m.clone(), Some("NOT_FOUND")),
            AppError::BadRequest(m) => (StatusCode::BAD_REQUEST, m.clone(), Some("BAD_REQUEST")),
            AppError::Unauthorized => (
                StatusCode::UNAUTHORIZED,
                "Unauthorized".to_string(),
                Some("UNAUTHORIZED"),
            ),
            AppError::AuthFailed(m) => (StatusCode::UNAUTHORIZED, m.clone(), Some("AUTH_FAILED")),
            AppError::Forbidden(m) => (StatusCode::FORBIDDEN, m.clone(), Some("FORBIDDEN")),
            AppError::Conflict(m) => (StatusCode::CONFLICT, m.clone(), Some("CONFLICT")),
            AppError::TooManyRequests => (
                StatusCode::TOO_MANY_REQUESTS,
                "Too many attempts, try later".to_string(),
                Some("RATE_LIMITED"),
            ),
            AppError::BadGateway(m) => (StatusCode::BAD_GATEWAY, m.clone(), Some("BAD_GATEWAY")),
            AppError::ServiceUnavailable(m) => (
                StatusCode::SERVICE_UNAVAILABLE,
                m.clone(),
                Some("SERVICE_UNAVAILABLE"),
            ),
            AppError::Database(e) => {
                tracing::error!("Database error: {e:?}");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Database error".to_string(),
                    Some("DB_ERROR"),
                )
            }
            AppError::Internal(e) => {
                tracing::error!("Internal error: {e:?}");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    e.to_string(),
                    Some("INTERNAL_ERROR"),
                )
            }
        };

        let mut payload = json!({
            "error": message,
            "message": message,
        });
        if let Some(c) = code {
            payload["code"] = json!(c);
        }

        (status, Json(payload)).into_response()
    }
}

pub type AppResult<T> = Result<T, AppError>;
