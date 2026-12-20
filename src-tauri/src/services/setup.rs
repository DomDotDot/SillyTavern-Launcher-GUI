use crate::process::runner::{npm_program, run_streaming_command_cancellable};
use crate::services::bridge::agy::{
    check_agy_status, install_agy_cli_inner, resolve_agy_binary, AgyStatus,
};
use crate::services::bridge::st_profile::upsert_st_connection_profile_with_seed;
use crate::services::remote::{ensure_cloudflared_cancellable, is_cloudflared_installed};
use crate::services::runtime::{
    install_portable_git, install_portable_node, remove_portable_runtime,
    resolve_default_install_parent, RuntimeSource,
};
use crate::services::sillytavern::{
    compute_deps_fingerprint, inspect_installation, read_package_metadata, InstallationInfo,
};
use crate::services::updater::{check_dependencies, DependencyStatus};
use crate::state::{AppState, SetupProgressEvent, SetupStepInfo, SetupStepStatus};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use tauri::AppHandle;
use tokio::sync::watch;

pub const OFFICIAL_SILLYTAVERN_REPO_URL: &str = "https://github.com/SillyTavern/SillyTavern.git";

#[derive(Debug, Clone, Deserialize)]
pub struct SetupOptions {
    pub parent_dir: String,
    pub branch: String,
    pub repo_url: Option<String>,
    pub install_agy_cli: bool,
    pub create_bridge_profile: bool,
    pub install_cloudflared: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SetupPreflight {
    pub default_parent_dir: String,
    pub default_is_portable: bool,
    pub official_repo_url: String,
    pub dependencies: DependencyStatus,
    pub agy_installed: bool,
    pub agy_signed_in: bool,
    pub cloudflared_installed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SetupSummaryItem {
    pub id: String,
    pub label: String,
    pub status: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SetupResult {
    pub installation: InstallationInfo,
    pub dependencies: DependencyStatus,
    pub agy_status: AgyStatus,
    pub cloudflared_installed: bool,
    pub bridge_profile_created: bool,
    pub summary_items: Vec<SetupSummaryItem>,
}

/// Validates an optional custom GitHub/Git repository URL, rejecting flag injection and non-HTTPS schemes.
pub fn validate_repo_url(raw: Option<&str>) -> Result<String, String> {
    let trimmed = raw.map(str::trim).unwrap_or("");
    if trimmed.is_empty() {
        return Ok(OFFICIAL_SILLYTAVERN_REPO_URL.to_string());
    }
    if trimmed.starts_with('-') {
        return Err("Repository URL must not start with `-`.".to_string());
    }
    if !trimmed.starts_with("https://") {
        return Err("Custom repository URL must start with `https://`.".to_string());
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("Repository URL must not contain spaces or control characters.".to_string());
    }
    let after_scheme = &trimmed["https://".len()..];
    let Some((host, path)) = after_scheme.split_once('/') else {
        return Err("Repository URL must include a host and repository path (e.g. https://github.com/owner/repo.git).".to_string());
    };
    if host.is_empty() || !host.contains('.') || path.trim_matches('/').is_empty() {
        return Err("Repository URL must point to a valid HTTPS Git repository.".to_string());
    }
    Ok(trimmed.to_string())
}

pub async fn get_setup_preflight(state: &AppState) -> SetupPreflight {
    let (default_parent, default_is_portable) =
        resolve_default_install_parent(state.exe_dir.as_deref());
    let dependencies = check_dependencies(state).await;
    let agy_status = check_agy_status(state).await;
    let (cloudflared_installed, _) = is_cloudflared_installed(state);

    SetupPreflight {
        default_parent_dir: default_parent.to_string_lossy().to_string(),
        default_is_portable,
        official_repo_url: OFFICIAL_SILLYTAVERN_REPO_URL.to_string(),
        dependencies,
        agy_installed: agy_status.installed,
        agy_signed_in: agy_status.signed_in,
        cloudflared_installed,
    }
}

struct SetupTracker<'a> {
    app: &'a AppHandle,
    state: &'a AppState,
    steps: Vec<SetupStepInfo>,
}

impl<'a> SetupTracker<'a> {
    fn new(app: &'a AppHandle, state: &'a AppState, opts: &SetupOptions) -> Self {
        let mut steps = vec![
            SetupStepInfo {
                id: "git".to_string(),
                label: "Git Runtime".to_string(),
                status: SetupStepStatus::Pending,
                detail: "Waiting...".to_string(),
                percent: None,
            },
            SetupStepInfo {
                id: "node".to_string(),
                label: "Node.js LTS Runtime".to_string(),
                status: SetupStepStatus::Pending,
                detail: "Waiting...".to_string(),
                percent: None,
            },
            SetupStepInfo {
                id: "clone".to_string(),
                label: "Download Official SillyTavern".to_string(),
                status: SetupStepStatus::Pending,
                detail: "Waiting...".to_string(),
                percent: None,
            },
            SetupStepInfo {
                id: "npm_deps".to_string(),
                label: "Install SillyTavern Packages (npm)".to_string(),
                status: SetupStepStatus::Pending,
                detail: "Waiting...".to_string(),
                percent: None,
            },
        ];

        if opts.install_agy_cli {
            steps.push(SetupStepInfo {
                id: "agy_cli".to_string(),
                label: "Antigravity CLI (agy)".to_string(),
                status: SetupStepStatus::Pending,
                detail: "Waiting...".to_string(),
                percent: None,
            });
            if opts.create_bridge_profile {
                steps.push(SetupStepInfo {
                    id: "bridge_profile".to_string(),
                    label: "SillyTavern Bridge Connection Profile".to_string(),
                    status: SetupStepStatus::Pending,
                    detail: "Waiting...".to_string(),
                    percent: None,
                });
            }
        }

        if opts.install_cloudflared {
            steps.push(SetupStepInfo {
                id: "cloudflared".to_string(),
                label: "Cloudflared Remote Tunnel".to_string(),
                status: SetupStepStatus::Pending,
                detail: "Waiting...".to_string(),
                percent: None,
            });
        }

        Self { app, state, steps }
    }

    fn compute_overall_percent(&self) -> u8 {
        if self.steps.is_empty() {
            return 100;
        }
        let total = self.steps.len() as f64;
        let mut completed = 0.0_f64;
        for step in &self.steps {
            match step.status {
                SetupStepStatus::Done | SetupStepStatus::Skipped => completed += 1.0,
                SetupStepStatus::Running => {
                    completed += f64::from(step.percent.unwrap_or(20)) / 100.0;
                }
                SetupStepStatus::Pending
                | SetupStepStatus::Error
                | SetupStepStatus::Cancelled => {}
            }
        }
        ((completed / total) * 100.0).round().clamp(0.0, 100.0) as u8
    }

    fn update(&mut self, id: &str, status: SetupStepStatus, detail: &str, percent: Option<u8>) {
        let mut label = id.to_string();
        for step in &mut self.steps {
            if step.id == id {
                step.status = status;
                step.detail = detail.to_string();
                step.percent = percent;
                label = step.label.clone();
                break;
            }
        }
        let overall = self.compute_overall_percent();
        self.state
            .emit_task_step(self.app, "Setting up SillyTavern", detail, Some(overall));
        self.state.emit_setup_progress(
            self.app,
            SetupProgressEvent {
                active: true,
                current_step: label,
                overall_percent: overall,
                detail: detail.to_string(),
                steps: self.steps.clone(),
            },
        );
    }

    fn finish(&mut self, detail: &str) {
        let overall = self.compute_overall_percent();
        self.state.emit_setup_progress(
            self.app,
            SetupProgressEvent {
                active: false,
                current_step: "Complete".to_string(),
                overall_percent: overall,
                detail: detail.to_string(),
                steps: self.steps.clone(),
            },
        );
    }

    fn mark_cancelled(&mut self, active_id: &str) {
        for step in &mut self.steps {
            if step.id == active_id || step.status == SetupStepStatus::Running {
                step.status = SetupStepStatus::Cancelled;
                step.detail = "Cancelled by user.".to_string();
            }
        }
        self.state.emit_setup_progress(
            self.app,
            SetupProgressEvent {
                active: false,
                current_step: "Cancelled".to_string(),
                overall_percent: self.compute_overall_percent(),
                detail: "Setup was cancelled.".to_string(),
                steps: self.steps.clone(),
            },
        );
    }
}

struct SetupCancelCleanup<'a> {
    state: &'a AppState,
}

impl Drop for SetupCancelCleanup<'_> {
    fn drop(&mut self) {
        if let Ok(mut tx) = self.state.setup_cancel_tx.lock() {
            *tx = None;
        }
        if let Ok(mut pid) = self.state.setup_child_pid.lock() {
            *pid = None;
        }
    }
}

