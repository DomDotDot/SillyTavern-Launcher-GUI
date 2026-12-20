use crate::services::backup::{self, BackupEntry};
use crate::services::bridge::{
    self,
    agy::{ensure_rp_workspace, AgyStatus},
    BridgeTestResult,
};
use crate::services::config::{self, StConfigDocument, StVisualConfig};
use crate::services::diagnostics::{self, DiagnosticsSummary, PortProcessInfo};
use crate::services::remote::{self, TailscaleInfo};
use crate::services::setup::{self, SetupOptions, SetupPreflight, SetupResult};
use crate::services::sillytavern::{self, InstallationInfo};
use crate::services::ssl::{self, SslStatus};
use crate::services::updater::{
    self, BranchInfo, DependencyStatus, GuiReleaseInfo, UpdateStatus,
};
use crate::settings::{
    detect_portable_st_path, normalize_st_dir, BridgeEngineMode, LauncherSettings, ReasoningMode,
    ThemeMode,
};
use crate::state::{
    AppState, BridgeRequestRecord, BridgeStatus, LogEntry, ServerStatus, TunnelStatus,
};
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

fn deserialize_double_option<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<String>::deserialize(deserializer).map(Some)
}

#[derive(Debug, Deserialize)]
pub struct SettingsPatch {
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub backup_dir: Option<Option<String>>,
    pub auto_open_browser: Option<bool>,
    pub minimize_to_tray: Option<bool>,
    pub auto_check_updates: Option<bool>,
    pub auto_backup_before_update: Option<bool>,
    pub auto_repair_prompt: Option<bool>,
    pub theme: Option<ThemeMode>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub gui_update_repo: Option<Option<String>>,
}

#[derive(Debug, Deserialize)]
pub struct BridgeSettingsPatch {
    pub auto_start_with_st: Option<bool>,
    pub port: Option<u16>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub api_key: Option<Option<String>>,
    pub engine_mode: Option<BridgeEngineMode>,
    pub sticky_session: Option<bool>,
    pub default_model: Option<String>,
    pub default_effort: Option<String>,
    pub reasoning_mode: Option<ReasoningMode>,
    pub timeout_seconds: Option<u64>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub custom_agent_prompt: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub agy_path_override: Option<Option<String>>,
}

#[derive(Debug, serde::Serialize)]
pub struct AppBootInfo {
    pub app_version: String,
    pub settings: LauncherSettings,
    pub settings_path: String,
    pub is_portable: bool,
    pub backup_dir: String,
    pub server_status: ServerStatus,
    pub tunnel_status: TunnelStatus,
    pub bridge_status: BridgeStatus,
    pub installation: InstallationInfo,
}

#[tauri::command]
pub async fn get_boot_info(state: State<'_, AppState>) -> Result<AppBootInfo, String> {
    let installation = sillytavern::inspect_installation(&state).await;
    Ok(AppBootInfo {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        settings: state.get_settings(),
        settings_path: state.settings_path.to_string_lossy().to_string(),
        is_portable: state.is_portable,
        backup_dir: state.backup_dir().to_string_lossy().to_string(),
        server_status: state.get_server_status(),
        tunnel_status: state.get_tunnel_status(),
        bridge_status: state.get_bridge_status(),
        installation,
    })
}

#[tauri::command]
pub async fn update_settings(
    state: State<'_, AppState>,
    patch: SettingsPatch,
) -> Result<LauncherSettings, String> {
    state.update_settings(|s| {
        if let Some(bd) = patch.backup_dir {
            s.backup_dir = bd.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        }
        if let Some(v) = patch.auto_open_browser {
            s.auto_open_browser = v;
        }
        if let Some(v) = patch.minimize_to_tray {
            s.minimize_to_tray = v;
        }
        if let Some(v) = patch.auto_check_updates {
            s.auto_check_updates = v;
        }
        if let Some(v) = patch.auto_backup_before_update {
            s.auto_backup_before_update = v;
        }
        if let Some(v) = patch.auto_repair_prompt {
            s.auto_repair_prompt = v;
        }
        if let Some(v) = patch.theme {
            s.theme = v;
        }
        if let Some(repo) = patch.gui_update_repo {
            s.gui_update_repo = repo.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        }
    })
}

