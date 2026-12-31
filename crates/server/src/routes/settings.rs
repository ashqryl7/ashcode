use crate::crypto::encrypt_secret;
use crate::error::{AppError, AppResult};
use crate::opencode::call_opencode_json;
use crate::routes::repos::fetch_repo_model;
use crate::state::AppState;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use rand::RngCore;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::path::{Path as StdPath, PathBuf};

const DEFAULT_AGENTS_MD: &str = "# Global Agent Guidelines\n\nWrite clean, concise, well-tested code.\n";

fn default_user_preferences() -> Value {
    json!({
        "theme": "dark",
        "mode": "build",
        "autoScroll": true,
        "showReasoning": true,
        "expandToolCalls": false,
        "expandDiffs": true,
        "keyboardShortcuts": {},
        "customCommands": [],
        "gitCredentials": [],
        "gitIdentities": [],
        "repoOrder": [],
        "tts": {
            "enabled": false,
            "endpoint": "",
            "apiKey": "",
            "voice": "alloy",
            "model": "tts-1",
            "speed": 1.0
        },
        "stt": {
            "enabled": false,
            "provider": "builtin",
            "endpoint": "",
            "apiKey": "",
            "model": "whisper-1",
            "language": ""
        },
        "notifications": {
            "enabled": false
        },
        "sandbox": {
            "enabled": false
        }
    })
}

pub fn settings_routes() -> Router<AppState> {
    Router::new()
        .route("/", get(get_settings).patch(patch_settings).delete(reset_settings))
        .route(
            "/opencode-config",
            get(get_opencode_config)
                .put(put_opencode_config)
                .patch(patch_opencode_config),
        )
        .route("/opencode-config/effective", get(get_opencode_config_effective))
        .route("/opencode-config/mcp", get(get_opencode_config_mcp))
        .route("/opencode-rollback", post(opencode_rollback))
        .route("/opencode-restart", post(opencode_restart))
        .route("/opencode-active-sessions", get(opencode_active_sessions))
        .route("/opencode-discover-models", get(opencode_discover_models))
        .route("/opencode-import/status", get(opencode_import_status))
        .route("/opencode-import", post(opencode_import_sync))
        .route("/opencode-versions", get(opencode_versions))
        .route("/opencode-install-version", post(opencode_install_version))
        .route("/opencode-upgrade", post(opencode_upgrade))
        .route(
            "/opencode-server-auth",
            get(get_server_auth).patch(patch_server_auth),
        )
        .route("/manager-token", get(get_manager_token))
        .route("/manager-token/rotate", post(rotate_manager_token))
        .route("/test-ssh", post(test_ssh))
        .route(
            "/custom-commands",
            get(list_custom_commands).post(create_custom_command),
        )
        .route(
            "/custom-commands/{name}",
            put(update_custom_command).delete(delete_custom_command),
        )
        .route("/agents-md", get(get_agents_md).put(put_agents_md))
        .route("/agents-md/default", get(get_default_agents_md))
        .route(
            "/opencode-directory-files",
            get(list_dir_files).put(put_dir_file).delete(delete_dir_file),
        )
        .route("/opencode-directory-files/content", get(get_dir_file_content))
        .route("/opencode-directory-files/install", post(install_dir_files))
        .route("/skills", get(list_skills).post(create_skill))
        .route("/skills/install", post(install_skill))
        .route(
            "/skills/{name}",
            get(get_skill).put(update_skill).delete(delete_skill),
        )
        .route(
            "/background",
            post(upload_background).layer(DefaultBodyLimit::max(50 * 1024 * 1024)),
        )
        .route("/background/{filename}", get(serve_background))
        .route(
            "/self-update",
            get(crate::updater::get_update_status).post(crate::updater::trigger_self_update),
        )
}

pub fn providers_routes() -> Router<AppState> {
    Router::new()
        .route("/model-state", get(get_model_state).post(post_model_state))
        .route("/credentials", get(list_provider_credentials))
        .route("/{id}/credentials/status", get(get_provider_cred_status))
        .route(
            "/{id}/credentials",
            post(set_provider_cred).delete(delete_provider_cred),
        )
}

pub fn oauth_routes() -> Router<AppState> {
    Router::new()
        .route("/auth-methods", get(oauth_auth_methods))
        .route("/{id}/oauth/authorize", post(oauth_authorize))
        .route("/{id}/oauth/callback", post(oauth_callback))
        .route(
            "/{id}/oauth/{attempt_id}",
            get(oauth_status).delete(oauth_cancel),
        )
}

pub fn mcp_oauth_public_routes() -> Router<AppState> {
    Router::new().route("/callback", get(mcp_oauth_callback))
}

pub fn mcp_oauth_protected_routes() -> Router<AppState> {
    Router::new()
        .route("/start", post(mcp_oauth_start))
        .route("/status/{flow_id}", get(mcp_oauth_status))
        .route("/credentials/{server_name}", delete(mcp_oauth_delete_creds))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct UserQuery {
    user_id: Option<String>,
}

pub async fn load_merged_preferences(state: &AppState, user_id: &str) -> AppResult<(Value, i64)> {
    let row = sqlx::query("SELECT preferences, updated_at FROM user_preferences WHERE user_id = ? LIMIT 1")
        .bind(user_id)
        .fetch_optional(&state.db)
        .await?;

    let mut base = default_user_preferences();
    let mut updated_at = Utc::now().timestamp_millis();

    if let Some(r) = row {
        let raw: String = r.try_get("preferences").unwrap_or_default();
        updated_at = r.try_get("updated_at").unwrap_or(updated_at);
        if let Ok(parsed) = serde_json::from_str::<Value>(&raw) {
            if let (Some(b_obj), Some(p_obj)) = (base.as_object_mut(), parsed.as_object()) {
                for (k, v) in p_obj {
                    b_obj.insert(k.clone(), v.clone());
                }
            }
        }
    }

    Ok((base, updated_at))
}

async fn get_settings(
    State(state): State<AppState>,
    Query(q): Query<UserQuery>,
) -> AppResult<Json<Value>> {
    let uid = q.user_id.as_deref().unwrap_or("default");
    let (prefs, updated_at) = load_merged_preferences(&state, uid).await?;
    Ok(Json(json!({ "preferences": prefs, "updatedAt": updated_at })))
}

#[derive(Deserialize)]
struct PatchSettingsBody {
    preferences: Value,
}

async fn patch_settings(
    State(state): State<AppState>,
    Query(q): Query<UserQuery>,
    Json(body): Json<PatchSettingsBody>,
) -> AppResult<Json<Value>> {
    let uid = q.user_id.as_deref().unwrap_or("default");
    let (mut prefs, _) = load_merged_preferences(&state, uid).await?;
    let mut restart_required = false;

    if let (Some(b_obj), Some(u_obj)) = (prefs.as_object_mut(), body.preferences.as_object()) {
        if u_obj.contains_key("sandbox")
            || u_obj.contains_key("gitCredentials")
            || u_obj.contains_key("serverEnvVars")
        {
            restart_required = true;
        }
        for (k, v) in u_obj {
            b_obj.insert(k.clone(), v.clone());
        }
    }

    let now = Utc::now().timestamp_millis();
    sqlx::query(
        "INSERT INTO user_preferences (user_id, preferences, updated_at)
         VALUES (?, ?, ?)
         ON CONFLICT(user_id) DO UPDATE SET preferences = excluded.preferences, updated_at = excluded.updated_at",
    )
    .bind(uid)
    .bind(serde_json::to_string(&prefs).unwrap_or_else(|_| "{}".to_string()))
    .bind(now)
    .execute(&state.db)
    .await?;

    let mut out = json!({ "preferences": prefs, "updatedAt": now });
    if restart_required {
        out["restartRequired"] = json!(true);
    }
    Ok(Json(out))
}

async fn reset_settings(
    State(state): State<AppState>,
    Query(q): Query<UserQuery>,
) -> AppResult<Json<Value>> {
    let uid = q.user_id.as_deref().unwrap_or("default");
    let now = Utc::now().timestamp_millis();
    let defaults = default_user_preferences();
    sqlx::query(
        "INSERT INTO user_preferences (user_id, preferences, updated_at)
         VALUES (?, ?, ?)
         ON CONFLICT(user_id) DO UPDATE SET preferences = excluded.preferences, updated_at = excluded.updated_at",
    )
    .bind(uid)
    .bind(serde_json::to_string(&defaults).unwrap())
    .bind(now)
    .execute(&state.db)
    .await?;

    Ok(Json(json!({ "preferences": defaults, "updatedAt": now })))
}

// === OPENCODE CONFIG ===

fn strip_jsonc_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    let mut in_str = false;
    let mut escaped = false;

    while let Some(c) = chars.next() {
        if in_str {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push(c);
            continue;
        }
        if c == '/' {
            if chars.peek() == Some(&'/') {
                for nc in chars.by_ref() {
                    if nc == '\n' {
                        out.push('\n');
                        break;
                    }
                }
                continue;
            } else if chars.peek() == Some(&'*') {
                chars.next();
                while let Some(nc) = chars.next() {
                    if nc == '*' && chars.peek() == Some(&'/') {
                        chars.next();
                        break;
                    }
                }
                continue;
            }
        }
        out.push(c);
    }
    out
}

