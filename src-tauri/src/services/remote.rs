use crate::process::runner::{
    detect_signals, headless_command, kill_process_tree, run_quiet_command, LogSignal,
};
use crate::services::config;
use crate::state::{AppState, TunnelStatus};
use futures_util::StreamExt;
use serde::Serialize;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use tauri::AppHandle;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::watch;

const CLOUDFLARED_DOWNLOAD_URL: &str =
    "https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-windows-amd64.exe";

#[derive(Debug, Clone, Serialize)]
pub struct TailscaleInfo {
    pub installed: bool,
    pub connected: bool,
    pub ipv4_url: Option<String>,
    pub hostname_url: Option<String>,
    pub magic_dns_url: Option<String>,
}

pub fn resolve_cloudflared_bin(state: &AppState) -> PathBuf {
    if let Some(st) = state.st_path() {
        let local_cf = st.join("cloudflared.exe");
        if local_cf.is_file() {
            return local_cf;
        }
    }

    let base = state
        .settings_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("bin");
    base.join("cloudflared.exe")
}

pub fn is_cloudflared_installed(state: &AppState) -> (bool, Option<PathBuf>) {
    let bin = resolve_cloudflared_bin(state);
    if bin.is_file() {
        (true, Some(bin))
    } else {
        (false, None)
    }
}

pub async fn ensure_cloudflared_cancellable<F>(
    app: &AppHandle,
    state: &AppState,
    cancel_rx: Option<&mut watch::Receiver<bool>>,
    on_progress: F,
) -> Result<PathBuf, String>
where
    F: FnMut(u8),
{
    let dest = resolve_cloudflared_bin(state);
    if dest.is_file() {
        return Ok(dest);
    }
    download_cloudflared_with_progress(app, state, &dest, cancel_rx, false, on_progress)
        .await?;
    Ok(dest)
}

async fn download_cloudflared(app: &AppHandle, state: &AppState, dest: &Path) -> Result<(), String> {
    download_cloudflared_with_progress(app, state, dest, None, true, |_| {}).await
}

async fn download_cloudflared_with_progress<F>(
    app: &AppHandle,
    state: &AppState,
    dest: &Path,
    cancel_rx: Option<&mut watch::Receiver<bool>>,
    update_tunnel_status: bool,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(u8),
{
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating bin directory for cloudflared: {e}"))?;
    }

    if update_tunnel_status {
        state.set_tunnel_status(app, TunnelStatus::Downloading { progress: 0 });
    }
    state.emit_log(
        app,
        "tunnel",
        "stdout",
        "Downloading cloudflared-windows-amd64.exe...",
    );

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(180))
        .build()
        .map_err(|e| format!("Failed creating HTTP client: {e}"))?;

    let resp = client
        .get(CLOUDFLARED_DOWNLOAD_URL)
        .header("User-Agent", "SillyTavern-Launcher-GUI")
        .send()
        .await
        .map_err(|e| format!("Failed downloading cloudflared: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "Failed downloading cloudflared: HTTP {}",
            resp.status()
        ));
    }

    let total_len = resp.content_length().unwrap_or(0);
    let temp_path = dest.with_extension("exe.part");
    let mut file = fs::File::create(&temp_path)
        .map_err(|e| format!("Failed creating temporary cloudflared file: {e}"))?;

    let mut downloaded: u64 = 0;
    let mut last_pct: u8 = 0;
    let mut stream = resp.bytes_stream();

    while let Some(chunk_res) = stream.next().await {
        if let Some(rx) = cancel_rx.as_deref() {
            if *rx.borrow() {
                drop(file);
                let _ = fs::remove_file(&temp_path);
                return Err("SETUP_CANCELLED".to_string());
            }
        }
        let chunk = match chunk_res {
            Ok(c) => c,
            Err(e) => {
                drop(file);
                let _ = fs::remove_file(&temp_path);
                return Err(format!("Download interrupted: {e}"));
            }
        };
        file.write_all(&chunk)
            .map_err(|e| format!("Failed writing cloudflared binary: {e}"))?;
        downloaded += chunk.len() as u64;

        if let Some(raw_pct) = (downloaded * 100).checked_div(total_len) {
            let pct = raw_pct.min(99) as u8;
            if pct >= last_pct.saturating_add(5) {
                last_pct = pct;
                if update_tunnel_status {
                    state.set_tunnel_status(app, TunnelStatus::Downloading { progress: pct });
                }
                on_progress(pct);
            }
        }
    }

    file.flush()
        .map_err(|e| format!("Failed flushing cloudflared binary: {e}"))?;
    drop(file);

    if dest.exists() {
        let _ = fs::remove_file(dest);
    }
    fs::rename(&temp_path, dest)
        .map_err(|e| format!("Failed finalizing cloudflared binary: {e}"))?;

    on_progress(100);
    state.emit_log(
        app,
        "tunnel",
        "stdout",
        &format!("Downloaded cloudflared to {}", dest.display()),
    );
    Ok(())
}

