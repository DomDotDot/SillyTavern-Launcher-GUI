use crate::process::runner::{
    detect_signals, headless_command_with_path, kill_process_tree, npm_program,
    run_quiet_command_with_state, run_streaming_command, strip_ansi, LogSignal,
};
use crate::services::runtime::{install_portable_git, install_portable_node, RuntimeSource};
use crate::services::{bridge, config, ssl};
use crate::settings::is_valid_st_dir;
use crate::state::{AppState, ServerStatus};
use chrono::Local;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;
use tokio::io::{AsyncBufReadExt, BufReader};

#[derive(Debug, Clone, Serialize)]
pub struct InstallationInfo {
    pub configured: bool,
    pub valid: bool,
    pub path: Option<String>,
    pub is_portable: bool,
    pub version: Option<String>,
    pub required_node: String,
    pub required_node_major: u64,
    pub branch: Option<String>,
    pub commit_hash: Option<String>,
    pub has_node_modules: bool,
    pub port: u16,
    pub ssl_enabled: bool,
    pub ssl_cert_exists: bool,
    pub path_warning: Option<String>,
}

/// Parses the minimum major Node.js version from `package.json` `engines.node` (e.g. `">= 20"` -> `20`).
pub fn parse_min_node_major(engines_node: &str) -> u64 {
    let digits: String = engines_node
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse::<u64>().ok().filter(|&v| v > 0).unwrap_or(20)
}

/// Computes a SHA-256 fingerprint of `package-lock.json` (or `package.json` fallback).
pub fn compute_deps_fingerprint(st_dir: &Path) -> Option<String> {
    let target = if st_dir.join("package-lock.json").is_file() {
        st_dir.join("package-lock.json")
    } else if st_dir.join("package.json").is_file() {
        st_dir.join("package.json")
    } else {
        return None;
    };

    let bytes = fs::read(target).ok()?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Some(format!("{:x}", hasher.finalize()))
}

pub fn read_package_metadata(st_dir: &Path) -> (Option<String>, String, u64) {
    let pkg_path = st_dir.join("package.json");
    let Ok(raw) = fs::read_to_string(pkg_path) else {
        return (None, ">= 20".to_string(), 20);
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return (None, ">= 20".to_string(), 20);
    };
    let version = json
        .get("version")
        .and_then(|v| v.as_str())
        .map(ToString::to_string);
    let required_node = json
        .get("engines")
        .and_then(|e| e.get("node"))
        .and_then(|v| v.as_str())
        .unwrap_or(">= 20")
        .to_string();
    let major = parse_min_node_major(&required_node);
    (version, required_node, major)
}

pub async fn inspect_installation(state: &AppState) -> InstallationInfo {
    let st_opt = state.st_path();
    let Some(st_dir) = st_opt else {
        return InstallationInfo {
            configured: false,
            valid: false,
            path: None,
            is_portable: state.is_portable,
            version: None,
            required_node: ">= 20".to_string(),
            required_node_major: 20,
            branch: None,
            commit_hash: None,
            has_node_modules: false,
            port: 8000,
            ssl_enabled: false,
            ssl_cert_exists: false,
            path_warning: None,
        };
    };

    let valid = is_valid_st_dir(&st_dir);
    if !valid {
        let warning = if !st_dir.exists() {
            Some("Configured SillyTavern directory does not exist.".to_string())
        } else {
            Some("Directory does not contain a valid SillyTavern installation (package.json + server.js).".to_string())
        };
        return InstallationInfo {
            configured: true,
            valid: false,
            path: Some(st_dir.to_string_lossy().to_string()),
            is_portable: state.is_portable,
            version: None,
            required_node: ">= 20".to_string(),
            required_node_major: 20,
            branch: None,
            commit_hash: None,
            has_node_modules: false,
            port: 8000,
            ssl_enabled: false,
            ssl_cert_exists: false,
            path_warning: warning,
        };
    }

    let (version, required_node, required_node_major) = read_package_metadata(&st_dir);
    let _ = state.refresh_runtime_env(required_node_major).await;
    let (port, ssl_enabled) = config::read_port_and_ssl(&st_dir);
    let ssl_cert_exists = ssl::get_ssl_status(&st_dir).exists;
    let has_node_modules = st_dir.join("node_modules").is_dir();

    let branch = run_quiet_command_with_state(state, "git", &["branch", "--show-current"], Some(&st_dir))
        .await
        .ok()
        .and_then(|(ok, out, _)| if ok && !out.is_empty() { Some(out) } else { None });

    let commit_hash =
        run_quiet_command_with_state(state, "git", &["rev-parse", "--short", "HEAD"], Some(&st_dir))
            .await
            .ok()
            .and_then(|(ok, out, _)| if ok && !out.is_empty() { Some(out) } else { None });

    let path_warning = if !st_dir.join(".git").exists() {
        Some("This SillyTavern folder is not a Git repository; Git updates and branch switching are unavailable.".to_string())
    } else {
        None
    };

    InstallationInfo {
        configured: true,
        valid: true,
        path: Some(st_dir.to_string_lossy().to_string()),
        is_portable: state.is_portable,
        version,
        required_node,
        required_node_major,
        branch,
        commit_hash,
        has_node_modules,
        port,
        ssl_enabled,
        ssl_cert_exists,
        path_warning,
    }
}