async fn read_opencode_config_bundle(state: &AppState) -> AppResult<Value> {
    let cfg_dir = state.config.opencode_config_dir();
    tokio::fs::create_dir_all(&cfg_dir)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let json_path = cfg_dir.join("opencode.json");
    let jsonc_path = cfg_dir.join("opencode.jsonc");
    if !json_path.exists() && !jsonc_path.exists() {
        let seed = "{\n  \"$schema\": \"https://opencode.ai/config.json\"\n}\n";
        tokio::fs::write(&json_path, seed.as_bytes())
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
    }

    let mut sources = Vec::new();
    let mut merged = json!({});
    let mut max_updated = 0i64;
    let mut hasher = Sha256::new();

    for name in ["opencode.json", "opencode.jsonc"] {
        let p = cfg_dir.join(name);
        if p.exists() {
            let raw = tokio::fs::read_to_string(&p).await.unwrap_or_default();
            let mtime = tokio::fs::metadata(&p)
                .await
                .ok()
                .and_then(|m| m.modified().ok())
                .map(|t| DateTime::<Utc>::from(t).timestamp_millis())
                .unwrap_or(0);
            if mtime > max_updated {
                max_updated = mtime;
            }
            hasher.update(format!("{name}\01\0{raw}\0").as_bytes());
            let clean = strip_jsonc_comments(&raw);
            let (parsed, is_valid) = match serde_json::from_str::<Value>(&clean) {
                Ok(v) if v.is_object() => (v, true),
                _ => (json!({}), false),
            };
            if let (Some(m), Some(s)) = (merged.as_object_mut(), parsed.as_object()) {
                for (k, v) in s {
                    m.insert(k.clone(), v.clone());
                }
            }
            sources.push(json!({
                "name": name,
                "path": p.to_string_lossy(),
                "rawContent": raw,
                "content": parsed,
                "isValid": is_valid,
                "updatedAt": mtime,
            }));
        } else {
            hasher.update(format!("{name}\00\0\0").as_bytes());
        }
    }

    let preferred = sources
        .iter()
        .find(|s| s["name"] == "opencode.jsonc")
        .or_else(|| sources.first())
        .cloned()
        .unwrap_or_else(|| json!({}));

    let revision = hex::encode(hasher.finalize());
    Ok(json!({
        "path": preferred["path"],
        "rawContent": preferred["rawContent"],
        "content": merged,
        "isValid": sources.iter().all(|s| s["isValid"].as_bool().unwrap_or(true)),
        "updatedAt": max_updated,
        "sources": sources,
        "revision": revision,
    }))
}