#[tauri::command]
pub async fn set_sillytavern_path(
    state: State<'_, AppState>,
    chosen_path: String,
) -> Result<InstallationInfo, String> {
    let raw = PathBuf::from(chosen_path.trim());
    let resolved = normalize_st_dir(&raw).ok_or_else(|| {
        "Selected folder is not a valid SillyTavern installation (package.json with name 'sillytavern' and server.js were not found).".to_string()
    })?;

    state.update_settings(|s| {
        s.sillytavern_path = Some(resolved.to_string_lossy().to_string());
        s.last_npm_lock_hash = None;
    })?;

    Ok(sillytavern::inspect_installation(&state).await)
}

#[tauri::command]
pub async fn reset_sillytavern_path(
    state: State<'_, AppState>,
) -> Result<InstallationInfo, String> {
    let portable = state
        .exe_dir
        .as_deref()
        .and_then(detect_portable_st_path)
        .map(|p| p.to_string_lossy().to_string());

    state.update_settings(|s| {
        s.sillytavern_path = portable;
        s.last_npm_lock_hash = None;
    })?;

    Ok(sillytavern::inspect_installation(&state).await)
}

#[tauri::command]
pub async fn inspect_installation(state: State<'_, AppState>) -> Result<InstallationInfo, String> {
    Ok(sillytavern::inspect_installation(&state).await)
}

#[tauri::command]
pub async fn install_sillytavern(
    app: AppHandle,
    state: State<'_, AppState>,
    parent_dir: String,
    branch: String,
) -> Result<InstallationInfo, String> {
    sillytavern::install_sillytavern(&app, &state, &parent_dir, &branch).await
}

#[tauri::command]
pub async fn start_server(
    app: AppHandle,
    state: State<'_, AppState>,
    force_npm_install: Option<bool>,
) -> Result<(), String> {
    sillytavern::start_server(&app, &state, force_npm_install.unwrap_or(false)).await
}

#[tauri::command]
pub async fn stop_server(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    sillytavern::stop_server(&app, &state).await
}

#[tauri::command]
pub async fn restart_server(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    sillytavern::restart_server(&app, &state).await
}

#[tauri::command]
pub async fn open_st_in_browser(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    match state.get_server_status() {
        ServerStatus::Running { url, .. } => app
            .opener()
            .open_url(url, None::<&str>)
            .map_err(|e| format!("Failed opening browser: {e}")),
        _ => Err("SillyTavern is not currently running.".to_string()),
    }
}

#[tauri::command]
pub async fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://") && !trimmed.starts_with("http://") {
        return Err("Only http:// and https:// URLs can be opened.".to_string());
    }
    app.opener()
        .open_url(trimmed, None::<&str>)
        .map_err(|e| format!("Failed opening URL: {e}"))
}

#[tauri::command]
pub async fn open_folder_path(app: AppHandle, path: String) -> Result<(), String> {
    let target = PathBuf::from(path.trim());
    if !target.exists() {
        return Err(format!("Path does not exist: {}", target.display()));
    }
    app.opener()
        .open_path(target.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| format!("Failed opening folder: {e}"))
}

#[tauri::command]
pub async fn get_console_logs(state: State<'_, AppState>) -> Result<Vec<LogEntry>, String> {
    Ok(state.get_logs())
}

#[tauri::command]
pub async fn clear_console_logs(state: State<'_, AppState>) -> Result<(), String> {
    state.clear_logs();
    Ok(())
}

#[tauri::command]
pub async fn check_st_updates(state: State<'_, AppState>) -> Result<UpdateStatus, String> {
    let st_dir = state
        .st_path()
        .ok_or_else(|| "SillyTavern directory is not configured.".to_string())?;
    updater::check_st_updates(&state, &st_dir).await
}

