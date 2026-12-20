use crate::state::AppState;
use regex::Regex;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tauri::AppHandle;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::watch;

#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Resolves an unqualified executable name against an explicit `PATH` value so Windows `CreateProcessW`
/// locates managed portable binaries (`node.exe`, `npm.cmd`, `git.exe`) before falling back to parent `PATH`.
pub fn resolve_program_in_path(program: &str, path_env: Option<&OsStr>) -> String {
    let p = Path::new(program);
    if p.is_absolute() || program.contains('\\') || program.contains('/') {
        return program.to_string();
    }
    let Some(raw_path) = path_env else {
        return program.to_string();
    };

    let has_ext = p.extension().is_some();
    for dir in std::env::split_paths(raw_path) {
        let direct: PathBuf = dir.join(program);
        if direct.is_file() {
            return direct.to_string_lossy().to_string();
        }
        #[cfg(windows)]
        if !has_ext {
            for ext in ["exe", "cmd", "bat"] {
                let cand = dir.join(format!("{program}.{ext}"));
                if cand.is_file() {
                    return cand.to_string_lossy().to_string();
                }
            }
        }
    }
    program.to_string()
}

/// Creates an async tokio `Command` configured to never spawn a visible console window on Windows.
pub fn headless_command(program: &str) -> Command {
    headless_command_with_path(program, None)
}

