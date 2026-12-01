use std::env;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub host: String,
    pub port: u16,
    pub database_path: PathBuf,
    pub workspace_path: PathBuf,
    pub data_dir: PathBuf,
    pub opencode_host: String,
    pub opencode_port: u16,
    pub opencode_server_password: Option<String>,
    pub opencode_manage_process: bool,
    pub auth_secret: String,
    pub secure_cookies: bool,
    pub trusted_origins: Vec<String>,
    pub admin_email: Option<String>,
    pub admin_password: Option<String>,
    pub mesh_public_url: Option<String>,
    pub vapid_public_key: Option<String>,
    pub max_file_size_mb: u64,
}

impl AppConfig {
    pub fn from_env() -> Self {
        let _ = dotenvy::dotenv();

        let host = env::var("HOST").unwrap_or_else(|_| "0.0.0.0".to_string());
        let port = env::var("PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(3001);

        let raw_workspace = PathBuf::from(
            env::var("WORKSPACE_PATH").unwrap_or_else(|_| "/root/opencode-manager/workspace".to_string()),
        );
        let workspace_path = absolutize_path(raw_workspace);

        let raw_db = PathBuf::from(
            env::var("DATABASE_PATH").unwrap_or_else(|_| "/root/opencode-manager/data/opencode.db".to_string()),
        );
        let database_path = absolutize_path(raw_db);

        let data_dir = database_path
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/root/opencode-manager/data"));

        let opencode_host = env::var("OPENCODE_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
        let opencode_port = env::var("OPENCODE_SERVER_PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(5551);

        let opencode_server_password = env::var("OPENCODE_SERVER_PASSWORD")
            .ok()
            .filter(|s| !s.is_empty());

        let opencode_manage_process = env::var("OPENCODE_MANAGE_PROCESS")
            .map(|v| v == "true" || v == "1")
            .unwrap_or(false);

        let auth_secret = env::var("AUTH_SECRET").unwrap_or_else(|_| "dev-secret-change-in-production".to_string());
        let secure_cookies = env::var("SECURE_COOKIES")
            .map(|v| v == "true" || v == "1")
            .unwrap_or(false);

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
        let mesh_public_url = env::var("MESH_PUBLIC_URL").ok().filter(|s| !s.is_empty());
        let vapid_public_key = env::var("VAPID_PUBLIC_KEY").ok().filter(|s| !s.is_empty());

        let max_file_size_mb = env::var("MAX_FILE_SIZE_MB")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(50);

        Self {
            host,
            port,
            database_path,
            workspace_path,
            data_dir,
            opencode_host,
            opencode_port,
            opencode_server_password,
            opencode_manage_process,
            auth_secret,
            secure_cookies,
            trusted_origins,
            admin_email,
            admin_password,
            mesh_public_url,
            vapid_public_key,
            max_file_size_mb,
        }
    }

    pub fn opencode_base_url(&self) -> String {
        format!("http://{}:{}", self.opencode_host, self.opencode_port)
    }

    pub fn repos_path(&self) -> PathBuf {
        self.workspace_path.join("repos")
    }

    pub fn opencode_config_dir(&self) -> PathBuf {
        self.workspace_path.join(".config").join("opencode")
    }

    pub fn opencode_state_dir(&self) -> PathBuf {
        self.workspace_path.join(".opencode").join("state").join("opencode")
    }
}

fn absolutize_path(p: PathBuf) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(&p) {
        return canon;
    }
    if p.is_absolute() {
        p
    } else if let Ok(cwd) = env::current_dir() {
        cwd.join(p)
    } else {
        p
    }
}
