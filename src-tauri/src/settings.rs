use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const SETTINGS_FILE_NAME: &str = "launcher-settings.json";
pub const DEFAULT_GUI_UPDATE_REPO: &str = "DomDotDot/SillyTavern-Launcher-GUI";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum BridgeEngineMode {
    #[default]
    Hybrid,
    AcpOnly,
    CliOnly,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningMode {
    #[default]
    ReasoningContent,
    ThinkTags,
    Hidden,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BridgeSettings {
    pub auto_start_with_st: bool,
    pub port: u16,
    pub api_key: Option<String>,
    pub engine_mode: BridgeEngineMode,
    pub sticky_session: bool,
    pub default_model: String,
    pub default_effort: String,
    pub reasoning_mode: ReasoningMode,
    pub timeout_seconds: u64,
    pub custom_agent_prompt: Option<String>,
    pub agy_path_override: Option<String>,
}

impl Default for BridgeSettings {
    fn default() -> Self {
        Self {
            auto_start_with_st: true,
            port: 8045,
            api_key: None,
            engine_mode: BridgeEngineMode::Hybrid,
            sticky_session: false,
            default_model: "gemini-4-neon".to_string(),
            default_effort: "medium".to_string(),
            reasoning_mode: ReasoningMode::ReasoningContent,
            timeout_seconds: 180,
            custom_agent_prompt: None,
            agy_path_override: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherSettings {
    pub sillytavern_path: Option<String>,
    pub backup_dir: Option<String>,
    pub auto_open_browser: bool,
    pub minimize_to_tray: bool,
    pub auto_check_updates: bool,
    pub auto_backup_before_update: bool,
    pub auto_repair_prompt: bool,
    pub theme: ThemeMode,
    pub gui_update_repo: Option<String>,
    pub last_npm_lock_hash: Option<String>,
    pub bridge: BridgeSettings,
}

impl Default for LauncherSettings {
    fn default() -> Self {
        Self {
            sillytavern_path: None,
            backup_dir: None,
            auto_open_browser: true,
            minimize_to_tray: true,
            auto_check_updates: true,
            auto_backup_before_update: false,
            auto_repair_prompt: true,
            theme: ThemeMode::System,
            gui_update_repo: Some(DEFAULT_GUI_UPDATE_REPO.to_string()),
            last_npm_lock_hash: None,
            bridge: BridgeSettings::default(),
        }
    }
}

/// Validates whether a directory is a SillyTavern installation (`package.json` name = "sillytavern" and `server.js` exists).
pub fn is_valid_st_dir(path: &Path) -> bool {
    let pkg_path = path.join("package.json");
    let server_path = path.join("server.js");
    if !pkg_path.is_file() || !server_path.is_file() {
        return false;
    }

    let Ok(raw) = fs::read_to_string(&pkg_path) else {
        return false;
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return false;
    };
    json.get("name")
        .and_then(|v| v.as_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("sillytavern"))
}

/// Normalizes a user-selected directory (accepting either `SillyTavern/` directly or its parent `SillyTavern-Launcher/` folder).
pub fn normalize_st_dir(chosen: &Path) -> Option<PathBuf> {
    if is_valid_st_dir(chosen) {
        return Some(chosen.to_path_buf());
    }
    let nested = chosen.join("SillyTavern");
    if is_valid_st_dir(&nested) {
        return Some(nested);
    }
    None
}

/// Searches beside the executable directory for a portable SillyTavern folder.
pub fn detect_portable_st_path(exe_dir: &Path) -> Option<PathBuf> {
    let nested = exe_dir.join("SillyTavern");
    if is_valid_st_dir(&nested) {
        return Some(nested);
    }
    if is_valid_st_dir(exe_dir) {
        return Some(exe_dir.to_path_buf());
    }
    None
}

/// Determines settings file location and whether portable mode is active.
pub fn resolve_settings_location_in(
    exe_dir: Option<&Path>,
    app_data_config_dir: Option<&Path>,
) -> (PathBuf, bool) {
    if let Some(dir) = exe_dir {
        let portable_settings = dir.join(SETTINGS_FILE_NAME);
        if portable_settings.is_file() || detect_portable_st_path(dir).is_some() {
            return (portable_settings, true);
        }
    }

    let base = app_data_config_dir
        .map(|d| d.join("SillyTavern-Launcher-GUI"))
        .or_else(|| exe_dir.map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    (base.join(SETTINGS_FILE_NAME), false)
}

/// Resolves the live executable directory and AppData settings path.
pub fn resolve_settings_location() -> (PathBuf, bool, Option<PathBuf>) {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));
    let app_config_dir = dirs::config_dir();
    let (settings_path, is_portable) =
        resolve_settings_location_in(exe_dir.as_deref(), app_config_dir.as_deref());
    (settings_path, is_portable, exe_dir)
}

/// Loads launcher settings from disk, auto-populating portable SillyTavern path if needed.
pub fn load_or_init_settings() -> (LauncherSettings, PathBuf, bool) {
    let (settings_path, is_portable, exe_dir) = resolve_settings_location();
    let mut settings = if settings_path.is_file() {
        fs::read_to_string(&settings_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<LauncherSettings>(&raw).ok())
            .unwrap_or_default()
    } else {
        LauncherSettings::default()
    };

    if settings.sillytavern_path.is_none() {
        if let Some(dir) = exe_dir.as_deref() {
            if let Some(detected) = detect_portable_st_path(dir) {
                settings.sillytavern_path = Some(detected.to_string_lossy().to_string());
            }
        }
    }

    (settings, settings_path, is_portable)
}

/// Persists launcher settings cleanly to disk.
pub fn save_settings_to_disk(path: &Path, settings: &LauncherSettings) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create settings directory: {e}"))?;
    }
    let json = serde_json::to_string_pretty(settings)
        .map_err(|e| format!("Failed to serialize settings: {e}"))?;
    fs::write(path, json).map_err(|e| format!("Failed to write settings file: {e}"))
}

/// Resolves the backup directory (custom override -> sibling `SillyTavern-backups` -> AppData fallback).
pub fn resolve_backup_dir(
    settings: &LauncherSettings,
    st_path: Option<&Path>,
    settings_path: &Path,
) -> PathBuf {
    if let Some(custom) = settings.backup_dir.as_deref().map(str::trim) {
        if !custom.is_empty() {
            return PathBuf::from(custom);
        }
    }

    if let Some(st) = st_path {
        let base = st.parent().unwrap_or(st);
        return base.join("SillyTavern-backups");
    }

    settings_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("SillyTavern-backups")
}

/// Resolves the effective SillyTavern directory (configured path or portable auto-detected path).
pub fn resolve_effective_st_path(
    settings: &LauncherSettings,
    exe_dir: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(raw) = settings.sillytavern_path.as_deref().map(str::trim) {
        if !raw.is_empty() {
            return Some(PathBuf::from(raw));
        }
    }
    exe_dir.and_then(detect_portable_st_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn create_fake_st(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        fs::write(
            dir.join("package.json"),
            r#"{"name":"sillytavern","version":"1.19.1"}"#,
        )
        .unwrap();
        fs::write(dir.join("server.js"), "// fake").unwrap();
    }

    #[test]
    fn validates_and_normalizes_st_directory() {
        let tmp = TempDir::new().unwrap();
        let launcher_root = tmp.path().join("SillyTavern-Launcher");
        let st_dir = launcher_root.join("SillyTavern");
        create_fake_st(&st_dir);

        assert!(is_valid_st_dir(&st_dir));
        assert!(!is_valid_st_dir(&launcher_root));
        assert_eq!(normalize_st_dir(&launcher_root), Some(st_dir.clone()));
        assert_eq!(normalize_st_dir(&st_dir), Some(st_dir));
        assert_eq!(normalize_st_dir(tmp.path()), None);
    }

    #[test]
    fn detects_portable_vs_appdata_settings_location() {
        let exe_dir = TempDir::new().unwrap();
        let app_data = TempDir::new().unwrap();

        let (path, portable) =
            resolve_settings_location_in(Some(exe_dir.path()), Some(app_data.path()));
        assert!(!portable);
        assert!(path.starts_with(app_data.path()));

        create_fake_st(&exe_dir.path().join("SillyTavern"));
        let (path2, portable2) =
            resolve_settings_location_in(Some(exe_dir.path()), Some(app_data.path()));
        assert!(portable2);
        assert_eq!(path2, exe_dir.path().join(SETTINGS_FILE_NAME));
    }

    #[test]
    fn defaults_include_gui_update_repo() {
        let defaults = LauncherSettings::default();
        assert_eq!(
            defaults.gui_update_repo.as_deref(),
            Some(DEFAULT_GUI_UPDATE_REPO)
        );
    }
}
