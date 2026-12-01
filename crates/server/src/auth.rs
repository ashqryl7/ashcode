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
use chrono::{TimeZone, Utc};
use hmac::{Hmac, Mac};
use rand::RngCore;
use scrypt::{scrypt, Params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Sha256;
use sqlx::Row;
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

const COOKIE_NAMES: [&str; 4] = [
    "__Secure-opencode.session_token",
    "opencode.session_token",
    "__Secure-better-auth.session_token",
    "better-auth.session_token",
];
const SESSION_TTL_SECS: i64 = 60 * 60 * 24 * 7;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthUser {
    pub id: String,
    pub name: String,
    pub email: String,
    pub email_verified: bool,
    pub image: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub role: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthSessionRecord {
    pub id: String,
    pub user_id: String,
    pub token: String,
    pub expires_at: String,
    pub created_at: String,
    pub updated_at: String,
    pub ip_address: Option<String>,
    pub user_agent: Option<String>,
}

pub fn ms_to_iso(ms: i64) -> String {
    Utc.timestamp_millis_opt(ms)
        .single()
        .unwrap_or_else(Utc::now)
        .to_rfc3339()
}

pub fn auth_routes() -> Router<AppState> {
    Router::new()
        .route("/sign-in/email", post(sign_in_email))
        .route("/sign-up/email", post(sign_up_email))
        .route("/sign-out", post(sign_out))
        .route("/get-session", get(get_session))
        .route("/change-password", post(change_password))
        .route("/passkey/list-user-passkeys", get(list_user_passkeys))
        .route("/passkey/delete-passkey", post(delete_passkey))
}

pub fn auth_info_routes() -> Router<AppState> {
    Router::new()
        .route("/config", get(auth_info_config))
        .route("/me", get(auth_info_me))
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
    image: Option<String>,
}

async fn sign_in_email(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<SignInPayload>,
) -> AppResult<Response> {
    check_rate_limit(&state, &headers, "/api/auth/sign-in/email").await?;

    let email = payload.email.trim().to_lowercase();
    let row = sqlx::query(
        r#"SELECT u.id, u.name, u.email, u.emailVerified, u.image, u.createdAt, u.updatedAt,
                  COALESCE(u.role, 'user') as role, a.password
           FROM "user" u
           JOIN "account" a ON a.userId = u.id
           WHERE lower(u.email) = ? AND a.providerId = 'credential'
           LIMIT 1"#,
    )
    .bind(&email)
    .fetch_optional(&state.db)
    .await?;

    let Some(row) = row else {
        return Err(AppError::AuthFailed("Invalid email or password".to_string()));
    };

    let stored_hash: Option<String> = row.try_get("password")?;
    let Some(stored_hash) = stored_hash else {
        return Err(AppError::AuthFailed("Invalid email or password".to_string()));
    };

    if !verify_better_auth_password(&payload.password, &stored_hash) {
        return Err(AppError::AuthFailed("Invalid email or password".to_string()));
    }

    let user = row_to_auth_user(&row)?;
    let (session, signed_cookie) = create_session(&state, &user.id, &headers).await?;

    let mut resp = Json(json!({
        "redirect": false,
        "token": session.token,
        "user": user,
    }))
    .into_response();

    set_session_cookie(&mut resp, &signed_cookie, state.config.secure_cookies);
    Ok(resp)
}

async fn sign_up_email(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<SignUpPayload>,
) -> AppResult<Response> {
    check_rate_limit(&state, &headers, "/api/auth/sign-up/email").await?;

    let admin_configured =
        state.config.admin_email.is_some() && state.config.admin_password.is_some();
    if admin_configured {
        return Err(AppError::Forbidden("Registration is disabled".to_string()));
    }

    if payload.password.len() < 8 || payload.password.len() > 128 {
        return Err(AppError::BadRequest(
            "Password must be between 8 and 128 characters".to_string(),
        ));
    }

    let email = payload.email.trim().to_lowercase();
    let exists: Option<String> =
        sqlx::query_scalar(r#"SELECT id FROM "user" WHERE lower(email) = ? LIMIT 1"#)
            .bind(&email)
            .fetch_optional(&state.db)
            .await?;
    if exists.is_some() {
        return Err(AppError::Conflict("User already exists".to_string()));
    }

    let user_count: i64 = sqlx::query_scalar(r#"SELECT COUNT(*) FROM "user""#)
        .fetch_one(&state.db)
        .await?;
    let role = if user_count == 0 { "admin" } else { "user" };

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
        r#"INSERT INTO "user" (id, name, email, emailVerified, image, createdAt, updatedAt, role)
           VALUES (?, ?, ?, 1, ?, ?, ?, ?)"#,
    )
    .bind(&user_id)
    .bind(&name)
    .bind(&email)
    .bind(&payload.image)
    .bind(now)
    .bind(now)
    .bind(role)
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
        email_verified: true,
        image: payload.image,
        created_at: ms_to_iso(now),
        updated_at: ms_to_iso(now),
        role: role.to_string(),
    };

    let (session, signed_cookie) = create_session(&state, &user_id, &headers).await?;
    let mut resp = Json(json!({
        "token": session.token,
        "user": user,
    }))
    .into_response();
    set_session_cookie(&mut resp, &signed_cookie, state.config.secure_cookies);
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
    for name in COOKIE_NAMES {
        let clear = format!("{name}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0");
        resp.headers_mut()
            .append(header::SET_COOKIE, clear.parse().unwrap());
    }
    Ok(resp)
}

async fn get_session(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Response> {
    if let Some((session, user)) = resolve_session_and_user(&state, &headers).await? {
        return Ok(Json(json!({ "session": session, "user": user })).into_response());
    }
    Ok(Json(serde_json::Value::Null).into_response())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChangePasswordPayload {
    current_password: String,
    new_password: String,
    #[serde(default)]
    revoke_other_sessions: bool,
}

async fn change_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<ChangePasswordPayload>,
) -> AppResult<Response> {
    let Some((current_session, user)) = resolve_session_and_user(&state, &headers).await? else {
        return Err(AppError::Unauthorized);
    };

    if payload.new_password.len() < 8 || payload.new_password.len() > 128 {
        return Err(AppError::BadRequest(
            "Password must be between 8 and 128 characters".to_string(),
        ));
    }

    let stored: Option<String> = sqlx::query_scalar(
        r#"SELECT password FROM "account" WHERE userId = ? AND providerId = 'credential' LIMIT 1"#,
    )
    .bind(&user.id)
    .fetch_optional(&state.db)
    .await?
    .flatten();

    let Some(stored) = stored else {
        return Err(AppError::BadRequest("No credential account found".to_string()));
    };

    if !verify_better_auth_password(&payload.current_password, &stored) {
        return Err(AppError::AuthFailed("Current password is incorrect".to_string()));
    }

    let new_hash = hash_better_auth_password(&payload.new_password)?;
    let now = Utc::now().timestamp_millis();
    sqlx::query(
        r#"UPDATE "account" SET password = ?, updatedAt = ? WHERE userId = ? AND providerId = 'credential'"#,
    )
    .bind(&new_hash)
    .bind(now)
    .bind(&user.id)
    .execute(&state.db)
    .await?;

    if payload.revoke_other_sessions {
        sqlx::query(r#"DELETE FROM "session" WHERE userId = ? AND id != ?"#)
            .bind(&user.id)
            .bind(&current_session.id)
            .execute(&state.db)
            .await?;
    }

    Ok(Json(json!({ "token": current_session.token, "user": user })).into_response())
}

async fn list_user_passkeys(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Vec<serde_json::Value>>> {
    let Some((_, user)) = resolve_session_and_user(&state, &headers).await? else {
        return Err(AppError::Unauthorized);
    };

    let rows = sqlx::query(
        r#"SELECT id, name, publicKey, userId, credentialID, counter, deviceType, backedUp, transports, createdAt, aaguid
           FROM "passkey" WHERE userId = ? ORDER BY createdAt DESC"#,
    )
    .bind(&user.id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let list: Vec<serde_json::Value> = rows
        .into_iter()
        .filter_map(|r| {
            let created_ms: Option<i64> = r.try_get("createdAt").ok();
            let backed_up: i64 = r.try_get("backedUp").unwrap_or(0);
            Some(json!({
                "id": r.try_get::<String, _>("id").ok()?,
                "name": r.try_get::<Option<String>, _>("name").ok().flatten(),
                "publicKey": r.try_get::<String, _>("publicKey").ok()?,
                "userId": r.try_get::<String, _>("userId").ok()?,
                "credentialID": r.try_get::<String, _>("credentialID").ok()?,
                "counter": r.try_get::<i64, _>("counter").unwrap_or(0),
                "deviceType": r.try_get::<String, _>("deviceType").unwrap_or_default(),
                "backedUp": backed_up != 0,
                "transports": r.try_get::<Option<String>, _>("transports").ok().flatten(),
                "createdAt": ms_to_iso(created_ms.unwrap_or(0)),
                "aaguid": r.try_get::<Option<String>, _>("aaguid").ok().flatten(),
            }))
        })
        .collect();

    Ok(Json(list))
}

#[derive(Deserialize)]
struct DeletePasskeyPayload {
    id: String,
}

async fn delete_passkey(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<DeletePasskeyPayload>,
) -> AppResult<Json<serde_json::Value>> {
    let Some((_, user)) = resolve_session_and_user(&state, &headers).await? else {
        return Err(AppError::Unauthorized);
    };

    sqlx::query(r#"DELETE FROM "passkey" WHERE id = ? AND userId = ?"#)
        .bind(&payload.id)
        .bind(&user.id)
        .execute(&state.db)
        .await?;

    Ok(Json(json!({ "status": true })))
}

async fn auth_info_config(State(state): State<AppState>) -> AppResult<Json<serde_json::Value>> {
    let user_count: i64 = sqlx::query_scalar(r#"SELECT COUNT(*) FROM "user""#)
        .fetch_one(&state.db)
        .await?;

    let admin_configured =
        state.config.admin_email.is_some() && state.config.admin_password.is_some();

    Ok(Json(json!({
        "enabledProviders": ["credentials"],
        "registrationEnabled": !admin_configured,
        "isFirstUser": user_count == 0,
        "adminConfigured": admin_configured,
    })))
}

async fn auth_info_me(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<serde_json::Value>> {
    if let Some((session, user)) = resolve_session_and_user(&state, &headers).await? {
        return Ok(Json(json!({
            "user": user,
            "session": {
                "id": session.id,
                "expiresAt": session.expires_at,
            }
        })));
    }
    Ok(Json(json!({ "user": null, "session": null })))
}

fn row_to_auth_user(row: &sqlx::sqlite::SqliteRow) -> AppResult<AuthUser> {
    let verified_int: i64 = row.try_get("emailVerified").unwrap_or(0);
    let created_ms: i64 = row.try_get("createdAt").unwrap_or(0);
    let updated_ms: i64 = row.try_get("updatedAt").unwrap_or(0);

    Ok(AuthUser {
        id: row.try_get("id")?,
        name: row.try_get("name")?,
        email: row.try_get("email")?,
        email_verified: verified_int != 0,
        image: row.try_get("image").ok().flatten(),
        created_at: ms_to_iso(created_ms),
        updated_at: ms_to_iso(updated_ms),
        role: row.try_get("role").unwrap_or_else(|_| "user".to_string()),
    })
}

async fn create_session(
    state: &AppState,
    user_id: &str,
    headers: &HeaderMap,
) -> AppResult<(AuthSessionRecord, String)> {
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
    .bind(&ip)
    .bind(&ua)
    .bind(user_id)
    .execute(&state.db)
    .await?;

    let signed = sign_token(&token, &state.config.auth_secret);
    let record = AuthSessionRecord {
        id: session_id,
        user_id: user_id.to_string(),
        token,
        expires_at: ms_to_iso(expires_at),
        created_at: ms_to_iso(now),
        updated_at: ms_to_iso(now),
        ip_address: ip,
        user_agent: ua,
    };
    Ok((record, signed))
}

fn sign_token(token: &str, secret: &str) -> String {
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length");
    mac.update(token.as_bytes());
    let sig = base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
    format!("{token}.{sig}")
}

fn set_session_cookie(resp: &mut Response, signed_cookie: &str, secure: bool) {
    let name = if secure {
        "__Secure-opencode.session_token"
    } else {
        "opencode.session_token"
    };
    let encoded = urlencoding::encode(signed_cookie);
    let secure_attr = if secure { "; Secure" } else { "" };
    let cookie = format!(
        "{name}={encoded}; Path=/; HttpOnly; SameSite=Lax; Max-Age={SESSION_TTL_SECS}{secure_attr}"
    );
    resp.headers_mut()
        .append(header::SET_COOKIE, cookie.parse().unwrap());
}

pub fn extract_token(headers: &HeaderMap) -> Option<String> {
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
            for name in COOKIE_NAMES {
                if let Some(val) = trimmed.strip_prefix(&format!("{name}=")) {
                    let decoded = urlencoding::decode(val)
                        .map(|c| c.into_owned())
                        .unwrap_or_else(|_| val.to_string());
                    let token = decoded.split('.').next().unwrap_or(&decoded).trim();
                    if !token.is_empty() {
                        return Some(token.to_string());
                    }
                }
            }
        }
    }

    None
}

pub async fn resolve_session_and_user(
    state: &AppState,
    headers: &HeaderMap,
) -> AppResult<Option<(AuthSessionRecord, AuthUser)>> {
    let Some(token) = extract_token(headers) else {
        return Ok(None);
    };

    let now = Utc::now().timestamp_millis();
    let row = sqlx::query(
        r#"SELECT s.id as s_id, s.userId as s_user_id, s.token as s_token, s.expiresAt as s_expires,
                  s.createdAt as s_created, s.updatedAt as s_updated, s.ipAddress as s_ip, s.userAgent as s_ua,
                  u.id, u.name, u.email, u.emailVerified, u.image, u.createdAt, u.updatedAt,
                  COALESCE(u.role, 'user') as role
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

    let user = row_to_auth_user(&row)?;
    let session = AuthSessionRecord {
        id: row.try_get("s_id")?,
        user_id: row.try_get("s_user_id")?,
        token: row.try_get("s_token")?,
        expires_at: ms_to_iso(row.try_get::<i64, _>("s_expires").unwrap_or(0)),
        created_at: ms_to_iso(row.try_get::<i64, _>("s_created").unwrap_or(0)),
        updated_at: ms_to_iso(row.try_get::<i64, _>("s_updated").unwrap_or(0)),
        ip_address: row.try_get("s_ip").ok().flatten(),
        user_agent: row.try_get("s_ua").ok().flatten(),
    };

    Ok(Some((session, user)))
}

pub async fn require_auth(
    State(state): State<AppState>,
    mut req: Request<Body>,
    next: Next,
) -> Result<Response, StatusCode> {
    match resolve_session_and_user(&state, req.headers()).await {
        Ok(Some((_session, user))) => {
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

pub fn hash_better_auth_password(password: &str) -> AppResult<String> {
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