pub async fn start_tunnel(app: &AppHandle, state: &AppState) -> Result<(), String> {
    if matches!(
        state.get_tunnel_status(),
        TunnelStatus::Downloading { .. } | TunnelStatus::Starting | TunnelStatus::Running { .. }
    ) {
        return Err("Remote tunnel is already running or starting.".to_string());
    }

    let st_dir = state
        .st_path()
        .ok_or_else(|| "SillyTavern directory is not configured.".to_string())?;

    let bin_path = resolve_cloudflared_bin(state);
    if !bin_path.is_file() {
        if let Err(err) = download_cloudflared(app, state, &bin_path).await {
            state.set_tunnel_status(app, TunnelStatus::Error { message: err.clone() });
            return Err(err);
        }
    }

    state.set_tunnel_status(app, TunnelStatus::Starting);

    let (port, ssl_enabled) = config::read_port_and_ssl(&st_dir);
    let scheme = if ssl_enabled && st_dir.join("certs").join("cert.pem").is_file() {
        "https"
    } else {
        "http"
    };
    let target_url = format!("{scheme}://localhost:{port}");

    state.emit_log(
        app,
        "tunnel",
        "stdout",
        &format!("Starting Cloudflare Tunnel targeting {target_url}..."),
    );

    let mut cmd = headless_command(&bin_path.to_string_lossy());
    let mut args = vec!["tunnel", "--url", &target_url];
    if scheme == "https" {
        args.push("--no-tls-verify");
    }
    cmd.args(&args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .stdin(std::process::Stdio::null());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let msg = format!("Failed starting cloudflared: {e}");
            state.set_tunnel_status(app, TunnelStatus::Error { message: msg.clone() });
            return Err(msg);
        }
    };

    let pid = child.id().unwrap_or(0);
    if pid != 0 {
        state.job.assign_pid(pid);
        if let Ok(mut guard) = state.tunnel_pid.lock() {
            *guard = Some(pid);
        }
    }

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let spawn_reader = |stream_opt: Option<Box<dyn tokio::io::AsyncRead + Unpin + Send>>,
                        stream_name: &'static str,
                        app_r: AppHandle,
                        state_r: AppState| {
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
                        state_r.emit_log(&app_r, "tunnel", stream_name, &line);

                        for sig in detect_signals(&line) {
                            if let LogSignal::TunnelUrl(url) = sig {
                                state_r.set_tunnel_status(
                                    &app_r,
                                    TunnelStatus::Running { url, pid },
                                );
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
    );
    let err_task = spawn_reader(
        stderr.map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
        "stderr",
        app.clone(),
        state.clone_arc_state(),
    );

    let app_wait = app.clone();
    let state_wait = state.clone_arc_state();
    tokio::spawn(async move {
        let exit_res = child.wait().await;
        let _ = out_task.await;
        let _ = err_task.await;

        if let Ok(mut guard) = state_wait.tunnel_pid.lock() {
            if *guard == Some(pid) {
                *guard = None;
            }
        }

        match exit_res {
            Ok(status) if status.success() => {
                state_wait.set_tunnel_status(&app_wait, TunnelStatus::Stopped);
            }
            Ok(status) => {
                if matches!(state_wait.get_tunnel_status(), TunnelStatus::Stopped) {
                    return;
                }
                state_wait.emit_log(
                    &app_wait,
                    "tunnel",
                    "stdout",
                    &format!("Cloudflare Tunnel stopped (exit code {}).", status.code().unwrap_or(-1)),
                );
                state_wait.set_tunnel_status(&app_wait, TunnelStatus::Stopped);
            }
            Err(e) => {
                state_wait.set_tunnel_status(
                    &app_wait,
                    TunnelStatus::Error {
                        message: format!("Tunnel process failed: {e}"),
                    },
                );
            }
        }
    });

    Ok(())
}

pub async fn stop_tunnel(app: &AppHandle, state: &AppState) -> Result<(), String> {
    let pid_opt = state.tunnel_pid.lock().ok().and_then(|g| *g);
    state.set_tunnel_status(app, TunnelStatus::Stopped);

    if let Some(pid) = pid_opt {
        state.emit_log(
            app,
            "tunnel",
            "stdout",
            &format!("Stopping Cloudflare Tunnel (PID {pid})..."),
        );
        kill_process_tree(pid).await?;
        if let Ok(mut guard) = state.tunnel_pid.lock() {
            *guard = None;
        }
    }
    Ok(())
}

pub async fn get_tailscale_status(st_dir: Option<&Path>) -> TailscaleInfo {
    let (port, ssl_enabled) = st_dir
        .map(config::read_port_and_ssl)
        .unwrap_or((8000, false));
    let scheme = if ssl_enabled
        && st_dir.is_some_and(|d| d.join("certs").join("cert.pem").is_file())
    {
        "https"
    } else {
        "http"
    };

    let Ok((ok, stdout, _)) = run_quiet_command("tailscale", &["status", "--json"], None).await
    else {
        return TailscaleInfo {
            installed: false,
            connected: false,
            ipv4_url: None,
            hostname_url: None,
            magic_dns_url: None,
        };
    };

    if !ok || stdout.is_empty() {
        return TailscaleInfo {
            installed: true,
            connected: false,
            ipv4_url: None,
            hostname_url: None,
            magic_dns_url: None,
        };
    }

    let Ok(json) = serde_json::from_str::<serde_json::Value>(&stdout) else {
        return TailscaleInfo {
            installed: true,
            connected: false,
            ipv4_url: None,
            hostname_url: None,
            magic_dns_url: None,
        };
    };

    let backend_state = json
        .get("BackendState")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let self_obj = json.get("Self");

    let ip4 = self_obj
        .and_then(|s| s.get("TailscaleIPs"))
        .and_then(|a| a.get(0))
        .and_then(|v| v.as_str())
        .map(|ip| format!("{scheme}://{ip}:{port}"));

    let host = self_obj
        .and_then(|s| s.get("HostName"))
        .and_then(|v| v.as_str())
        .filter(|h| !h.is_empty())
        .map(|h| format!("{scheme}://{h}:{port}"));

    let magic_dns = self_obj
        .and_then(|s| s.get("DNSName"))
        .and_then(|v| v.as_str())
        .map(|d| d.trim_end_matches('.'))
        .filter(|d| !d.is_empty())
        .map(|d| format!("{scheme}://{d}:{port}"));

    let connected = backend_state.eq_ignore_ascii_case("Running")
        || ip4.is_some()
        || magic_dns.is_some();

    TailscaleInfo {
        installed: true,
        connected,
        ipv4_url: ip4,
        hostname_url: host,
        magic_dns_url: magic_dns,
    }
}
