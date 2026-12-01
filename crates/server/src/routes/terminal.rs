use crate::error::{AppError, AppResult};
use crate::routes::repos::fetch_repo_model;
use crate::state::AppState;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::response::IntoResponse;
use axum::routing::{get, patch};
use axum::{Json, Router};
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use portable_pty::{native_pty_system, CommandBuilder, MasterPty, PtySize};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::{broadcast, Mutex};
use uuid::Uuid;

const MAX_SCROLLBACK_CHARS: usize = 256 * 1024;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalInfo {
    pub id: String,
    pub title: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action_id: Option<String>,
    pub cwd: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
}

fn parse_raw_title(raw: &str) -> (String, Option<String>, String) {
    if let Some(rest) = raw.strip_prefix("ocm:action:") {
        if let Some((aid, title)) = rest.split_once(':') {
            return ("action".to_string(), Some(aid.to_string()), title.to_string());
        }
    }
    if let Some(title) = raw.strip_prefix("ocm:setup:") {
        return ("setup".to_string(), None, title.to_string());
    }
    ("shell".to_string(), None, raw.to_string())
}

struct ScrollbackState {
    buffer: String,
    base_cursor: usize,
    total_cursor: usize,
}

pub struct TerminalSession {
    pub id: String,
    pub repo_id: i64,
    pub cwd: String,
    pub raw_title: String,
    exited: AtomicBool,
    writer: std::sync::Mutex<Box<dyn Write + Send>>,
    master: std::sync::Mutex<Box<dyn MasterPty + Send>>,
    scrollback: std::sync::Mutex<ScrollbackState>,
    output_tx: broadcast::Sender<(usize, String)>,
}

impl TerminalSession {
    pub fn to_info(&self) -> TerminalInfo {
        let (kind, action_id, title) = parse_raw_title(&self.raw_title);
        let exited = self.exited.load(Ordering::SeqCst);
        TerminalInfo {
            id: self.id.clone(),
            title,
            kind,
            action_id,
            cwd: self.cwd.clone(),
            status: if exited {
                "exited".to_string()
            } else {
                "running".to_string()
            },
            exit_code: if exited { Some(0) } else { None },
        }
    }
}

pub struct TerminalManager {
    sessions: Mutex<HashMap<String, Arc<TerminalSession>>>,
}

