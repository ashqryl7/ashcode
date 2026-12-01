use crate::config::AppConfig;
use crate::opencode::{OpenCodeSupervisor, SseAggregator};
use crate::routes::mesh::MeshHub;
use crate::routes::terminal::TerminalManager;
use crate::routes::workflows::LogRingBuffer;
use reqwest::Client;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;

#[derive(Clone)]
pub struct AppState {
    pub config: AppConfig,
    pub db: SqlitePool,
    pub http: Client,
    pub supervisor: Arc<OpenCodeSupervisor>,
    pub sse_hub: Arc<SseAggregator>,
    pub terminals: Arc<TerminalManager>,
    pub mesh_hub: Arc<MeshHub>,
    pub logs: Arc<LogRingBuffer>,
    pub auth_rate_limit: Arc<Mutex<HashMap<String, Vec<i64>>>>,
}
