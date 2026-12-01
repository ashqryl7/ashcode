use crate::error::{AppError, AppResult};
use crate::state::AppState;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use chrono::Utc;
use hmac::{Hmac, Mac};
use rand::RngCore;
use scrypt::{scrypt, Params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Sha256;
use sqlx::Row;
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

const SESSION_COOKIE_NAME: &str = "better-auth.session_token";
const SECURE_SESSION_COOKIE_NAME: &str = "__Secure-better-auth.session_token";
const SESSION_TTL_SECS: i64 = 60 * 60 * 24 * 30;

#[derive(Clone, Debug, Serialize)]
pub struct AuthUser {
    pub id: String,
    pub name: String,
    pub email: String,
    pub role: String,
}

pub fn auth_routes() -> Router<AppState> {
    Router::new()
        .route("/sign-in/email", post(sign_in_email))
        .route("/sign-up/email", post(sign_up_email))
        .route("/sign-out", post(sign_out))
        .route("/get-session", get(get_session))
}

pub fn auth_info_routes() -> Router<AppState> {
    Router::new().route("/config", get(auth_info_config))
}

async fn check_rate_limit(state: &AppState, headers: &HeaderMap, path: &str) -> AppResult<()> {
    let ip = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(str::trim)
        .unwrap_or("local");

    let key = format!("{ip}:{path}");
    let now = Utc::now().timestamp_millis();
    let cutoff = now - 300_000;

    let mut map = state.auth_rate_limit.lock().await;
    let hits = map.entry(key).or_default();
    hits.retain(|&t| t >= cutoff);
    if hits.len() >= 10 {
        return Err(AppError::TooManyRequests);
    }
    hits.push(now);
    Ok(())
}

#[derive(Deserialize)]
struct SignInPayload {
    email: String,
    password: String,
}

#[derive(Deserialize)]
struct SignUpPayload {
    email: String,
    password: String,
    name: Option<String>,
}

async fn sign_in_email(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<SignInPayload>,
) -> AppResult<Response> {
    check_rate_limit(&state, &headers, "/api/auth/sign-in/email").await?;

    let email = payload.email.trim().to_lowercase();
    let row = sqlx::query(
        r#"SELECT u.id, u.name, u.email, COALESCE(u.role, 'user') as role, a.password
           FROM "user" u
           JOIN "account" a ON a.userId = u.id
           WHERE lower(u.email) = ? AND a.providerId = 'credential'
           LIMIT 1"#,
    )
    .bind(&email)
    .fetch_optional(&state.db)
    .await?;

    let Some(row) = row else {
        return Err(AppError::Unauthorized);
    };

    let stored_hash: Option<String> = row.try_get("password")?;
    let Some(stored_hash) = stored_hash else {
        return Err(AppError::Unauthorized);
    };

    if !verify_better_auth_password(&payload.password, &stored_hash) {
        return Err(AppError::Unauthorized);
    }

    let user = AuthUser {
        id: row.try_get("id")?,
        name: row.try_get("name")?,
        email: row.try_get("email")?,
        role: row.try_get("role")?,
    };

    let (token, signed_cookie) = create_session(&state, &user.id, &headers).await?;
    let mut resp = Json(json!({
        "token": token,
        "user": user,
    }))
    .into_response();

    set_session_cookie(&mut resp, &signed_cookie);
    Ok(resp)
}

async fn sign_up_email(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<SignUpPayload>,
) -> AppResult<Response> {
    check_rate_limit(&state, &headers, "/api/auth/sign-up/email").await?;

    let user_count: i64 = sqlx::query_scalar(r#"SELECT COUNT(*) FROM "user""#)
        .fetch_one(&state.db)
        .await?;

    if user_count > 0 {
        return Err(AppError::Forbidden("Registration is disabled".to_string()));
    }

    if payload.password.len() < 8 {
        return Err(AppError::BadRequest(
            "Password must be at least 8 characters".to_string(),
        ));
    }

    let email = payload.email.trim().to_lowercase();
    let name = payload
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Admin")
        .to_string();

    let user_id = Uuid::new_v4().to_string();
    let account_id = Uuid::new_v4().to_string();
    let now = Utc::now().timestamp_millis();
    let hashed = hash_better_auth_password(&payload.password)?;

    sqlx::query(
        r#"INSERT INTO "user" (id, name, email, emailVerified, createdAt, updatedAt, role)
           VALUES (?, ?, ?, 1, ?, ?, 'admin')"#,
    )
    .bind(&user_id)
    .bind(&name)
    .bind(&email)
    .bind(now)
    .bind(now)
    .execute(&state.db)
    .await?;

    sqlx::query(
        r#"INSERT INTO "account" (id, accountId, providerId, userId, password, createdAt, updatedAt)
           VALUES (?, ?, 'credential', ?, ?, ?, ?)"#,
    )
    .bind(&account_id)
    .bind(&user_id)
    .bind(&user_id)
    .bind(&hashed)
    .bind(now)
    .bind(now)
    .execute(&state.db)
    .await?;

    let user = AuthUser {
        id: user_id.clone(),
        name,
        email,
        role: "admin".to_string(),
    };

    let (token, signed_cookie) = create_session(&state, &user_id, &headers).await?;
    let mut resp = Json(json!({
        "token": token,
        "user": user,
    }))
    .into_response();
    set_session_cookie(&mut resp, &signed_cookie);
    Ok(resp)
}

async fn sign_out(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Response> {
    if let Some(token) = extract_token(&headers) {
        let _ = sqlx::query(r#"DELETE FROM "session" WHERE token = ?"#)
            .bind(&token)
            .execute(&state.db)
            .await;
    }

    let mut resp = Json(json!({ "success": true })).into_response();
    let clear = format!("{SESSION_COOKIE_NAME}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0");
    resp.headers_mut()
        .append(header::SET_COOKIE, clear.parse().unwrap());
    Ok(resp)
}

async fn get_session(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Response> {
    if let Some(user) = resolve_user_from_headers(&state, &headers).await? {
        return Ok(Json(json!({ "user": user, "session": { "userId": user.id } })).into_response());
    }
    Ok(Json(serde_json::Value::Null).into_response())
}

async fn auth_info_config(State(state): State<AppState>) -> AppResult<Json<serde_json::Value>> {
    let user_count: i64 = sqlx::query_scalar(r#"SELECT COUNT(*) FROM "user""#)
        .fetch_one(&state.db)
        .await?;

    Ok(Json(json!({
        "providers": ["credentials"],
        "registrationEnabled": user_count == 0,
        "hasUsers": user_count > 0,
    })))
}

async fn create_session(
    state: &AppState,
    user_id: &str,
    headers: &HeaderMap,
) -> AppResult<(String, String)> {
    let mut raw = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut raw);
    let token = hex::encode(raw);
    let session_id = Uuid::new_v4().to_string();
    let now = Utc::now().timestamp_millis();
    let expires_at = now + SESSION_TTL_SECS * 1000;

    let ip = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    sqlx::query(
        r#"INSERT INTO "session" (id, expiresAt, token, createdAt, updatedAt, ipAddress, userAgent, userId)
           VALUES (?, ?, ?, ?, ?, ?, ?, ?)"#,
    )
    .bind(&session_id)
    .bind(expires_at)
    .bind(&token)
    .bind(now)
    .bind(now)
    .bind(ip)
    .bind(ua)
    .bind(user_id)
    .execute(&state.db)
    .await?;

    let signed = sign_token(&token, &state.config.auth_secret);
    Ok((token, signed))
}

fn sign_token(token: &str, secret: &str) -> String {
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length");
    mac.update(token.as_bytes());
    let sig = base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
    format!("{token}.{sig}")
}

fn set_session_cookie(resp: &mut Response, signed_cookie: &str) {
    let cookie = format!(
        "{SESSION_COOKIE_NAME}={signed_cookie}; Path=/; HttpOnly; SameSite=Lax; Max-Age={SESSION_TTL_SECS}"
    );
    resp.headers_mut()
        .append(header::SET_COOKIE, cookie.parse().unwrap());
}

fn extract_token(headers: &HeaderMap) -> Option<String> {
    if let Some(auth_hdr) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(bearer) = auth_hdr.strip_prefix("Bearer ") {
            let t = bearer.trim();
            if !t.is_empty() {
                return Some(t.split('.').next().unwrap_or(t).to_string());
            }
        }
    }

    if let Some(cookie_hdr) = headers.get(header::COOKIE).and_then(|v| v.to_str().ok()) {
        for part in cookie_hdr.split(';') {
            let trimmed = part.trim();
            for name in [SECURE_SESSION_COOKIE_NAME, SESSION_COOKIE_NAME] {
                if let Some(val) = trimmed.strip_prefix(&format!("{name}=")) {
                    let decoded = url::form_urlencoded::parse(val.as_bytes())
                        .next()
                        .map(|(k, _)| k.into_owned())
                        .unwrap_or_else(|| val.to_string());
                    let raw = if decoded.is_empty() { val } else { &decoded };
                    let token = raw.split('.').next().unwrap_or(raw).trim();
                    if !token.is_empty() {
                        return Some(token.to_string());
                    }
                }
            }
        }
    }

    None
}

pub async fn resolve_user_from_headers(
    state: &AppState,
    headers: &HeaderMap,
) -> AppResult<Option<AuthUser>> {
    let Some(token) = extract_token(headers) else {
        return Ok(None);
    };

    let now = Utc::now().timestamp_millis();
    let row = sqlx::query(
        r#"SELECT u.id, u.name, u.email, COALESCE(u.role, 'user') as role
           FROM "session" s
           JOIN "user" u ON u.id = s.userId
           WHERE s.token = ? AND s.expiresAt > ?
           LIMIT 1"#,
    )
    .bind(&token)
    .bind(now)
    .fetch_optional(&state.db)
    .await?;

    let Some(row) = row else {
        return Ok(None);
    };

    Ok(Some(AuthUser {
        id: row.try_get("id")?,
        name: row.try_get("name")?,
        email: row.try_get("email")?,
        role: row.try_get("role")?,
    }))
}

pub async fn require_auth(
    State(state): State<AppState>,
    mut req: Request<Body>,
    next: Next,
) -> Result<Response, StatusCode> {
    match resolve_user_from_headers(&state, req.headers()).await {
        Ok(Some(user)) => {
            req.extensions_mut().insert(user);
            Ok(next.run(req).await)
        }
        Ok(None) => Err(StatusCode::UNAUTHORIZED),
        Err(e) => {
            tracing::error!("Auth middleware error: {e:?}");
            Err(StatusCode::INTERNAL_SERVER_ERROR)
        }
    }
}

fn verify_better_auth_password(password: &str, stored: &str) -> bool {
    let Some((salt, expected_hex)) = stored.split_once(':') else {
        return false;
    };
    let Ok(expected) = hex::decode(expected_hex) else {
        return false;
    };
    let Ok(params) = Params::new(14, 16, 1, expected.len()) else {
        return false;
    };
    let mut output = vec![0u8; expected.len()];
    if scrypt(password.as_bytes(), salt.as_bytes(), &params, &mut output).is_err() {
        return false;
    }
    output == expected
}

fn hash_better_auth_password(password: &str) -> AppResult<String> {
    let mut salt_bytes = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut salt_bytes);
    let salt = hex::encode(salt_bytes);
    let params = Params::new(14, 16, 1, 64)
        .map_err(|e| AppError::Internal(anyhow::anyhow!("scrypt params error: {e}")))?;
    let mut output = [0u8; 64];
    scrypt(password.as_bytes(), salt.as_bytes(), &params, &mut output)
        .map_err(|e| AppError::Internal(anyhow::anyhow!("scrypt hash error: {e}")))?;
    Ok(format!("{salt}:{}", hex::encode(output)))
}