fn check_cancelled(rx: &watch::Receiver<bool>) -> Result<(), String> {
    if *rx.borrow() {
        return Err("SETUP_CANCELLED".to_string());
    }
    Ok(())
}

/// Runs the unified 1-click SillyTavern & dependency installation wizard.
/// Never auto-starts SillyTavern; stops cleanly with a full readiness summary.
pub async fn run_guided_setup(
    app: &AppHandle,
    state: &AppState,
    options: SetupOptions,
) -> Result<SetupResult, String> {
    let repo_url = validate_repo_url(options.repo_url.as_deref())?;
    let clean_branch = match options.branch.trim() {
        "staging" => "staging",
        _ => "release",
    };

    let parent_raw = options.parent_dir.trim();
    if parent_raw.is_empty() {
        return Err("Select a destination folder first.".to_string());
    }
    let target_parent = PathBuf::from(parent_raw);
    fs::create_dir_all(&target_parent)
        .map_err(|e| format!("Could not create destination folder `{}`: {e}", target_parent.display()))?;

    let target_st = target_parent.join("SillyTavern");
    if target_st.exists() {
        let has_entries = fs::read_dir(&target_st)
            .map(|mut rd| rd.next().is_some())
            .unwrap_or(true);
        if has_entries {
            return Err(format!(
                "Directory `{}` already exists and is not empty. Choose another destination or click Connect Existing Folder.",
                target_st.display()
            ));
        }
    }

    let _guard = state.acquire_task(app, "Setting up SillyTavern")?;
    let (cancel_tx, mut cancel_rx) = watch::channel(false);
    if let Ok(mut slot) = state.setup_cancel_tx.lock() {
        *slot = Some(cancel_tx);
    }
    let _cancel_cleanup = SetupCancelCleanup { state };

    let mut tracker = SetupTracker::new(app, state, &options);
    let mut summary_items: Vec<SetupSummaryItem> = Vec::new();

    // Helper closure to clean up incomplete clone if cancelled or failed mid-way
    let cleanup_incomplete_clone = |created: bool, dir: &PathBuf| {
        if created && dir.exists() {
            let _ = fs::remove_dir_all(dir);
        }
    };

    // 1. Ensure Git (System -> Portable MinGit)
    tracker.update("git", SetupStepStatus::Running, "Checking Git runtime...", Some(10));
    let mut snap = state.refresh_runtime_env(20).await;
    if snap.git.source == RuntimeSource::None {
        state.emit_log(
            app,
            "tasks",
            "stdout",
            "Git not found in system PATH. Downloading official portable MinGit (SHA-256 verified)...",
        );
        let res = install_portable_git(
            &state.runtimes_dir,
            Some(&mut cancel_rx),
            |msg, pct| {
                tracker.update("git", SetupStepStatus::Running, msg, pct);
            },
        )
        .await;
        match res {
            Ok(tool) => {
                snap = state.refresh_runtime_env(20).await;
                let ver = tool.version.unwrap_or_else(|| "Portable MinGit".to_string());
                state.emit_log(app, "tasks", "stdout", &format!("Portable Git ready: {ver}"));
                tracker.update("git", SetupStepStatus::Done, &format!("Installed Portable ({ver})"), Some(100));
                summary_items.push(SetupSummaryItem {
                    id: "git".to_string(),
                    label: "Git".to_string(),
                    status: "portable".to_string(),
                    detail: ver,
                });
            }
            Err(e) if e == "SETUP_CANCELLED" => {
                tracker.mark_cancelled("git");
                return Err("Setup cancelled.".to_string());
            }
            Err(e) => {
                tracker.update("git", SetupStepStatus::Error, &e, None);
                tracker.finish(&e);
                return Err(e);
            }
        }
    } else {
        let src_label = match snap.git.source {
            RuntimeSource::System => "System",
            RuntimeSource::Portable => "Portable",
            RuntimeSource::None => "Missing",
        };
        let ver = snap
            .git
            .version
            .clone()
            .unwrap_or_else(|| "Detected".to_string());
        tracker.update(
            "git",
            SetupStepStatus::Skipped,
            &format!("Using {src_label} ({ver})"),
            Some(100),
        );
        summary_items.push(SetupSummaryItem {
            id: "git".to_string(),
            label: "Git".to_string(),
            status: src_label.to_ascii_lowercase(),
            detail: ver,
        });
    }

    if check_cancelled(&cancel_rx).is_err() {
        tracker.mark_cancelled("node");
        return Err("Setup cancelled.".to_string());
    }

    // 2. Ensure Node.js LTS >= 20 (System -> Portable Node.js)
    tracker.update(
        "node",
        SetupStepStatus::Running,
        "Checking Node.js runtime (>= 20)...",
        Some(10),
    );
    if !snap.node.meets_requirement || snap.npm.bin_path.is_none() {
        if let Some(old_ver) = snap.node.version.as_deref() {
            state.emit_log(
                app,
                "tasks",
                "stdout",
                &format!(
                    "Detected Node.js {old_ver} does not meet >= 20 requirement. Downloading official portable Node.js LTS..."
                ),
            );
        } else {
            state.emit_log(
                app,
                "tasks",
                "stdout",
                "Node.js not found. Downloading official portable Node.js LTS (SHA-256 verified)...",
            );
        }
        let res = install_portable_node(
            &state.runtimes_dir,
            20,
            Some(&mut cancel_rx),
            |msg, pct| {
                tracker.update("node", SetupStepStatus::Running, msg, pct);
            },
        )
        .await;
        match res {
            Ok(tool) => {
                let _ = state.refresh_runtime_env(20).await;
                let ver = tool.version.unwrap_or_else(|| "Portable LTS".to_string());
                state.emit_log(app, "tasks", "stdout", &format!("Portable Node.js ready: {ver}"));
                tracker.update(
                    "node",
                    SetupStepStatus::Done,
                    &format!("Installed Portable ({ver})"),
                    Some(100),
                );
                summary_items.push(SetupSummaryItem {
                    id: "node".to_string(),
                    label: "Node.js".to_string(),
                    status: "portable".to_string(),
                    detail: ver,
                });
            }
            Err(e) if e == "SETUP_CANCELLED" => {
                tracker.mark_cancelled("node");
                return Err("Setup cancelled.".to_string());
            }
            Err(e) => {
                tracker.update("node", SetupStepStatus::Error, &e, None);
                tracker.finish(&e);
                return Err(e);
            }
        }
    } else {
        let src_label = match snap.node.source {
            RuntimeSource::System => "System",
            RuntimeSource::Portable => "Portable",
            RuntimeSource::None => "Missing",
        };
        let ver = snap
            .node
            .version
            .clone()
            .unwrap_or_else(|| "Detected".to_string());
        tracker.update(
            "node",
            SetupStepStatus::Skipped,
            &format!("Using {src_label} ({ver})"),
            Some(100),
        );
        summary_items.push(SetupSummaryItem {
            id: "node".to_string(),
            label: "Node.js".to_string(),
            status: src_label.to_ascii_lowercase(),
            detail: ver,
        });
    }

    if check_cancelled(&cancel_rx).is_err() {
        tracker.mark_cancelled("clone");
        return Err("Setup cancelled.".to_string());
    }

    // 3. Clone SillyTavern repository
    let target_st_str = target_st.to_string_lossy().to_string();
    tracker.update(
        "clone",
        SetupStepStatus::Running,
        &format!("Cloning SillyTavern ({clean_branch}) from {repo_url}..."),
        Some(20),
    );
    state.emit_log(
        app,
        "tasks",
        "stdout",
        &format!("Cloning {repo_url} (branch `{clean_branch}`) into {target_st_str}..."),
    );

    let created_st_dir = !target_st.exists();
    let clone_res = run_streaming_command_cancellable(
        app,
        state,
        "tasks",
        "git",
        &[
            "clone",
            "--progress",
            "-b",
            clean_branch,
            &repo_url,
            &target_st_str,
        ],
        Some(&target_parent),
        &[],
        Some(&mut cancel_rx),
    )
    .await;

    match clone_res {
        Ok(out) if out.success => {
            tracker.update(
                "clone",
                SetupStepStatus::Done,
                &format!("Cloned branch `{clean_branch}`"),
                Some(100),
            );
            summary_items.push(SetupSummaryItem {
                id: "sillytavern".to_string(),
                label: "SillyTavern Repository".to_string(),
                status: "installed".to_string(),
                detail: format!("{clean_branch} → {target_st_str}"),
            });
        }
        Ok(out) => {
            cleanup_incomplete_clone(created_st_dir, &target_st);
            let msg = format!(
                "Git clone failed (exit code {}). Check internet connectivity and Console logs.",
                out.exit_code
            );
            tracker.update("clone", SetupStepStatus::Error, &msg, None);
            tracker.finish(&msg);
            return Err(msg);
        }
        Err(e) if e == "SETUP_CANCELLED" => {
            cleanup_incomplete_clone(created_st_dir, &target_st);
            tracker.mark_cancelled("clone");
            return Err("Setup cancelled.".to_string());
        }
        Err(e) => {
            cleanup_incomplete_clone(created_st_dir, &target_st);
            tracker.update("clone", SetupStepStatus::Error, &e, None);
            tracker.finish(&e);
            return Err(e);
        }
    }

    // Re-check engines.node in the freshly cloned package.json
    let (_, req_node_str, req_major) = read_package_metadata(&target_st);
    let snap_after_clone = state.refresh_runtime_env(req_major).await;
    if !snap_after_clone.node.meets_requirement {
        tracker.update(
            "npm_deps",
            SetupStepStatus::Running,
            &format!("Upgrading portable Node.js to satisfy {req_node_str}..."),
            Some(10),
        );
        install_portable_node(&state.runtimes_dir, req_major, Some(&mut cancel_rx), |msg, pct| {
            tracker.update("npm_deps", SetupStepStatus::Running, msg, pct);
        })
        .await
        .map_err(|e| {
            if e == "SETUP_CANCELLED" {
                tracker.mark_cancelled("npm_deps");
                "Setup cancelled.".to_string()
            } else {
                tracker.update("npm_deps", SetupStepStatus::Error, &e, None);
                tracker.finish(&e);
                e
            }
        })?;
        let _ = state.refresh_runtime_env(req_major).await;
    }

    // 4. Install SillyTavern npm dependencies
    tracker.update(
        "npm_deps",
        SetupStepStatus::Running,
        "Installing SillyTavern npm dependencies (this may take 1–2 minutes)...",
        Some(30),
    );
    let npm_res = run_streaming_command_cancellable(
        app,
        state,
        "tasks",
        npm_program(),
        &[
            "install",
            "--no-save",
            "--no-audit",
            "--no-fund",
            "--loglevel=error",
            "--no-progress",
            "--omit=dev",
            "--ignore-scripts",
        ],
        Some(&target_st),
        &[("NODE_ENV", "production")],
        Some(&mut cancel_rx),
    )
    .await;

    match npm_res {
        Ok(out) if out.success => {
            if let Some(hash) = compute_deps_fingerprint(&target_st) {
                let _ = state.update_settings(|s| {
                    s.last_npm_lock_hash = Some(hash);
                });
            }
            tracker.update(
                "npm_deps",
                SetupStepStatus::Done,
                "npm packages installed.",
                Some(100),
            );
            summary_items.push(SetupSummaryItem {
                id: "npm_deps".to_string(),
                label: "SillyTavern Packages".to_string(),
                status: "installed".to_string(),
                detail: "node_modules ready".to_string(),
            });
        }
        Ok(out) => {
            let msg = format!(
                "npm install failed (exit code {}). Check Console for details.",
                out.exit_code
            );
            tracker.update("npm_deps", SetupStepStatus::Error, &msg, None);
            tracker.finish(&msg);
            return Err(msg);
        }
        Err(e) if e == "SETUP_CANCELLED" => {
            tracker.mark_cancelled("npm_deps");
            return Err("Setup cancelled.".to_string());
        }
        Err(e) => {
            tracker.update("npm_deps", SetupStepStatus::Error, &e, None);
            tracker.finish(&e);
            return Err(e);
        }
    }

    // Save sillytavern_path right after core ST + npm succeed so optional tool errors never discard ST setup
    state.update_settings(|s| {
        s.sillytavern_path = Some(target_st_str.clone());
    })?;

    // 5. Optional: Antigravity CLI (`agy`) + Bridge Connection Profile
    let mut bridge_profile_created = false;
    if options.install_agy_cli {
        if check_cancelled(&cancel_rx).is_err() {
            tracker.mark_cancelled("agy_cli");
            return Err("Setup cancelled (SillyTavern core installation was saved).".to_string());
        }

        let settings = state.get_settings();
        if resolve_agy_binary(settings.bridge.agy_path_override.as_deref()).is_some() {
            tracker.update(
                "agy_cli",
                SetupStepStatus::Skipped,
                "Antigravity CLI already installed.",
                Some(100),
            );
            summary_items.push(SetupSummaryItem {
                id: "agy_cli".to_string(),
                label: "Antigravity CLI (agy)".to_string(),
                status: "installed".to_string(),
                detail: "Already present".to_string(),
            });
        } else {
            tracker.update(
                "agy_cli",
                SetupStepStatus::Running,
                "Installing official Google Antigravity CLI...",
                Some(35),
            );
            match install_agy_cli_inner(app, state, Some(&mut cancel_rx)).await {
                Ok(st) if st.installed => {
                    let ver = st.version.unwrap_or_else(|| "Installed".to_string());
                    tracker.update(
                        "agy_cli",
                        SetupStepStatus::Done,
                        &format!("Installed ({ver})"),
                        Some(100),
                    );
                    summary_items.push(SetupSummaryItem {
                        id: "agy_cli".to_string(),
                        label: "Antigravity CLI (agy)".to_string(),
                        status: if st.signed_in {
                            "ready".to_string()
                        } else {
                            "needs_login".to_string()
                        },
                        detail: if st.signed_in {
                            format!("{ver} (signed in)")
                        } else {
                            format!("{ver} — sign in required")
                        },
                    });
                }
                Ok(_) => {
                    let warn = "Installer finished, but `agy.exe` was not detected yet. Check Bridge tab.";
                    tracker.update("agy_cli", SetupStepStatus::Error, warn, None);
                    summary_items.push(SetupSummaryItem {
                        id: "agy_cli".to_string(),
                        label: "Antigravity CLI (agy)".to_string(),
                        status: "warning".to_string(),
                        detail: warn.to_string(),
                    });
                }
                Err(e) if e == "SETUP_CANCELLED" => {
                    tracker.mark_cancelled("agy_cli");
                    return Err("Setup cancelled (SillyTavern core installation was saved).".to_string());
                }
                Err(e) => {
                    state.emit_log(app, "tasks", "stderr", &format!("Optional Antigravity CLI install warning: {e}"));
                    tracker.update("agy_cli", SetupStepStatus::Error, &e, None);
                    summary_items.push(SetupSummaryItem {
                        id: "agy_cli".to_string(),
                        label: "Antigravity CLI (agy)".to_string(),
                        status: "warning".to_string(),
                        detail: e,
                    });
                }
            }
        }

        if options.create_bridge_profile {
            tracker.update(
                "bridge_profile",
                SetupStepStatus::Running,
                "Creating Antigravity Bridge connection profile...",
                Some(50),
            );
            let bridge_cfg = state.get_settings().bridge;
            let base_url = format!("http://127.0.0.1:{}/v1", bridge_cfg.port);
            match upsert_st_connection_profile_with_seed(
                &target_st,
                "default-user",
                &base_url,
                &bridge_cfg.default_model,
                true,
            ) {
                Ok(msg) => {
                    bridge_profile_created = true;
                    state.emit_log(app, "tasks", "stdout", &msg);
                    tracker.update("bridge_profile", SetupStepStatus::Done, &msg, Some(100));
                    summary_items.push(SetupSummaryItem {
                        id: "bridge_profile".to_string(),
                        label: "Bridge Connection Profile".to_string(),
                        status: "installed".to_string(),
                        detail: format!("Antigravity Bridge ({base_url})"),
                    });
                }
                Err(e) => {
                    state.emit_log(app, "tasks", "stderr", &format!("Connection profile warning: {e}"));
                    tracker.update("bridge_profile", SetupStepStatus::Error, &e, None);
                    summary_items.push(SetupSummaryItem {
                        id: "bridge_profile".to_string(),
                        label: "Bridge Connection Profile".to_string(),
                        status: "warning".to_string(),
                        detail: e,
                    });
                }
            }
        }
    }

    // 6. Optional: Cloudflared Remote Tunnel binary
    if options.install_cloudflared {
        if check_cancelled(&cancel_rx).is_err() {
            tracker.mark_cancelled("cloudflared");
            return Err("Setup cancelled (SillyTavern core installation was saved).".to_string());
        }

        let (already_cf, _) = is_cloudflared_installed(state);
        if already_cf {
            tracker.update(
                "cloudflared",
                SetupStepStatus::Skipped,
                "cloudflared.exe already installed.",
                Some(100),
            );
            summary_items.push(SetupSummaryItem {
                id: "cloudflared".to_string(),
                label: "Cloudflared".to_string(),
                status: "installed".to_string(),
                detail: "Already present".to_string(),
            });
        } else {
            tracker.update(
                "cloudflared",
                SetupStepStatus::Running,
                "Downloading cloudflared-windows-amd64.exe...",
                Some(20),
            );
            match ensure_cloudflared_cancellable(app, state, Some(&mut cancel_rx), |pct| {
                tracker.update(
                    "cloudflared",
                    SetupStepStatus::Running,
                    &format!("Downloading cloudflared ({pct}%)..."),
                    Some(pct),
                );
            })
            .await
            {
                Ok(path) => {
                    tracker.update(
                        "cloudflared",
                        SetupStepStatus::Done,
                        "cloudflared.exe ready.",
                        Some(100),
                    );
                    summary_items.push(SetupSummaryItem {
                        id: "cloudflared".to_string(),
                        label: "Cloudflared".to_string(),
                        status: "installed".to_string(),
                        detail: path.to_string_lossy().to_string(),
                    });
                }
                Err(e) if e == "SETUP_CANCELLED" => {
                    tracker.mark_cancelled("cloudflared");
                    return Err("Setup cancelled (SillyTavern core installation was saved).".to_string());
                }
                Err(e) => {
                    state.emit_log(app, "tasks", "stderr", &format!("Optional Cloudflared warning: {e}"));
                    tracker.update("cloudflared", SetupStepStatus::Error, &e, None);
                    summary_items.push(SetupSummaryItem {
                        id: "cloudflared".to_string(),
                        label: "Cloudflared".to_string(),
                        status: "warning".to_string(),
                        detail: e,
                    });
                }
            }
        }
    }

    let installation = inspect_installation(state).await;
    let dependencies = check_dependencies(state).await;
    let agy_status = check_agy_status(state).await;
    let (cloudflared_installed, _) = is_cloudflared_installed(state);

    tracker.finish("SillyTavern setup complete.");
    state.emit_log(
        app,
        "tasks",
        "stdout",
        "Guided setup finished. Ready to start SillyTavern from the Dashboard.",
    );

    Ok(SetupResult {
        installation,
        dependencies,
        agy_status,
        cloudflared_installed,
        bridge_profile_created,
        summary_items,
    })
}

