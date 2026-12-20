use crate::services::bridge::acp::AcpEngine;
use crate::services::bridge::agy::{
    curated_default_models, ensure_rp_workspace, resolve_agy_binary, AgyModelInfo,
};
use crate::services::bridge::cli::run_cli_completion;
use crate::services::bridge::prompt::{
    apply_stop_sequences, format_messages_for_rp, parse_model_and_effort, ChatCompletionRequest,
};
use crate::services::bridge::{BridgeChunk, UsageCounts};
use crate::settings::{BridgeEngineMode, ReasoningMode};
use crate::state::{AppState, BridgeRequestRecord};
use axum::extract::State as AxumState;
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Local;
use futures_util::stream::Stream;
use serde_json::{json, Value};
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::AppHandle;
use tokio::sync::{mpsc, watch};
use uuid::Uuid;

pub struct BridgeHttpContext {
    pub app: Option<AppHandle>,
    pub state: AppState,
    pub acp: Arc<AcpEngine>,
    pub cached_models: RwLock<Vec<AgyModelInfo>>,
}

impl BridgeHttpContext {
    pub fn new(app: Option<AppHandle>, state: AppState, acp: Arc<AcpEngine>, models: Vec<AgyModelInfo>) -> Self {
        let initial = if models.is_empty() {
            curated_default_models()
        } else {
            models
        };
        Self {
            app,
            state,
            acp,
            cached_models: RwLock::new(initial),
        }
    }

    fn emit_log(&self, stream: &str, text: &str) {
        if let Some(app) = &self.app {
            self.state.emit_log(app, "bridge", stream, text);
        }
    }

    fn inc_active(&self) {
        if let Some(app) = &self.app {
            self.state.update_bridge_active_requests(app, 1);
        }
    }

    fn dec_active(&self) {
        if let Some(app) = &self.app {
            self.state.update_bridge_active_requests(app, -1);
        }
    }

    fn record_request(&self, rec: BridgeRequestRecord) {
        if let Some(app) = &self.app {
            self.state.record_bridge_request(app, rec);
        }
    }
}

fn check_bearer_auth(headers: &HeaderMap, expected_key: Option<&str>) -> bool {
    let Some(expected) = expected_key.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    let Some(auth) = headers.get("authorization").and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let provided = auth
        .strip_prefix("Bearer ")
        .or_else(|| auth.strip_prefix("bearer "))
        .unwrap_or(auth)
        .trim();
    provided == expected
}

fn openai_error(status: StatusCode, message: impl Into<String>, err_type: &str) -> Response {
    (
        status,
        Json(json!({
            "error": {
                "message": message.into(),
                "type": err_type,
                "param": null,
                "code": null
            }
        })),
    )
        .into_response()
}

fn unix_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

async fn health_handler(AxumState(ctx): AxumState<Arc<BridgeHttpContext>>) -> Json<Value> {
    let settings = ctx.state.get_settings();
    let agy_ready = resolve_agy_binary(settings.bridge.agy_path_override.as_deref()).is_some();
    Json(json!({
        "status": "ok",
        "service": "sillytavern-antigravity-bridge",
        "engine_mode": settings.bridge.engine_mode,
        "agy_ready": agy_ready
    }))
}

async fn models_handler(
    AxumState(ctx): AxumState<Arc<BridgeHttpContext>>,
    headers: HeaderMap,
) -> Response {
    let settings = ctx.state.get_settings();
    if !check_bearer_auth(&headers, settings.bridge.api_key.as_deref()) {
        return openai_error(
            StatusCode::UNAUTHORIZED,
            "Invalid or missing Bearer API key for local Antigravity Bridge.",
            "authentication_error",
        );
    }

    let models = ctx
        .cached_models
        .read()
        .map(|m| m.clone())
        .unwrap_or_else(|_| curated_default_models());
    let created = unix_timestamp();
    let data: Vec<Value> = models
        .into_iter()
        .map(|m| {
            json!({
                "id": m.id,
                "object": "model",
                "created": created,
                "owned_by": m.owned_by
            })
        })
        .collect();

    Json(json!({
        "object": "list",
        "data": data
    }))
    .into_response()
}

