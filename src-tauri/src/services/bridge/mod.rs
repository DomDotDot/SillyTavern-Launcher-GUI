pub mod acp;
pub mod agy;
pub mod cli;
pub mod prompt;
pub mod server;
pub mod st_profile;

use crate::services::bridge::acp::AcpEngine;
use crate::services::bridge::agy::{
    check_agy_status, ensure_rp_workspace, resolve_agy_binary, AgyStatus,
};
use crate::services::bridge::server::{build_router, BridgeHttpContext};
use crate::settings::BridgeEngineMode;
use crate::state::{AppState, BridgeStatus, ServerStatus};
use serde::Serialize;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Instant;
use tauri::AppHandle;
use tokio::net::TcpListener;
use tokio::sync::oneshot;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsageCounts {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub thinking_tokens: Option<u64>,
}

#[derive(Debug, Clone)]
pub enum BridgeChunk {
    Content(String),
    Thought(String),
    Usage(UsageCounts),
    Done { finish_reason: String },
    Error(String),
}

#[derive(Debug, Clone, Serialize)]
pub struct BridgeTestResult {
    pub reply: String,
    pub reasoning: Option<String>,
    pub model: String,
    pub duration_ms: u64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
}

fn engine_label(mode: BridgeEngineMode) -> &'static str {
    match mode {
        BridgeEngineMode::Hybrid => "Hybrid (ACP + CLI)",
        BridgeEngineMode::AcpOnly => "ACP Only",
        BridgeEngineMode::CliOnly => "CLI Only",
    }
}

pub async fn start_bridge(app: &AppHandle, state: &AppState) -> Result<BridgeStatus, String> {
    if matches!(
        state.get_bridge_status(),
        BridgeStatus::Starting | BridgeStatus::Running { .. }
    ) {
        return Ok(state.get_bridge_status());
    }

    let settings = state.get_settings();
    let cfg = settings.bridge;
    if cfg.port == 0 {
        return Err("Bridge port must be between 1 and 65535.".to_string());
    }

    if resolve_agy_binary(cfg.agy_path_override.as_deref()).is_none() {
        let msg = "Antigravity CLI (`agy`) is not installed. Click Install Antigravity CLI first."
            .to_string();
        state.set_bridge_status(app, BridgeStatus::Error { message: msg.clone() });
        return Err(msg);
    }

    ensure_rp_workspace(&state.settings_path, cfg.custom_agent_prompt.as_deref())?;
    state.set_bridge_status(app, BridgeStatus::Starting);

    let agy_status = check_agy_status(state).await;
    let addr = SocketAddr::from(([127, 0, 0, 1], cfg.port));
    let listener = match TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            let msg = format!("Could not bind Antigravity Bridge to {addr}: {e}");
            state.set_bridge_status(app, BridgeStatus::Error { message: msg.clone() });
            return Err(msg);
        }
    };

    let acp = Arc::new(AcpEngine::new());
    let ctx = Arc::new(BridgeHttpContext::new(
        Some(app.clone()),
        state.clone_arc_state(),
        Arc::clone(&acp),
        agy_status.models,
    ));
    let router = build_router(ctx);

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    if let Ok(mut guard) = state.bridge_shutdown_tx.lock() {
        *guard = Some(shutdown_tx);
    }

    let base_url = format!("http://127.0.0.1:{}/v1", cfg.port);
    let status = BridgeStatus::Running {
        base_url: base_url.clone(),
        port: cfg.port,
        engine: engine_label(cfg.engine_mode).to_string(),
        active_requests: 0,
    };
    state.set_bridge_status(app, status.clone());
    state.emit_log(
        app,
        "bridge",
        "stdout",
        &format!(
            "Antigravity Bridge listening at {base_url} (engine: {}, loopback only).",
            engine_label(cfg.engine_mode)
        ),
    );

    let app_task = app.clone();
    let state_task = state.clone_arc_state();
    tokio::spawn(async move {
        let serve_res = axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.await;
            })
            .await;

        acp.shutdown(&state_task).await;
        if let Ok(mut guard) = state_task.bridge_shutdown_tx.lock() {
            *guard = None;
        }

        match serve_res {
            Ok(()) => {
                state_task.set_bridge_status(&app_task, BridgeStatus::Stopped);
                state_task.emit_log(&app_task, "bridge", "stdout", "Antigravity Bridge stopped.");
            }
            Err(e) => {
                let msg = format!("Antigravity Bridge server exited with error: {e}");
                state_task.emit_log(&app_task, "bridge", "stderr", &msg);
                state_task.set_bridge_status(&app_task, BridgeStatus::Error { message: msg });
            }
        }
    });

    Ok(status)
}