#[tauri::command]
pub async fn update_sillytavern(
    app: AppHandle,
    state: State<'_, AppState>,
    start_after: bool,
) -> Result<UpdateStatus, String> {
    updater::update_sillytavern(&app, &state, start_after).await
}

#[tauri::command]
pub async fn list_branches(state: State<'_, AppState>) -> Result<BranchInfo, String> {
    let st_dir = state
        .st_path()
        .ok_or_else(|| "SillyTavern directory is not configured.".to_string())?;
    updater::list_branches(&state, &st_dir).await
}

#[tauri::command]
pub async fn switch_branch(
    app: AppHandle,
    state: State<'_, AppState>,
    branch: String,
    stash_if_dirty: bool,
) -> Result<UpdateStatus, String> {
    updater::switch_branch(&app, &state, &branch, stash_if_dirty).await
}

#[tauri::command]
pub async fn resolve_git_conflicts(
    app: AppHandle,
    state: State<'_, AppState>,
    mode: String,
) -> Result<UpdateStatus, String> {
    updater::resolve_git_conflicts(&app, &state, &mode).await
}

#[tauri::command]
pub async fn check_dependencies(state: State<'_, AppState>) -> Result<DependencyStatus, String> {
    Ok(updater::check_dependencies(&state).await)
}

#[tauri::command]
pub async fn install_or_upgrade_dependency(
    app: AppHandle,
    state: State<'_, AppState>,
    tool: String,
) -> Result<DependencyStatus, String> {
    updater::install_or_upgrade_dependency(&app, &state, &tool).await
}

#[tauri::command]
pub async fn check_gui_release(repo: String) -> Result<GuiReleaseInfo, String> {
    updater::check_gui_release(&repo).await
}

#[tauri::command]
pub async fn start_tunnel(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    remote::start_tunnel(&app, &state).await
}

#[tauri::command]
pub async fn stop_tunnel(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    remote::stop_tunnel(&app, &state).await
}

#[tauri::command]
pub async fn get_tailscale_status(state: State<'_, AppState>) -> Result<TailscaleInfo, String> {
    let st_dir = state.st_path();
    Ok(remote::get_tailscale_status(st_dir.as_deref()).await)
}

#[tauri::command]
pub async fn load_config(state: State<'_, AppState>) -> Result<StConfigDocument, String> {
    let st_dir = state
        .st_path()
        .ok_or_else(|| "SillyTavern directory is not configured.".to_string())?;
    config::load_config(&st_dir)
}

#[tauri::command]
pub async fn save_visual_config(
    state: State<'_, AppState>,
    visual: StVisualConfig,
) -> Result<StConfigDocument, String> {
    let st_dir = state
        .st_path()
        .ok_or_else(|| "SillyTavern directory is not configured.".to_string())?;
    config::save_visual_config(&st_dir, &visual)
}

#[tauri::command]
pub async fn save_raw_config(
    state: State<'_, AppState>,
    raw_yaml: String,
) -> Result<StConfigDocument, String> {
    let st_dir = state
        .st_path()
        .ok_or_else(|| "SillyTavern directory is not configured.".to_string())?;
    config::save_raw_config(&st_dir, &raw_yaml)
}

#[tauri::command]
pub async fn get_ssl_status(state: State<'_, AppState>) -> Result<SslStatus, String> {
    let st_dir = state
        .st_path()
        .ok_or_else(|| "SillyTavern directory is not configured.".to_string())?;
    Ok(ssl::get_ssl_status(&st_dir))
}

#[tauri::command]
pub async fn generate_ssl_cert(state: State<'_, AppState>) -> Result<SslStatus, String> {
    let st_dir = state
        .st_path()
        .ok_or_else(|| "SillyTavern directory is not configured.".to_string())?;
    ssl::generate_ssl_cert(&st_dir)
}

#[tauri::command]
pub async fn delete_ssl_cert(state: State<'_, AppState>) -> Result<SslStatus, String> {
    let st_dir = state
        .st_path()
        .ok_or_else(|| "SillyTavern directory is not configured.".to_string())?;
    ssl::delete_ssl_cert(&st_dir)
}