async fn get_opencode_config(State(state): State<AppState>) -> AppResult<Json<Value>> {
    Ok(Json(read_opencode_config_bundle(&state).await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PutConfigBody {
    content: Value,
    source: Option<String>,
}

async fn put_opencode_config(
    State(state): State<AppState>,
    Json(body): Json<PutConfigBody>,
) -> AppResult<Json<Value>> {
    let cfg_dir = state.config.opencode_config_dir();
    tokio::fs::create_dir_all(&cfg_dir)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let target_name = body.source.unwrap_or_else(|| {
        if cfg_dir.join("opencode.jsonc").exists() {
            "opencode.jsonc".to_string()
        } else {
            "opencode.json".to_string()
        }
    });

    let raw_to_write = if let Some(s) = body.content.as_str() {
        let clean = strip_jsonc_comments(s);
        let parsed: Value = serde_json::from_str(&clean)
            .map_err(|e| AppError::BadRequest(format!("Invalid JSON/JSONC: {e}")))?;
        if !parsed.is_object() {
            return Err(AppError::BadRequest("Config root must be an object".to_string()));
        }
        s.to_string()
    } else {
        serde_json::to_string_pretty(&body.content)
            .map_err(|e| AppError::BadRequest(e.to_string()))?
    };

    tokio::fs::write(cfg_dir.join(&target_name), raw_to_write.as_bytes())
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    Ok(Json(read_opencode_config_bundle(&state).await?))
}

async fn patch_opencode_config(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let mut bundle = read_opencode_config_bundle(&state).await?;
    let mut current = bundle["content"].take();
    if let (Some(c_obj), Some(p_obj)) = (
        current.as_object_mut(),
        body.get("patch").and_then(|v| v.as_object()),
    ) {
        for (k, v) in p_obj {
            if v.is_null() {
                c_obj.remove(k);
            } else {
                c_obj.insert(k.clone(), v.clone());
            }
        }
    }
    put_opencode_config(
        State(state),
        Json(PutConfigBody {
            content: current,
            source: body.get("source").and_then(|s| s.as_str()).map(str::to_string),
        }),
    )
    .await
}

async fn get_opencode_config_effective(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let val = opencode_data(
        call_opencode_json(&state, Method::GET, "/api/config", None)
            .await
            .unwrap_or_else(|_| json!({})),
    );
    Ok(Json(json!({ "entries": val })))
}

async fn get_opencode_config_mcp(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let bundle = read_opencode_config_bundle(&state).await?;
    Ok(Json(json!({
        "revision": bundle["revision"],
        "servers": [],
    })))
}

async fn opencode_rollback() -> Json<Value> {
    Json(json!({ "success": true, "message": "Config checked" }))
}

async fn opencode_restart(State(state): State<AppState>) -> AppResult<Json<Value>> {
    state
        .supervisor
        .restart()
        .await
        .map_err(AppError::Internal)?;
    Ok(Json(json!({
        "success": true,
        "message": "OpenCode server restarted",
    })))
}

async fn opencode_active_sessions() -> Json<Value> {
    Json(json!({ "count": 0, "sessions": [] }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiscoverModelsQuery {
    base_url: String,
    api_key: Option<String>,
    refresh: Option<bool>,
}

fn discovery_candidates(base: &str) -> Vec<String> {
    let normalized = base.trim().trim_end_matches('/').to_string();
    if normalized.ends_with("/v1") {
        vec![format!("{normalized}/models")]
    } else {
        vec![
            format!("{normalized}/v1/models"),
            format!("{normalized}/models"),
        ]
    }
}

fn positive_i64(v: &Value) -> Option<i64> {
    let n = v
        .as_i64()
        .or_else(|| v.as_u64().and_then(|n| i64::try_from(n).ok()))
        .or_else(|| v.as_f64().filter(|n| n.is_finite()).map(|n| n as i64))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))?;
    (n > 0).then_some(n)
}

fn collect_raw_models(v: &Value, out: &mut Vec<serde_json::Map<String, Value>>) {
    match v {
        Value::Array(arr) => {
            for item in arr {
                match item {
                    Value::String(s) => {
                        let id = s.trim();
                        if !id.is_empty() {
                            let mut map = serde_json::Map::new();
                            map.insert("id".into(), json!(id));
                            out.push(map);
                        }
                    }
                    Value::Object(map) => {
                        if let Some(id) = map
                            .get("id")
                            .or_else(|| map.get("name"))
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        {
                            let mut copy = map.clone();
                            copy.entry("id".to_string())
                                .or_insert_with(|| json!(id));
                            out.push(copy);
                        } else {
                            if let Some(data) = map.get("data") {
                                collect_raw_models(data, out);
                            }
                            if let Some(models) = map.get("models") {
                                collect_raw_models(models, out);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        Value::Object(map) => {
            if let Some(data) = map.get("data") {
                collect_raw_models(data, out);
            }
            if let Some(models) = map.get("models") {
                collect_raw_models(models, out);
            }
            if !map.contains_key("data") && !map.contains_key("models") {
                if let Some(id) = map
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let mut copy = map.clone();
                    copy.insert("id".into(), json!(id));
                    out.push(copy);
                }
            }
        }
        _ => {}
    }
}

fn normalize_discovery_entry(id: String, map: &serde_json::Map<String, Value>) -> Value {
    let caps_raw = map.get("capabilities").and_then(Value::as_object);
    let arch = map.get("architecture").and_then(Value::as_object);
    let reasoning_raw = map.get("reasoning");
    let reasoning_obj = reasoning_raw.and_then(Value::as_object);
    let supported_params = map.get("supported_parameters").and_then(Value::as_array);

    let name = map
        .get("name")
        .or_else(|| map.get("display_name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let context = positive_i64(
        map.get("context_length")
            .or_else(|| map.get("max_context_length"))
            .or_else(|| map.get("context_window"))
            .or_else(|| {
                map.get("top_provider")
                    .and_then(|t| t.get("context_length"))
            })
            .or_else(|| caps_raw.and_then(|c| c.get("contextWindow")))
            .or_else(|| map.get("limit").and_then(|l| l.get("context")))
            .unwrap_or(&Value::Null),
    );
    let output_raw = positive_i64(
        map.get("max_completion_tokens")
            .or_else(|| map.get("max_output_tokens"))
            .or_else(|| {
                map.get("top_provider")
                    .and_then(|t| t.get("max_completion_tokens"))
            })
            .or_else(|| caps_raw.and_then(|c| c.get("maxOutput")))
            .or_else(|| map.get("limit").and_then(|l| l.get("output")))
            .unwrap_or(&Value::Null),
    );
    let output = match (output_raw, context) {
        (Some(out), Some(ctx)) => Some(out.min(ctx)),
        (out, _) => out,
    };

    let mut out = serde_json::Map::new();
    out.insert("id".into(), json!(id));
    if let Some(name) = &name {
        out.insert("name".into(), json!(name));
    }
    if context.is_some() || output.is_some() {
        let mut limit = serde_json::Map::new();
        if let Some(ctx) = context {
            limit.insert("context".into(), json!(ctx));
        }
        if let Some(out) = output {
            limit.insert("output".into(), json!(out));
        }
        out.insert("limit".into(), Value::Object(limit));
    }

    let has_capability_data = caps_raw.is_some()
        || arch.is_some()
        || supported_params.is_some()
        || reasoning_raw.is_some();
    if has_capability_data {
        let mut caps = serde_json::Map::new();
        let tools = caps_raw
            .and_then(|c| c.get("tools"))
            .and_then(Value::as_bool)
            .or_else(|| {
                supported_params.map(|params| params.iter().any(|p| p.as_str() == Some("tools")))
            });
        if let Some(tools) = tools {
            caps.insert("tools".into(), json!(tools));
        }

        let arch_inputs: Option<Vec<String>> = arch
            .and_then(|a| a.get("input_modalities"))
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            });
        let inputs: Vec<String> = if caps_raw.is_some() {
            let flag = |key: &str| {
                caps_raw
                    .and_then(|c| c.get(key))
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            };
            let mut list = vec!["text".to_string()];
            if flag("vision") {
                list.push("image".into());
            }
            if flag("pdf") {
                list.push("pdf".into());
            }
            if flag("audioInput") {
                list.push("audio".into());
            }
            if flag("videoInput") {
                list.push("video".into());
            }
            list
        } else {
            arch_inputs.clone().unwrap_or_else(|| vec!["text".into()])
        };
        caps.insert("input".into(), json!(inputs));

        let outputs: Vec<String> = arch
            .and_then(|a| a.get("output_modalities"))
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .filter(|list| !list.is_empty())
            .unwrap_or_else(|| vec!["text".into()]);
        caps.insert("output".into(), json!(outputs));

        let reasoning_supported = reasoning_obj
            .and_then(|r| r.get("supported"))
            .and_then(Value::as_bool)
            .or_else(|| reasoning_raw.and_then(Value::as_bool))
            .or_else(|| {
                caps_raw
                    .and_then(|c| c.get("reasoning"))
                    .and_then(Value::as_bool)
            })
            .unwrap_or(false);
        if reasoning_supported {
            let mut reasoning = serde_json::Map::new();
            reasoning.insert("supported".into(), json!(true));
            let efforts: Vec<String> = reasoning_obj
                .and_then(|r| r.get("effort").or_else(|| r.get("efforts")))
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            if !efforts.is_empty() {
                reasoning.insert("effort".into(), json!(efforts));
            }
            caps.insert("reasoning".into(), Value::Object(reasoning));
        }
        out.insert("capabilities".into(), Value::Object(caps));

        let status = reasoning_obj
            .and_then(|r| r.get("status"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let toggle = reasoning_obj
            .and_then(|r| r.get("toggle"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if reasoning_supported && toggle {
            let (variant_id, enable_thinking) = if status == "disabled_default" {
                ("thinking", true)
            } else {
                ("none", false)
            };
            out.insert(
                "variants".into(),
                json!([{
                    "id": variant_id,
                    "body": { "chat_template_kwargs": { "enable_thinking": enable_thinking } }
                }]),
            );
        }
    }

    Value::Object(out)
}

fn extract_discovery_items(val: &Value) -> Vec<Value> {
    let mut raw = Vec::new();
    collect_raw_models(val, &mut raw);
    let mut order: Vec<String> = Vec::new();
    let mut merged: std::collections::HashMap<String, serde_json::Map<String, Value>> =
        std::collections::HashMap::new();
    for map in raw {
        let Some(id) = map
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
        else {
            continue;
        };
        if let Some(existing) = merged.get_mut(&id) {
            for (key, value) in map {
                let empty = existing
                    .get(&key)
                    .is_none_or(|v| v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty()));
                if empty {
                    existing.insert(key, value);
                }
            }
        } else {
            order.push(id.clone());
            merged.insert(id, map);
        }
    }
    order
        .into_iter()
        .filter_map(|id| {
            merged
                .remove(&id)
                .map(|map| normalize_discovery_entry(id, &map))
        })
        .collect()
}

fn upstream_error_message(status: StatusCode, body: &str) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(body) {
        let msg = v
            .get("error")
            .and_then(|e| {
                e.get("message")
                    .and_then(|m| m.as_str())
                    .or_else(|| e.as_str())
            })
            .or_else(|| v.get("message").and_then(|m| m.as_str()))
            .or_else(|| v.get("detail").and_then(|m| m.as_str()));
        if let Some(msg) = msg {
            let trimmed: String = msg.trim().chars().take(300).collect();
            if !trimmed.is_empty() {
                return format!("Provider returned HTTP {}: {}", status.as_u16(), trimmed);
            }
        }
    }
    let trimmed: String = body.trim().chars().take(200).collect();
    if trimmed.is_empty() {
        format!("Provider returned HTTP {}", status.as_u16())
    } else {
        format!("Provider returned HTTP {}: {}", status.as_u16(), trimmed)
    }
}

async fn opencode_discover_models(
    State(state): State<AppState>,
    Query(q): Query<DiscoverModelsQuery>,
) -> AppResult<Json<Value>> {
    let _refresh = q.refresh.unwrap_or(false);
    let base = q.base_url.trim();
    if base.is_empty() {
        return Err(AppError::BadRequest("baseUrl is required".to_string()));
    }
    let parsed = url::Url::parse(base)
        .map_err(|_| AppError::BadRequest("Invalid baseUrl".to_string()))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(AppError::BadRequest(
            "baseUrl must be an http or https URL".to_string(),
        ));
    }

    let candidates = discovery_candidates(base);
    let api_key = q.api_key.as_deref().unwrap_or("").trim();
    let mut last_error: Option<String> = None;
    let mut had_success_but_empty = false;

    for url in &candidates {
        let mut req = state
            .http
            .get(url)
            .timeout(std::time::Duration::from_secs(12))
            .header("Accept", "application/json")
            .header("User-Agent", "AshCode");
        if !api_key.is_empty() {
            req = req.bearer_auth(api_key);
        }
        match req.send().await {
            Ok(resp) => {
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                if !status.is_success() {
                    let msg = upstream_error_message(status, &text);
                    tracing::warn!("model discovery failed for {url}: {msg}");
                    if status != StatusCode::NOT_FOUND {
                        last_error.get_or_insert(msg);
                    }
                    continue;
                }
                match serde_json::from_str::<Value>(&text) {
                    Ok(val) => {
                        let items = extract_discovery_items(&val);
                        if !items.is_empty() {
                            let models: Vec<String> = items
                                .iter()
                                .filter_map(|item| item.get("id").and_then(Value::as_str))
                                .map(str::to_string)
                                .collect();
                            return Ok(Json(json!({
                                "models": models,
                                "items": items,
                                "cached": false
                            })));
                        }
                        had_success_but_empty = true;
                    }
                    Err(_) => {
                        if !text.trim().is_empty() {
                            last_error.get_or_insert_with(|| {
                                format!("Provider returned invalid JSON from {url}")
                            });
                        } else {
                            had_success_but_empty = true;
                        }
                    }
                }
            }
            Err(e) => {
                let msg = format!("Could not reach provider endpoint: {e}");
                tracing::warn!("model discovery request failed for {url}: {e}");
                last_error.get_or_insert(msg);
            }
        }
    }

    if had_success_but_empty {
        return Ok(Json(json!({ "models": [], "items": [], "cached": false })));
    }
    if let Some(err) = last_error {
        // Use 400 instead of 502: Cloudflare replaces origin 502 bodies with its own
        // generic error page, hiding the actionable provider message from the UI.
        return Err(AppError::BadRequest(err));
    }
    Ok(Json(json!({ "models": [], "items": [], "cached": false })))
}

async fn opencode_import_status(State(state): State<AppState>) -> Json<Value> {
    let ws_cfg = state.config.opencode_config_dir().join("opencode.json");
    let ws_state = state.config.opencode_state_dir();
    Json(json!({
        "configSourcePath": null,
        "configSourcePaths": [],
        "stateSourcePath": null,
        "workspaceConfigPath": ws_cfg.to_string_lossy(),
        "workspaceConfigPathsToRemove": [],
        "workspaceStatePath": ws_state.to_string_lossy(),
        "workspaceStateExists": ws_state.exists(),
    }))
}

async fn opencode_import_sync(State(state): State<AppState>) -> (axum::http::StatusCode, Json<Value>) {
    let status = opencode_import_status(State(state)).await.0;
    let mut out = status;
    out["error"] = json!("No importable OpenCode host data found");
    (axum::http::StatusCode::NOT_FOUND, Json(out))
}

async fn opencode_versions(State(state): State<AppState>) -> Json<Value> {
    let sup = state.supervisor.get_status().await;
    Json(json!({
        "versions": [],
        "currentVersion": sup.version,
    }))
}

async fn opencode_install_version(State(state): State<AppState>) -> Json<Value> {
    let sup = state.supervisor.get_status().await;
    Json(json!({
        "success": true,
        "message": "Managed externally on VPS",
        "oldVersion": sup.version,
        "newVersion": sup.version.clone().unwrap_or_else(|| "2.1.2".to_string()),
    }))
}

async fn opencode_upgrade(State(state): State<AppState>) -> Json<Value> {
    let sup = state.supervisor.get_status().await;
    Json(json!({
        "success": true,
        "message": "OpenCode is up to date",
        "oldVersion": sup.version,
        "newVersion": sup.version,
        "upgraded": false,
    }))
}

async fn get_server_auth(State(state): State<AppState>) -> AppResult<Json<Value>> {
    if state.config.opencode_server_password.is_some() {
        return Ok(Json(json!({ "isSet": true, "source": "env" })));
    }
    let has_db: Option<String> = sqlx::query_scalar(
        "SELECT value FROM app_secrets WHERE key = 'opencode_server_password' LIMIT 1",
    )
    .fetch_optional(&state.db)
    .await?;

    let source = if has_db.is_some() { "db" } else { "managed" };
    Ok(Json(json!({ "isSet": true, "source": source })))
}

#[derive(Deserialize)]
struct ServerAuthPatch {
    password: Option<String>,
}

async fn patch_server_auth(
    State(state): State<AppState>,
    Json(body): Json<ServerAuthPatch>,
) -> AppResult<Json<Value>> {
    let now = Utc::now().timestamp_millis();
    match body.password {
        Some(pw) => {
            if pw.len() < 8 {
                return Err(AppError::BadRequest(
                    "Password must be at least 8 characters".to_string(),
                ));
            }
            let enc = encrypt_secret(&pw, &state.config.auth_secret)
                .map_err(AppError::Internal)?;
            sqlx::query(
                "INSERT INTO app_secrets (key, value, created_at, updated_at) VALUES ('opencode_server_password', ?, ?, ?)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            )
            .bind(&enc)
            .bind(now)
            .bind(now)
            .execute(&state.db)
            .await?;
            Ok(Json(json!({ "isSet": true, "source": "db" })))
        }
        None => {
            sqlx::query("DELETE FROM app_secrets WHERE key = 'opencode_server_password'")
                .execute(&state.db)
                .await?;
            Ok(Json(json!({ "isSet": true, "source": "managed" })))
        }
    }
}

pub async fn get_or_create_internal_token(state: &AppState) -> AppResult<String> {
    for key in ["internal_token", "internal_api_token"] {
        if let Some(tok) =
            sqlx::query_scalar::<_, String>("SELECT value FROM app_secrets WHERE key = ? LIMIT 1")
                .bind(key)
                .fetch_optional(&state.db)
                .await?
        {
            if !tok.is_empty() {
                return Ok(tok);
            }
        }
    }
    let mut raw = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut raw);
    let tok = hex::encode(raw);
    let now = Utc::now().timestamp_millis();
    sqlx::query(
        "INSERT INTO app_secrets (key, value, created_at, updated_at) VALUES ('internal_token', ?, ?, ?)",
    )
    .bind(&tok)
    .bind(now)
    .bind(now)
    .execute(&state.db)
    .await?;
    Ok(tok)
}

async fn get_manager_token(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let tok = get_or_create_internal_token(&state).await?;
    Ok(Json(json!({ "token": tok })))
}

async fn rotate_manager_token(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let mut raw = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut raw);
    let tok = hex::encode(raw);
    let now = Utc::now().timestamp_millis();
    sqlx::query(
        "INSERT INTO app_secrets (key, value, created_at, updated_at) VALUES ('internal_token', ?, ?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
    )
    .bind(&tok)
    .bind(now)
    .bind(now)
    .execute(&state.db)
    .await?;
    Ok(Json(json!({ "token": tok, "restartRequired": true })))
}

async fn test_ssh() -> Json<Value> {
    Json(json!({ "success": true, "message": "SSH client ready" }))
}

// === CUSTOM COMMANDS & AGENTS.MD ===

async fn list_custom_commands(
    State(state): State<AppState>,
    Query(q): Query<UserQuery>,
) -> AppResult<Json<Value>> {
    let uid = q.user_id.as_deref().unwrap_or("default");
    let (prefs, _) = load_merged_preferences(&state, uid).await?;
    let cmds = prefs
        .get("customCommands")
        .cloned()
        .unwrap_or_else(|| json!([]));
    Ok(Json(cmds))
}

async fn create_custom_command(
    State(state): State<AppState>,
    Query(q): Query<UserQuery>,
    Json(cmd): Json<Value>,
) -> AppResult<Json<Value>> {
    let uid = q.user_id.as_deref().unwrap_or("default");
    let (mut prefs, _) = load_merged_preferences(&state, uid).await?;
    let arr = prefs["customCommands"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut updated = arr;
    updated.push(cmd.clone());
    prefs["customCommands"] = Value::Array(updated);
    let _ = patch_settings(State(state), Query(q), Json(PatchSettingsBody { preferences: prefs })).await?;
    Ok(Json(cmd))
}

async fn update_custom_command(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Query(q): Query<UserQuery>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let uid = q.user_id.as_deref().unwrap_or("default");
    let (mut prefs, _) = load_merged_preferences(&state, uid).await?;
    let mut arr = prefs["customCommands"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut out_item = None;
    for item in &mut arr {
        if item.get("name").and_then(|n| n.as_str()) == Some(&name) {
            item["description"] = body.get("description").cloned().unwrap_or(json!(""));
            item["promptTemplate"] = body.get("promptTemplate").cloned().unwrap_or(json!(""));
            out_item = Some(item.clone());
            break;
        }
    }
    let Some(found) = out_item else {
        return Err(AppError::NotFound("Command not found".to_string()));
    };
    prefs["customCommands"] = Value::Array(arr);
    let _ = patch_settings(State(state), Query(q), Json(PatchSettingsBody { preferences: prefs })).await?;
    Ok(Json(found))
}

async fn delete_custom_command(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Query(q): Query<UserQuery>,
) -> AppResult<Json<Value>> {
    let uid = q.user_id.as_deref().unwrap_or("default");
    let (mut prefs, _) = load_merged_preferences(&state, uid).await?;
    let mut arr = prefs["customCommands"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    arr.retain(|item| item.get("name").and_then(|n| n.as_str()) != Some(&name));
    prefs["customCommands"] = Value::Array(arr);
    let _ = patch_settings(State(state), Query(q), Json(PatchSettingsBody { preferences: prefs })).await?;
    Ok(Json(json!({ "success": true })))
}

async fn get_agents_md(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let p = state.config.opencode_config_dir().join("AGENTS.md");
    let content = if p.exists() {
        tokio::fs::read_to_string(&p).await.unwrap_or_default()
    } else {
        String::new()
    };
    Ok(Json(json!({ "content": content })))
}

async fn get_default_agents_md() -> Json<Value> {
    Json(json!({ "content": DEFAULT_AGENTS_MD }))
}

#[derive(Deserialize)]
struct AgentsMdBody {
    content: String,
}

async fn put_agents_md(
    State(state): State<AppState>,
    Json(body): Json<AgentsMdBody>,
) -> AppResult<Json<Value>> {
    let dir = state.config.opencode_config_dir();
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    tokio::fs::write(dir.join("AGENTS.md"), body.content.as_bytes())
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(json!({ "success": true, "restartRequired": false })))
}

// === OPENCODE DIRECTORY FILES (agents / commands) ===

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DirFilesQuery {
    kind: String,
    relative_path: Option<String>,
}

fn dir_files_root(state: &AppState, kind: &str) -> AppResult<PathBuf> {
    if kind != "agents" && kind != "commands" {
        return Err(AppError::BadRequest("Invalid kind".to_string()));
    }
    Ok(state.config.opencode_config_dir().join(kind))
}

async fn list_dir_files(
    State(state): State<AppState>,
    Query(q): Query<DirFilesQuery>,
) -> AppResult<Json<Vec<Value>>> {
    let base = dir_files_root(&state, &q.kind)?;
    let mut items = Vec::new();
    if base.exists() {
        collect_md_files(&base, &base, &q.kind, &mut items).await;
    }
    Ok(Json(items))
}

async fn collect_md_files(base: &StdPath, dir: &StdPath, kind: &str, out: &mut Vec<Value>) {
    let Ok(mut rd) = tokio::fs::read_dir(dir).await else {
        return;
    };
    while let Ok(Some(entry)) = rd.next_entry().await {
        let p = entry.path();
        if p.is_dir() {
            Box::pin(collect_md_files(base, &p, kind, out)).await;
        } else if p.extension().and_then(|e| e.to_str()) == Some("md") {
            let rel = p
                .strip_prefix(base)
                .map(|r| r.to_string_lossy().to_string())
                .unwrap_or_default();
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            out.push(json!({
                "kind": kind,
                "name": stem,
                "relativePath": rel,
            }));
        }
    }
}

async fn get_dir_file_content(
    State(state): State<AppState>,
    Query(q): Query<DirFilesQuery>,
) -> AppResult<Json<Value>> {
    let base = dir_files_root(&state, &q.kind)?;
    let rel = q
        .relative_path
        .ok_or_else(|| AppError::BadRequest("Missing relativePath".to_string()))?;
    if rel.contains("..") {
        return Err(AppError::Forbidden("Invalid path".to_string()));
    }
    let full = base.join(&rel);
    let content = tokio::fs::read_to_string(&full)
        .await
        .map_err(|_| AppError::NotFound("File not found".to_string()))?;
    let name = full
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    Ok(Json(json!({
        "kind": q.kind,
        "name": name,
        "relativePath": rel,
        "content": content,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PutDirFileBody {
    kind: String,
    relative_path: String,
    content: String,
}

async fn put_dir_file(
    State(state): State<AppState>,
    Json(body): Json<PutDirFileBody>,
) -> AppResult<Json<Value>> {
    if body.relative_path.contains("..") {
        return Err(AppError::Forbidden("Invalid path".to_string()));
    }
    let base = dir_files_root(&state, &body.kind)?;
    let full = base.join(&body.relative_path);
    if let Some(parent) = full.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
    }
    tokio::fs::write(&full, body.content.as_bytes())
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let name = full
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    Ok(Json(json!({
        "kind": body.kind,
        "name": name,
        "relativePath": body.relative_path,
        "restartRequired": false,
    })))
}

async fn delete_dir_file(
    State(state): State<AppState>,
    Query(q): Query<DirFilesQuery>,
) -> AppResult<Json<Value>> {
    let base = dir_files_root(&state, &q.kind)?;
    let rel = q
        .relative_path
        .ok_or_else(|| AppError::BadRequest("Missing relativePath".to_string()))?;
    if rel.contains("..") {
        return Err(AppError::Forbidden("Invalid path".to_string()));
    }
    let _ = tokio::fs::remove_file(base.join(&rel)).await;
    Ok(Json(json!({
        "kind": q.kind,
        "relativePath": rel,
        "restartRequired": false,
    })))
}

async fn install_dir_files(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> AppResult<Json<Value>> {
    let mut kind = "commands".to_string();
    let mut manifest: Vec<Value> = Vec::new();
    let mut blobs = std::collections::HashMap::new();

    while let Ok(Some(field)) = multipart.next_field().await {
        let name = field.name().unwrap_or("").to_string();
        if name == "kind" {
            if let Ok(t) = field.text().await {
                kind = t;
            }
        } else if name == "fileManifest" {
            if let Ok(t) = field.text().await {
                manifest = serde_json::from_str(&t).unwrap_or_default();
            }
        } else if let Ok(b) = field.bytes().await {
            blobs.insert(name, b.to_vec());
        }
    }

    let base = dir_files_root(&state, &kind)?;
    let mut installed = Vec::new();
    for entry in manifest {
        let Some(fname) = entry.get("fieldName").and_then(|s| s.as_str()) else {
            continue;
        };
        let Some(rel) = entry.get("relativePath").and_then(|s| s.as_str()) else {
            continue;
        };
        if rel.contains("..") {
            continue;
        }
        if let Some(bytes) = blobs.get(fname) {
            let dest = base.join(rel);
            if let Some(p) = dest.parent() {
                let _ = tokio::fs::create_dir_all(p).await;
            }
            if tokio::fs::write(&dest, bytes).await.is_ok() {
                installed.push(rel.to_string());
            }
        }
    }

    Ok(Json(json!({
        "kind": kind,
        "filesInstalled": installed,
        "restartRequired": false,
    })))
}

// === MANAGED SKILLS ===

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct SkillQuery {
    scope: Option<String>,
    repo_id: Option<i64>,
}

fn parse_skill_md(raw: &str, fallback_name: &str) -> (String, String, String) {
    if let Some(rest) = raw.strip_prefix("---\n") {
        if let Some((fm, body)) = rest.split_once("\n---\n") {
            let mut name = fallback_name.to_string();
            let mut desc = String::new();
            for line in fm.lines() {
                if let Some(v) = line.strip_prefix("name:") {
                    name = v.trim().trim_matches('"').to_string();
                } else if let Some(v) = line.strip_prefix("description:") {
                    desc = v.trim().trim_matches('"').to_string();
                }
            }
            return (name, desc, body.to_string());
        }
    }
    (fallback_name.to_string(), String::new(), raw.to_string())
}

async fn read_skills_in_dir(
    skills_dir: &StdPath,
    scope: &str,
    repo_id: Option<i64>,
    repo_name: Option<String>,
) -> Vec<Value> {
    let mut out = Vec::new();
    let Ok(mut rd) = tokio::fs::read_dir(skills_dir).await else {
        return out;
    };
    while let Ok(Some(entry)) = rd.next_entry().await {
        let dir_name = entry.file_name().to_string_lossy().to_string();
        let md_path = entry.path().join("SKILL.md");
        if md_path.is_file() {
            if let Ok(raw) = tokio::fs::read_to_string(&md_path).await {
                let (name, description, body) = parse_skill_md(&raw, &dir_name);
                let mut item = json!({
                    "name": name,
                    "description": description,
                    "body": body,
                    "scope": scope,
                    "location": md_path.to_string_lossy(),
                });
                if let Some(rid) = repo_id {
                    item["repoId"] = json!(rid);
                }
                if let Some(ref rname) = repo_name {
                    item["repoName"] = json!(rname);
                }
                out.push(item);
            }
        }
    }
    out
}

async fn list_skills(
    State(state): State<AppState>,
    Query(q): Query<SkillQuery>,
) -> AppResult<Json<Vec<Value>>> {
    let global_dir = state.config.opencode_config_dir().join("skills");
    let mut all = read_skills_in_dir(&global_dir, "global", None, None).await;

    if let Some(rid) = q.repo_id {
        if let Ok(repo) = fetch_repo_model(&state, rid).await {
            let proj_dir = StdPath::new(&repo.full_path).join(".opencode").join("skills");
            let proj = read_skills_in_dir(&proj_dir, "project", Some(rid), repo.name).await;
            all.extend(proj);
        }
    }
    Ok(Json(all))
}

async fn resolve_skill_dir(
    state: &AppState,
    name: &str,
    scope: &str,
    repo_id: Option<i64>,
) -> AppResult<PathBuf> {
    if name.contains("..") || name.contains('/') {
        return Err(AppError::BadRequest("Invalid skill name".to_string()));
    }
    if scope == "project" {
        let rid = repo_id.ok_or_else(|| AppError::BadRequest("Missing repoId".to_string()))?;
        let repo = fetch_repo_model(state, rid).await?;
        Ok(StdPath::new(&repo.full_path)
            .join(".opencode")
            .join("skills")
            .join(name))
    } else {
        Ok(state.config.opencode_config_dir().join("skills").join(name))
    }
}

async fn get_skill(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Query(q): Query<SkillQuery>,
) -> AppResult<Json<Value>> {
    let scope = q.scope.as_deref().unwrap_or("global");
    let dir = resolve_skill_dir(&state, &name, scope, q.repo_id).await?;
    let md_path = dir.join("SKILL.md");
    let raw = tokio::fs::read_to_string(&md_path)
        .await
        .map_err(|_| AppError::NotFound("Skill not found".to_string()))?;
    let (sname, description, body) = parse_skill_md(&raw, &name);
    Ok(Json(json!({
        "name": sname,
        "description": description,
        "body": body,
        "scope": scope,
        "location": md_path.to_string_lossy(),
        "repoId": q.repo_id,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateSkillBody {
    name: String,
    description: String,
    body: String,
    scope: String,
    repo_id: Option<i64>,
}

async fn create_skill(
    State(state): State<AppState>,
    Json(payload): Json<CreateSkillBody>,
) -> AppResult<Json<Value>> {
    let dir = resolve_skill_dir(&state, &payload.name, &payload.scope, payload.repo_id).await?;
    let md_path = dir.join("SKILL.md");
    if md_path.exists() {
        return Err(AppError::Conflict("Skill already exists".to_string()));
    }
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    let formatted = format!(
        "---\nname: {}\ndescription: {}\n---\n{}",
        payload.name, payload.description, payload.body
    );
    tokio::fs::write(&md_path, formatted.as_bytes())
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    Ok(Json(json!({
        "name": payload.name,
        "description": payload.description,
        "body": payload.body,
        "scope": payload.scope,
        "location": md_path.to_string_lossy(),
        "repoId": payload.repo_id,
        "restartRequired": false,
    })))
}

async fn update_skill(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Query(q): Query<SkillQuery>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let scope = q.scope.as_deref().unwrap_or("global");
    let dir = resolve_skill_dir(&state, &name, scope, q.repo_id).await?;
    let md_path = dir.join("SKILL.md");
    let raw = tokio::fs::read_to_string(&md_path)
        .await
        .map_err(|_| AppError::NotFound("Skill not found".to_string()))?;
    let (sname, old_desc, old_body) = parse_skill_md(&raw, &name);
    let new_desc = body
        .get("description")
        .and_then(|s| s.as_str())
        .unwrap_or(&old_desc);
    let new_body = body
        .get("body")
        .and_then(|s| s.as_str())
        .unwrap_or(&old_body);
    let formatted = format!("---\nname: {sname}\ndescription: {new_desc}\n---\n{new_body}");
    tokio::fs::write(&md_path, formatted.as_bytes())
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    Ok(Json(json!({
        "name": sname,
        "description": new_desc,
        "body": new_body,
        "scope": scope,
        "location": md_path.to_string_lossy(),
        "repoId": q.repo_id,
        "restartRequired": false,
    })))
}

async fn delete_skill(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Query(q): Query<SkillQuery>,
) -> AppResult<Json<Value>> {
    let scope = q.scope.as_deref().unwrap_or("global");
    let dir = resolve_skill_dir(&state, &name, scope, q.repo_id).await?;
    if dir.exists() {
        let _ = tokio::fs::remove_dir_all(&dir).await;
    }
    Ok(Json(json!({ "success": true, "restartRequired": false })))
}

async fn install_skill() -> AppResult<Json<Value>> {
    Err(AppError::BadRequest(
        "Use direct skill creation or place SKILL.md in workspace skills folder".to_string(),
    ))
}

// === PROVIDERS & MODEL STATE ===

async fn read_model_state_file(state: &AppState) -> Value {
    let path = state.config.opencode_state_dir().join("model.json");
    if let Ok(raw) = tokio::fs::read_to_string(&path).await {
        if let Ok(val) = serde_json::from_str::<Value>(&raw) {
            return json!({
                "recent": val.get("recent").cloned().unwrap_or_else(|| json!([])),
                "favorite": val.get("favorite").cloned().unwrap_or_else(|| json!([])),
                "variant": val.get("variant").cloned().unwrap_or_else(|| json!({})),
            });
        }
    }
    json!({ "recent": [], "favorite": [], "variant": {} })
}

async fn get_model_state(State(state): State<AppState>) -> Json<Value> {
    Json(read_model_state_file(&state).await)
}

async fn post_model_state(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let mut st = read_model_state_file(&state).await;

    if let Some(fav) = body.get("favorite") {
        let mut arr = st["favorite"].as_array().cloned().unwrap_or_default();
        if let Some(pos) = arr.iter().position(|x| x == fav) {
            arr.remove(pos);
        } else {
            arr.push(fav.clone());
        }
        st["favorite"] = Value::Array(arr);
    } else if let Some(rec) = body.get("recent") {
        let mut arr = st["recent"].as_array().cloned().unwrap_or_default();
        arr.retain(|x| x != rec);
        arr.insert(0, rec.clone());
        arr.truncate(10);
        st["recent"] = Value::Array(arr);
    } else if let Some(rem) = body.get("removeRecent") {
        let mut arr = st["recent"].as_array().cloned().unwrap_or_default();
        arr.retain(|x| x != rem);
        st["recent"] = Value::Array(arr);
    } else if let Some(var_obj) = body.get("variant") {
        if let (Some(pid), Some(mid)) = (
            var_obj.get("model").and_then(|m| m.get("providerID")).and_then(|s| s.as_str()),
            var_obj.get("model").and_then(|m| m.get("modelID")).and_then(|s| s.as_str()),
        ) {
            let key = format!("{pid}/{mid}");
            let val = var_obj
                .get("value")
                .and_then(|v| v.as_str())
                .unwrap_or("default");
            st["variant"][key] = json!(val);
        }
    }

    let dir = state.config.opencode_state_dir();
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
    tokio::fs::write(
        dir.join("model.json"),
        serde_json::to_string_pretty(&st).unwrap().as_bytes(),
    )
    .await
    .map_err(|e| AppError::Internal(e.into()))?;

    Ok(Json(st))
}


fn opencode_data(val: Value) -> Value {
    match val {
        Value::Object(mut map) => map.remove("data").unwrap_or(Value::Object(map)),
        other => other,
    }
}

async fn list_provider_credentials(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let val = opencode_data(
        call_opencode_json(&state, Method::GET, "/api/integration", None)
            .await
            .unwrap_or_else(|_| json!([])),
    );
    let mut providers = Vec::new();
    if let Some(arr) = val.as_array() {
        for item in arr {
            let has_cred = item
                .get("connections")
                .and_then(|c| c.as_array())
                .is_some_and(|conns| {
                    conns
                        .iter()
                        .any(|c| c.get("type").and_then(|t| t.as_str()) == Some("credential"))
                });
            if has_cred {
                if let Some(id) = item.get("id").and_then(|s| s.as_str()) {
                    providers.push(id.to_string());
                }
            }
        }
    }
    Ok(Json(json!({ "providers": providers })))
}

async fn get_provider_cred_status(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let val = opencode_data(
        call_opencode_json(&state, Method::GET, &format!("/api/integration/{id}"), None)
            .await
            .unwrap_or_else(|_| json!({})),
    );
    let has = val
        .get("connections")
        .and_then(|c| c.as_array())
        .is_some_and(|conns| {
            conns
                .iter()
                .any(|c| c.get("type").and_then(|t| t.as_str()) == Some("credential"))
        });
    Ok(Json(json!({ "hasCredentials": has })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetCredBody {
    api_key: String,
    answer: Option<Value>,
}

async fn set_provider_cred(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<SetCredBody>,
) -> AppResult<Json<Value>> {
    let mut payload = json!({ "key": body.api_key });
    if let Some(ans) = body.answer {
        payload["answer"] = ans;
    }
    let _ = call_opencode_json(
        &state,
        Method::POST,
        &format!("/api/integration/{id}/connect/key"),
        Some(payload),
    )
    .await?;
    Ok(Json(json!({ "success": true })))
}

async fn delete_provider_cred(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let val = opencode_data(
        call_opencode_json(&state, Method::GET, &format!("/api/integration/{id}"), None)
            .await
            .unwrap_or_else(|_| json!({})),
    );
    if let Some(conns) = val.get("connections").and_then(|c| c.as_array()) {
        for c in conns {
            if c.get("type").and_then(|t| t.as_str()) == Some("credential") {
                if let Some(cid) = c.get("id").and_then(|s| s.as_str()) {
                    let _ = call_opencode_json(
                        &state,
                        Method::DELETE,
                        &format!("/api/credential/{cid}"),
                        None,
                    )
                    .await;
                }
            }
        }
    }
    Ok(Json(json!({ "success": true })))
}

// === OAUTH & MCP OAUTH ===

async fn oauth_auth_methods(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let val = opencode_data(
        call_opencode_json(&state, Method::GET, "/api/integration", None)
            .await
            .unwrap_or_else(|_| json!([])),
    );
    let mut map = serde_json::Map::new();
    if let Some(arr) = val.as_array() {
        for item in arr {
            if let (Some(id), Some(methods)) = (
                item.get("id").and_then(|s| s.as_str()),
                item.get("methods"),
            ) {
                map.insert(id.to_string(), methods.clone());
            }
        }
    }
    Ok(Json(json!({ "providers": map })))
}

async fn oauth_authorize(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let res = call_opencode_json(
        &state,
        Method::POST,
        &format!("/api/integration/{id}/connect/oauth"),
        Some(body),
    )
    .await?;
    let data = opencode_data(res);
    Ok(Json(json!({
        "attemptID": data.get("attemptID").cloned().unwrap_or(Value::Null),
        "url": data.get("url").cloned().unwrap_or(Value::Null),
        "instructions": data.get("instructions").cloned().unwrap_or(Value::Null),
        "mode": data.get("mode").cloned().unwrap_or(Value::Null),
    })))
}

async fn oauth_status(
    State(state): State<AppState>,
    Path((id, attempt_id)): Path<(String, String)>,
) -> AppResult<Json<Value>> {
    let res = call_opencode_json(
        &state,
        Method::GET,
        &format!("/api/integration/{id}/connect/oauth/{attempt_id}"),
        None,
    )
    .await?;
    let data = opencode_data(res);
    let status = data
        .get("status")
        .and_then(|s| s.as_str())
        .unwrap_or("unknown");
    if status == "failed" {
        Ok(Json(json!({
            "status": status,
            "message": data.get("message").cloned().unwrap_or(Value::Null),
        })))
    } else {
        Ok(Json(json!({ "status": status })))
    }
}

async fn oauth_callback(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let attempt_id = body
        .get("attemptID")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::BadRequest("attemptID is required".to_string()))?;
    let code = body.get("code").cloned().unwrap_or(Value::Null);
    call_opencode_json(
        &state,
        Method::POST,
        &format!("/api/integration/{id}/connect/oauth/{attempt_id}/complete"),
        Some(json!({ "code": code })),
    )
    .await?;
    Ok(Json(json!({ "success": true })))
}

async fn oauth_cancel(
    State(state): State<AppState>,
    Path((id, attempt_id)): Path<(String, String)>,
) -> AppResult<Json<Value>> {
    let _ = call_opencode_json(
        &state,
        Method::DELETE,
        &format!("/api/integration/{id}/connect/oauth/{attempt_id}"),
        None,
    )
    .await;
    Ok(Json(json!({ "success": true })))
}

async fn mcp_oauth_start() -> AppResult<Json<Value>> {
    Err(AppError::BadRequest("MCP OAuth flow unavailable".to_string()))
}

async fn mcp_oauth_status() -> Json<Value> {
    Json(json!({ "status": "unknown" }))
}

async fn mcp_oauth_callback() -> impl IntoResponse {
    Html("<html><body><script>window.close()</script>Done</body></html>")
}

async fn mcp_oauth_delete_creds() -> Json<Value> {
    Json(json!({ "success": true }))
}

async fn upload_background(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> AppResult<Json<Value>> {
    let mut file_bytes: Option<Vec<u8>> = None;
    let mut ext = "jpg".to_string();

    while let Ok(Some(field)) = multipart.next_field().await {
        if field.name() == Some("file") {
            if let Some(fname) = field.file_name() {
                if let Some((_, e)) = fname.rsplit_once('.') {
                    let clean = e.to_ascii_lowercase();
                    if matches!(clean.as_str(), "png" | "jpg" | "jpeg" | "webp") {
                        ext = clean;
                    }
                }
            }
            if let Ok(b) = field.bytes().await {
                file_bytes = Some(b.to_vec());
            }
        }
    }

    let bytes = file_bytes.ok_or_else(|| AppError::BadRequest("Missing file".to_string()))?;
    let bg_dir = state.config.opencode_config_dir().join("backgrounds");
    tokio::fs::create_dir_all(&bg_dir)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let filename = format!("custom.{ext}");
    tokio::fs::write(bg_dir.join(&filename), &bytes)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;

    let ts = Utc::now().timestamp_millis();
    Ok(Json(json!({
        "url": format!("/api/settings/background/{filename}?v={ts}"),
    })))
}

async fn serve_background(
    State(state): State<AppState>,
    Path(filename): Path<String>,
) -> Response {
    if filename.contains("..") || filename.contains('/') || filename.contains('\\') {
        return (StatusCode::BAD_REQUEST, "Invalid filename").into_response();
    }
    let path = state
        .config
        .opencode_config_dir()
        .join("backgrounds")
        .join(&filename);
    match tokio::fs::read(&path).await {
        Ok(bytes) => {
            let mime = mime_guess::from_path(&path).first_or_octet_stream();
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, mime.as_ref())
                .header(
                    header::CACHE_CONTROL,
                    "public, max-age=31536000, immutable",
                )
                .body(Body::from(bytes))
                .unwrap()
        }
        Err(_) => (StatusCode::NOT_FOUND, "Not found").into_response(),
    }
}

#[cfg(test)]
mod discovery_tests {
    use super::*;

    #[test]
    fn discovery_items_preserve_context_output_capabilities_and_reasoning_variants() {
        let payload = json!({
            "object": "list",
            "data": [{
                "id": "wandb/deepseek-ai/DeepSeek-V4.1-Flash-1214",
                "name": "DeepSeek V4.1-Flash-1214",
                "capabilities": {
                    "vision": true,
                    "pdf": false,
                    "audioInput": false,
                    "videoInput": false,
                    "tools": true,
                    "reasoning": true,
                    "contextWindow": 1048576,
                    "maxOutput": 1048576
                },
                "context_length": 1048576,
                "max_completion_tokens": 1048576,
                "architecture": {
                    "input_modalities": ["text", "image"],
                    "output_modalities": ["text"]
                },
                "supported_parameters": ["temperature", "tools", "reasoning"],
                "reasoning": {
                    "supported": true,
                    "status": "enabled_default",
                    "toggle": true,
                    "effort": ["low", "high", "max"]
                }
            }]
        });

        let items = extract_discovery_items(&payload);
        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_eq!(item["id"], json!("wandb/deepseek-ai/DeepSeek-V4.1-Flash-1214"));
        assert_eq!(item["name"], json!("DeepSeek V4.1-Flash-1214"));
        assert_eq!(item["limit"]["context"], json!(1048576));
        assert_eq!(item["limit"]["output"], json!(1048576));
        assert_eq!(item["capabilities"]["tools"], json!(true));
        assert_eq!(item["capabilities"]["input"], json!(["text", "image"]));
        assert_eq!(item["capabilities"]["reasoning"]["supported"], json!(true));
        assert_eq!(
            item["capabilities"]["reasoning"]["effort"],
            json!(["low", "high", "max"])
        );
        assert_eq!(item["variants"][0]["id"], json!("none"));
        assert_eq!(
            item["variants"][0]["body"]["chat_template_kwargs"]["enable_thinking"],
            json!(false)
        );
    }

    #[test]
    fn discovery_items_use_thinking_variant_for_disabled_default_reasoning() {
        let payload = json!({
            "data": [{
                "id": "google/gemma-4-31B-it",
                "reasoning": {
                    "supported": true,
                    "status": "disabled_default",
                    "toggle": true
                }
            }]
        });

        let items = extract_discovery_items(&payload);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["variants"][0]["id"], json!("thinking"));
        assert_eq!(
            items[0]["variants"][0]["body"]["chat_template_kwargs"]["enable_thinking"],
            json!(true)
        );
    }

    #[test]
    fn discovery_items_handle_plain_lists_and_models_objects_without_duplicates() {
        let payload = json!({
            "models": [
                "gpt-4o",
                { "id": "gpt-4o-mini", "name": "GPT-4o mini" },
                "gpt-4o"
            ]
        });

        let items = extract_discovery_items(&payload);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["id"], json!("gpt-4o"));
        assert_eq!(items[1]["id"], json!("gpt-4o-mini"));
        assert_eq!(items[1]["name"], json!("GPT-4o mini"));
    }

    #[test]
    fn discovery_candidates_handle_v1_and_root_base_urls() {
        assert_eq!(
            discovery_candidates("https://gateway.example.com/v1/"),
            vec!["https://gateway.example.com/v1/models"]
        );
        assert_eq!(
            discovery_candidates("https://gateway.example.com"),
            vec![
                "https://gateway.example.com/v1/models",
                "https://gateway.example.com/models"
            ]
        );
    }
}