/// Non-fatal helper invoked when SillyTavern starts if `auto_start_with_st` is enabled.
pub async fn start_bridge_if_ready(app: &AppHandle, state: &AppState) {
    let cfg = state.get_settings().bridge;
    if !cfg.auto_start_with_st {
        return;
    }
    if matches!(
        state.get_bridge_status(),
        BridgeStatus::Starting | BridgeStatus::Running { .. }
    ) {
        return;
    }
    if resolve_agy_binary(cfg.agy_path_override.as_deref()).is_none() {
        state.emit_log(
            app,
            "bridge",
            "stdout",
            "Skipping Antigravity Bridge auto-start because `agy` CLI is not installed yet.",
        );
        return;
    }
    if let Err(err) = start_bridge(app, state).await {
        state.emit_log(
            app,
            "bridge",
            "stderr",
            &format!("Antigravity Bridge auto-start skipped: {err}"),
        );
    }
}

pub async fn stop_bridge(app: &AppHandle, state: &AppState) -> Result<(), String> {
    if let Ok(mut cancel_guard) = state.bridge_cancel_tx.lock() {
        if let Some(cancel) = cancel_guard.take() {
            let _ = cancel.send(true);
        }
    }
    if let Ok(mut guard) = state.bridge_shutdown_tx.lock() {
        if let Some(tx) = guard.take() {
            let _ = tx.send(());
        }
    }
    state.set_bridge_status(app, BridgeStatus::Stopped);
    Ok(())
}

pub fn cancel_active_generation(app: &AppHandle, state: &AppState) -> Result<(), String> {
    if let Ok(guard) = state.bridge_cancel_tx.lock() {
        if let Some(tx) = guard.as_ref() {
            let _ = tx.send(true);
            state.emit_log(
                app,
                "bridge",
                "stdout",
                "Cancellation signal sent to active Antigravity generation.",
            );
            return Ok(());
        }
    }
    Err("No active Antigravity generation to cancel.".to_string())
}

pub async fn test_bridge_completion(
    app: &AppHandle,
    state: &AppState,
) -> Result<BridgeTestResult, String> {
    let base_url = match state.get_bridge_status() {
        BridgeStatus::Running { base_url, .. } => base_url,
        _ => {
            let started = start_bridge(app, state).await?;
            match started {
                BridgeStatus::Running { base_url, .. } => base_url,
                _ => return Err("Antigravity Bridge could not be started.".to_string()),
            }
        }
    };

    let cfg = state.get_settings().bridge;
    let url = format!("{base_url}/chat/completions");
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(cfg.timeout_seconds.max(30)))
        .build()
        .map_err(|e| format!("Failed creating HTTP client: {e}"))?;

    let started = Instant::now();
    let mut req = client.post(&url).json(&json!({
        "model": cfg.default_model,
        "reasoning_effort": cfg.default_effort,
        "stream": false,
        "messages": [
            { "role": "system", "content": "You are verifying a roleplay connection. Reply in one short, friendly in-character tavern greeting sentence." },
            { "role": "user", "content": "Hello! Is the tavern lantern lit?" }
        ]
    }));

    if let Some(key) = cfg.api_key.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        req = req.header("Authorization", format!("Bearer {key}"));
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format!("Test request failed: {e}"))?;
    let status = resp.status();
    let body: Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid response from bridge: {e}"))?;

    if !status.is_success() {
        let err = body
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|v| v.as_str())
            .unwrap_or("Bridge returned an error");
        return Err(err.to_string());
    }

    let reply = body["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let reasoning = body["choices"][0]["message"]["reasoning_content"]
        .as_str()
        .map(ToString::to_string);
    let model = body["model"]
        .as_str()
        .unwrap_or(&cfg.default_model)
        .to_string();
    let prompt_tokens = body["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
    let completion_tokens = body["usage"]["completion_tokens"].as_u64().unwrap_or(0);

    Ok(BridgeTestResult {
        reply,
        reasoning,
        model,
        duration_ms: started.elapsed().as_millis() as u64,
        prompt_tokens,
        completion_tokens,
    })
}

pub async fn add_st_connection_profile(
    state: &AppState,
    account: &str,
) -> Result<String, String> {
    if matches!(
        state.get_server_status(),
        ServerStatus::Running { .. } | ServerStatus::Starting | ServerStatus::InstallingDeps
    ) {
        return Err(
            "Stop SillyTavern first before adding a Connection Profile so SillyTavern does not overwrite settings.json."
                .to_string(),
        );
    }

    let st_dir = state
        .st_path()
        .ok_or_else(|| "SillyTavern directory is not configured.".to_string())?;
    let cfg = state.get_settings().bridge;
    let base_url = format!("http://127.0.0.1:{}/v1", cfg.port);

    st_profile::upsert_st_connection_profile(&st_dir, account, &base_url, &cfg.default_model)
}

pub async fn refresh_agy_status(state: &AppState) -> AgyStatus {
    check_agy_status(state).await
}