impl TerminalManager {
    pub fn new() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
        }
    }

    pub async fn create_session(
        &self,
        repo_id: i64,
        cwd: String,
        raw_title: String,
        initial_command: Option<&str>,
    ) -> AppResult<Arc<TerminalSession>> {
        let _ = tokio::fs::create_dir_all(&cwd).await;
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: 30,
                cols: 120,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| AppError::Internal(anyhow::anyhow!("openpty failed: {e}")))?;

        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".to_string());
        let mut cmd = CommandBuilder::new(&shell);
        if let Some(icmd) = initial_command.filter(|s| !s.trim().is_empty()) {
            cmd.arg("-c");
            cmd.arg(icmd);
        }
        cmd.cwd(&cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");

        let _child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| AppError::Internal(anyhow::anyhow!("spawn shell failed: {e}")))?;

        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| AppError::Internal(anyhow::anyhow!("clone pty reader failed: {e}")))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|e| AppError::Internal(anyhow::anyhow!("take pty writer failed: {e}")))?;

        let (output_tx, _) = broadcast::channel::<(usize, String)>(512);
        let id = Uuid::new_v4().to_string();

        let session = Arc::new(TerminalSession {
            id: id.clone(),
            repo_id,
            cwd,
            raw_title,
            exited: AtomicBool::new(false),
            writer: std::sync::Mutex::new(writer),
            master: std::sync::Mutex::new(pair.master),
            scrollback: std::sync::Mutex::new(ScrollbackState {
                buffer: String::new(),
                base_cursor: 0,
                total_cursor: 0,
            }),
            output_tx,
        });

        let session_bg = Arc::clone(&session);
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => {
                        session_bg.exited.store(true, Ordering::SeqCst);
                        let _ = session_bg.output_tx.send((usize::MAX, String::new()));
                        break;
                    }
                    Ok(n) => {
                        let text = String::from_utf8_lossy(&buf[..n]).to_string();
                        let utf16_len = text.encode_utf16().count();
                        let new_cursor = if let Ok(mut sb) = session_bg.scrollback.lock() {
                            sb.buffer.push_str(&text);
                            sb.total_cursor += utf16_len;
                            if sb.buffer.len() > MAX_SCROLLBACK_CHARS {
                                let trim_target = sb.buffer.len() - MAX_SCROLLBACK_CHARS / 2;
                                let boundary = sb
                                    .buffer
                                    .char_indices()
                                    .map(|(i, _)| i)
                                    .find(|&i| i >= trim_target)
                                    .unwrap_or(0);
                                let dropped = sb.buffer[..boundary].encode_utf16().count();
                                sb.buffer.drain(..boundary);
                                sb.base_cursor += dropped;
                            }
                            sb.total_cursor
                        } else {
                            0
                        };
                        let _ = session_bg.output_tx.send((new_cursor, text));
                    }
                }
            }
        });

        self.sessions.lock().await.insert(id, Arc::clone(&session));
        Ok(session)
    }

    pub async fn get(&self, id: &str) -> Option<Arc<TerminalSession>> {
        self.sessions.lock().await.get(id).cloned()
    }

    pub async fn list_for_dir(&self, repo_id: i64, dir: &str) -> Vec<TerminalInfo> {
        self.sessions
            .lock()
            .await
            .values()
            .filter(|s| s.repo_id == repo_id && s.cwd == dir)
            .map(|s| s.to_info())
            .collect()
    }

    pub async fn resize(&self, id: &str, cols: u16, rows: u16) -> bool {
        let Some(sess) = self.get(id).await else {
            return false;
        };
        if let Ok(m) = sess.master.lock() {
            let _ = m.resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            });
            return true;
        }
        false
    }

    pub async fn kill(&self, id: &str) -> bool {
        self.sessions.lock().await.remove(id).is_some()
    }
}

pub fn terminal_routes() -> Router<AppState> {
    Router::new()
        .route("/{id}/terminals", get(list_terminals).post(create_terminal))
        .route(
            "/{id}/terminals/{pty_id}",
            patch(resize_terminal).delete(delete_terminal),
        )
        .route("/{id}/terminals/{pty_id}/connect", get(connect_terminal_ws))
}

#[derive(Deserialize)]
struct DirQuery {
    directory: Option<String>,
    cursor: Option<i64>,
}

async fn resolve_dir(state: &AppState, repo_id: i64, dir_opt: Option<String>) -> AppResult<String> {
    let repo = fetch_repo_model(state, repo_id).await?;
    Ok(dir_opt.filter(|s| !s.is_empty()).unwrap_or(repo.full_path))
}

async fn list_terminals(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<DirQuery>,
) -> AppResult<Json<serde_json::Value>> {
    let dir = resolve_dir(&state, id, query.directory).await?;
    let list = state.terminals.list_for_dir(id, &dir).await;
    Ok(Json(json!({ "terminals": list })))
}

#[derive(Deserialize, Default)]
struct CreateTerminalBody {
    directory: Option<String>,
    title: Option<String>,
}

async fn create_terminal(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    body_bytes: axum::body::Bytes,
) -> AppResult<Json<TerminalInfo>> {
    let body: CreateTerminalBody =
        serde_json::from_slice(&body_bytes).unwrap_or_default();
    let dir = resolve_dir(&state, id, body.directory).await?;
    let title = body
        .title
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Terminal".to_string());

    let session = state.terminals.create_session(id, dir, title, None).await?;
    Ok(Json(session.to_info()))
}

#[derive(Deserialize)]
struct ResizeTerminalBody {
    cols: u16,
    rows: u16,
}

async fn resize_terminal(
    State(state): State<AppState>,
    Path((_id, pty_id)): Path<(i64, String)>,
    Json(body): Json<ResizeTerminalBody>,
) -> AppResult<Json<serde_json::Value>> {
    if !state.terminals.resize(&pty_id, body.cols, body.rows).await {
        return Err(AppError::NotFound("Terminal not found".to_string()));
    }
    Ok(Json(json!({ "success": true })))
}

