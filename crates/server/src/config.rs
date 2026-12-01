use std::env;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub host: String,
    pub port: u16,
    pub database_path: PathBuf,
    pub workspace_path: PathBuf,
    pub opencode_host: String,
    pub opencode_port: u16,
    pub opencode_manage_process: bool,
    pub auth_secret: String,
    pub trusted_origins: Vec<String>,
    pub admin_email: Option<String>,
    pub admin_password: Option<String>,
    pub max_file_size_mb: u64,
    pub node_env: String,
}

impl AppConfig {
    pub fn from_env() -> Self {
        let _ = dotenvy::dotenv();

        let host = env::var("HOST").unwrap_or_else(|_| "0.0.0.0".to_string());
        let port = env::var("PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(3001);

        let workspace_path = PathBuf::from(
            env::var("WORKSPACE_PATH").unwrap_or_else(|_| "/root/opencode-manager/workspace".to_string()),
        );

        let database_path = PathBuf::from(
            env::var("DATABASE_PATH").unwrap_or_else(|_| "/root/opencode-manager/data/opencode.db".to_string()),
        );

        let opencode_host = env::var("OPENCODE_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
        let opencode_port = env::var("OPENCODE_SERVER_PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(5551);

        let opencode_manage_process = env::var("OPENCODE_MANAGE_PROCESS")
            .map(|v| v == "true" || v == "1")
            .unwrap_or(false);

        let auth_secret = env::var("AUTH_SECRET").unwrap_or_else(|_| "dev-secret-change-in-production".to_string());

        let mut trusted_origins: Vec<String> = env::var("AUTH_TRUSTED_ORIGINS")
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        if let Ok(cors) = env::var("CORS_ORIGIN") {
            for origin in cors.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
                if !trusted_origins.contains(&origin) {
                    trusted_origins.push(origin);
                }
            }
        }

        if trusted_origins.is_empty() {
            trusted_origins.push(format!("http://localhost:{port}"));
            trusted_origins.push("http://localhost:5173".to_string());
        }

        let admin_email = env::var("ADMIN_EMAIL").ok().filter(|s| !s.is_empty());
        let admin_password = env::var("ADMIN_PASSWORD").ok().filter(|s| !s.is_empty());

        let max_file_size_mb = env::var("MAX_FILE_SIZE_MB")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(50);

        let node_env = env::var("NODE_ENV").unwrap_or_else(|_| "production".to_string());

        Self {
            host,
            port,
            database_path,
            workspace_path,
            opencode_host,
            opencode_port,
            opencode_manage_process,
            auth_secret,
            trusted_origins,
            admin_email,
            admin_password,
            max_file_size_mb,
            node_env,
        }
    }

    pub fn opencode_base_url(&self) -> String {
        format!("http://{}:{}", self.opencode_host, self.opencode_port)
    }

    pub fn repos_path(&self) -> PathBuf {
        self.workspace_path.join("repos")
    }

    pub fn config_path(&self) -> PathBuf {
        self.workspace_path.join("config")
    }
}