/// Creates a headless async `Command` with optional custom `PATH` injection and executable resolution.
pub fn headless_command_with_path(program: &str, path_env: Option<&OsStr>) -> Command {
    let resolved = resolve_program_in_path(program, path_env);
    let mut cmd = Command::new(resolved);
    if let Some(path_val) = path_env {
        cmd.env("PATH", path_val);
    }
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Creates a synchronous `std::process::Command` configured with `CREATE_NO_WINDOW` on Windows.
pub fn headless_std_command(program: &str) -> std::process::Command {
    let mut cmd = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Returns the platform npm executable (`npm.cmd` on Windows, `npm` elsewhere).
pub fn npm_program() -> &'static str {
    if cfg!(windows) {
        "npm.cmd"
    } else {
        "npm"
    }
}

/// Strips ANSI CSI/OSC escape codes and trailing carriage returns from log text.
pub fn strip_ansi(input: &str) -> String {
    static ANSI_RE: OnceLock<Regex> = OnceLock::new();
    let re = ANSI_RE.get_or_init(|| {
        Regex::new(r"\x1B(?:\[[0-9;?]*[ -/]*[@-~]|\][^\x07\x1B]*(?:\x07|\x1B\\))")
            .expect("valid ANSI regex")
    });
    re.replace_all(input, "").replace('\r', "")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogSignal {
    ListeningUrl(String),
    ServerListening,
    ModuleNotFound(String),
    AddressInUse,
    TunnelUrl(String),
}

/// Extracts well-known SillyTavern and Cloudflare Tunnel runtime signals from a raw log line.
pub fn detect_signals(raw_line: &str) -> Vec<LogSignal> {
    static GOTO_RE: OnceLock<Regex> = OnceLock::new();
    static CF_RE: OnceLock<Regex> = OnceLock::new();

    let clean = strip_ansi(raw_line);
    let mut signals = Vec::new();

    let goto_re = GOTO_RE
        .get_or_init(|| Regex::new(r"Go to:\s*(https?://[^\s]+)").expect("valid Go to URL regex"));
    if let Some(cap) = goto_re.captures(&clean) {
        if let Some(url) = cap.get(1) {
            let trimmed = url.as_str().trim_end_matches(['.', ',', ';', ')']);
            signals.push(LogSignal::ListeningUrl(trimmed.to_string()));
        }
    }

    if clean.contains("SillyTavern is listening on") {
        signals.push(LogSignal::ServerListening);
    }

    if clean.contains("Error: Cannot find module") || clean.contains("MODULE_NOT_FOUND") {
        signals.push(LogSignal::ModuleNotFound(clean.trim().to_string()));
    }

    let lower = clean.to_ascii_lowercase();
    if clean.contains("EADDRINUSE")
        || lower.contains("port is already in use")
        || lower.contains("address already in use")
    {
        signals.push(LogSignal::AddressInUse);
    }

    let cf_re = CF_RE.get_or_init(|| {
        Regex::new(r"(https://[a-zA-Z0-9-]+\.trycloudflare\.com)").expect("valid cloudflared regex")
    });
    if let Some(cap) = cf_re.captures(&clean) {
        if let Some(url) = cap.get(1) {
            signals.push(LogSignal::TunnelUrl(url.as_str().to_string()));
        }
    }

    signals
}

#[derive(Debug, Clone)]
pub struct CommandOutput {
    pub success: bool,
    pub exit_code: i32,
    pub combined_text: String,
}

/// Executes a command headlessly and streams its stdout/stderr lines into the GUI console.
/// Automatically injects the launcher's effective runtime `PATH` (managed portable runtimes + refreshed Registry PATH).
pub async fn run_streaming_command(
    app: &AppHandle,
    state: &AppState,
    source: &str,
    program: &str,
    args: &[&str],
    cwd: Option<&Path>,
    envs: &[(&str, &str)],
) -> Result<CommandOutput, String> {
    run_streaming_command_cancellable(app, state, source, program, args, cwd, envs, None).await
}

/// Executes a command headlessly with optional cooperative cancellation (terminating the process tree immediately).
#[allow(clippy::too_many_arguments)]
pub async fn run_streaming_command_cancellable(
    app: &AppHandle,
    state: &AppState,
    source: &str,
    program: &str,
    args: &[&str],
    cwd: Option<&Path>,
    envs: &[(&str, &str)],
    mut cancel_rx: Option<&mut watch::Receiver<bool>>,
) -> Result<CommandOutput, String> {
    if let Some(rx) = cancel_rx.as_deref() {
        if *rx.borrow() {
            return Err("SETUP_CANCELLED".to_string());
        }
    }

    let path_env = state.effective_path_env();
    let mut cmd = headless_command_with_path(program, path_env.as_deref());
    cmd.args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .stdin(std::process::Stdio::null());

    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    for (k, v) in envs {
        cmd.env(k, v);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start `{program}`: {e}"))?;

    let child_pid = child.id();
    if let Some(pid) = child_pid {
        state.job.assign_pid(pid);
        if cancel_rx.is_some() {
            if let Ok(mut guard) = state.setup_child_pid.lock() {
                *guard = Some(pid);
            }
        }
    }

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let app_out = app.clone();
    let state_out = state.clone_arc_state();
    let src_out = source.to_string();
    let out_handle = tokio::spawn(async move {
        let mut collected = String::new();
        if let Some(stream) = stdout {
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
                        if !line.is_empty() {
                            state_out.emit_log(&app_out, &src_out, "stdout", &line);
                            collected.push_str(&strip_ansi(&line));
                            collected.push('\n');
                        }
                    }
                    Err(_) => break,
                }
            }
        }
        collected
    });

    let app_err = app.clone();
    let state_err = state.clone_arc_state();
    let src_err = source.to_string();
    let err_handle = tokio::spawn(async move {
        let mut collected = String::new();
        if let Some(stream) = stderr {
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
                        if !line.is_empty() {
                            state_err.emit_log(&app_err, &src_err, "stderr", &line);
                            collected.push_str(&strip_ansi(&line));
                            collected.push('\n');
                        }
                    }
                    Err(_) => break,
                }
            }
        }
        collected
    });

    let mut cancelled = false;
    let status = if let Some(rx) = cancel_rx.as_deref_mut() {
        tokio::select! {
            res = child.wait() => {
                res.map_err(|e| format!("Failed waiting on `{program}`: {e}"))?
            }
            _ = async {
                loop {
                    if *rx.borrow() {
                        break;
                    }
                    if rx.changed().await.is_err() {
                        std::future::pending::<()>().await;
                    }
                }
            } => {
                cancelled = true;
                if let Some(pid) = child_pid {
                    let _ = kill_process_tree(pid).await;
                } else {
                    let _ = child.kill().await;
                }
                child
                    .wait()
                    .await
                    .map_err(|e| format!("Failed waiting on cancelled `{program}`: {e}"))?
            }
        }
    } else {
        child
            .wait()
            .await
            .map_err(|e| format!("Failed waiting on `{program}`: {e}"))?
    };

    if child_pid.is_some() && cancel_rx.is_some() {
        if let Ok(mut guard) = state.setup_child_pid.lock() {
            if *guard == child_pid {
                *guard = None;
            }
        }
    }

    let out_text = out_handle.await.unwrap_or_default();
    let err_text = err_handle.await.unwrap_or_default();

    if cancelled {
        return Err("SETUP_CANCELLED".to_string());
    }

    let mut combined_text = out_text;
    if !err_text.is_empty() {
        combined_text.push_str(&err_text);
    }

    Ok(CommandOutput {
        success: status.success(),
        exit_code: status.code().unwrap_or(-1),
        combined_text,
    })
}