pub async fn parse_node_major_version_with_state(
    state: &AppState,
    required_major: u64,
) -> Result<(String, u64), String> {
    let snap = state.refresh_runtime_env(required_major).await;
    match (snap.node.version, snap.node.major) {
        (Some(ver), Some(maj)) => Ok((ver, maj)),
        _ => Err(
            "Node.js (`node`) was not found. Click Install Portable Node.js in Dashboard or Updates."
                .to_string(),
        ),
    }
}

pub async fn run_npm_install(app: &AppHandle, state: &AppState, st_dir: &Path) -> Result<(), String> {
    state.emit_log(
        app,
        "tasks",
        "stdout",
        "Installing/verifying SillyTavern npm dependencies...",
    );

    let out = run_streaming_command(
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
        Some(st_dir),
        &[("NODE_ENV", "production")],
    )
    .await?;

    if !out.success {
        return Err(format!(
            "npm install failed with exit code {}. Check Console for details.",
            out.exit_code
        ));
    }

    if let Some(hash) = compute_deps_fingerprint(st_dir) {
        let _ = state.update_settings(|s| {
            s.last_npm_lock_hash = Some(hash);
        });
    }
    Ok(())
}

pub async fn run_npm_install_if_needed(
    app: &AppHandle,
    state: &AppState,
    st_dir: &Path,
    force: bool,
) -> Result<(), String> {
    let missing_modules = !st_dir.join("node_modules").is_dir();
    let current_hash = compute_deps_fingerprint(st_dir);
    let stored_hash = state.get_settings().last_npm_lock_hash;
    let hash_changed = current_hash.is_some() && current_hash != stored_hash;

    if force || missing_modules || hash_changed {
        run_npm_install(app, state, st_dir).await?;
    }
    Ok(())
}

