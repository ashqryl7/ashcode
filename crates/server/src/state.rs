use crate::config::AppConfig;
use crate::opencode::OpenCodeSupervisor;
use crate::routes::terminal::TerminalManager;
use reqwest::Client;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{broadcast, Mutex};

#[derive(Clone)]
pub struct AppState {
    pub config: AppConfig,
    pub db: SqlitePool,
    pub http: Client,
    pub supervisor: Arc<OpenCodeSupervisor>,
    pub sse_tx: broadcast::Sender<SseBroadcastEvent>,
    pub terminals: Arc<TerminalManager>,
    pub auth_rate_limit: Arc<Mutex<HashMap<String, Vec<i64>>>>,
}

#[derive(Clone, Debug)]
pub struct SseBroadcastEvent {
    pub directory: Option<String>,
    pub event: String,
    pub data: String,
}