/// Runs a short-lived silent command and captures trimmed stdout/stderr without emitting to the GUI console.
pub async fn run_quiet_command(
    program: &str,
    args: &[&str],
    cwd: Option<&Path>,
) -> Result<(bool, String, String), String> {
    run_quiet_command_with_path(program, args, cwd, None).await
}

/// Runs a short-lived silent command with the launcher's effective runtime `PATH`.
pub async fn run_quiet_command_with_state(
    state: &AppState,
    program: &str,
    args: &[&str],
    cwd: Option<&Path>,
) -> Result<(bool, String, String), String> {
    let path_env = state.effective_path_env();
    run_quiet_command_with_path(program, args, cwd, path_env.as_deref()).await
}

/// Runs a short-lived silent command with an explicit optional `PATH` override.
pub async fn run_quiet_command_with_path(
    program: &str,
    args: &[&str],
    cwd: Option<&Path>,
    path_env: Option<&OsStr>,
) -> Result<(bool, String, String), String> {
    let mut cmd = headless_command_with_path(program, path_env);
    cmd.args(args).stdin(std::process::Stdio::null());
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let output = cmd
        .output()
        .await
        .map_err(|e| format!("Failed to execute `{program}`: {e}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Ok((output.status.success(), stdout, stderr))
}

/// Terminates a process and all of its descendant child processes cleanly without a console window.
pub async fn kill_process_tree(pid: u32) -> Result<(), String> {
    #[cfg(windows)]
    {
        let pid_str = pid.to_string();
        let output = headless_command("taskkill")
            .args(["/PID", &pid_str, "/T", "/F"])
            .output()
            .await
            .map_err(|e| format!("Failed to run taskkill for PID {pid}: {e}"))?;
        if output.status.success() {
            return Ok(());
        }
        let err = String::from_utf8_lossy(&output.stderr).to_string();
        if err.to_ascii_lowercase().contains("not found") {
            return Ok(());
        }
        Err(format!("taskkill failed for PID {pid}: {}", err.trim()))
    }
    #[cfg(not(windows))]
    {
        let _ = headless_command("kill")
            .args(["-TERM", &pid.to_string()])
            .output()
            .await;
        Ok(())
    }
}

/// Synchronous process tree kill used during final shutdown hooks.
pub fn kill_process_tree_sync(pid: u32) {
    #[cfg(windows)]
    {
        let _ = headless_std_command("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .output();
    }
    #[cfg(not(windows))]
    {
        let _ = headless_std_command("kill")
            .args(["-TERM", &pid.to_string()])
            .output();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_ansi_color_codes_and_carriage_returns() {
        let raw = "\x1b[36mGo to: \x1b[34mhttp://127.0.0.1:8000\x1b[39m to open SillyTavern\r\n";
        let clean = strip_ansi(raw);
        assert_eq!(clean, "Go to: http://127.0.0.1:8000 to open SillyTavern\n");
    }

    #[test]
    fn detects_sillytavern_url_and_errors() {
        let line = "Go to: \x1b[34mhttps://127.0.0.1:8000\x1b[0m to open SillyTavern";
        assert_eq!(
            detect_signals(line),
            vec![LogSignal::ListeningUrl(
                "https://127.0.0.1:8000".to_string()
            )]
        );

        assert_eq!(
            detect_signals("Error: Cannot find module 'express'"),
            vec![LogSignal::ModuleNotFound(
                "Error: Cannot find module 'express'".to_string()
            )]
        );

        assert_eq!(
            detect_signals("Error: listen EADDRINUSE: address already in use 0.0.0.0:8000"),
            vec![LogSignal::AddressInUse]
        );
    }

    #[test]
    fn detects_cloudflare_tunnel_url() {
        let line = "2026-12-20T00:00:00Z INF |  https://gentle-breeze-1234.trycloudflare.com";
        assert_eq!(
            detect_signals(line),
            vec![LogSignal::TunnelUrl(
                "https://gentle-breeze-1234.trycloudflare.com".to_string()
            )]
        );
    }
}