pub async fn start_server(
    app: &AppHandle,
    state: &AppState,
    force_npm_install: bool,
) -> Result<(), String> {
    let st_dir = state
        .st_path()
        .ok_or_else(|| "SillyTavern directory is not configured.".to_string())?;
    if !is_valid_st_dir(&st_dir) {
        return Err(format!(
            "Invalid SillyTavern directory: {}",
            st_dir.display()
        ));
    }

    if matches!(
        state.get_server_status(),
        ServerStatus::Starting
            | ServerStatus::InstallingDeps
            | ServerStatus::Running { .. }
            | ServerStatus::Stopping
    ) {
        return Err("SillyTavern is already running or transitioning.".to_string());
    }

    let (_, required_node_str, required_major) = read_package_metadata(&st_dir);
    let (node_ver, node_major) = parse_node_major_version_with_state(state, required_major).await?;
    if node_major < required_major {
        return Err(format!(
            "Node.js {node_ver} is outdated. SillyTavern requires {required_node_str}. Install Portable Node.js LTS in Updates & Git."
        ));
    }

    let needs_npm = force_npm_install
        || !st_dir.join("node_modules").is_dir()
        || compute_deps_fingerprint(&st_dir) != state.get_settings().last_npm_lock_hash;

    if needs_npm {
        state.set_server_status(app, ServerStatus::InstallingDeps);
        if let Err(err) = run_npm_install_if_needed(app, state, &st_dir, force_npm_install).await {
            state.set_server_status(app, ServerStatus::Error { message: err.clone() });
            return Err(err);
        }
    }

    state.set_server_status(app, ServerStatus::Starting);

    // Auto-start Antigravity Bridge non-fatally if configured and agy CLI is installed
    bridge::start_bridge_if_ready(app, state).await;

    let (port, ssl_enabled) = config::read_port_and_ssl(&st_dir);
    let ssl_certs_ok = ssl::get_ssl_status(&st_dir).exists;
    let use_ssl = ssl_enabled && ssl_certs_ok;

    if ssl_enabled && !ssl_certs_ok {
        state.emit_log(
            app,
            "sillytavern",
            "stderr",
            "Warning: SSL is enabled in config.yaml, but certs/cert.pem or privkey.pem was not found. Starting without --ssl.",
        );
    }

    let mut args = vec!["server.js", "--browserLaunchEnabled=false"];
    if use_ssl {
        args.push("--ssl");
    }

    state.emit_log(
        app,
        "sillytavern",
        "stdout",
        &format!(
            "Starting SillyTavern ({}, Node {node_ver}, port {port}{})...",
            st_dir.display(),
            if use_ssl { ", SSL" } else { "" }
        ),
    );

    let path_env = state.effective_path_env();
    let mut cmd = headless_command_with_path("node", path_env.as_deref());
    cmd.args(&args)
        .current_dir(&st_dir)
        .env("NODE_ENV", "production")
        .env("FORCE_COLOR", "1")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .stdin(std::process::Stdio::null());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let msg = format!("Failed to launch node server.js: {e}");
            state.set_server_status(app, ServerStatus::Error { message: msg.clone() });
            return Err(msg);
        }
    };

    let pid = child.id().unwrap_or(0);
    if pid != 0 {
        state.job.assign_pid(pid);
        if let Ok(mut guard) = state.server_pid.lock() {
            *guard = Some(pid);
        }
    }

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let fallback_url = format!("{}://127.0.0.1:{}", if use_ssl { "https" } else { "http" }, port);
    let ready_announced = Arc::new(AtomicBool::new(false));
    let saw_module_error = Arc::new(AtomicBool::new(false));
    let saw_port_error = Arc::new(AtomicBool::new(false));

    let spawn_reader = |stream_opt: Option<Box<dyn tokio::io::AsyncRead + Unpin + Send>>,
                        stream_name: &'static str,
                        app_r: AppHandle,
                        state_r: AppState,
                        ready_flag: Arc<AtomicBool>,
                        mod_err_flag: Arc<AtomicBool>,
                        port_err_flag: Arc<AtomicBool>,
                        fallback_u: String| {
        tokio::spawn(async move {
            let Some(stream) = stream_opt else {
                return;
            };
            let mut reader = BufReader::new(stream);
            let mut buf = Vec::with_capacity(512);
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) => break,
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&buf)
                            .trim_end_matches(['\r', '\n'])
                            .to_string();
                        if line.is_empty() {
                            continue;
                        }
                        state_r.emit_log(&app_r, "sillytavern", stream_name, &line);

                        for sig in detect_signals(&line) {
                            match sig {
                                LogSignal::ListeningUrl(url) => {
                                    if !ready_flag.swap(true, Ordering::SeqCst) {
                                        let started_at = Local::now().format("%H:%M:%S").to_string();
                                        state_r.set_server_status(
                                            &app_r,
                                            ServerStatus::Running {
                                                url: url.clone(),
                                                pid,
                                                started_at,
                                            },
                                        );
                                        if state_r.get_settings().auto_open_browser {
                                            let _ = app_r.opener().open_url(&url, None::<&str>);
                                        }
                                    }
                                }
                                LogSignal::ServerListening => {
                                    let app_fb = app_r.clone();
                                    let state_fb = state_r.clone_arc_state();
                                    let flag_fb = Arc::clone(&ready_flag);
                                    let url_fb = fallback_u.clone();
                                    tokio::spawn(async move {
                                        tokio::time::sleep(std::time::Duration::from_millis(800)).await;
                                        if !flag_fb.swap(true, Ordering::SeqCst)
                                            && matches!(state_fb.get_server_status(), ServerStatus::Starting)
                                        {
                                            let started_at =
                                                Local::now().format("%H:%M:%S").to_string();
                                            state_fb.set_server_status(
                                                &app_fb,
                                                ServerStatus::Running {
                                                    url: url_fb.clone(),
                                                    pid,
                                                    started_at,
                                                },
                                            );
                                            if state_fb.get_settings().auto_open_browser {
                                                let _ = app_fb
                                                    .opener()
                                                    .open_url(&url_fb, None::<&str>);
                                            }
                                        }
                                    });
                                }
                                LogSignal::ModuleNotFound(detail) => {
                                    if !mod_err_flag.swap(true, Ordering::SeqCst)
                                        && state_r.get_settings().auto_repair_prompt
                                    {
                                        state_r.emit_diagnostic_hint(
                                            &app_r,
                                            "module_not_found",
                                            &detail,
                                            Some(port),
                                        );
                                    }
                                }
                                LogSignal::AddressInUse => {
                                    if !port_err_flag.swap(true, Ordering::SeqCst) {
                                        state_r.emit_diagnostic_hint(
                                            &app_r,
                                            "port_in_use",
                                            &strip_ansi(&line),
                                            Some(port),
                                        );
                                    }
                                }
                                LogSignal::TunnelUrl(_) => {}
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
        })
    };

    let out_task = spawn_reader(
        stdout.map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
        "stdout",
        app.clone(),
        state.clone_arc_state(),
        Arc::clone(&ready_announced),
        Arc::clone(&saw_module_error),
        Arc::clone(&saw_port_error),
        fallback_url.clone(),
    );

    let err_task = spawn_reader(
        stderr.map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
        "stderr",
        app.clone(),
        state.clone_arc_state(),
        Arc::clone(&ready_announced),
        Arc::clone(&saw_module_error),
        Arc::clone(&saw_port_error),
        fallback_url,
    );

    let app_wait = app.clone();
    let state_wait = state.clone_arc_state();
    tokio::spawn(async move {
        let exit_res = child.wait().await;
        let _ = out_task.await;
        let _ = err_task.await;

        if let Ok(mut guard) = state_wait.server_pid.lock() {
            if *guard == Some(pid) {
                *guard = None;
            }
        }

        let was_stopping = matches!(state_wait.get_server_status(), ServerStatus::Stopping);
        match exit_res {
            Ok(status) => {
                let code = status.code().unwrap_or(-1);
                state_wait.emit_log(
                    &app_wait,
                    "sillytavern",
                    "stdout",
                    &format!("SillyTavern process exited (code {code})."),
                );
                if was_stopping || status.success() {
                    state_wait.set_server_status(&app_wait, ServerStatus::Stopped);
                } else if saw_port_error.load(Ordering::SeqCst) {
                    state_wait.set_server_status(
                        &app_wait,
                        ServerStatus::Error {
                            message: format!(
                                "Port {port} is already in use. Inspect or free the port in Diagnostics."
                            ),
                        },
                    );
                } else if saw_module_error.load(Ordering::SeqCst) {
                    state_wait.set_server_status(
                        &app_wait,
                        ServerStatus::Error {
                            message: "Missing Node.js module (MODULE_NOT_FOUND). Reinstall node_modules to repair.".to_string(),
                        },
                    );
                } else {
                    state_wait.set_server_status(
                        &app_wait,
                        ServerStatus::Error {
                            message: format!("SillyTavern exited unexpectedly with code {code}."),
                        },
                    );
                }
            }
            Err(e) => {
                state_wait.set_server_status(
                    &app_wait,
                    ServerStatus::Error {
                        message: format!("Failed monitoring SillyTavern process: {e}"),
                    },
                );
            }
        }
    });

    Ok(())
}

