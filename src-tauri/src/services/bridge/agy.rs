use crate::process::runner::{
    run_quiet_command, run_streaming_command, run_streaming_command_cancellable, strip_ansi,
};
use crate::state::AppState;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tauri::AppHandle;
use tokio::sync::watch;

pub const RP_AGENT_NAME: &str = "sillytavern-rp";

pub const DEFAULT_RP_AGENT_BODY: &str = "\
# Roleplay & Creative Writing Directive

You are acting solely as a conversational roleplay and creative writing model for SillyTavern.
- Follow the system instructions, character cards, world info, and conversation history provided in the prompt faithfully.
- Output only the next in-character assistant reply.
- Do not add coding-assistant commentary, workspace notes, file/tool notices, or meta preambles.
- If a trailing partial assistant reply (prefill) is supplied, continue seamlessly from it without repeating it.";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgyModelInfo {
    pub id: String,
    pub label: String,
    pub owned_by: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgyStatus {
    pub installed: bool,
    pub binary_path: Option<String>,
    pub version: Option<String>,
    pub signed_in: bool,
    pub auth_message: String,
    pub models: Vec<AgyModelInfo>,
    pub rp_workspace_path: String,
    pub rp_agent_path: String,
    pub default_agent_prompt: String,
}

pub fn curated_default_models() -> Vec<AgyModelInfo> {
    vec![
        AgyModelInfo {
            id: "gemini-4-neon".to_string(),
            label: "Gemini 4 Neon".to_string(),
            owned_by: "google-antigravity".to_string(),
        },
        AgyModelInfo {
            id: "gemini-4-carbon".to_string(),
            label: "Gemini 4 Carbon".to_string(),
            owned_by: "google-antigravity".to_string(),
        },
        AgyModelInfo {
            id: "gemini-4-hydrogen".to_string(),
            label: "Gemini 4 Hydrogen".to_string(),
            owned_by: "google-antigravity".to_string(),
        },
    ]
}

pub fn rp_workspace_dir(settings_path: &Path) -> PathBuf {
    settings_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("antigravity-rp-workspace")
}

pub fn rp_agent_file_path(workspace: &Path) -> PathBuf {
    workspace
        .join(".agents")
        .join("agents")
        .join(format!("{RP_AGENT_NAME}.md"))
}

/// Builds the `.agents/agents/sillytavern-rp.md` file with strictly enforced tool-free frontmatter.
pub fn build_rp_agent_markdown(custom_body: Option<&str>) -> String {
    let body = custom_body
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_RP_AGENT_BODY);

    format!(
        "---\n\
name: {RP_AGENT_NAME}\n\
description: Isolated text-only roleplay and creative writing agent for SillyTavern.\n\
tools: []\n\
mainAgent: true\n\
subagent: false\n\
commandExecutionPolicy: off\n\
excludeDefaultComponents: true\n\
---\n\n\
{body}\n"
    )
}

/// Ensures the isolated empty workspace and `sillytavern-rp.md` custom agent exist and are up to date.
pub fn ensure_rp_workspace(
    settings_path: &Path,
    custom_body: Option<&str>,
) -> Result<(PathBuf, PathBuf), String> {
    let workspace = rp_workspace_dir(settings_path);
    let agent_path = rp_agent_file_path(&workspace);

    if let Some(parent) = agent_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating isolated RP workspace directory: {e}"))?;
    }

    let content = build_rp_agent_markdown(custom_body);
    let needs_write = fs::read_to_string(&agent_path)
        .map(|existing| existing != content)
        .unwrap_or(true);
    if needs_write {
        fs::write(&agent_path, content)
            .map_err(|e| format!("Failed writing RP custom agent file: {e}"))?;
    }

    Ok((workspace, agent_path))
}

