use crate::process::runner::{headless_command, kill_process_tree, strip_ansi};
use crate::services::bridge::agy::RP_AGENT_NAME;
use crate::services::bridge::prompt::{
    compute_sticky_delta, format_delta_for_sticky_turn, format_messages_for_rp, ChatMessage,
    MessageContent, PromptBlock,
};
use crate::services::bridge::{BridgeChunk, UsageCounts};
use crate::state::AppState;
use serde_json::{json, Value};
use std::path::Path;
use tauri::AppHandle;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio::sync::{mpsc, watch, Mutex};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcpUpdate {
    AgentMessageChunk(String),
    AgentThoughtChunk(String),
    Usage(UsageCounts),
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AcpIncoming {
    Response {
        id: u64,
        result: Option<Value>,
        error: Option<String>,
    },
    SessionUpdate {
        session_id: Option<String>,
        update: AcpUpdate,
    },
    PermissionRequest {
        id: Value,
    },
    Ignored,
}

/// Converts RP `PromptBlock`s into ACP `session/prompt` content block JSON objects.
pub fn build_acp_prompt_blocks(blocks: &[PromptBlock]) -> Vec<Value> {
    blocks
        .iter()
        .map(|b| match b {
            PromptBlock::Text(text) => json!({ "type": "text", "text": text }),
            PromptBlock::Image {
                mime_type,
                data_base64,
            } => json!({
                "type": "image",
                "mimeType": mime_type,
                "data": data_base64
            }),
        })
        .collect()
}

fn extract_chunk_text(update_obj: &Value) -> Option<String> {
    if let Some(content) = update_obj.get("content") {
        if let Some(text) = content.get("text").and_then(|v| v.as_str()) {
            return Some(text.to_string());
        }
        if let Some(s) = content.as_str() {
            return Some(s.to_string());
        }
        if let Some(arr) = content.as_array() {
            let joined: String = arr
                .iter()
                .filter_map(|item| item.get("text").and_then(|v| v.as_str()))
                .collect();
            if !joined.is_empty() {
                return Some(joined);
            }
        }
    }
    update_obj
        .get("text")
        .or_else(|| update_obj.get("delta"))
        .and_then(|v| v.as_str())
        .map(ToString::to_string)
}

/// Parses a single JSON-RPC 2.0 newline-delimited message from `agy acp` stdout.
pub fn parse_acp_line(raw: &str) -> Option<AcpIncoming> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.starts_with('{') {
        return None;
    }
    let msg: Value = serde_json::from_str(trimmed).ok()?;

    // Server -> client method (notification or request)
    if let Some(method) = msg.get("method").and_then(|v| v.as_str()) {
        if method == "session/request_permission" {
            if let Some(id) = msg.get("id") {
                return Some(AcpIncoming::PermissionRequest { id: id.clone() });
            }
        }
        if method == "session/update" {
            let params = msg.get("params")?;
            let session_id = params
                .get("sessionId")
                .or_else(|| params.get("session_id"))
                .and_then(|v| v.as_str())
                .map(ToString::to_string);
            let update_obj = params.get("update")?;
            let kind = update_obj
                .get("sessionUpdate")
                .or_else(|| update_obj.get("type"))
                .and_then(|v| v.as_str())
                .unwrap_or("");

            let update = match kind {
                "agent_message_chunk" => AcpUpdate::AgentMessageChunk(
                    extract_chunk_text(update_obj).unwrap_or_default(),
                ),
                "agent_thought_chunk" => AcpUpdate::AgentThoughtChunk(
                    extract_chunk_text(update_obj).unwrap_or_default(),
                ),
                "usage_update" => {
                    let u = update_obj.get("usage").unwrap_or(update_obj);
                    AcpUpdate::Usage(UsageCounts {
                        input_tokens: u
                            .get("inputTokens")
                            .or_else(|| u.get("input_tokens"))
                            .and_then(|v| v.as_u64()),
                        output_tokens: u
                            .get("outputTokens")
                            .or_else(|| u.get("output_tokens"))
                            .and_then(|v| v.as_u64()),
                        thinking_tokens: u
                            .get("thoughtTokens")
                            .or_else(|| u.get("thinkingTokens"))
                            .or_else(|| u.get("thinking_tokens"))
                            .and_then(|v| v.as_u64()),
                    })
                }
                _ => AcpUpdate::Other,
            };
            return Some(AcpIncoming::SessionUpdate { session_id, update });
        }
        return Some(AcpIncoming::Ignored);
    }

    // Response matching a client request ID
    if let Some(id) = msg.get("id").and_then(|v| v.as_u64()) {
        let error = msg.get("error").map(|err| {
            err.get("message")
                .and_then(|v| v.as_str())
                .map(ToString::to_string)
                .unwrap_or_else(|| err.to_string())
        });
        let result = msg.get("result").cloned();
        return Some(AcpIncoming::Response { id, result, error });
    }

    Some(AcpIncoming::Ignored)
}