#[tauri::command]
pub async fn list_user_accounts(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let st_dir = state
        .st_path()
        .ok_or_else(|| "SillyTavern directory is not configured.".to_string())?;
    Ok(backup::list_user_accounts(&st_dir))
}

#[tauri::command]
pub async fn list_backups(state: State<'_, AppState>) -> Result<Vec<BackupEntry>, String> {
    let dir = state.backup_dir();
    Ok(backup::list_backups(&dir))
}

#[tauri::command]
pub async fn create_backup(
    app: AppHandle,
    state: State<'_, AppState>,
    account: String,
    custom_name: Option<String>,
) -> Result<BackupEntry, String> {
    backup::create_backup(&app, &state, &account, custom_name).await
}

#[tauri::command]
pub async fn restore_backup(
    app: AppHandle,
    state: State<'_, AppState>,
    filename: String,
    target_account: String,
) -> Result<(), String> {
    backup::restore_backup(&app, &state, &filename, &target_account).await
}

#[tauri::command]
pub async fn delete_backup(state: State<'_, AppState>, filename: String) -> Result<(), String> {
    let dir = state.backup_dir();
    backup::delete_backup(&dir, &filename)
}

#[tauri::command]
pub async fn open_backups_folder(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let dir = state.backup_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed creating backups folder: {e}"))?;
    app.opener()
        .open_path(dir.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| format!("Failed opening backups folder: {e}"))
}

#[tauri::command]
pub async fn inspect_port(
    state: State<'_, AppState>,
    port: u16,
) -> Result<PortProcessInfo, String> {
    let st_pid = state.server_pid.lock().ok().and_then(|g| *g);
    Ok(diagnostics::inspect_port(port, st_pid).await)
}

#[tauri::command]
pub async fn kill_port_process(
    app: AppHandle,
    state: State<'_, AppState>,
    pid: u32,
) -> Result<(), String> {
    diagnostics::kill_port_process(&app, &state, pid).await
}

#[tauri::command]
pub async fn reinstall_node_modules(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    diagnostics::reinstall_node_modules(&app, &state).await
}

#[tauri::command]
pub async fn clear_npm_cache(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    diagnostics::clear_npm_cache(&app, &state).await
}

#[tauri::command]
pub async fn get_diagnostics_summary(
    state: State<'_, AppState>,
) -> Result<DiagnosticsSummary, String> {
    Ok(diagnostics::get_diagnostics_summary(&state).await)
}

#[tauri::command]
pub async fn update_bridge_settings(
    state: State<'_, AppState>,
    patch: BridgeSettingsPatch,
) -> Result<LauncherSettings, String> {
    if let Some(p) = patch.port {
        if p == 0 {
            return Err("Bridge port must be between 1 and 65535.".to_string());
        }
    }

    let updated = state.update_settings(|s| {
        if let Some(v) = patch.auto_start_with_st {
            s.bridge.auto_start_with_st = v;
        }
        if let Some(v) = patch.port {
            s.bridge.port = v;
        }
        if let Some(v) = patch.api_key {
            s.bridge.api_key = v.map(|x| x.trim().to_string()).filter(|x| !x.is_empty());
        }
        if let Some(v) = patch.engine_mode {
            s.bridge.engine_mode = v;
        }
        if let Some(v) = patch.sticky_session {
            s.bridge.sticky_session = v;
        }
        if let Some(v) = patch.default_model {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                s.bridge.default_model = trimmed.to_string();
            }
        }
        if let Some(v) = patch.default_effort {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                s.bridge.default_effort = trimmed.to_string();
            }
        }
        if let Some(v) = patch.reasoning_mode {
            s.bridge.reasoning_mode = v;
        }
        if let Some(v) = patch.timeout_seconds {
            s.bridge.timeout_seconds = v.clamp(15, 900);
        }
        if let Some(v) = patch.custom_agent_prompt {
            s.bridge.custom_agent_prompt = v
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty());
        }
        if let Some(v) = patch.agy_path_override {
            s.bridge.agy_path_override = v
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty());
        }
    })?;

    ensure_rp_workspace(
        &state.settings_path,
        updated.bridge.custom_agent_prompt.as_deref(),
    )?;

    Ok(updated)
}

