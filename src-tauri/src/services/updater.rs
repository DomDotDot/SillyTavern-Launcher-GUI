use crate::process::runner::{
    run_quiet_command, run_quiet_command_with_state, run_streaming_command,
};
use crate::services::backup::{create_zip_backup_sync, list_user_accounts};
use crate::services::bridge::agy::check_agy_status;
use crate::services::remote::is_cloudflared_installed;
use crate::services::runtime::{has_portable_runtime, RuntimeSource};
use crate::services::sillytavern::{
    compute_deps_fingerprint, read_package_metadata, run_npm_install_if_needed, start_server,
    stop_server,
};
use crate::state::{AppState, ServerStatus};
use chrono::Local;
use semver::Version;
use serde::Serialize;
use std::path::Path;
use tauri::AppHandle;

#[derive(Debug, Clone, Serialize)]
pub struct CommitSummary {
    pub hash: String,
    pub author: String,
    pub date_relative: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateStatus {
    pub current_branch: String,
    pub local_commit: String,
    pub remote_commit: Option<String>,
    pub behind_count: u32,
    pub ahead_count: u32,
    pub has_update: bool,
    pub dirty_files: Vec<String>,
    pub commits: Vec<CommitSummary>,
    pub checked_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BranchInfo {
    pub current: String,
    pub local: Vec<String>,
    pub remote: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DependencyStatus {
    pub node_installed: bool,
    pub node_source: RuntimeSource,
    pub node_path: Option<String>,
    pub node_portable_installed: bool,
    pub node_version: Option<String>,
    pub node_major: Option<u64>,
    pub node_meets_requirement: bool,
    pub required_node: String,
    pub npm_installed: bool,
    pub npm_version: Option<String>,
    pub git_installed: bool,
    pub git_source: RuntimeSource,
    pub git_path: Option<String>,
    pub git_portable_installed: bool,
    pub git_version: Option<String>,
    pub cloudflared_installed: bool,
    pub cloudflared_path: Option<String>,
    pub agy_installed: bool,
    pub agy_signed_in: bool,
    pub runtimes_dir: String,
    pub winget_available: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct GuiReleaseInfo {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_url: String,
    pub notes: String,
}

/// Parses `git rev-list --left-right --count HEAD...@{upstream}` output (`ahead\tbehind`).
pub fn parse_ahead_behind(raw: &str) -> (u32, u32) {
    let mut parts = raw.split_whitespace();
    let ahead = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    let behind = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    (ahead, behind)
}

/// Parses `git log` lines formatted with `\x1f` field separators.
pub fn parse_commit_log(raw: &str) -> Vec<CommitSummary> {
    raw.lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| {
            let parts: Vec<&str> = line.split('\x1f').collect();
            if parts.len() >= 4 {
                Some(CommitSummary {
                    hash: parts[0].trim().to_string(),
                    author: parts[1].trim().to_string(),
                    date_relative: parts[2].trim().to_string(),
                    message: parts[3].trim().to_string(),
                })
            } else {
                None
            }
        })
        .collect()
}

pub async fn check_st_updates(state: &AppState, st_dir: &Path) -> Result<UpdateStatus, String> {
    if !st_dir.join(".git").exists() {
        return Err("SillyTavern folder is not a Git repository.".to_string());
    }
    let _ = state.refresh_runtime_env(20).await;

    let (fetch_ok, _, fetch_err) =
        run_quiet_command_with_state(state, "git", &["fetch", "origin"], Some(st_dir)).await?;
    if !fetch_ok {
        return Err(format!("Failed to fetch remote updates: {fetch_err}"));
    }

    let (_, branch_out, _) =
        run_quiet_command_with_state(state, "git", &["branch", "--show-current"], Some(st_dir))
            .await?;
    let current_branch = if branch_out.is_empty() {
        "HEAD".to_string()
    } else {
        branch_out
    };

    let (_, local_commit, _) =
        run_quiet_command_with_state(state, "git", &["rev-parse", "--short", "HEAD"], Some(st_dir))
            .await?;

    let (up_ok, remote_commit_out, _) = run_quiet_command_with_state(
        state,
        "git",
        &["rev-parse", "--short", "@{upstream}"],
        Some(st_dir),
    )
    .await?;
    let remote_commit = if up_ok && !remote_commit_out.is_empty() {
        Some(remote_commit_out)
    } else {
        None
    };

    let (cnt_ok, cnt_out, _) = run_quiet_command_with_state(
        state,
        "git",
        &["rev-list", "--left-right", "--count", "HEAD...@{upstream}"],
        Some(st_dir),
    )
    .await?;
    let (ahead_count, behind_count) = if cnt_ok {
        parse_ahead_behind(&cnt_out)
    } else {
        (0, 0)
    };

    let commits = if behind_count > 0 {
        let (_, log_out, _) = run_quiet_command_with_state(
            state,
            "git",
            &[
                "log",
                "HEAD..@{upstream}",
                "--pretty=format:%h%x1f%an%x1f%ar%x1f%s",
                "-n",
                "30",
            ],
            Some(st_dir),
        )
        .await?;
        parse_commit_log(&log_out)
    } else {
        Vec::new()
    };

    let (_, status_out, _) =
        run_quiet_command_with_state(state, "git", &["status", "--porcelain"], Some(st_dir))
            .await?;
    let dirty_files: Vec<String> = status_out
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(ToString::to_string)
        .collect();

    Ok(UpdateStatus {
        current_branch,
        local_commit,
        remote_commit,
        behind_count,
        ahead_count,
        has_update: behind_count > 0,
        dirty_files,
        commits,
        checked_at: Local::now().format("%H:%M:%S").to_string(),
    })
}

pub async fn update_sillytavern(
    app: &AppHandle,
    state: &AppState,
    start_after: bool,
) -> Result<UpdateStatus, String> {
    let st_dir = state
        .st_path()
        .ok_or_else(|| "SillyTavern directory is not configured.".to_string())?;
    if !st_dir.join(".git").exists() {
        return Err("SillyTavern folder is not a Git repository.".to_string());
    }

    let was_running = matches!(
        state.get_server_status(),
        ServerStatus::Running { .. } | ServerStatus::Starting | ServerStatus::InstallingDeps
    );

    {
        let _guard = state.acquire_task(app, "Updating SillyTavern")?;

        if was_running {
            state.emit_task_step(app, "Updating SillyTavern", "Stopping running server...", Some(10));
            stop_server(app, state).await?;
        }

        if state.get_settings().auto_backup_before_update {
            let accounts = list_user_accounts(&st_dir);
            if let Some(primary) = accounts.first().cloned() {
                state.emit_task_step(
                    app,
                    "Updating SillyTavern",
                    &format!("Creating pre-update backup ({primary})..."),
                    Some(25),
                );
                let backup_dir = state.backup_dir();
                let st_clone = st_dir.clone();
                let acc_clone = primary.clone();
                tokio::task::spawn_blocking(move || {
                    create_zip_backup_sync(
                        &st_clone,
                        &backup_dir,
                        &acc_clone,
                        Some(&format!("pre_update_{acc_clone}_{}", Local::now().format("%Y-%m-%d_%H-%M"))),
                        |_, _| {},
                    )
                })
                .await
                .map_err(|e| format!("Pre-update backup task failed: {e}"))??;
                state.emit_log(
                    app,
                    "tasks",
                    "stdout",
                    &format!("Pre-update backup created for `{primary}`."),
                );
            }
        }

        let lock_before = compute_deps_fingerprint(&st_dir);
        state.emit_task_step(app, "Updating SillyTavern", "Pulling latest commits...", Some(50));

        let mut pulled = false;
        let mut last_err = String::new();
        for attempt in 1..=3 {
            state.emit_log(
                app,
                "tasks",
                "stdout",
                &format!("Running `git pull --ff-only` (attempt {attempt}/3)..."),
            );
            let out = run_streaming_command(
                app,
                state,
                "tasks",
                "git",
                &["pull", "--ff-only"],
                Some(&st_dir),
                &[],
            )
            .await?;

            if out.success {
                pulled = true;
                break;
            }
            last_err = out.combined_text;
            let lower = last_err.to_ascii_lowercase();
            if lower.contains("local changes")
                || lower.contains("unmerged")
                || lower.contains("not possible to fast-forward")
                || lower.contains("would be overwritten")
            {
                return Err(
                    "Update paused because local repository changes or divergent history prevent a clean fast-forward pull. Open Diagnostics -> Resolve Git Conflicts to stash or reset safely."
                        .to_string(),
                );
            }
            if attempt < 3 {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
        }

        if !pulled {
            return Err(format!(
                "Failed to update SillyTavern after 3 attempts: {}",
                last_err.lines().last().unwrap_or("Unknown git error")
            ));
        }

        let lock_after = compute_deps_fingerprint(&st_dir);
        let deps_changed = lock_before != lock_after || !st_dir.join("node_modules").is_dir();
        if deps_changed {
            state.emit_task_step(
                app,
                "Updating SillyTavern",
                "Syncing npm dependencies...",
                Some(80),
            );
            run_npm_install_if_needed(app, state, &st_dir, true).await?;
        }

        state.emit_log(
            app,
            "tasks",
            "stdout",
            "SillyTavern update completed successfully.",
        );
    }

    let status = check_st_updates(state, &st_dir).await?;
    if start_after || was_running {
        start_server(app, state, false).await?;
    }

    Ok(status)
}

pub async fn list_branches(state: &AppState, st_dir: &Path) -> Result<BranchInfo, String> {
    if !st_dir.join(".git").exists() {
        return Err("SillyTavern folder is not a Git repository.".to_string());
    }
    let _ = state.refresh_runtime_env(20).await;

    let (_, current_out, _) =
        run_quiet_command_with_state(state, "git", &["branch", "--show-current"], Some(st_dir))
            .await?;
    let (_, local_out, _) = run_quiet_command_with_state(
        state,
        "git",
        &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
        Some(st_dir),
    )
    .await?;
    let (_, remote_out, _) = run_quiet_command_with_state(
        state,
        "git",
        &["for-each-ref", "--format=%(refname:short)", "refs/remotes/origin"],
        Some(st_dir),
    )
    .await?;

    let local: Vec<String> = local_out
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect();

    let mut remote: Vec<String> = remote_out
        .lines()
        .map(str::trim)
        .filter_map(|s| s.strip_prefix("origin/"))
        .filter(|s| !s.is_empty() && *s != "HEAD")
        .map(ToString::to_string)
        .collect();

    // Put release and staging at the front if present
    remote.sort_by_key(|b| match b.as_str() {
        "release" => (0, b.clone()),
        "staging" => (1, b.clone()),
        _ => (2, b.clone()),
    });

    Ok(BranchInfo {
        current: current_out,
        local,
        remote,
    })
}

pub async fn switch_branch(
    app: &AppHandle,
    state: &AppState,
    branch: &str,
    stash_if_dirty: bool,
) -> Result<UpdateStatus, String> {
    let target_branch = branch.trim();
    if target_branch.is_empty() {
        return Err("Branch name cannot be empty.".to_string());
    }

    let st_dir = state
        .st_path()
        .ok_or_else(|| "SillyTavern directory is not configured.".to_string())?;

    let was_running = matches!(
        state.get_server_status(),
        ServerStatus::Running { .. } | ServerStatus::Starting | ServerStatus::InstallingDeps
    );

    {
        let _guard = state.acquire_task(app, "Switching Branch")?;
        if was_running {
            stop_server(app, state).await?;
        }

        let _ = state.refresh_runtime_env(20).await;
        let (_, dirty_out, _) =
            run_quiet_command_with_state(state, "git", &["status", "--porcelain"], Some(&st_dir))
                .await?;
        if !dirty_out.trim().is_empty() {
            if !stash_if_dirty {
                return Err("DIRTY_WORKING_TREE".to_string());
            }
            state.emit_log(
                app,
                "tasks",
                "stdout",
                "Stashing local changes before switching branch...",
            );
            let stash_res = run_streaming_command(
                app,
                state,
                "tasks",
                "git",
                &["stash", "push", "-u", "-m", "Auto-stash before branch switch"],
                Some(&st_dir),
                &[],
            )
            .await?;
            if !stash_res.success {
                return Err("Failed to stash local changes.".to_string());
            }
        }

        state.emit_task_step(
            app,
            "Switching Branch",
            &format!("Fetching `{target_branch}`..."),
            Some(30),
        );
        let _ = run_streaming_command(
            app,
            state,
            "tasks",
            "git",
            &["fetch", "origin", target_branch],
            Some(&st_dir),
            &[],
        )
        .await?;

        state.emit_task_step(
            app,
            "Switching Branch",
            &format!("Switching to `{target_branch}`..."),
            Some(60),
        );
        let switch_res = run_streaming_command(
            app,
            state,
            "tasks",
            "git",
            &["switch", target_branch],
            Some(&st_dir),
            &[],
        )
        .await?;

        if !switch_res.success {
            let origin_ref = format!("origin/{target_branch}");
            let fallback = run_streaming_command(
                app,
                state,
                "tasks",
                "git",
                &["checkout", "-B", target_branch, &origin_ref],
                Some(&st_dir),
                &[],
            )
            .await?;
            if !fallback.success {
                return Err(format!("Failed to switch to branch `{target_branch}`."));
            }
        }

        state.emit_task_step(
            app,
            "Switching Branch",
            "Verifying dependencies...",
            Some(85),
        );
        run_npm_install_if_needed(app, state, &st_dir, false).await?;
    }

    if was_running {
        start_server(app, state, false).await?;
    }

    check_st_updates(state, &st_dir).await
}

pub async fn resolve_git_conflicts(
    app: &AppHandle,
    state: &AppState,
    mode: &str,
) -> Result<UpdateStatus, String> {
    let st_dir = state
        .st_path()
        .ok_or_else(|| "SillyTavern directory is not configured.".to_string())?;
    let _guard = state.acquire_task(app, "Resolving Git Conflicts")?;

    if matches!(
        state.get_server_status(),
        ServerStatus::Running { .. } | ServerStatus::Starting | ServerStatus::InstallingDeps
    ) {
        stop_server(app, state).await?;
    }

    state.emit_log(
        app,
        "tasks",
        "stdout",
        &format!("Running Git conflict recovery ({mode})..."),
    );

    let _ = state.refresh_runtime_env(20).await;
    let _ = run_quiet_command_with_state(state, "git", &["merge", "--abort"], Some(&st_dir)).await;
    let _ = run_quiet_command_with_state(state, "git", &["rebase", "--abort"], Some(&st_dir)).await;

    match mode {
        "stash_and_pull" => {
            let stash = run_streaming_command(
                app,
                state,
                "tasks",
                "git",
                &["stash", "push", "-u", "-m", "Launcher conflict recovery stash"],
                Some(&st_dir),
                &[],
            )
            .await?;
            if !stash.success {
                return Err("Failed to stash local changes.".to_string());
            }

            let pull = run_streaming_command(
                app,
                state,
                "tasks",
                "git",
                &["pull", "--rebase"],
                Some(&st_dir),
                &[],
            )
            .await?;
            if !pull.success {
                return Err("Git pull --rebase failed after stashing. You may need a hard reset.".to_string());
            }
        }
        "hard_reset" => {
            let (_, branch, _) = run_quiet_command_with_state(
                state,
                "git",
                &["branch", "--show-current"],
                Some(&st_dir),
            )
            .await?;
            let target = if branch.trim().is_empty() {
                "HEAD".to_string()
            } else {
                format!("origin/{}", branch.trim())
            };

            let _ = run_streaming_command(
                app,
                state,
                "tasks",
                "git",
                &["fetch", "origin"],
                Some(&st_dir),
                &[],
            )
            .await?;
            let reset = run_streaming_command(
                app,
                state,
                "tasks",
                "git",
                &["reset", "--hard", &target],
                Some(&st_dir),
                &[],
            )
            .await?;
            if !reset.success {
                return Err("Git hard reset failed.".to_string());
            }
        }
        _ => return Err("Unknown Git conflict resolution mode.".to_string()),
    }

    run_npm_install_if_needed(app, state, &st_dir, false).await?;
    check_st_updates(state, &st_dir).await
}

pub async fn check_dependencies(state: &AppState) -> DependencyStatus {
    let st_dir = state.st_path();
    let (required_node, required_major) = st_dir
        .as_deref()
        .map(|p| {
            let (_, req, maj) = read_package_metadata(p);
            (req, maj)
        })
        .unwrap_or_else(|| (">= 20".to_string(), 20));

    let snap = state.refresh_runtime_env(required_major).await;
    let (cloudflared_installed, cloudflared_bin) = is_cloudflared_installed(state);
    let agy_status = check_agy_status(state).await;

    let winget_available = run_quiet_command("winget", &["--version"], None)
        .await
        .is_ok_and(|(ok, _, _)| ok);

    DependencyStatus {
        node_installed: snap.node.source != RuntimeSource::None,
        node_source: snap.node.source,
        node_path: snap.node.bin_path.map(|p| p.to_string_lossy().to_string()),
        node_portable_installed: has_portable_runtime(&state.runtimes_dir, "node"),
        node_version: snap.node.version,
        node_major: snap.node.major,
        node_meets_requirement: snap.node.meets_requirement,
        required_node,
        npm_installed: snap.npm.source != RuntimeSource::None,
        npm_version: snap.npm.version,
        git_installed: snap.git.source != RuntimeSource::None,
        git_source: snap.git.source,
        git_path: snap.git.bin_path.map(|p| p.to_string_lossy().to_string()),
        git_portable_installed: has_portable_runtime(&state.runtimes_dir, "git"),
        git_version: snap.git.version,
        cloudflared_installed,
        cloudflared_path: cloudflared_bin.map(|p| p.to_string_lossy().to_string()),
        agy_installed: agy_status.installed,
        agy_signed_in: agy_status.signed_in,
        runtimes_dir: state.runtimes_dir.to_string_lossy().to_string(),
        winget_available,
    }
}

pub async fn install_or_upgrade_dependency(
    app: &AppHandle,
    state: &AppState,
    tool: &str,
) -> Result<DependencyStatus, String> {
    let _guard = state.acquire_task(app, &format!("Updating {tool}"))?;

    let snap_before = state.refresh_runtime_env(20).await;
    let (pkg_id, is_installed) = match tool {
        "node" => (
            "OpenJS.NodeJS.LTS",
            snap_before.node.source == RuntimeSource::System,
        ),
        "git" => (
            "Git.Git",
            snap_before.git.source == RuntimeSource::System,
        ),
        _ => return Err(format!("Unsupported dependency tool: {tool}")),
    };

    let subcmd = if is_installed { "upgrade" } else { "install" };
    state.emit_log(
        app,
        "tasks",
        "stdout",
        &format!("Running `winget {subcmd} -e --id {pkg_id}`..."),
    );

    let out = run_streaming_command(
        app,
        state,
        "tasks",
        "winget",
        &[
            subcmd,
            "-e",
            "--id",
            pkg_id,
            "--accept-package-agreements",
            "--accept-source-agreements",
        ],
        None,
        &[],
    )
    .await?;

    let lower = out.combined_text.to_ascii_lowercase();
    let already_latest = lower.contains("no available upgrade found")
        || lower.contains("no newer package versions are available");

    if !out.success && !already_latest {
        return Err(format!(
            "winget {subcmd} for {pkg_id} finished with exit code {}. Check Console for details.",
            out.exit_code
        ));
    }

    if already_latest {
        state.emit_log(
            app,
            "tasks",
            "stdout",
            &format!("{pkg_id} is already up to date."),
        );
    }

    // Refresh Windows Registry PATH immediately so newly installed system binaries are visible without restarting.
    Ok(check_dependencies(state).await)
}

pub async fn check_gui_release(repo: &str) -> Result<GuiReleaseInfo, String> {
    let trimmed = repo.trim().trim_matches('/');
    let parts: Vec<&str> = trimmed.split('/').collect();
    if parts.len() != 2
        || parts.iter().any(|p| {
            p.is_empty()
                || !p
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        })
    {
        return Err("GitHub repository must be formatted as `owner/repo`.".to_string());
    }

    let api_url = format!("https://api.github.com/repos/{trimmed}/releases/latest");
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| format!("Failed creating HTTP client: {e}"))?;

    let resp = client
        .get(&api_url)
        .header("User-Agent", "SillyTavern-Launcher-GUI")
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("Failed checking GitHub Releases: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "GitHub API returned status {} for `{trimmed}`.",
            resp.status()
        ));
    }

    let payload: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid JSON response from GitHub API: {e}"))?;

    let tag = payload
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("0.0.0")
        .trim_start_matches('v')
        .to_string();
    let release_url = payload
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let notes = payload
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let current = env!("CARGO_PKG_VERSION").to_string();
    let update_available = match (Version::parse(&tag), Version::parse(&current)) {
        (Ok(latest_v), Ok(curr_v)) => latest_v > curr_v,
        _ => tag != current,
    };

    Ok(GuiReleaseInfo {
        current_version: current,
        latest_version: tag,
        update_available,
        release_url,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_git_ahead_behind_and_commits() {
        assert_eq!(parse_ahead_behind("1\t5"), (1, 5));
        assert_eq!(parse_ahead_behind("0 0"), (0, 0));

        let raw_log = "abc1234\x1fCohee\x1f2 hours ago\x1ffix: streaming race condition\n\
                       def5678\x1fRoss\x1f1 day ago\x1ffeat: new prompt option\n";
        let commits = parse_commit_log(raw_log);
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].hash, "abc1234");
        assert_eq!(commits[0].author, "Cohee");
        assert_eq!(commits[1].message, "feat: new prompt option");
    }
}