/// Installs a single portable dependency (`"node"`, `"git"`, or `"cloudflared"`) without UAC or `winget`.
pub async fn install_portable_dependency(
    app: &AppHandle,
    state: &AppState,
    tool: &str,
) -> Result<DependencyStatus, String> {
    let task_label = match tool {
        "node" => "Installing Portable Node.js LTS",
        "git" => "Installing Portable Git (MinGit)",
        "cloudflared" => "Downloading Cloudflared",
        _ => return Err(format!("Unsupported portable dependency: {tool}")),
    };

    let _guard = state.acquire_task(app, task_label)?;
    let required_major = state
        .st_path()
        .map(|p| read_package_metadata(&p).2)
        .unwrap_or(20);

    match tool {
        "node" => {
            state.emit_log(
                app,
                "tasks",
                "stdout",
                "Downloading official portable Node.js LTS (SHA-256 verified)...",
            );
            install_portable_node(&state.runtimes_dir, required_major, None, |msg, pct| {
                state.emit_task_step(app, task_label, msg, pct);
            })
            .await?;
            let _ = state.refresh_runtime_env(required_major).await;
        }
        "git" => {
            state.emit_log(
                app,
                "tasks",
                "stdout",
                "Downloading official portable Git for Windows (MinGit, SHA-256 verified)...",
            );
            install_portable_git(&state.runtimes_dir, None, |msg, pct| {
                state.emit_task_step(app, task_label, msg, pct);
            })
            .await?;
            let _ = state.refresh_runtime_env(required_major).await;
        }
        "cloudflared" => {
            ensure_cloudflared_cancellable(app, state, None, |pct| {
                state.emit_task_step(
                    app,
                    task_label,
                    &format!("Downloading cloudflared ({pct}%)..."),
                    Some(pct),
                );
            })
            .await?;
        }
        _ => unreachable!(),
    }

    state.emit_log(app, "tasks", "stdout", &format!("{task_label} completed."));
    Ok(check_dependencies(state).await)
}