struct StickySessionCache {
    session_id: String,
    model: String,
    effort: String,
    last_messages: Vec<ChatMessage>,
}

struct AcpProcessHandle {
    child: Child,
    pid: u32,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
    sticky: Option<StickySessionCache>,
}

impl AcpProcessHandle {
    async fn send_json(&mut self, payload: &Value) -> Result<(), String> {
        let mut line = serde_json::to_string(payload)
            .map_err(|e| format!("Failed serializing ACP JSON-RPC payload: {e}"))?;
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|e| format!("Failed writing to agy acp stdin: {e}"))?;
        self.stdin
            .flush()
            .await
            .map_err(|e| format!("Failed flushing agy acp stdin: {e}"))
    }

    async fn next_json_message(&mut self) -> Result<Option<AcpIncoming>, String> {
        let mut buf = Vec::with_capacity(2048);
        loop {
            buf.clear();
            let n = self
                .stdout
                .read_until(b'\n', &mut buf)
                .await
                .map_err(|e| format!("Failed reading from agy acp stdout: {e}"))?;
            if n == 0 {
                return Ok(None);
            }
            let line = String::from_utf8_lossy(&buf)
                .trim_end_matches(['\r', '\n'])
                .to_string();
            if let Some(parsed) = parse_acp_line(&line) {
                return Ok(Some(parsed));
            }
        }
    }

    async fn call_simple(
        &mut self,
        method: &str,
        params: Value,
        timeout_secs: u64,
    ) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let req = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        });
        self.send_json(&req).await?;

        let deadline = tokio::time::sleep(std::time::Duration::from_secs(timeout_secs));
        tokio::pin!(deadline);

        loop {
            tokio::select! {
                _ = &mut deadline => {
                    return Err(format!("Timed out waiting for ACP `{method}` response."));
                }
                msg_res = self.next_json_message() => {
                    match msg_res? {
                        None => return Err(format!("agy acp closed stdout while waiting for `{method}`.")),
                        Some(AcpIncoming::PermissionRequest { id: perm_id }) => {
                            let deny = json!({
                                "jsonrpc": "2.0",
                                "id": perm_id,
                                "result": { "outcome": { "outcome": "cancelled" } }
                            });
                            let _ = self.send_json(&deny).await;
                        }
                        Some(AcpIncoming::Response { id: resp_id, result, error }) if resp_id == id => {
                            if let Some(err) = error {
                                return Err(format!("ACP `{method}` error: {err}"));
                            }
                            return Ok(result.unwrap_or(Value::Null));
                        }
                        Some(_) => {}
                    }
                }
            }
        }
    }
}

pub struct AcpEngine {
    inner: Mutex<Option<AcpProcessHandle>>,
}