pub async fn stop_server(app: &AppHandle, state: &AppState) -> Result<(), String> {
    let pid_opt = state.server_pid.lock().ok().and_then(|g| *g);
    let Some(pid) = pid_opt else {
        state.set_server_status(app, ServerStatus::Stopped);
        return Ok(());
    };

    state.set_server_status(app, ServerStatus::Stopping);
    state.emit_log(
        app,
        "sillytavern",
        "stdout",
        &format!("Stopping SillyTavern (PID {pid})..."),
    );

    kill_process_tree(pid).await?;

    for _ in 0..30 {
        if matches!(
            state.get_server_status(),
            ServerStatus::Stopped | ServerStatus::Error { .. }
        ) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }

    if let Ok(mut guard) = state.server_pid.lock() {
        *guard = None;
    }
    state.set_server_status(app, ServerStatus::Stopped);
    Ok(())
}

pub async fn restart_server(app: &AppHandle, state: &AppState) -> Result<(), String> {
    stop_server(app, state).await?;
    tokio::time::sleep(std::time::Duration::from_millis(350)).await;
    start_server(app, state, false).await
}

pub async fn install_sillytavern(
    app: &AppHandle,
    state: &AppState,
    parent_dir: &str,
    branch: &str,
) -> Result<InstallationInfo, String> {
    let target_parent = PathBuf::from(parent_dir.trim());
    if !target_parent.is_dir() {
        return Err("Selected destination directory does not exist.".to_string());
    }

    let clean_branch = match branch.trim() {
        "staging" => "staging",
        _ => "release",
    };

    let target_st = target_parent.join("SillyTavern");
    if target_st.exists() {
        let has_entries = fs::read_dir(&target_st)
            .map(|mut rd| rd.next().is_some())
            .unwrap_or(true);
        if has_entries {
            return Err(format!(
                "Directory `{}` already exists and is not empty. Choose an empty destination or select the existing SillyTavern folder.",
                target_st.display()
            ));
        }
    }

    let _guard = state.acquire_task(app, "Installing SillyTavern")?;

    // Automatically ensure Git and Node.js >= 20 via portable runtimes if missing
    let snap = state.refresh_runtime_env(20).await;
    if snap.git.source == RuntimeSource::None {
        state.emit_task_step(
            app,
            "Installing SillyTavern",
            "Downloading portable Git (MinGit)...",
            Some(5),
        );
        install_portable_git(&state.runtimes_dir, None, |msg, _| {
            state.emit_task_step(app, "Installing SillyTavern", msg, Some(10));
        })
        .await?;
        let _ = state.refresh_runtime_env(20).await;
    }
    if !snap.node.meets_requirement || snap.npm.bin_path.is_none() {
        state.emit_task_step(
            app,
            "Installing SillyTavern",
            "Downloading portable Node.js LTS...",
            Some(12),
        );
        install_portable_node(&state.runtimes_dir, 20, None, |msg, _| {
            state.emit_task_step(app, "Installing SillyTavern", msg, Some(18));
        })
        .await?;
        let _ = state.refresh_runtime_env(20).await;
    }

    state.emit_task_step(
        app,
        "Installing SillyTavern",
        &format!("Cloning SillyTavern ({clean_branch})..."),
        Some(25),
    );
    state.emit_log(
        app,
        "tasks",
        "stdout",
        &format!(
            "Cloning SillyTavern ({clean_branch}) into {}...",
            target_st.display()
        ),
    );

    let target_st_str = target_st.to_string_lossy().to_string();
    let clone_out = run_streaming_command(
        app,
        state,
        "tasks",
        "git",
        &[
            "clone",
            "--progress",
            "-b",
            clean_branch,
            "https://github.com/SillyTavern/SillyTavern.git",
            &target_st_str,
        ],
        Some(&target_parent),
        &[],
    )
    .await?;

    if !clone_out.success {
        return Err("Git clone failed. Verify Git is installed and internet access is available.".to_string());
    }

    state.emit_task_step(
        app,
        "Installing SillyTavern",
        "Installing npm dependencies...",
        Some(65),
    );
    run_npm_install(app, state, &target_st).await?;

    state.update_settings(|s| {
        s.sillytavern_path = Some(target_st_str);
    })?;

    state.emit_log(
        app,
        "tasks",
        "stdout",
        "SillyTavern installed and configured successfully.",
    );
    Ok(inspect_installation(state).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn parses_engines_node_versions() {
        assert_eq!(parse_min_node_major(">= 20"), 20);
        assert_eq!(parse_min_node_major(">=22.1.0"), 22);
        assert_eq!(parse_min_node_major("^18"), 18);
        assert_eq!(parse_min_node_major("invalid"), 20);
    }

    #[test]
    fn computes_deterministic_deps_fingerprint() {
        let tmp = TempDir::new().unwrap();
        assert_eq!(compute_deps_fingerprint(tmp.path()), None);

        fs::write(tmp.path().join("package.json"), r#"{"name":"sillytavern"}"#).unwrap();
        let fp1 = compute_deps_fingerprint(tmp.path()).unwrap();

        fs::write(tmp.path().join("package-lock.json"), r#"{"lockfileVersion":3}"#).unwrap();
        let fp2 = compute_deps_fingerprint(tmp.path()).unwrap();
        assert_ne!(fp1, fp2);
        assert_eq!(compute_deps_fingerprint(tmp.path()).unwrap(), fp2);
    }
}
