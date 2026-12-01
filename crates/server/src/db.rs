use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::SqlitePool;
use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

pub async fn init_pool(db_path: &Path) -> anyhow::Result<SqlitePool> {
    if let Some(parent) = db_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let url = format!("sqlite://{}?mode=rwc", db_path.display());
    let opts = SqliteConnectOptions::from_str(&url)?
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(Duration::from_secs(5))
        .foreign_keys(true)
        .create_if_missing(true);

    let pool = SqlitePoolOptions::new()
        .max_connections(16)
        .connect_with(opts)
        .await?;

    ensure_core_tables(&pool).await?;
    Ok(pool)
}

async fn ensure_core_tables(pool: &SqlitePool) -> anyhow::Result<()> {
    let stmts = [
        r#"CREATE TABLE IF NOT EXISTS "user" (
            id TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            email TEXT NOT NULL UNIQUE,
            emailVerified INTEGER NOT NULL DEFAULT 0,
            image TEXT,
            createdAt INTEGER NOT NULL,
            updatedAt INTEGER NOT NULL,
            role TEXT DEFAULT 'user'
        )"#,
        r#"CREATE TABLE IF NOT EXISTS "session" (
            id TEXT PRIMARY KEY NOT NULL,
            expiresAt INTEGER NOT NULL,
            token TEXT NOT NULL UNIQUE,
            createdAt INTEGER NOT NULL,
            updatedAt INTEGER NOT NULL,
            ipAddress TEXT,
            userAgent TEXT,
            userId TEXT NOT NULL REFERENCES "user"(id) ON DELETE CASCADE
        )"#,
        r#"CREATE TABLE IF NOT EXISTS "account" (
            id TEXT PRIMARY KEY NOT NULL,
            accountId TEXT NOT NULL,
            providerId TEXT NOT NULL,
            userId TEXT NOT NULL REFERENCES "user"(id) ON DELETE CASCADE,
            accessToken TEXT,
            refreshToken TEXT,
            idToken TEXT,
            accessTokenExpiresAt INTEGER,
            refreshTokenExpiresAt INTEGER,
            scope TEXT,
            password TEXT,
            createdAt INTEGER NOT NULL,
            updatedAt INTEGER NOT NULL
        )"#,
        r#"CREATE TABLE IF NOT EXISTS repos (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            repo_url TEXT,
            local_path TEXT NOT NULL,
            branch TEXT,
            default_branch TEXT,
            clone_status TEXT NOT NULL,
            cloned_at INTEGER NOT NULL,
            last_pulled INTEGER,
            is_worktree BOOLEAN DEFAULT FALSE,
            is_local BOOLEAN DEFAULT FALSE,
            source_path TEXT,
            last_accessed_at INTEGER,
            name TEXT
        )"#,
        r#"CREATE TABLE IF NOT EXISTS repo_settings (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            repo_id INTEGER NOT NULL REFERENCES repos(id) ON DELETE CASCADE,
            key TEXT NOT NULL,
            value TEXT NOT NULL,
            updated_at INTEGER NOT NULL,
            UNIQUE(repo_id, key)
        )"#,
        r#"CREATE TABLE IF NOT EXISTS user_preferences (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id TEXT NOT NULL DEFAULT 'default',
            preferences TEXT NOT NULL,
            updated_at INTEGER NOT NULL,
            UNIQUE(user_id)
        )"#,
        r#"CREATE TABLE IF NOT EXISTS app_secrets (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        )"#,
        r#"CREATE TABLE IF NOT EXISTS prompt_templates (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            description TEXT,
            prompt TEXT NOT NULL,
            category TEXT,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        )"#,
        r#"CREATE TABLE IF NOT EXISTS session_pins (
            session_id TEXT NOT NULL,
            directory TEXT NOT NULL,
            pinned_at INTEGER NOT NULL,
            PRIMARY KEY (session_id, directory)
        )"#,
        r#"CREATE TABLE IF NOT EXISTS session_permission_modes (
            session_id TEXT PRIMARY KEY,
            mode TEXT NOT NULL CHECK(mode IN ('ask','auto')),
            updated_at INTEGER NOT NULL
        )"#,
        r#"CREATE TABLE IF NOT EXISTS session_goals (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id TEXT NOT NULL,
            directory TEXT NOT NULL,
            objective TEXT NOT NULL,
            status TEXT NOT NULL CHECK(status IN ('active','paused','completed','blocked','stopped')),
            stop_reason TEXT,
            turn_state TEXT NOT NULL DEFAULT 'waiting',
            continuation_count INTEGER NOT NULL DEFAULT 0,
            max_continuations INTEGER NOT NULL,
            token_budget INTEGER,
            tokens_at_start INTEGER NOT NULL DEFAULT 0,
            tokens_used INTEGER NOT NULL DEFAULT 0,
            consecutive_blocked INTEGER NOT NULL DEFAULT 0,
            last_verdict TEXT,
            last_reason TEXT,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            finished_at INTEGER
        )"#,
        r#"CREATE TABLE IF NOT EXISTS schedule_jobs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            repo_id INTEGER NOT NULL REFERENCES repos(id) ON DELETE CASCADE,
            name TEXT NOT NULL,
            description TEXT,
            enabled BOOLEAN NOT NULL DEFAULT TRUE,
            interval_minutes INTEGER,
            schedule_mode TEXT NOT NULL DEFAULT 'interval',
            cron_expression TEXT,
            timezone TEXT,
            agent_slug TEXT,
            prompt TEXT NOT NULL,
            model TEXT,
            skill_metadata TEXT,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            last_run_at INTEGER,
            next_run_at INTEGER,
            branch TEXT,
            permission_config TEXT,
            mcp_servers TEXT,
            workspace_mode TEXT NOT NULL DEFAULT 'worktree'
        )"#,
        r#"CREATE TABLE IF NOT EXISTS schedule_runs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            job_id INTEGER NOT NULL REFERENCES schedule_jobs(id) ON DELETE CASCADE,
            repo_id INTEGER NOT NULL REFERENCES repos(id) ON DELETE CASCADE,
            trigger_source TEXT NOT NULL,
            status TEXT NOT NULL,
            started_at INTEGER NOT NULL,
            finished_at INTEGER,
            created_at INTEGER NOT NULL,
            session_id TEXT,
            session_title TEXT,
            log_text TEXT,
            response_text TEXT,
            error_text TEXT,
            run_branch TEXT,
            commit_hash TEXT,
            worktree_path TEXT,
            viewed_at INTEGER
        )"#,
    ];

    for sql in stmts {
        sqlx::query(sql).execute(pool).await?;
    }

    Ok(())
}