impl Default for AcpEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AcpEngine {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(None),
        }
    }

    pub async fn shutdown(&self, state: &AppState) {
        let mut guard = self.inner.lock().await;
        if let Some(mut handle) = guard.take() {
            if handle.pid != 0 {
                let _ = kill_process_tree(handle.pid).await;
                state.unregister_bridge_child_pid(handle.pid);
            }
            let _ = handle.child.wait().await;
        }
    }

    async fn spawn_and_initialize(
        app: &AppHandle,
        state: &AppState,
        agy_bin: &Path,
        rp_workspace: &Path,
        with_agent_flag: bool,
    ) -> Result<AcpProcessHandle, String> {
        let bin_str = agy_bin.to_string_lossy().to_string();
        let mut cmd = headless_command(&bin_str);
        if with_agent_flag {
            cmd.args(["acp", "--agent", RP_AGENT_NAME]);
        } else {
            cmd.arg("acp");
        }
        cmd.current_dir(rp_workspace)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed spawning `agy acp`: {e}"))?;
        let pid = child.id().unwrap_or(0);
        if pid != 0 {
            state.register_bridge_child_pid(pid);
        }

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "Failed capturing agy acp stdin.".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Failed capturing agy acp stdout.".to_string())?;
        let stderr = child.stderr.take();

        let app_err = app.clone();
        let state_err = state.clone_arc_state();
        tokio::spawn(async move {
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
                                state_err.emit_log(&app_err, "bridge", "stderr", &strip_ansi(&line));
                            }
                        }
                        Err(_) => break,
                    }
                }
            }
        });

        let mut handle = AcpProcessHandle {
            child,
            pid,
            stdin,
            stdout: BufReader::new(stdout),
            next_id: 1,
            sticky: None,
        };

        let init_res = handle
            .call_simple(
                "initialize",
                json!({
                    "protocolVersion": 1,
                    "clientCapabilities": {},
                    "clientInfo": {
                        "name": "sillytavern-launcher-gui",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }),
                15,
            )
            .await;

        if let Err(err) = init_res {
            if handle.pid != 0 {
                let _ = kill_process_tree(handle.pid).await;
                state.unregister_bridge_child_pid(handle.pid);
            }
            let _ = handle.child.wait().await;
            return Err(err);
        }

        Ok(handle)
    }

    async fn ensure_connected<'a>(
        guard: &'a mut Option<AcpProcessHandle>,
        app: &AppHandle,
        state: &AppState,
        agy_bin: &Path,
        rp_workspace: &Path,
    ) -> Result<&'a mut AcpProcessHandle, String> {
        let alive = match guard.as_mut() {
            Some(h) => matches!(h.child.try_wait(), Ok(None)),
            None => false,
        };

        if !alive {
            if let Some(mut old) = guard.take() {
                if old.pid != 0 {
                    state.unregister_bridge_child_pid(old.pid);
                }
                let _ = old.child.wait().await;
            }
            let connected = match Self::spawn_and_initialize(app, state, agy_bin, rp_workspace, true).await {
                Ok(h) => h,
                Err(first_err) => {
                    state.emit_log(
                        app,
                        "bridge",
                        "stdout",
                        &format!(
                            "ACP with --agent flag did not initialize ({first_err}); retrying default `agy acp` in isolated RP workspace..."
                        ),
                    );
                    Self::spawn_and_initialize(app, state, agy_bin, rp_workspace, false).await?
                }
            };
            *guard = Some(connected);
        }

        Ok(guard.as_mut().expect("connected handle ensured"))
    }

    /// Runs a streaming RP completion through the warm `agy acp` process.
    /// Returns `Ok(sticky_reused)` if streaming completed/started cleanly, or `Err(msg)` if ACP failed before emitting any tokens (allowing Hybrid fallback to `agy -p`).
    #[allow(clippy::too_many_arguments)]
    pub async fn run_completion(
        &self,
        app: &AppHandle,
        state: &AppState,
        agy_bin: &Path,
        rp_workspace: &Path,
        model: &str,
        effort: &str,
        messages: &[ChatMessage],
        sticky_enabled: bool,
        timeout_secs: u64,
        mut cancel_rx: watch::Receiver<bool>,
        tx: mpsc::Sender<BridgeChunk>,
    ) -> Result<bool, String> {
        let mut guard = self.inner.lock().await;
        let handle = Self::ensure_connected(&mut guard, app, state, agy_bin, rp_workspace).await?;

        let mut sticky_reused = false;
        let (session_id, prompt_blocks) = if sticky_enabled {
            if let Some(cache) = &handle.sticky {
                if cache.model == model && cache.effort == effort {
                    if let Some(delta) = compute_sticky_delta(&cache.last_messages, messages) {
                        sticky_reused = true;
                        let (blocks, _) = format_delta_for_sticky_turn(&delta);
                        (cache.session_id.clone(), blocks)
                    } else {
                        let (blocks, _) = format_messages_for_rp(messages);
                        (String::new(), blocks)
                    }
                } else {
                    let (blocks, _) = format_messages_for_rp(messages);
                    (String::new(), blocks)
                }
            } else {
                let (blocks, _) = format_messages_for_rp(messages);
                (String::new(), blocks)
            }
        } else {
            let (blocks, _) = format_messages_for_rp(messages);
            (String::new(), blocks)
        };

        let active_session_id = if !session_id.is_empty() {
            session_id
        } else {
            let new_res = handle
                .call_simple(
                    "session/new",
                    json!({
                        "cwd": rp_workspace.to_string_lossy().to_string(),
                        "mcpServers": []
                    }),
                    20,
                )
                .await?;

            let sid = new_res
                .get("sessionId")
                .or_else(|| new_res.get("session_id"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| "ACP session/new response did not include sessionId.".to_string())?
                .to_string();

            // Best-effort model & effort configuration when supported by ACP session capabilities
            let _ = handle
                .call_simple(
                    "session/set_model",
                    json!({ "sessionId": sid, "modelId": model }),
                    8,
                )
                .await;
            let _ = handle
                .call_simple(
                    "session/set_config_option",
                    json!({ "sessionId": sid, "configId": "reasoning_effort", "value": effort }),
                    8,
                )
                .await;

            sid
        };

        let prompt_req_id = handle.next_id;
        handle.next_id += 1;
        let prompt_payload = json!({
            "jsonrpc": "2.0",
            "id": prompt_req_id,
            "method": "session/prompt",
            "params": {
                "sessionId": active_session_id,
                "prompt": build_acp_prompt_blocks(&prompt_blocks)
            }
        });
        handle.send_json(&prompt_payload).await?;

        let deadline = tokio::time::sleep(std::time::Duration::from_secs(timeout_secs.max(15)));
        tokio::pin!(deadline);

        let mut emitted_any = false;
        let mut accumulated_reply = String::new();
        let mut usage = UsageCounts::default();

        loop {
            tokio::select! {
                _ = &mut deadline => {
                    let cancel_msg = json!({
                        "jsonrpc": "2.0",
                        "method": "session/cancel",
                        "params": { "sessionId": active_session_id }
                    });
                    let _ = handle.send_json(&cancel_msg).await;
                    handle.sticky = None;
                    let msg = format!("ACP generation timed out after {timeout_secs}s.");
                    if emitted_any {
                        let _ = tx.send(BridgeChunk::Error(msg)).await;
                        return Ok(sticky_reused);
                    }
                    return Err(msg);
                }
                changed = cancel_rx.changed() => {
                    if changed.is_ok() && *cancel_rx.borrow() {
                        let cancel_msg = json!({
                            "jsonrpc": "2.0",
                            "method": "session/cancel",
                            "params": { "sessionId": active_session_id }
                        });
                        let _ = handle.send_json(&cancel_msg).await;
                        handle.sticky = None;
                        let _ = tx.send(BridgeChunk::Done {
                            finish_reason: "stop".to_string(),
                        }).await;
                        return Ok(sticky_reused);
                    }
                }
                msg_res = handle.next_json_message() => {
                    match msg_res {
                        Err(e) => {
                            // Drop broken ACP handle so next request respawns cleanly
                            if let Some(old) = guard.take() {
                                if old.pid != 0 {
                                    let _ = kill_process_tree(old.pid).await;
                                    state.unregister_bridge_child_pid(old.pid);
                                }
                            }
                            if emitted_any {
                                let _ = tx.send(BridgeChunk::Error(e)).await;
                                return Ok(sticky_reused);
                            }
                            return Err(e);
                        }
                        Ok(None) => {
                            if let Some(old) = guard.take() {
                                if old.pid != 0 {
                                    state.unregister_bridge_child_pid(old.pid);
                                }
                            }
                            let err = "agy acp exited unexpectedly during generation.".to_string();
                            if emitted_any {
                                let _ = tx.send(BridgeChunk::Error(err)).await;
                                return Ok(sticky_reused);
                            }
                            return Err(err);
                        }
                        Ok(Some(AcpIncoming::PermissionRequest { id: perm_id })) => {
                            let deny = json!({
                                "jsonrpc": "2.0",
                                "id": perm_id,
                                "result": { "outcome": { "outcome": "cancelled" } }
                            });
                            let _ = handle.send_json(&deny).await;
                        }
                        Ok(Some(AcpIncoming::SessionUpdate { update, .. })) => {
                            match update {
                                AcpUpdate::AgentMessageChunk(chunk) if !chunk.is_empty() => {
                                    emitted_any = true;
                                    accumulated_reply.push_str(&chunk);
                                    if tx.send(BridgeChunk::Content(chunk)).await.is_err() {
                                        let cancel_msg = json!({
                                            "jsonrpc": "2.0",
                                            "method": "session/cancel",
                                            "params": { "sessionId": active_session_id }
                                        });
                                        let _ = handle.send_json(&cancel_msg).await;
                                        handle.sticky = None;
                                        return Ok(sticky_reused);
                                    }
                                }
                                AcpUpdate::AgentThoughtChunk(thought) if !thought.is_empty() => {
                                    emitted_any = true;
                                    if tx.send(BridgeChunk::Thought(thought)).await.is_err() {
                                        let cancel_msg = json!({
                                            "jsonrpc": "2.0",
                                            "method": "session/cancel",
                                            "params": { "sessionId": active_session_id }
                                        });
                                        let _ = handle.send_json(&cancel_msg).await;
                                        handle.sticky = None;
                                        return Ok(sticky_reused);
                                    }
                                }
                                AcpUpdate::Usage(u) => {
                                    usage = u.clone();
                                    let _ = tx.send(BridgeChunk::Usage(u)).await;
                                }
                                _ => {}
                            }
                        }
                        Ok(Some(AcpIncoming::Response { id, result, error })) if id == prompt_req_id => {
                            if let Some(err) = error {
                                handle.sticky = None;
                                if emitted_any {
                                    let _ = tx.send(BridgeChunk::Error(err)).await;
                                    return Ok(sticky_reused);
                                }
                                return Err(err);
                            }
                            let finish_reason = result
                                .as_ref()
                                .and_then(|r| r.get("stopReason").or_else(|| r.get("stop_reason")))
                                .and_then(|v| v.as_str())
                                .map(|s| if s == "max_tokens" { "length" } else { "stop" })
                                .unwrap_or("stop")
                                .to_string();

                            if sticky_enabled {
                                let mut updated_history = messages.to_vec();
                                updated_history.push(ChatMessage {
                                    role: "assistant".to_string(),
                                    content: MessageContent::Text(accumulated_reply),
                                    name: None,
                                });
                                handle.sticky = Some(StickySessionCache {
                                    session_id: active_session_id,
                                    model: model.to_string(),
                                    effort: effort.to_string(),
                                    last_messages: updated_history,
                                });
                            } else {
                                handle.sticky = None;
                            }

                            if usage.input_tokens.is_some() || usage.output_tokens.is_some() {
                                let _ = tx.send(BridgeChunk::Usage(usage)).await;
                            }
                            let _ = tx.send(BridgeChunk::Done { finish_reason }).await;
                            return Ok(sticky_reused);
                        }
                        Ok(Some(_)) => {}
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_acp_streaming_chunks_and_permission_requests() {
        let msg_line = r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Hello!"}}}}"#;
        assert_eq!(
            parse_acp_line(msg_line),
            Some(AcpIncoming::SessionUpdate {
                session_id: Some("s1".to_string()),
                update: AcpUpdate::AgentMessageChunk("Hello!".to_string())
            })
        );

        let thought_line = r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"Planning reply..."}}}}"#;
        assert_eq!(
            parse_acp_line(thought_line),
            Some(AcpIncoming::SessionUpdate {
                session_id: Some("s1".to_string()),
                update: AcpUpdate::AgentThoughtChunk("Planning reply...".to_string())
            })
        );

        let perm_line = r#"{"jsonrpc":"2.0","id":77,"method":"session/request_permission","params":{"sessionId":"s1"}}"#;
        assert_eq!(
            parse_acp_line(perm_line),
            Some(AcpIncoming::PermissionRequest { id: json!(77) })
        );
    }

    #[test]
    fn builds_multimodal_acp_prompt_blocks() {
        let blocks = build_acp_prompt_blocks(&[
            PromptBlock::Text("Describe this.".to_string()),
            PromptBlock::Image {
                mime_type: "image/jpeg".to_string(),
                data_base64: "AAAA".to_string(),
            },
        ]);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0]["type"], "text");
        assert_eq!(blocks[1]["type"], "image");
        assert_eq!(blocks[1]["mimeType"], "image/jpeg");
    }
}