async fn chat_completions_handler(
    AxumState(ctx): AxumState<Arc<BridgeHttpContext>>,
    headers: HeaderMap,
    Json(req): Json<ChatCompletionRequest>,
) -> Response {
    let settings = ctx.state.get_settings();
    let bridge_cfg = settings.bridge.clone();

    if !check_bearer_auth(&headers, bridge_cfg.api_key.as_deref()) {
        return openai_error(
            StatusCode::UNAUTHORIZED,
            "Invalid or missing Bearer API key for local Antigravity Bridge.",
            "authentication_error",
        );
    }

    if req.messages.is_empty() {
        return openai_error(
            StatusCode::BAD_REQUEST,
            "`messages` array cannot be empty.",
            "invalid_request_error",
        );
    }

    let Some(agy_bin) = resolve_agy_binary(bridge_cfg.agy_path_override.as_deref()) else {
        return openai_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Antigravity CLI (`agy`) is not installed. Open Launcher -> Antigravity Bridge to install it.",
            "service_unavailable",
        );
    };

    let (rp_workspace, _) = match ensure_rp_workspace(
        &ctx.state.settings_path,
        bridge_cfg.custom_agent_prompt.as_deref(),
    ) {
        Ok(pair) => pair,
        Err(e) => return openai_error(StatusCode::INTERNAL_SERVER_ERROR, e, "server_error"),
    };

    let (model, effort) = parse_model_and_effort(
        &req.model,
        req.reasoning_effort.as_deref(),
        &bridge_cfg.default_model,
        &bridge_cfg.default_effort,
    );
    let stop_sequences = req.stop.map(|s| s.into_vec()).unwrap_or_default();
    let completion_id = format!("chatcmpl-{}", Uuid::new_v4().simple());
    let created = unix_timestamp();
    let started_at = Instant::now();
    let req_timestamp = Local::now().format("%H:%M:%S").to_string();

    let (cancel_tx, cancel_rx) = watch::channel(false);
    if let Ok(mut guard) = ctx.state.bridge_cancel_tx.lock() {
        *guard = Some(cancel_tx.clone());
    }

    let (chunk_tx, mut chunk_rx) = mpsc::channel::<BridgeChunk>(128);

    ctx.inc_active();
    ctx.emit_log(
        "stdout",
        &format!(
            "Completion {} started (model={}, effort={}, stream={}, messages={})",
            &completion_id[..15],
            model,
            effort,
            req.stream,
            req.messages.len()
        ),
    );

    // Spawn engine execution worker
    let worker_ctx = Arc::clone(&ctx);
    let worker_model = model.clone();
    let worker_effort = effort.clone();
    let worker_messages = req.messages.clone();
    let worker_cancel_rx = cancel_rx.clone();
    let engine_mode = bridge_cfg.engine_mode;
    let sticky_enabled = bridge_cfg.sticky_session;
    let timeout_secs = bridge_cfg.timeout_seconds;

    let (meta_tx, meta_rx) = tokio::sync::oneshot::channel::<(&'static str, bool)>();

    tokio::spawn(async move {
        let Some(app_handle) = worker_ctx.app.clone() else {
            let _ = meta_tx.send(("none", false));
            let _ = chunk_tx
                .send(BridgeChunk::Error(
                    "Bridge execution requires active launcher runtime.".to_string(),
                ))
                .await;
            return;
        };

        match engine_mode {
            BridgeEngineMode::CliOnly => {
                let _ = meta_tx.send(("cli", false));
                let (_, plain_prompt) = format_messages_for_rp(&worker_messages);
                run_cli_completion(
                    &app_handle,
                    &worker_ctx.state,
                    &agy_bin,
                    &rp_workspace,
                    &worker_model,
                    &worker_effort,
                    &plain_prompt,
                    timeout_secs,
                    worker_cancel_rx,
                    chunk_tx,
                )
                .await;
            }
            BridgeEngineMode::AcpOnly => {
                match worker_ctx
                    .acp
                    .run_completion(
                        &app_handle,
                        &worker_ctx.state,
                        &agy_bin,
                        &rp_workspace,
                        &worker_model,
                        &worker_effort,
                        &worker_messages,
                        sticky_enabled,
                        timeout_secs,
                        worker_cancel_rx,
                        chunk_tx.clone(),
                    )
                    .await
                {
                    Ok(reused) => {
                        let _ = meta_tx.send(("acp", reused));
                    }
                    Err(err) => {
                        let _ = meta_tx.send(("acp", false));
                        let _ = chunk_tx.send(BridgeChunk::Error(err)).await;
                    }
                }
            }
            BridgeEngineMode::Hybrid => {
                match worker_ctx
                    .acp
                    .run_completion(
                        &app_handle,
                        &worker_ctx.state,
                        &agy_bin,
                        &rp_workspace,
                        &worker_model,
                        &worker_effort,
                        &worker_messages,
                        sticky_enabled,
                        timeout_secs,
                        worker_cancel_rx.clone(),
                        chunk_tx.clone(),
                    )
                    .await
                {
                    Ok(reused) => {
                        let _ = meta_tx.send(("acp", reused));
                    }
                    Err(acp_err) => {
                        worker_ctx.emit_log(
                            "stdout",
                            &format!(
                                "ACP unavailable ({acp_err}); falling back to `agy -p --output-format stream-json`..."
                            ),
                        );
                        let _ = meta_tx.send(("cli (fallback)", false));
                        let (_, plain_prompt) = format_messages_for_rp(&worker_messages);
                        run_cli_completion(
                            &app_handle,
                            &worker_ctx.state,
                            &agy_bin,
                            &rp_workspace,
                            &worker_model,
                            &worker_effort,
                            &plain_prompt,
                            timeout_secs,
                            worker_cancel_rx,
                            chunk_tx,
                        )
                        .await;
                    }
                }
            }
        }
    });

    if req.stream {
        let reasoning_mode = bridge_cfg.reasoning_mode;
        let stream_ctx = Arc::clone(&ctx);
        let stream_model = model.clone();
        let stream_effort = effort.clone();
        let stream_id = completion_id.clone();

        let (sse_tx, sse_rx) = mpsc::channel::<Result<Event, Infallible>>(128);
        let cancel_tx_stream = cancel_tx.clone();

        tokio::spawn(async move {
            let mut usage = UsageCounts::default();
            let mut in_think_block = false;
            let mut accumulated_content = String::new();
            let mut status_label = "ok".to_string();
            let mut err_msg: Option<String> = None;

            // Send initial role delta per OpenAI SSE convention
            let role_chunk = json!({
                "id": stream_id,
                "object": "chat.completion.chunk",
                "created": created,
                "model": stream_model,
                "choices": [{
                    "index": 0,
                    "delta": { "role": "assistant" },
                    "finish_reason": null
                }]
            });
            let _ = sse_tx
                .send(Ok(Event::default().data(role_chunk.to_string())))
                .await;

            while let Some(chunk) = chunk_rx.recv().await {
                match chunk {
                    BridgeChunk::Thought(thought) => match reasoning_mode {
                        ReasoningMode::Hidden => {}
                        ReasoningMode::ReasoningContent => {
                            let ev_json = json!({
                                "id": stream_id,
                                "object": "chat.completion.chunk",
                                "created": created,
                                "model": stream_model,
                                "choices": [{
                                    "index": 0,
                                    "delta": { "reasoning_content": thought },
                                    "finish_reason": null
                                }]
                            });
                            if sse_tx
                                .send(Ok(Event::default().data(ev_json.to_string())))
                                .await
                                .is_err()
                            {
                                status_label = "cancelled".to_string();
                                break;
                            }
                        }
                        ReasoningMode::ThinkTags => {
                            let text_piece = if !in_think_block {
                                in_think_block = true;
                                format!("<think>{thought}")
                            } else {
                                thought
                            };
                            let ev_json = json!({
                                "id": stream_id,
                                "object": "chat.completion.chunk",
                                "created": created,
                                "model": stream_model,
                                "choices": [{
                                    "index": 0,
                                    "delta": { "content": text_piece },
                                    "finish_reason": null
                                }]
                            });
                            if sse_tx
                                .send(Ok(Event::default().data(ev_json.to_string())))
                                .await
                                .is_err()
                            {
                                status_label = "cancelled".to_string();
                                break;
                            }
                        }
                    },
                    BridgeChunk::Content(text) => {
                        let mut piece = String::new();
                        if in_think_block {
                            in_think_block = false;
                            piece.push_str("</think>\n");
                        }

                        if stop_sequences.is_empty() {
                            accumulated_content.push_str(&text);
                            piece.push_str(&text);
                        } else {
                            let prev_len = accumulated_content.len();
                            accumulated_content.push_str(&text);
                            let (trimmed, hit) =
                                apply_stop_sequences(&accumulated_content, &stop_sequences);
                            if trimmed.len() > prev_len {
                                piece.push_str(&trimmed[prev_len..]);
                            }
                            if hit {
                                if !piece.is_empty() {
                                    let ev_json = json!({
                                        "id": stream_id,
                                        "object": "chat.completion.chunk",
                                        "created": created,
                                        "model": stream_model,
                                        "choices": [{
                                            "index": 0,
                                            "delta": { "content": piece },
                                            "finish_reason": null
                                        }]
                                    });
                                    let _ = sse_tx
                                        .send(Ok(Event::default().data(ev_json.to_string())))
                                        .await;
                                }
                                let _ = cancel_tx.send(true);
                                break;
                            }
                        }

                        if !piece.is_empty() {
                            let ev_json = json!({
                                "id": stream_id,
                                "object": "chat.completion.chunk",
                                "created": created,
                                "model": stream_model,
                                "choices": [{
                                    "index": 0,
                                    "delta": { "content": piece },
                                    "finish_reason": null
                                }]
                            });
                            if sse_tx
                                .send(Ok(Event::default().data(ev_json.to_string())))
                                .await
                                .is_err()
                            {
                                status_label = "cancelled".to_string();
                                break;
                            }
                        }
                    }
                    BridgeChunk::Usage(u) => {
                        usage = u;
                    }
                    BridgeChunk::Done { finish_reason } => {
                        if in_think_block {
                            let close_ev = json!({
                                "id": stream_id,
                                "object": "chat.completion.chunk",
                                "created": created,
                                "model": stream_model,
                                "choices": [{
                                    "index": 0,
                                    "delta": { "content": "</think>\n" },
                                    "finish_reason": null
                                }]
                            });
                            let _ = sse_tx
                                .send(Ok(Event::default().data(close_ev.to_string())))
                                .await;
                        }
                        let final_ev = json!({
                            "id": stream_id,
                            "object": "chat.completion.chunk",
                            "created": created,
                            "model": stream_model,
                            "choices": [{
                                "index": 0,
                                "delta": {},
                                "finish_reason": finish_reason
                            }]
                        });
                        let _ = sse_tx
                            .send(Ok(Event::default().data(final_ev.to_string())))
                            .await;
                        break;
                    }
                    BridgeChunk::Error(e) => {
                        status_label = "error".to_string();
                        err_msg = Some(e.clone());
                        stream_ctx.emit_log("stderr", &format!("Bridge stream error: {e}"));
                        let err_ev = json!({
                            "error": {
                                "message": e,
                                "type": "bridge_error"
                            }
                        });
                        let _ = sse_tx
                            .send(Ok(Event::default().data(err_ev.to_string())))
                            .await;
                        break;
                    }
                }
            }

            let _ = sse_tx.send(Ok(Event::default().data("[DONE]"))).await;
            stream_ctx.dec_active();

            let (engine_used, sticky_reused) = meta_rx.await.unwrap_or(("hybrid", false));
            stream_ctx.record_request(BridgeRequestRecord {
                id: stream_id,
                timestamp: req_timestamp,
                model: stream_model,
                effort: stream_effort,
                engine: engine_used.to_string(),
                sticky_reused,
                status: status_label,
                duration_ms: started_at.elapsed().as_millis() as u64,
                input_tokens: usage.input_tokens,
                output_tokens: usage.output_tokens,
                thinking_tokens: usage.thinking_tokens,
                error: err_msg,
            });
        });

        let stream = ReceiverStream::new(sse_rx, cancel_tx_stream);
        return Sse::new(stream)
            .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)).text("keep-alive"))
            .into_response();
    }

    // Non-streaming JSON mode
    let mut content_buf = String::new();
    let mut thought_buf = String::new();
    let mut usage = UsageCounts::default();
    let mut finish_reason = "stop".to_string();
    let mut err_msg: Option<String> = None;

    while let Some(chunk) = chunk_rx.recv().await {
        match chunk {
            BridgeChunk::Content(t) => content_buf.push_str(&t),
            BridgeChunk::Thought(t) => thought_buf.push_str(&t),
            BridgeChunk::Usage(u) => usage = u,
            BridgeChunk::Done {
                finish_reason: fr,
            } => {
                finish_reason = fr;
                break;
            }
            BridgeChunk::Error(e) => {
                err_msg = Some(e);
                break;
            }
        }
    }

    ctx.dec_active();
    let (engine_used, sticky_reused) = meta_rx.await.unwrap_or(("hybrid", false));

    if let Some(e) = err_msg {
        ctx.emit_log("stderr", &format!("Bridge completion error: {e}"));
        ctx.record_request(BridgeRequestRecord {
            id: completion_id,
            timestamp: req_timestamp,
            model,
            effort,
            engine: engine_used.to_string(),
            sticky_reused,
            status: "error".to_string(),
            duration_ms: started_at.elapsed().as_millis() as u64,
            input_tokens: usage.input_tokens,
            output_tokens: usage.output_tokens,
            thinking_tokens: usage.thinking_tokens,
            error: Some(e.clone()),
        });
        return openai_error(StatusCode::BAD_GATEWAY, e, "bridge_error");
    }

    let (trimmed_content, _) = if stop_sequences.is_empty() {
        (content_buf, false)
    } else {
        apply_stop_sequences(&content_buf, &stop_sequences)
    };

    let (final_content, final_reasoning) = match bridge_cfg.reasoning_mode {
        ReasoningMode::Hidden => (trimmed_content, None),
        ReasoningMode::ReasoningContent => (
            trimmed_content,
            if thought_buf.is_empty() {
                None
            } else {
                Some(thought_buf)
            },
        ),
        ReasoningMode::ThinkTags => {
            if thought_buf.is_empty() {
                (trimmed_content, None)
            } else {
                (format!("<think>{thought_buf}</think>\n{trimmed_content}"), None)
            }
        }
    };

    ctx.record_request(BridgeRequestRecord {
        id: completion_id.clone(),
        timestamp: req_timestamp,
        model: model.clone(),
        effort,
        engine: engine_used.to_string(),
        sticky_reused,
        status: "ok".to_string(),
        duration_ms: started_at.elapsed().as_millis() as u64,
        input_tokens: usage.input_tokens,
        output_tokens: usage.output_tokens,
        thinking_tokens: usage.thinking_tokens,
        error: None,
    });

    let mut message_obj = json!({
        "role": "assistant",
        "content": final_content
    });
    if let Some(reasoning) = final_reasoning {
        message_obj["reasoning_content"] = Value::String(reasoning);
    }

    let prompt_tokens = usage.input_tokens.unwrap_or(0);
    let completion_tokens = usage.output_tokens.unwrap_or(0);

    Json(json!({
        "id": completion_id,
        "object": "chat.completion",
        "created": created,
        "model": model,
        "choices": [{
            "index": 0,
            "message": message_obj,
            "finish_reason": finish_reason
        }],
        "usage": {
            "prompt_tokens": prompt_tokens,
            "completion_tokens": completion_tokens,
            "total_tokens": prompt_tokens + completion_tokens
        }
    }))
    .into_response()
}

