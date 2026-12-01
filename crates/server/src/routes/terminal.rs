use crate::error::{AppError, AppResult};
use crate::routes::repos::fetch_repo;
use crate::state::AppState;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use portable_pty::{native_pty_system, CommandBuilder, MasterPty, PtySize};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::Arc;
use tokio::sync::{broadcast, Mutex};
use uuid::Uuid;

pub struct TerminalSession {
    pub id: String,
    pub repo_id: i64,
    pub cwd: String,
    writer: Arc<std::sync::Mutex<Box<dyn Write + Send>>>,
    master: Arc<std::sync::Mutex<Box<dyn MasterPty + Send>>>,
    output_tx: broadcast::Sender<Vec<u8>>,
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

    pub async fn create_session(&self, repo_id: i64, cwd: String) -> AppResult<Arc<TerminalSession>> {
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
        let mut cmd = CommandBuilder::new(shell);
        cmd.cwd(&cwd);
        cmd.env("TERM", "xterm-256color");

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

        let (output_tx, _) = broadcast::channel::<Vec<u8>>(256);
        let tx_clone = output_tx.clone();

        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let _ = tx_clone.send(buf[..n].to_vec());
                    }
                }
            }
        });

        let id = Uuid::new_v4().to_string();
        let session = Arc::new(TerminalSession {
            id: id.clone(),
            repo_id,
            cwd,
            writer: Arc::new(std::sync::Mutex::new(writer)),
            master: Arc::new(std::sync::Mutex::new(pair.master)),
            output_tx,
        });

        self.sessions.lock().await.insert(id, Arc::clone(&session));
        Ok(session)
    }

    pub async fn get_or_create(&self, id: Option<&str>, repo_id: i64, cwd: String) -> AppResult<Arc<TerminalSession>> {
        if let Some(tid) = id {
            if let Some(existing) = self.sessions.lock().await.get(tid).cloned() {
                return Ok(existing);
            }
        }
        self.create_session(repo_id, cwd).await
    }

    pub async fn list_for_repo(&self, repo_id: i64) -> Vec<serde_json::Value> {
        self.sessions
            .lock()
            .await
            .values()
            .filter(|s| s.repo_id == repo_id)
            .map(|s| json!({ "id": s.id, "repoId": s.repo_id, "cwd": s.cwd }))
            .collect()
    }

    pub async fn kill(&self, id: &str) -> bool {
        self.sessions.lock().await.remove(id).is_some()
    }
}

pub fn terminal_routes() -> Router<AppState> {
    Router::new()
        .route("/{id}/terminals", get(list_terminals).post(create_terminal))
        .route("/{id}/terminals/ws", get(terminal_ws))
        .route("/{id}/terminals/{tid}", axum::routing::delete(delete_terminal))
}

async fn list_terminals(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Json<serde_json::Value> {
    let list = state.terminals.list_for_repo(id).await;
    Json(json!({ "terminals": list }))
}

async fn create_terminal(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<serde_json::Value>> {
    let repo = fetch_repo(&state.db, id).await?;
    let session = state.terminals.create_session(id, repo.local_path).await?;
    Ok(Json(json!({ "id": session.id, "repoId": id, "cwd": session.cwd })))
}

async fn delete_terminal(
    State(state): State<AppState>,
    Path((_id, tid)): Path<(i64, String)>,
) -> Json<serde_json::Value> {
    let killed = state.terminals.kill(&tid).await;
    Json(json!({ "success": killed }))
}

#[derive(Deserialize)]
struct WsQuery {
    #[serde(rename = "terminalId")]
    terminal_id: Option<String>,
}

async fn terminal_ws(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<WsQuery>,
    ws: WebSocketUpgrade,
) -> AppResult<impl IntoResponse> {
    let repo = fetch_repo(&state.db, id).await?;
    let session = state
        .terminals
        .get_or_create(query.terminal_id.as_deref(), id, repo.local_path)
        .await?;

    Ok(ws.on_upgrade(move |socket| handle_terminal_socket(socket, session)))
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum TerminalClientMsg {
    #[serde(rename = "input")]
    Input { data: String },
    #[serde(rename = "resize")]
    Resize { cols: u16, rows: u16 },
}

async fn handle_terminal_socket(socket: WebSocket, session: Arc<TerminalSession>) {
    let (mut sender, mut receiver) = socket.split();
    let mut rx = session.output_tx.subscribe();

    let _ = sender
        .send(Message::Text(
            json!({ "type": "ready", "terminalId": session.id })
                .to_string()
                .into(),
        ))
        .await;

    let send_task = tokio::spawn(async move {
        while let Ok(bytes) = rx.recv().await {
            let text = String::from_utf8_lossy(&bytes).to_string();
            let payload = json!({ "type": "output", "data": text }).to_string();
            if sender.send(Message::Text(payload.into())).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(msg)) = receiver.next().await {
        match msg {
            Message::Text(txt) => {
                if let Ok(parsed) = serde_json::from_str::<TerminalClientMsg>(&txt) {
                    match parsed {
                        TerminalClientMsg::Input { data } => {
                            if let Ok(mut w) = session.writer.lock() {
                                let _ = w.write_all(data.as_bytes());
                                let _ = w.flush();
                            }
                        }
                        TerminalClientMsg::Resize { cols, rows } => {
                            if let Ok(m) = session.master.lock() {
                                let _ = m.resize(PtySize {
                                    rows,
                                    cols,
                                    pixel_width: 0,
                                    pixel_height: 0,
                                });
                            }
                        }
                    }
                } else if let Ok(mut w) = session.writer.lock() {
                    let _ = w.write_all(txt.as_bytes());
                    let _ = w.flush();
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    send_task.abort();
}
