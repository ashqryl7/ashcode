use crate::error::{AppError, AppResult};
use crate::state::AppState;
use axum::extract::State;
use axum::Json;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::process::Command;

static UPDATE_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

struct UpdateGuard;
impl Drop for UpdateGuard {
    fn drop(&mut self) {
        UPDATE_IN_PROGRESS.store(false, Ordering::SeqCst);
    }
}

fn auto_update_enabled() -> bool {
    matches!(
        std::env::var("ASHCODE_AUTO_UPDATE")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn update_interval_secs() -> u64 {
    std::env::var("ASHCODE_UPDATE_INTERVAL_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(1800)
        .max(60)
}

fn find_repo_dir() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("ASHCODE_REPO_DIR") {
        let p = PathBuf::from(explicit);
        if p.join(".git").exists() {
            return Some(p);
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        if cwd.join(".git").exists() {
            return Some(cwd);
        }
    }
    let manifest_parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(Path::to_path_buf);
    manifest_parent.filter(|p| p.join(".git").exists())
}

async fn run_cmd(dir: &Path, program: &str, args: &[&str]) -> anyhow::Result<String> {
    let mut cmd = Command::new(program);
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".to_string());
    let current_path = std::env::var("PATH").unwrap_or_default();
    let cargo_bin = format!("{home}/.cargo/bin");
    if !current_path.split(':').any(|p| p == cargo_bin) {
        cmd.env("PATH", format!("{cargo_bin}:{current_path}"));
    }
    let out = cmd.args(args).current_dir(dir).output().await?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!("`{program} {}` failed: {}", args.join(" "), stderr.trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

async fn check_commits(repo_dir: &Path) -> anyhow::Result<(String, String, bool)> {
    let local = run_cmd(repo_dir, "git", &["rev-parse", "HEAD"]).await?;
    let ls = run_cmd(repo_dir, "git", &["ls-remote", "origin", "refs/heads/main"]).await?;
    let remote = ls
        .split_whitespace()
        .next()
        .unwrap_or(&local)
        .to_string();
    Ok((local.clone(), remote.clone(), local != remote))
}

async fn apply_update_and_restart(state: &AppState, repo_dir: &Path) -> anyhow::Result<Option<String>> {
    if UPDATE_IN_PROGRESS
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Ok(None);
    }
    let _guard = UpdateGuard;

    let (_, remote, has_update) = check_commits(repo_dir).await?;
    if !has_update {
        return Ok(None);
    }

    tracing::info!("AshCode update available ({remote}); pulling and rebuilding...");
    run_cmd(repo_dir, "git", &["fetch", "origin", "main", "--quiet"]).await?;
    run_cmd(repo_dir, "git", &["pull", "--ff-only", "origin", "main"]).await?;
    run_cmd(repo_dir, "pnpm", &["--filter", "frontend", "build"]).await?;
    run_cmd(repo_dir, "cargo", &["build", "--release"]).await?;

    tracing::info!("AshCode rebuilt at {remote}; exiting cleanly for supervisor restart");
    let sup = state.supervisor.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        sup.stop().await;
        std::process::exit(0);
    });

    Ok(Some(remote))
}

pub fn spawn_auto_updater(state: AppState) {
    if !auto_update_enabled() {
        return;
    }
    let Some(repo_dir) = find_repo_dir() else {
        tracing::warn!("ASHCODE_AUTO_UPDATE enabled, but no .git repo directory found");
        return;
    };

    let interval_secs = update_interval_secs();
    tracing::info!(
        "AshCode GitHub auto-updater enabled (dir={}, interval={}s)",
        repo_dir.display(),
        interval_secs
    );

    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(interval_secs));
        ticker.tick().await;
        loop {
            ticker.tick().await;
            if let Err(e) = apply_update_and_restart(&state, &repo_dir).await {
                tracing::warn!("AshCode auto-update check failed: {e}");
            }
        }
    });
}

pub async fn get_update_status() -> AppResult<Json<Value>> {
    let enabled = auto_update_enabled();
    let Some(repo_dir) = find_repo_dir() else {
        return Ok(Json(json!({
            "autoUpdateEnabled": enabled,
            "repoFound": false,
            "updateAvailable": false,
        })));
    };

    match check_commits(&repo_dir).await {
        Ok((local, remote, available)) => Ok(Json(json!({
            "autoUpdateEnabled": enabled,
            "repoFound": true,
            "currentCommit": local,
            "remoteCommit": remote,
            "updateAvailable": available,
        }))),
        Err(e) => Err(AppError::Internal(e)),
    }
}

pub async fn trigger_self_update(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let Some(repo_dir) = find_repo_dir() else {
        return Err(AppError::BadRequest(
            "No git checkout found for self-update".to_string(),
        ));
    };

    match apply_update_and_restart(&state, &repo_dir).await? {
        Some(new_sha) => Ok(Json(json!({
            "updated": true,
            "restarting": true,
            "commit": new_sha,
        }))),
        None => {
            let (local, remote, _) = check_commits(&repo_dir).await?;
            Ok(Json(json!({
                "updated": false,
                "currentCommit": local,
                "remoteCommit": remote,
                "message": "AshCode is already up to date (or update already in progress)",
            })))
        }
    }
}