struct ReceiverStream<T> {
    rx: mpsc::Receiver<T>,
    cancel_tx: watch::Sender<bool>,
    finished: bool,
}

impl<T> ReceiverStream<T> {
    fn new(rx: mpsc::Receiver<T>, cancel_tx: watch::Sender<bool>) -> Self {
        Self {
            rx,
            cancel_tx,
            finished: false,
        }
    }
}

impl<T> Drop for ReceiverStream<T> {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.cancel_tx.send(true);
        }
    }
}

impl<T> Stream for ReceiverStream<T> {
    type Item = T;

    fn poll_next(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        let poll = self.rx.poll_recv(cx);
        if matches!(poll, std::task::Poll::Ready(None)) {
            self.finished = true;
        }
        poll
    }
}

pub fn build_router(ctx: Arc<BridgeHttpContext>) -> Router {
    Router::new()
        .route("/health", get(health_handler))
        .route("/v1/models", get(models_handler))
        .route("/models", get(models_handler))
        .route("/v1/chat/completions", post(chat_completions_handler))
        .route("/chat/completions", post(chat_completions_handler))
        .with_state(ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn serves_health_models_and_enforces_optional_bearer_auth() {
        let tmp = TempDir::new().unwrap();
        let state = AppState::initialize_for_test(tmp.path().join("launcher-settings.json"));
        state
            .update_settings(|s| {
                s.bridge.api_key = Some("secret-local-token".to_string());
            })
            .unwrap();
        let ctx = Arc::new(BridgeHttpContext::new(
            None,
            state,
            Arc::new(AcpEngine::new()),
            curated_default_models(),
        ));
        let app = build_router(ctx);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();
        let health = client
            .get(format!("http://{addr}/health"))
            .send()
            .await
            .unwrap();
        assert_eq!(health.status(), StatusCode::OK);

        // Unauthorized without token
        let unauth = client
            .get(format!("http://{addr}/v1/models"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        // Authorized with matching Bearer token
        let ok = client
            .get(format!("http://{addr}/v1/models"))
            .header("Authorization", "Bearer secret-local-token")
            .send()
            .await
            .unwrap();
        assert_eq!(ok.status(), StatusCode::OK);
        let body: Value = ok.json().await.unwrap();
        assert_eq!(body["object"], "list");
        assert!(body["data"].as_array().unwrap().len() >= 3);

        server_task.abort();
    }
}