/// Locates the official `agy` CLI binary from an explicit override, `PATH`, or standard Windows install folders.
pub fn resolve_agy_binary(override_path: Option<&str>) -> Option<PathBuf> {
    if let Some(raw) = override_path.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(raw);
        if p.is_file() {
            return Some(p);
        }
    }

    let names: &[&str] = if cfg!(windows) {
        &["agy.exe", "agy.cmd", "agy.bat", "agy"]
    } else {
        &["agy"]
    };

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for name in names {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }

    #[cfg(windows)]
    {
        let mut standard_candidates: Vec<PathBuf> = Vec::new();
        if let Some(home) = dirs::home_dir() {
            standard_candidates.push(home.join(".local").join("bin").join("agy.exe"));
            standard_candidates.push(home.join(".antigravity").join("bin").join("agy.exe"));
            standard_candidates.push(home.join(".antigravity").join("agy.exe"));
            standard_candidates.push(home.join(".gemini").join("bin").join("agy.exe"));
        }
        if let Some(local_app) = dirs::data_local_dir() {
            standard_candidates.push(local_app.join("Antigravity").join("bin").join("agy.exe"));
            standard_candidates.push(local_app.join("Antigravity").join("agy.exe"));
            standard_candidates.push(
                local_app
                    .join("Programs")
                    .join("Antigravity")
                    .join("bin")
                    .join("agy.exe"),
            );
            standard_candidates.push(
                local_app
                    .join("Programs")
                    .join("Antigravity")
                    .join("agy.exe"),
            );
            standard_candidates.push(
                local_app
                    .join("Programs")
                    .join("Antigravity")
                    .join("resources")
                    .join("bin")
                    .join("agy.exe"),
            );
        }

        for candidate in standard_candidates {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

/// Parses model identifiers from `agy models` stdout and merges with curated Antigravity defaults.
pub fn parse_agy_models_output(raw: &str) -> Vec<AgyModelInfo> {
    static MODEL_RE: OnceLock<Regex> = OnceLock::new();
    let re = MODEL_RE.get_or_init(|| {
        Regex::new(r"\b((?:gemini|claude|gpt|o[134])[a-zA-Z0-9._-]{2,})\b")
            .expect("valid model id regex")
    });

    let clean = strip_ansi(raw);
    let mut seen = HashSet::new();
    let mut result = Vec::new();

    // Try JSON array/object first if `agy models` outputs JSON
    if let Ok(json) = serde_json::from_str::<serde_json::Value>(&clean) {
        let arr_opt = json
            .as_array()
            .or_else(|| json.get("models").and_then(|v| v.as_array()))
            .or_else(|| json.get("data").and_then(|v| v.as_array()));
        if let Some(arr) = arr_opt {
            for item in arr {
                let id_opt = item
                    .as_str()
                    .or_else(|| item.get("id").and_then(|v| v.as_str()))
                    .or_else(|| item.get("name").and_then(|v| v.as_str()));
                if let Some(id) = id_opt {
                    let trimmed = id.trim();
                    if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
                        let label = item
                            .get("displayName")
                            .or_else(|| item.get("label"))
                            .and_then(|v| v.as_str())
                            .unwrap_or(trimmed)
                            .to_string();
                        result.push(AgyModelInfo {
                            id: trimmed.to_string(),
                            label,
                            owned_by: "google-antigravity".to_string(),
                        });
                    }
                }
            }
        }
    }

    if result.is_empty() {
        for cap in re.captures_iter(&clean) {
            if let Some(m) = cap.get(1) {
                let id = m.as_str().trim();
                if seen.insert(id.to_string()) {
                    result.push(AgyModelInfo {
                        id: id.to_string(),
                        label: id.to_string(),
                        owned_by: "google-antigravity".to_string(),
                    });
                }
            }
        }
    }

    for default_model in curated_default_models() {
        if seen.insert(default_model.id.clone()) {
            result.push(default_model);
        }
    }

    result
}

pub async fn check_agy_status(state: &AppState) -> AgyStatus {
    let settings = state.get_settings();
    let (workspace, agent_path) = ensure_rp_workspace(
        &state.settings_path,
        settings.bridge.custom_agent_prompt.as_deref(),
    )
    .unwrap_or_else(|_| {
        let ws = rp_workspace_dir(&state.settings_path);
        let ag = rp_agent_file_path(&ws);
        (ws, ag)
    });

    let Some(bin_path) = resolve_agy_binary(settings.bridge.agy_path_override.as_deref()) else {
        return AgyStatus {
            installed: false,
            binary_path: None,
            version: None,
            signed_in: false,
            auth_message: "Antigravity CLI (`agy`) was not found. Click Install Antigravity CLI to install Google's official CLI."
                .to_string(),
            models: curated_default_models(),
            rp_workspace_path: workspace.to_string_lossy().to_string(),
            rp_agent_path: agent_path.to_string_lossy().to_string(),
            default_agent_prompt: DEFAULT_RP_AGENT_BODY.to_string(),
        };
    };

    let bin_str = bin_path.to_string_lossy().to_string();

    let version = run_quiet_command(&bin_str, &["--version"], None)
        .await
        .ok()
        .and_then(|(ok, out, err)| {
            let text = if !out.is_empty() { out } else { err };
            if ok && !text.is_empty() {
                Some(strip_ansi(&text).lines().next().unwrap_or("").trim().to_string())
            } else {
                None
            }
        });

    let models_check = run_quiet_command(&bin_str, &["models"], Some(&workspace)).await;
    let (signed_in, auth_message, models) = match models_check {
        Ok((true, stdout, stderr)) => {
            let combined = format!("{stdout}\n{stderr}");
            let lower = combined.to_ascii_lowercase();
            let needs_auth = lower.contains("not signed in")
                || lower.contains("not authenticated")
                || lower.contains("please run `agy login`")
                || lower.contains("sign in required");
            let parsed_models = parse_agy_models_output(&stdout);
            if needs_auth {
                (
                    false,
                    "Antigravity CLI is installed, but sign-in is required. Click Sign In with Google."
                        .to_string(),
                    parsed_models,
                )
            } else {
                (
                    true,
                    "Signed in via official Google Antigravity CLI.".to_string(),
                    parsed_models,
                )
            }
        }
        Ok((false, stdout, stderr)) => {
            let combined = strip_ansi(&format!("{stderr}\n{stdout}"));
            let lower = combined.to_ascii_lowercase();
            if lower.contains("login")
                || lower.contains("auth")
                || lower.contains("sign in")
                || lower.contains("credential")
                || lower.contains("token")
            {
                (
                    false,
                    "Sign-in required. Click Sign In with Google (`agy login`) to authenticate via first-party OAuth."
                        .to_string(),
                    curated_default_models(),
                )
            } else {
                let first_line = combined
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("Could not query models from agy CLI.")
                    .trim();
                (
                    false,
                    format!("CLI check returned an error: {first_line}"),
                    curated_default_models(),
                )
            }
        }
        Err(e) => (
            false,
            format!("Failed executing agy CLI: {e}"),
            curated_default_models(),
        ),
    };

    AgyStatus {
        installed: true,
        binary_path: Some(bin_str),
        version,
        signed_in,
        auth_message,
        models,
        rp_workspace_path: workspace.to_string_lossy().to_string(),
        rp_agent_path: agent_path.to_string_lossy().to_string(),
        default_agent_prompt: DEFAULT_RP_AGENT_BODY.to_string(),
    }
}

/// Runs Google's official Antigravity CLI Windows installer inside the integrated console (zero popping windows).
pub async fn install_agy_cli(app: &AppHandle, state: &AppState) -> Result<AgyStatus, String> {
    let _guard = state.acquire_task(app, "Installing Antigravity CLI")?;
    state.emit_task_step(
        app,
        "Installing Antigravity CLI",
        "Running official Google Antigravity CLI installer...",
        Some(25),
    );
    let status = install_agy_cli_inner(app, state, None).await?;
    state.emit_task_step(
        app,
        "Installing Antigravity CLI",
        "Verifying agy installation...",
        Some(85),
    );
    Ok(status)
}

/// Shared inner installer used by both standalone `install_agy_cli` and `setup::run_guided_setup`
/// without double-acquiring `active_task`.
pub async fn install_agy_cli_inner(
    app: &AppHandle,
    state: &AppState,
    cancel_rx: Option<&mut watch::Receiver<bool>>,
) -> Result<AgyStatus, String> {
    state.emit_log(
        app,
        "bridge",
        "stdout",
        "Installing official Google Antigravity CLI (https://antigravity.google/cli/install.ps1)...",
    );

    let out = run_streaming_command_cancellable(
        app,
        state,
        "bridge",
        "powershell",
        &[
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            "irm https://antigravity.google/cli/install.ps1 | iex",
        ],
        None,
        &[],
        cancel_rx,
    )
    .await?;

    if !out.success {
        return Err(format!(
            "Antigravity CLI installer exited with code {}. Check the Console tab for details.",
            out.exit_code
        ));
    }

    let status = check_agy_status(state).await;
    if status.installed {
        state.emit_log(
            app,
            "bridge",
            "stdout",
            &format!(
                "Antigravity CLI installed at {}",
                status.binary_path.as_deref().unwrap_or("PATH")
            ),
        );
    } else {
        state.emit_log(
            app,
            "bridge",
            "stderr",
            "Installer finished, but `agy.exe` was not found in standard directories yet. You may set the binary path manually or restart the launcher to refresh PATH.",
        );
    }

    Ok(status)
}

/// Starts official first-party Google sign-in via `agy login` (no third-party OAuth).
pub async fn login_agy_cli(app: &AppHandle, state: &AppState) -> Result<AgyStatus, String> {
    let settings = state.get_settings();
    let bin_path = resolve_agy_binary(settings.bridge.agy_path_override.as_deref())
        .ok_or_else(|| "Antigravity CLI (`agy`) is not installed yet.".to_string())?;
    let bin_str = bin_path.to_string_lossy().to_string();

    let _guard = state.acquire_task(app, "Signing In to Antigravity")?;
    state.emit_task_step(
        app,
        "Signing In to Antigravity",
        "Complete Google sign-in in your browser...",
        Some(40),
    );
    state.emit_log(
        app,
        "bridge",
        "stdout",
        "Starting official first-party `agy login` flow. Complete sign-in in your browser...",
    );

    let out = run_streaming_command(app, state, "bridge", &bin_str, &["login"], None, &[]).await?;
    if !out.success {
        // Fallback to `agy acp --login` if `agy login` subcommand differs on a CLI release
        state.emit_log(
            app,
            "bridge",
            "stdout",
            "`agy login` returned non-zero; trying `agy acp --login`...",
        );
        let fallback = run_streaming_command(
            app,
            state,
            "bridge",
            &bin_str,
            &["acp", "--login"],
            None,
            &[],
        )
        .await?;
        if !fallback.success {
            return Err(format!(
                "Antigravity sign-in did not complete (exit code {}). Check the Console tab.",
                fallback.exit_code
            ));
        }
    }

    let status = check_agy_status(state).await;
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn ensures_tool_free_rp_agent_workspace() {
        let tmp = TempDir::new().unwrap();
        let fake_settings = tmp.path().join("launcher-settings.json");

        let (ws, agent) = ensure_rp_workspace(&fake_settings, Some("Custom RP rules.")).unwrap();
        assert!(ws.is_dir());
        assert!(agent.is_file());

        let content = fs::read_to_string(&agent).unwrap();
        assert!(content.contains("name: sillytavern-rp"));
        assert!(content.contains("tools: []"));
        assert!(content.contains("commandExecutionPolicy: off"));
        assert!(content.contains("excludeDefaultComponents: true"));
        assert!(content.contains("Custom RP rules."));
    }

    #[test]
    fn parses_agy_models_and_includes_curated_fallbacks() {
        let raw = "\x1b[1mAvailable Models:\x1b[0m\n  gemini-4-neon (default)\n  gemini-4-carbon\n  claude-sonnet-4-5\n";
        let models = parse_agy_models_output(raw);
        let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
        assert!(ids.contains(&"gemini-4-neon"));
        assert!(ids.contains(&"gemini-4-carbon"));
        assert!(ids.contains(&"gemini-4-hydrogen"));
        assert!(ids.contains(&"claude-sonnet-4-5"));
    }
}