/// One-click install of any missing/outdated core runtime dependencies (Git & Node.js LTS) as portable builds.
pub async fn install_missing_dependencies(
    app: &AppHandle,
    state: &AppState,
) -> Result<DependencyStatus, String> {
    let task_label = "Installing Missing Dependencies";
    let _guard = state.acquire_task(app, task_label)?;

    let required_major = state
        .st_path()
        .map(|p| read_package_metadata(&p).2)
        .unwrap_or(20);
    let snap = state.refresh_runtime_env(required_major).await;

    if snap.git.source == RuntimeSource::None {
        state.emit_log(
            app,
            "tasks",
            "stdout",
            "Git is missing — downloading official portable MinGit...",
        );
        install_portable_git(&state.runtimes_dir, None, |msg, pct| {
            let scaled = pct.map(|p| p / 2);
            state.emit_task_step(app, task_label, msg, scaled);
        })
        .await?;
    }

    if !snap.node.meets_requirement || snap.npm.bin_path.is_none() {
        state.emit_log(
            app,
            "tasks",
            "stdout",
            "Node.js is missing or outdated — downloading official portable Node.js LTS...",
        );
        install_portable_node(&state.runtimes_dir, required_major, None, |msg, pct| {
            let scaled = pct.map(|p| 50 + (p / 2));
            state.emit_task_step(app, task_label, msg, scaled);
        })
        .await?;
    }

    let _ = state.refresh_runtime_env(required_major).await;
    state.emit_log(app, "tasks", "stdout", "Core runtime dependencies are ready.");
    Ok(check_dependencies(state).await)
}

