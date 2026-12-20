use crate::process::runner::{
    kill_process_tree, npm_program, run_quiet_command, run_streaming_command,
};
use crate::services::sillytavern::{inspect_installation, run_npm_install, stop_server};
use crate::services::updater::{check_dependencies, DependencyStatus};
use crate::state::{AppState, ServerStatus};
use serde::Serialize;
use std::fs;
use sysinfo::{Networks, Pid, ProcessesToUpdate, System};
use tauri::AppHandle;

#[derive(Debug, Clone, Serialize)]
pub struct PortProcessInfo {
    pub port: u16,
    pub in_use: bool,
    pub pid: Option<u32>,
    pub name: Option<String>,
    pub exe_path: Option<String>,
    pub is_sillytavern: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct VpnInfo {
    pub detected: bool,
    pub adapters: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiagnosticsSummary {
    pub os_version: String,
    pub launcher_version: String,
    pub portable_mode: bool,
    pub settings_path: String,
    pub st_path: Option<String>,
    pub st_version: Option<String>,
    pub st_branch: Option<String>,
    pub dependencies: DependencyStatus,
    pub port_status: PortProcessInfo,
    pub vpn: VpnInfo,
    pub report_text: String,
}

/// Parses Windows `netstat -ano -p TCP` output to find the PID listening on `port`.
pub fn parse_listening_pid_from_netstat(output: &str, port: u16) -> Option<u32> {
    let suffix = format!(":{port}");
    for line in output.lines() {
        let trimmed = line.trim();
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() >= 5 && parts[0].eq_ignore_ascii_case("TCP") {
            let local_addr = parts[1];
            let state = parts[3];
            let pid_str = parts[4];
            if state.eq_ignore_ascii_case("LISTENING") && local_addr.ends_with(&suffix) {
                if let Ok(pid) = pid_str.parse::<u32>() {
                    return Some(pid);
                }
            }
        }
    }
    None
}

pub async fn inspect_port(port: u16, current_st_pid: Option<u32>) -> PortProcessInfo {
    let Ok((ok, stdout, _)) =
        run_quiet_command("netstat", &["-ano", "-p", "TCP"], None).await
    else {
        return PortProcessInfo {
            port,
            in_use: false,
            pid: None,
            name: None,
            exe_path: None,
            is_sillytavern: false,
        };
    };

    if !ok {
        return PortProcessInfo {
            port,
            in_use: false,
            pid: None,
            name: None,
            exe_path: None,
            is_sillytavern: false,
        };
    }

    let Some(pid) = parse_listening_pid_from_netstat(&stdout, port) else {
        return PortProcessInfo {
            port,
            in_use: false,
            pid: None,
            name: None,
            exe_path: None,
            is_sillytavern: false,
        };
    };

    let (name, exe_path) = tokio::task::spawn_blocking(move || {
        let mut sys = System::new();
        sys.refresh_processes(ProcessesToUpdate::All, true);
        if let Some(proc_info) = sys.process(Pid::from_u32(pid)) {
            let pname = Some(proc_info.name().to_string_lossy().to_string());
            let pexe = proc_info
                .exe()
                .map(|p| p.to_string_lossy().to_string());
            (pname, pexe)
        } else {
            (None, None)
        }
    })
    .await
    .unwrap_or((None, None));

    PortProcessInfo {
        port,
        in_use: true,
        pid: Some(pid),
        name,
        exe_path,
        is_sillytavern: current_st_pid.is_some_and(|st_pid| st_pid == pid),
    }
}

pub async fn kill_port_process(
    app: &AppHandle,
    state: &AppState,
    pid: u32,
) -> Result<(), String> {
    if pid == std::process::id() {
        return Err("Refusing to terminate the launcher itself.".to_string());
    }
    state.emit_log(
        app,
        "tasks",
        "stdout",
        &format!("Terminating process tree for PID {pid}..."),
    );
    kill_process_tree(pid).await?;
    if state
        .server_pid
        .lock()
        .ok()
        .and_then(|g| *g)
        .is_some_and(|st_pid| st_pid == pid)
    {
        if let Ok(mut g) = state.server_pid.lock() {
            *g = None;
        }
        state.set_server_status(app, ServerStatus::Stopped);
    }
    Ok(())
}

pub async fn reinstall_node_modules(app: &AppHandle, state: &AppState) -> Result<(), String> {
    let st_dir = state
        .st_path()
        .ok_or_else(|| "SillyTavern directory is not configured.".to_string())?;
    let _guard = state.acquire_task(app, "Reinstalling node_modules")?;

    if matches!(
        state.get_server_status(),
        ServerStatus::Running { .. } | ServerStatus::Starting | ServerStatus::InstallingDeps
    ) {
        state.emit_task_step(
            app,
            "Reinstalling node_modules",
            "Stopping SillyTavern...",
            Some(15),
        );
        stop_server(app, state).await?;
    }

    let modules_dir = st_dir.join("node_modules");
    if modules_dir.exists() {
        state.emit_task_step(
            app,
            "Reinstalling node_modules",
            "Removing existing node_modules...",
            Some(35),
        );
        state.emit_log(
            app,
            "tasks",
            "stdout",
            &format!("Removing {}...", modules_dir.display()),
        );
        let dir_to_rm = modules_dir.clone();
        tokio::task::spawn_blocking(move || fs::remove_dir_all(&dir_to_rm))
            .await
            .map_err(|e| format!("Failed joining removal task: {e}"))?
            .map_err(|e| format!("Failed removing node_modules: {e}"))?;
    }

    state.emit_task_step(
        app,
        "Reinstalling node_modules",
        "Running fresh npm install...",
        Some(60),
    );
    run_npm_install(app, state, &st_dir).await?;
    state.emit_log(
        app,
        "tasks",
        "stdout",
        "node_modules reinstalled successfully.",
    );
    Ok(())
}

pub async fn clear_npm_cache(app: &AppHandle, state: &AppState) -> Result<(), String> {
    let _guard = state.acquire_task(app, "Clearing npm cache")?;
    state.emit_log(app, "tasks", "stdout", "Clearing npm cache...");
    let out = run_streaming_command(
        app,
        state,
        "tasks",
        npm_program(),
        &["cache", "clean", "--force"],
        None,
        &[],
    )
    .await?;

    if !out.success {
        return Err(format!("npm cache clean failed (exit code {}).", out.exit_code));
    }
    state.emit_log(app, "tasks", "stdout", "npm cache cleared.");
    Ok(())
}

pub fn detect_vpn() -> VpnInfo {
    const KEYWORDS: [&str; 11] = [
        "wireguard",
        "wintun",
        "openvpn",
        "tap-windows",
        "nordlynx",
        "mullvad",
        "tailscale",
        "proton",
        "cloudflare",
        "zerotier",
        "vpn",
    ];

    let networks = Networks::new_with_refreshed_list();
    let mut adapters = Vec::new();
    for (name, _) in &networks {
        let lower = name.to_ascii_lowercase();
        if KEYWORDS.iter().any(|kw| lower.contains(kw)) {
            adapters.push(name.clone());
        }
    }
    adapters.sort();
    VpnInfo {
        detected: !adapters.is_empty(),
        adapters,
    }
}

pub async fn get_diagnostics_summary(state: &AppState) -> DiagnosticsSummary {
    let install = inspect_installation(state).await;
    let dependencies = check_dependencies(state).await;
    let st_pid = state.server_pid.lock().ok().and_then(|g| *g);
    let port_status = inspect_port(install.port, st_pid).await;
    let vpn = tokio::task::spawn_blocking(detect_vpn)
        .await
        .unwrap_or(VpnInfo {
            detected: false,
            adapters: Vec::new(),
        });

    let os_version = System::long_os_version().unwrap_or_else(|| "Windows".to_string());
    let launcher_version = env!("CARGO_PKG_VERSION").to_string();
    let settings_path = state.settings_path.to_string_lossy().to_string();

    let report_text = format!(
        "SillyTavern Launcher GUI v{launcher_version}\n\
         OS: {os_version}\n\
         Portable Mode: {}\n\
         Settings File: {settings_path}\n\
         Runtimes Dir: {}\n\
         SillyTavern Path: {}\n\
         SillyTavern Version: {}\n\
         SillyTavern Branch: {}\n\
         Node.js: {} ({:?}, Required: {})\n\
         npm: {}\n\
         Git: {} ({:?})\n\
         Cloudflared: {}\n\
         Antigravity CLI: {} (Signed in: {})\n\
         Configured Port: {} (In Use: {}, Process: {})\n\
         VPN Adapters: {}",
        state.is_portable,
        dependencies.runtimes_dir,
        install.path.as_deref().unwrap_or("Not configured"),
        install.version.as_deref().unwrap_or("Unknown"),
        install.branch.as_deref().unwrap_or("Unknown"),
        dependencies.node_version.as_deref().unwrap_or("Not found"),
        dependencies.node_source,
        dependencies.required_node,
        dependencies.npm_version.as_deref().unwrap_or("Not found"),
        dependencies.git_version.as_deref().unwrap_or("Not found"),
        dependencies.git_source,
        if dependencies.cloudflared_installed {
            "Installed"
        } else {
            "Not downloaded"
        },
        if dependencies.agy_installed {
            "Installed"
        } else {
            "Not installed"
        },
        dependencies.agy_signed_in,
        port_status.port,
        port_status.in_use,
        port_status.name.as_deref().unwrap_or("None"),
        if vpn.adapters.is_empty() {
            "None detected".to_string()
        } else {
            vpn.adapters.join(", ")
        }
    );

    DiagnosticsSummary {
        os_version,
        launcher_version,
        portable_mode: state.is_portable,
        settings_path,
        st_path: install.path,
        st_version: install.version,
        st_branch: install.branch,
        dependencies,
        port_status,
        vpn,
        report_text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_listening_pid_from_windows_netstat() {
        let sample = "\
Active Connections\n\
\n\
  Proto  Local Address          Foreign Address        State           PID\n\
  TCP    0.0.0.0:135            0.0.0.0:0              LISTENING       1140\n\
  TCP    127.0.0.1:8000         0.0.0.0:0              LISTENING       24512\n\
  TCP    127.0.0.1:53012        127.0.0.1:8000         ESTABLISHED     9999\n";

        assert_eq!(parse_listening_pid_from_netstat(sample, 8000), Some(24512));
        assert_eq!(parse_listening_pid_from_netstat(sample, 9000), None);
    }
}