#[tauri::command]
pub async fn get_agy_status(state: State<'_, AppState>) -> Result<AgyStatus, String> {
    Ok(bridge::refresh_agy_status(&state).await)
}

#[tauri::command]
pub async fn install_agy_cli(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AgyStatus, String> {
    bridge::agy::install_agy_cli(&app, &state).await
}

#[tauri::command]
pub async fn login_agy_cli(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AgyStatus, String> {
    bridge::agy::login_agy_cli(&app, &state).await
}

#[tauri::command]
pub async fn start_bridge(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<BridgeStatus, String> {
    bridge::start_bridge(&app, &state).await
}

#[tauri::command]
pub async fn stop_bridge(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    bridge::stop_bridge(&app, &state).await
}

#[tauri::command]
pub async fn test_bridge_completion(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<BridgeTestResult, String> {
    bridge::test_bridge_completion(&app, &state).await
}

#[tauri::command]
pub async fn cancel_bridge_generation(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    bridge::cancel_active_generation(&app, &state)
}

#[tauri::command]
pub async fn get_bridge_requests(
    state: State<'_, AppState>,
) -> Result<Vec<BridgeRequestRecord>, String> {
    Ok(state.get_bridge_requests())
}

#[tauri::command]
pub async fn clear_bridge_requests(state: State<'_, AppState>) -> Result<(), String> {
    state.clear_bridge_requests();
    Ok(())
}

#[tauri::command]
pub async fn add_st_connection_profile(
    state: State<'_, AppState>,
    account: String,
) -> Result<String, String> {
    bridge::add_st_connection_profile(&state, &account).await
}

#[tauri::command]
pub async fn get_setup_preflight(state: State<'_, AppState>) -> Result<SetupPreflight, String> {
    Ok(setup::get_setup_preflight(&state).await)
}

#[tauri::command]
pub async fn run_guided_setup(
    app: AppHandle,
    state: State<'_, AppState>,
    options: SetupOptions,
) -> Result<SetupResult, String> {
    setup::run_guided_setup(&app, &state, options).await
}

#[tauri::command]
pub async fn cancel_guided_setup(state: State<'_, AppState>) -> Result<(), String> {
    state.cancel_active_setup();
    Ok(())
}

#[tauri::command]
pub async fn install_portable_dependency(
    app: AppHandle,
    state: State<'_, AppState>,
    tool: String,
) -> Result<DependencyStatus, String> {
    setup::install_portable_dependency(&app, &state, &tool).await
}

#[tauri::command]
pub async fn install_missing_dependencies(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<DependencyStatus, String> {
    setup::install_missing_dependencies(&app, &state).await
}

#[tauri::command]
pub async fn remove_portable_runtime(
    app: AppHandle,
    state: State<'_, AppState>,
    tool: String,
) -> Result<DependencyStatus, String> {
    setup::remove_portable_dependency(&app, &state, &tool).await
}

#[tauri::command]
pub async fn quit_application(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    state.is_quitting.store(true, Ordering::SeqCst);
    state.shutdown_children_sync();
    app.exit(0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_patch_distinguishes_omitted_vs_explicit_null() {
        let omitted: SettingsPatch = serde_json::from_str("{}").unwrap();
        assert_eq!(omitted.backup_dir, None);
        assert_eq!(omitted.gui_update_repo, None);

        let cleared: SettingsPatch =
            serde_json::from_str(r#"{"backup_dir": null, "gui_update_repo": null}"#).unwrap();
        assert_eq!(cleared.backup_dir, Some(None));
        assert_eq!(cleared.gui_update_repo, Some(None));

        let set_val: SettingsPatch =
            serde_json::from_str(r#"{"backup_dir": "C:\\Backups"}"#).unwrap();
        assert_eq!(
            set_val.backup_dir,
            Some(Some("C:\\Backups".to_string()))
        );
    }
}