/// Removes a managed portable runtime (`"node"` or `"git"`) and refreshes runtime detection.
pub async fn remove_portable_dependency(
    app: &AppHandle,
    state: &AppState,
    tool: &str,
) -> Result<DependencyStatus, String> {
    let _guard = state.acquire_task(app, &format!("Removing Portable {tool}"))?;
    remove_portable_runtime(&state.runtimes_dir, tool).await?;
    let required_major = state
        .st_path()
        .map(|p| read_package_metadata(&p).2)
        .unwrap_or(20);
    let _ = state.refresh_runtime_env(required_major).await;
    state.emit_log(
        app,
        "tasks",
        "stdout",
        &format!("Removed managed portable `{tool}` runtime."),
    );
    Ok(check_dependencies(state).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_github_repo_urls_and_rejects_flag_injection() {
        assert_eq!(
            validate_repo_url(None).unwrap(),
            OFFICIAL_SILLYTAVERN_REPO_URL
        );
        assert_eq!(
            validate_repo_url(Some("   ")).unwrap(),
            OFFICIAL_SILLYTAVERN_REPO_URL
        );
        assert_eq!(
            validate_repo_url(Some("https://github.com/MyFork/SillyTavern.git")).unwrap(),
            "https://github.com/MyFork/SillyTavern.git"
        );

        assert!(validate_repo_url(Some("--upload-pack=calc.exe")).is_err());
        assert!(validate_repo_url(Some("http://github.com/SillyTavern/SillyTavern.git")).is_err());
        assert!(validate_repo_url(Some("file:///C:/repo")).is_err());
        assert!(validate_repo_url(Some("https://github.com/SillyTavern/SillyTavern.git --config core.sshCommand=x")).is_err());
        assert!(validate_repo_url(Some("https://localhost/")).is_err());
    }
}