async fn delete_terminal(
    State(state): State<AppState>,
    Path((_id, pty_id)): Path<(i64, String)>,
) -> AppResult<Json<serde_json::Value>> {
    if !state.terminals.kill(&pty_id).await {
        return Err(AppError::NotFound("Terminal not found".to_string()));
    }
    Ok(Json(json!({ "success": true })))
}

async fn connect_terminal_ws(
    State(state): State<AppState>,
    Path((id, pty_id)): Path<(i64, String)>,
    Query(query): Query<DirQuery>,
    ws: WebSocketUpgrade,
) -> AppResult<impl IntoResponse> {
    let _dir = resolve_dir(&state, id, query.directory).await?;
    if let Some(c) = query.cursor {
        if c < -1 {
            return Err(AppError::BadRequest("Invalid cursor".to_string()));
        }
    }
    let session = state.terminals.get(&pty_id).await;
    let req_cursor = query.cursor;

    Ok(ws.on_upgrade(move |socket| handle_pty_socket(socket, session, req_cursor)))
}

fn encode_cursor_frame(cursor: usize) -> Bytes {
    let payload = json!({ "cursor": cursor }).to_string();
    let mut out = Vec::with_capacity(1 + payload.len());
    out.push(0x00);
    out.extend_from_slice(payload.as_bytes());
    Bytes::from(out)
}

async fn handle_pty_socket(
    socket: WebSocket,
    session_opt: Option<Arc<TerminalSession>>,
    req_cursor: Option<i64>,
) {
    let (mut sender, mut receiver) = socket.split();

    let Some(session) = session_opt else {
        let _ = sender
            .send(Message::Close(Some(CloseFrame {
                code: 4404,
                reason: "PTY not found".into(),
            })))
            .await;
        return;
    };

    let mut rx = session.output_tx.subscribe();

    // Snapshot scrollback & current cursor
    let (replay_text, current_cursor) = if let Ok(sb) = session.scrollback.lock() {
        let cur = sb.total_cursor;
        let requested = req_cursor.unwrap_or(0).max(0) as usize;
        if requested >= cur {
            (String::new(), cur)
        } else if requested <= sb.base_cursor {
            (sb.buffer.clone(), cur)
        } else {
            let skip_utf16 = requested - sb.base_cursor;
            let mut seen_utf16 = 0usize;
            let mut byte_idx = sb.buffer.len();
            for (i, ch) in sb.buffer.char_indices() {
                if seen_utf16 >= skip_utf16 {
                    byte_idx = i;
                    break;
                }
                seen_utf16 += ch.len_utf16();
            }
            (sb.buffer[byte_idx..].to_string(), cur)
        }
    } else {
        (String::new(), 0)
    };

    if !replay_text.is_empty() {
        let _ = sender.send(Message::Text(replay_text.into())).await;
    }
    let _ = sender
        .send(Message::Binary(encode_cursor_frame(current_cursor)))
        .await;

    if session.exited.load(Ordering::SeqCst) {
        let _ = sender
            .send(Message::Close(Some(CloseFrame {
                code: 1000,
                reason: "exited".into(),
            })))
            .await;
        return;
    }

    let send_task = tokio::spawn(async move {
        while let Ok((cursor, chunk)) = rx.recv().await {
            if cursor == usize::MAX {
                let _ = sender
                    .send(Message::Close(Some(CloseFrame {
                        code: 1000,
                        reason: "exited".into(),
                    })))
                    .await;
                break;
            }
            if sender.send(Message::Text(chunk.into())).await.is_err() {
                break;
            }
            if sender
                .send(Message::Binary(encode_cursor_frame(cursor)))
                .await
                .is_err()
            {
                break;
            }
        }
    });

    while let Some(Ok(msg)) = receiver.next().await {
        match msg {
            Message::Text(txt) => {
                if let Ok(mut w) = session.writer.lock() {
                    let _ = w.write_all(txt.as_bytes());
                    let _ = w.flush();
                }
            }
            Message::Binary(bin) => {
                if let Ok(mut w) = session.writer.lock() {
                    let _ = w.write_all(&bin);
                    let _ = w.flush();
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    send_task.abort();
}
