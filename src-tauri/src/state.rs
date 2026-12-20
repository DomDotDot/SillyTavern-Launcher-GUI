use crate::process::job::JobObject;
use crate::process::runner::kill_process_tree_sync;
use crate::services::runtime::{
    build_effective_path, resolve_runtime_snapshot, resolve_runtimes_dir, RuntimeSnapshot,
};
use crate::settings::{
    load_or_init_settings, resolve_backup_dir, resolve_effective_st_path, save_settings_to_disk,
    LauncherSettings,
};
use chrono::Local;
use serde::Serialize;
use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use tauri::menu::MenuItem;
use tauri::{AppHandle, Emitter, Wry};
use tokio::sync::{oneshot, watch};

const MAX_LOG_ENTRIES: usize = 2000;
const MAX_BRIDGE_REQUEST_HISTORY: usize = 50;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ServerStatus {
    Stopped,
    InstallingDeps,
    Starting,
    Running {
        url: String,
        pid: u32,
        started_at: String,
    },
    Stopping,
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum TunnelStatus {
    Stopped,
    Downloading { progress: u8 },
    Starting,
    Running { url: String, pid: u32 },
    Error { message: String },
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum BridgeStatus {
    Stopped,
    Starting,
    Running {
        base_url: String,
        port: u16,
        engine: String,
        active_requests: u32,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct BridgeRequestRecord {
    pub id: String,
    pub timestamp: String,
    pub model: String,
    pub effort: String,
    pub engine: String,
    pub sticky_reused: bool,
    pub status: String,
    pub duration_ms: u64,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub thinking_tokens: Option<u64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogEntry {
    pub id: u64,
    pub timestamp: String,
    pub source: String,
    pub stream: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskProgress {
    pub task: String,
    pub step: String,
    pub percent: Option<u8>,
    pub done: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiagnosticHint {
    pub kind: String,
    pub message: String,
    pub port: Option<u16>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SetupStepStatus {
    Pending,
    Running,
    Done,
    Skipped,
    Error,
    Cancelled,
}

#[derive(Debug, Clone, Serialize)]
pub struct SetupStepInfo {
    pub id: String,
    pub label: String,
    pub status: SetupStepStatus,
    pub detail: String,
    pub percent: Option<u8>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SetupProgressEvent {
    pub active: bool,
    pub current_step: String,
    pub overall_percent: u8,
    pub detail: String,
    pub steps: Vec<SetupStepInfo>,
}

pub struct TrayMenuRefs {
    pub status_item: MenuItem<Wry>,
    pub open_browser_item: MenuItem<Wry>,
    pub start_item: MenuItem<Wry>,
    pub stop_item: MenuItem<Wry>,
    pub restart_item: MenuItem<Wry>,
    pub bridge_item: MenuItem<Wry>,
    pub tunnel_item: MenuItem<Wry>,
}

pub struct TaskGuard {
    lock: Arc<Mutex<Option<String>>>,
    app: AppHandle,
    task_name: String,
}

impl Drop for TaskGuard {
    fn drop(&mut self) {
        if let Ok(mut active) = self.lock.lock() {
            *active = None;
        }
        let _ = self.app.emit(
            "task-progress",
            TaskProgress {
                task: self.task_name.clone(),
                step: "Completed".to_string(),
                percent: Some(100),
                done: true,
            },
        );
    }
}

/// Shared application state wrapped in `Arc` for safe use across Tauri commands, async tasks, and tray callbacks.
pub struct AppStateInner {
    pub settings: RwLock<LauncherSettings>,
    pub settings_path: PathBuf,
    pub runtimes_dir: PathBuf,
    pub runtime_path_env: RwLock<Option<OsString>>,
    pub is_portable: bool,
    pub exe_dir: Option<PathBuf>,
    pub server_status: RwLock<ServerStatus>,
    pub server_pid: Mutex<Option<u32>>,
    pub tunnel_status: RwLock<TunnelStatus>,
    pub tunnel_pid: Mutex<Option<u32>>,
    pub bridge_status: RwLock<BridgeStatus>,
    pub bridge_shutdown_tx: Mutex<Option<oneshot::Sender<()>>>,
    pub bridge_child_pids: Mutex<Vec<u32>>,
    pub bridge_active_requests: AtomicU32,
    pub bridge_cancel_tx: Mutex<Option<watch::Sender<bool>>>,
    pub bridge_requests: Mutex<VecDeque<BridgeRequestRecord>>,
    pub setup_cancel_tx: Mutex<Option<watch::Sender<bool>>>,
    pub setup_child_pid: Mutex<Option<u32>>,
    pub active_task: Arc<Mutex<Option<String>>>,
    pub logs: Mutex<VecDeque<LogEntry>>,
    pub next_log_id: AtomicU64,
    pub job: JobObject,
    pub is_quitting: AtomicBool,
    pub tray_refs: Mutex<Option<TrayMenuRefs>>,
}

#[derive(Clone)]
pub struct AppState(pub Arc<AppStateInner>);

impl std::ops::Deref for AppState {
    type Target = AppStateInner;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl AppState {
    pub fn initialize() -> Self {
        let (settings, settings_path, is_portable) = load_or_init_settings();
        let runtimes_dir = resolve_runtimes_dir(&settings_path, is_portable);
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()));

        Self(Arc::new(AppStateInner {
            settings: RwLock::new(settings),
            settings_path,
            runtimes_dir,
            runtime_path_env: RwLock::new(None),
            is_portable,
            exe_dir,
            server_status: RwLock::new(ServerStatus::Stopped),
            server_pid: Mutex::new(None),
            tunnel_status: RwLock::new(TunnelStatus::Stopped),
            tunnel_pid: Mutex::new(None),
            bridge_status: RwLock::new(BridgeStatus::Stopped),
            bridge_shutdown_tx: Mutex::new(None),
            bridge_child_pids: Mutex::new(Vec::new()),
            bridge_active_requests: AtomicU32::new(0),
            bridge_cancel_tx: Mutex::new(None),
            bridge_requests: Mutex::new(VecDeque::with_capacity(MAX_BRIDGE_REQUEST_HISTORY)),
            setup_cancel_tx: Mutex::new(None),
            setup_child_pid: Mutex::new(None),
            active_task: Arc::new(Mutex::new(None)),
            logs: Mutex::new(VecDeque::with_capacity(MAX_LOG_ENTRIES)),
            next_log_id: AtomicU64::new(1),
            job: JobObject::new(),
            is_quitting: AtomicBool::new(false),
            tray_refs: Mutex::new(None),
        }))
    }

    #[cfg(test)]
    pub fn initialize_for_test(settings_path: PathBuf) -> Self {
        let runtimes_dir = settings_path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join("runtimes");
        Self(Arc::new(AppStateInner {
            settings: RwLock::new(LauncherSettings::default()),
            settings_path,
            runtimes_dir,
            runtime_path_env: RwLock::new(None),
            is_portable: false,
            exe_dir: None,
            server_status: RwLock::new(ServerStatus::Stopped),
            server_pid: Mutex::new(None),
            tunnel_status: RwLock::new(TunnelStatus::Stopped),
            tunnel_pid: Mutex::new(None),
            bridge_status: RwLock::new(BridgeStatus::Stopped),
            bridge_shutdown_tx: Mutex::new(None),
            bridge_child_pids: Mutex::new(Vec::new()),
            bridge_active_requests: AtomicU32::new(0),
            bridge_cancel_tx: Mutex::new(None),
            bridge_requests: Mutex::new(VecDeque::with_capacity(MAX_BRIDGE_REQUEST_HISTORY)),
            setup_cancel_tx: Mutex::new(None),
            setup_child_pid: Mutex::new(None),
            active_task: Arc::new(Mutex::new(None)),
            logs: Mutex::new(VecDeque::with_capacity(MAX_LOG_ENTRIES)),
            next_log_id: AtomicU64::new(1),
            job: JobObject::new(),
            is_quitting: AtomicBool::new(false),
            tray_refs: Mutex::new(None),
        }))
    }

    pub fn effective_path_env(&self) -> Option<OsString> {
        self.runtime_path_env
            .read()
            .ok()
            .and_then(|g| g.clone())
    }

    pub fn set_effective_path_env(&self, path: Option<OsString>) {
        if let Ok(mut g) = self.runtime_path_env.write() {
            *g = path;
        }
    }

    pub async fn refresh_runtime_env(&self, required_node_major: u64) -> RuntimeSnapshot {
        let snap = resolve_runtime_snapshot(&self.runtimes_dir, required_node_major).await;
        let base_path = std::env::var_os("PATH");
        let effective = build_effective_path(&snap, base_path.as_deref());
        self.set_effective_path_env(effective);
        snap
    }

    pub fn emit_setup_progress(&self, app: &AppHandle, event: SetupProgressEvent) {
        let _ = app.emit("setup-progress", event);
    }

    pub fn cancel_active_setup(&self) {
        if let Ok(guard) = self.setup_cancel_tx.lock() {
            if let Some(tx) = guard.as_ref() {
                let _ = tx.send(true);
            }
        }
        if let Ok(mut pid_guard) = self.setup_child_pid.lock() {
            if let Some(pid) = pid_guard.take() {
                kill_process_tree_sync(pid);
            }
        }
    }

    pub fn clone_arc_state(&self) -> Self {
        Self(Arc::clone(&self.0))
    }

    pub fn get_settings(&self) -> LauncherSettings {
        self.settings
            .read()
            .map(|s| s.clone())
            .unwrap_or_default()
    }

    pub fn update_settings<F>(&self, updater: F) -> Result<LauncherSettings, String>
    where
        F: FnOnce(&mut LauncherSettings),
    {
        let updated = {
            let mut guard = self
                .settings
                .write()
                .map_err(|_| "Settings lock poisoned".to_string())?;
            updater(&mut guard);
            guard.clone()
        };
        save_settings_to_disk(&self.settings_path, &updated)?;
        Ok(updated)
    }

    pub fn st_path(&self) -> Option<PathBuf> {
        let settings = self.get_settings();
        resolve_effective_st_path(&settings, self.exe_dir.as_deref())
    }

    pub fn backup_dir(&self) -> PathBuf {
        let settings = self.get_settings();
        let st = self.st_path();
        resolve_backup_dir(&settings, st.as_deref(), &self.settings_path)
    }

    pub fn acquire_task(&self, app: &AppHandle, task_name: &str) -> Result<TaskGuard, String> {
        let mut guard = self
            .active_task
            .lock()
            .map_err(|_| "Task lock poisoned".to_string())?;
        if let Some(current) = guard.as_ref() {
            return Err(format!("Another operation is already in progress: {current}"));
        }
        *guard = Some(task_name.to_string());
        let _ = app.emit(
            "task-progress",
            TaskProgress {
                task: task_name.to_string(),
                step: "Starting...".to_string(),
                percent: Some(0),
                done: false,
            },
        );
        Ok(TaskGuard {
            lock: Arc::clone(&self.active_task),
            app: app.clone(),
            task_name: task_name.to_string(),
        })
    }

    pub fn emit_task_step(&self, app: &AppHandle, task: &str, step: &str, percent: Option<u8>) {
        let _ = app.emit(
            "task-progress",
            TaskProgress {
                task: task.to_string(),
                step: step.to_string(),
                percent,
                done: false,
            },
        );
    }

    pub fn emit_log(&self, app: &AppHandle, source: &str, stream: &str, text: &str) {
        let id = self.next_log_id.fetch_add(1, Ordering::Relaxed);
        let entry = LogEntry {
            id,
            timestamp: Local::now().format("%H:%M:%S").to_string(),
            source: source.to_string(),
            stream: stream.to_string(),
            text: text.to_string(),
        };

        if let Ok(mut logs) = self.logs.lock() {
            if logs.len() >= MAX_LOG_ENTRIES {
                logs.pop_front();
            }
            logs.push_back(entry.clone());
        }

        let _ = app.emit("console-log", entry);
    }

    pub fn get_logs(&self) -> Vec<LogEntry> {
        self.logs
            .lock()
            .map(|l| l.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn clear_logs(&self) {
        if let Ok(mut logs) = self.logs.lock() {
            logs.clear();
        }
    }

    pub fn get_server_status(&self) -> ServerStatus {
        self.server_status
            .read()
            .map(|s| s.clone())
            .unwrap_or(ServerStatus::Stopped)
    }

    pub fn set_server_status(&self, app: &AppHandle, status: ServerStatus) {
        if let Ok(mut guard) = self.server_status.write() {
            *guard = status.clone();
        }
        let _ = app.emit("server-status", status);
        self.refresh_tray_state();
    }

    pub fn get_tunnel_status(&self) -> TunnelStatus {
        self.tunnel_status
            .read()
            .map(|s| s.clone())
            .unwrap_or(TunnelStatus::Stopped)
    }

    pub fn set_tunnel_status(&self, app: &AppHandle, status: TunnelStatus) {
        if let Ok(mut guard) = self.tunnel_status.write() {
            *guard = status.clone();
        }
        let _ = app.emit("tunnel-status", status);
        self.refresh_tray_state();
    }

    pub fn get_bridge_status(&self) -> BridgeStatus {
        self.bridge_status
            .read()
            .map(|s| s.clone())
            .unwrap_or(BridgeStatus::Stopped)
    }

    pub fn set_bridge_status(&self, app: &AppHandle, status: BridgeStatus) {
        if let Ok(mut guard) = self.bridge_status.write() {
            *guard = status.clone();
        }
        let _ = app.emit("bridge-status", status);
        self.refresh_tray_state();
    }

    pub fn register_bridge_child_pid(&self, pid: u32) {
        self.job.assign_pid(pid);
        if let Ok(mut guard) = self.bridge_child_pids.lock() {
            if !guard.contains(&pid) {
                guard.push(pid);
            }
        }
    }

    pub fn unregister_bridge_child_pid(&self, pid: u32) {
        if let Ok(mut guard) = self.bridge_child_pids.lock() {
            guard.retain(|&p| p != pid);
        }
    }

    pub fn update_bridge_active_requests(&self, app: &AppHandle, delta: i32) {
        let next = if delta >= 0 {
            self.bridge_active_requests
                .fetch_add(delta as u32, Ordering::SeqCst)
                .saturating_add(delta as u32)
        } else {
            let sub = (-delta) as u32;
            let mut cur = self.bridge_active_requests.load(Ordering::SeqCst);
            loop {
                let target = cur.saturating_sub(sub);
                match self.bridge_active_requests.compare_exchange(
                    cur,
                    target,
                    Ordering::SeqCst,
                    Ordering::SeqCst,
                ) {
                    Ok(_) => break target,
                    Err(actual) => cur = actual,
                }
            }
        };

        let updated = match self.get_bridge_status() {
            BridgeStatus::Running {
                base_url,
                port,
                engine,
                ..
            } => Some(BridgeStatus::Running {
                base_url,
                port,
                engine,
                active_requests: next,
            }),
            _ => None,
        };
        if let Some(st) = updated {
            self.set_bridge_status(app, st);
        }
    }

    pub fn record_bridge_request(&self, app: &AppHandle, record: BridgeRequestRecord) {
        if let Ok(mut guard) = self.bridge_requests.lock() {
            if guard.len() >= MAX_BRIDGE_REQUEST_HISTORY {
                guard.pop_back();
            }
            guard.push_front(record.clone());
        }
        let _ = app.emit("bridge-request", record);
    }

    pub fn get_bridge_requests(&self) -> Vec<BridgeRequestRecord> {
        self.bridge_requests
            .lock()
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn clear_bridge_requests(&self) {
        if let Ok(mut guard) = self.bridge_requests.lock() {
            guard.clear();
        }
    }

    pub fn emit_diagnostic_hint(
        &self,
        app: &AppHandle,
        kind: &str,
        message: &str,
        port: Option<u16>,
    ) {
        let _ = app.emit(
            "server-diagnostic-hint",
            DiagnosticHint {
                kind: kind.to_string(),
                message: message.to_string(),
                port,
            },
        );
    }

    pub fn is_any_service_active(&self) -> bool {
        let srv_active = matches!(
            self.get_server_status(),
            ServerStatus::InstallingDeps
                | ServerStatus::Starting
                | ServerStatus::Running { .. }
                | ServerStatus::Stopping
        );
        let tun_active = matches!(
            self.get_tunnel_status(),
            TunnelStatus::Downloading { .. }
                | TunnelStatus::Starting
                | TunnelStatus::Running { .. }
        );
        let bridge_active = matches!(
            self.get_bridge_status(),
            BridgeStatus::Starting | BridgeStatus::Running { .. }
        );
        srv_active || tun_active || bridge_active
    }

    pub fn refresh_tray_state(&self) {
        let Ok(guard) = self.tray_refs.lock() else {
            return;
        };
        let Some(refs) = guard.as_ref() else {
            return;
        };

        let srv = self.get_server_status();
        let tun = self.get_tunnel_status();
        let bridge = self.get_bridge_status();

        let (status_label, can_open, can_start, can_stop, can_restart) = match &srv {
            ServerStatus::Stopped => ("SillyTavern: Stopped", false, true, false, false),
            ServerStatus::InstallingDeps => (
                "SillyTavern: Installing Dependencies...",
                false,
                false,
                false,
                false,
            ),
            ServerStatus::Starting => ("SillyTavern: Starting...", false, false, true, false),
            ServerStatus::Running { .. } => ("SillyTavern: Running", true, false, true, true),
            ServerStatus::Stopping => ("SillyTavern: Stopping...", false, false, false, false),
            ServerStatus::Error { .. } => ("SillyTavern: Error", false, true, false, false),
        };

        let bridge_label = match &bridge {
            BridgeStatus::Stopped | BridgeStatus::Error { .. } => {
                "Start Antigravity Bridge".to_string()
            }
            BridgeStatus::Starting => "Starting Antigravity Bridge...".to_string(),
            BridgeStatus::Running { port, .. } => format!("Stop Antigravity Bridge (:{port})"),
        };

        let tunnel_label = match &tun {
            TunnelStatus::Stopped | TunnelStatus::Error { .. } => "Start Remote Tunnel",
            TunnelStatus::Downloading { .. } => "Downloading cloudflared...",
            TunnelStatus::Starting => "Starting Remote Tunnel...",
            TunnelStatus::Running { .. } => "Stop Remote Tunnel",
        };

        let _ = refs.status_item.set_text(status_label);
        let _ = refs.open_browser_item.set_enabled(can_open);
        let _ = refs.start_item.set_enabled(can_start);
        let _ = refs.stop_item.set_enabled(can_stop);
        let _ = refs.restart_item.set_enabled(can_restart);
        let _ = refs.bridge_item.set_text(bridge_label);
        let _ = refs.tunnel_item.set_text(tunnel_label);
    }

    /// Synchronously terminates any active child processes when shutting down the launcher.
    pub fn shutdown_children_sync(&self) {
        self.cancel_active_setup();
        if let Ok(mut tx) = self.bridge_shutdown_tx.lock() {
            if let Some(sender) = tx.take() {
                let _ = sender.send(());
            }
        }
        if let Ok(mut pids) = self.bridge_child_pids.lock() {
            for pid in pids.drain(..) {
                kill_process_tree_sync(pid);
            }
        }
        if let Ok(mut pid_guard) = self.server_pid.lock() {
            if let Some(pid) = pid_guard.take() {
                kill_process_tree_sync(pid);
            }
        }
        if let Ok(mut tun_guard) = self.tunnel_pid.lock() {
            if let Some(pid) = tun_guard.take() {
                kill_process_tree_sync(pid);
            }
        }
    }
}
