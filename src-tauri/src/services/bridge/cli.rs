use crate::process::runner::{headless_command, kill_process_tree, strip_ansi};
use crate::services::bridge::agy::RP_AGENT_NAME;
use crate::services::bridge::{BridgeChunk, UsageCounts};
use crate::state::AppState;
use serde_json::Value;
use std::path::Path;
use tauri::AppHandle;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, watch};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliNdjsonEvent {
    Init {
        session_id: Option<String>,
        model: Option<String>,
    },
    StepUpdate {
        state: String,
    },
    DeltaText(String),
    DeltaThought(String),
    Result {
        success: bool,
        response: String,
        error: Option<String>,
        usage: UsageCounts,
    },
}

fn extract_usage(val: &Value) -> UsageCounts {
    let u = val.get("usage").unwrap_or(val);
    UsageCounts {
        input_tokens: u
            .get("input_tokens")
            .or_else(|| u.get("inputTokens"))
            .or_else(|| u.get("prompt_tokens"))
            .and_then(|v| v.as_u64()),
        output_tokens: u
            .get("output_tokens")
            .or_else(|| u.get("outputTokens"))
            .or_else(|| u.get("completion_tokens"))
            .and_then(|v| v.as_u64()),
        thinking_tokens: u
            .get("thinking_tokens")
            .or_else(|| u.get("thinkingTokens"))
            .or_else(|| u.get("thoughtTokens"))
            .and_then(|v| v.as_u64()),
    }
}

/// Parses a single NDJSON line emitted by `agy -p --output-format stream-json`.
pub fn parse_cli_ndjson_line(line: &str) -> Option<CliNdjsonEvent> {
    let trimmed = line.trim();
    if trimmed.is_empty() || !trimmed.starts_with('{') {
        return None;
    }
    let json: Value = serde_json::from_str(trimmed).ok()?;
    let event_kind = json
        .get("event")
        .or_else(|| json.get("type"))
        .and_then(|v| v.as_str())
        .unwrap_or("");

    match event_kind {
        "init" => Some(CliNdjsonEvent::Init {
            session_id: json
                .get("session_id")
                .or_else(|| json.get("sessionId"))
                .and_then(|v| v.as_str())
                .map(ToString::to_string),
            model: json
                .get("model")
                .and_then(|v| v.as_str())
                .map(ToString::to_string),
        }),
        "step_update" => Some(CliNdjsonEvent::StepUpdate {
            state: json
                .get("state")
                .and_then(|v| v.as_str())
                .unwrap_or("ACTIVE")
                .to_string(),
        }),
        "text_delta" | "content_delta" | "agent_message_chunk" => json
            .get("text")
            .or_else(|| json.get("delta"))
            .or_else(|| json.get("content").and_then(|c| c.get("text")))
            .and_then(|v| v.as_str())
            .map(|s| CliNdjsonEvent::DeltaText(s.to_string())),
        "thought_delta" | "thinking_delta" | "agent_thought_chunk" => json
            .get("text")
            .or_else(|| json.get("delta"))
            .or_else(|| json.get("content").and_then(|c| c.get("text")))
            .and_then(|v| v.as_str())
            .map(|s| CliNdjsonEvent::DeltaThought(s.to_string())),
        "result" => {
            let status_str = json
                .get("status")
                .and_then(|v| v.as_str())
                .unwrap_or("SUCCESS");
            let success = status_str.eq_ignore_ascii_case("SUCCESS")
                || status_str.eq_ignore_ascii_case("OK")
                || status_str.eq_ignore_ascii_case("COMPLETED");
            let response = json
                .get("response")
                .or_else(|| json.get("text"))
                .or_else(|| json.get("output"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let error = if success {
                None
            } else {
                json.get("error")
                    .or_else(|| json.get("message"))
                    .and_then(|v| v.as_str())
                    .map(ToString::to_string)
                    .or_else(|| Some(format!("agy CLI finished with status: {status_str}")))
            };
            Some(CliNdjsonEvent::Result {
                success,
                response,
                error,
                usage: extract_usage(&json),
            })
        }
        "error" => {
            let msg = json
                .get("error")
                .or_else(|| json.get("message"))
                .and_then(|v| v.as_str())
                .unwrap_or("Unknown error from agy CLI")
                .to_string();
            Some(CliNdjsonEvent::Result {
                success: false,
                response: String::new(),
                error: Some(msg),
                usage: UsageCounts::default(),
            })
        }
        _ => None,
    }
}

/// Runs a single stateless completion via `agy -p --output-format stream-json`,
/// piping the prompt over `stdin` to avoid Windows command-line length limits.
#[allow(clippy::too_many_arguments)]
pub async fn run_cli_completion(
    app: &AppHandle,
    state: &AppState,
    agy_bin: &Path,
    rp_workspace: &Path,
    model: &str,
    effort: &str,
    plain_prompt: &str,
    timeout_secs: u64,
    mut cancel_rx: watch::Receiver<bool>,
    tx: mpsc::Sender<BridgeChunk>,
) {
    let bin_str = agy_bin.to_string_lossy().to_string();
    let mut cmd = headless_command(&bin_str);
    cmd.args([
        "-p",
        "--output-format",
        "stream-json",
        "--disable-slash-commands",
        "--agent",
        RP_AGENT_NAME,
        "--model",
        model,
        "--effort",
        effort,
    ])
    .current_dir(rp_workspace)
    .stdin(std::process::Stdio::piped())
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = tx
                .send(BridgeChunk::Error(format!(
                    "Failed starting `agy -p`: {e}"
                )))
                .await;
            return;
        }
    };

    let pid = child.id().unwrap_or(0);
    if pid != 0 {
        state.register_bridge_child_pid(pid);
    }

    if let Some(mut stdin) = child.stdin.take() {
        let prompt_bytes = plain_prompt.as_bytes().to_vec();
        tokio::spawn(async move {
            let _ = stdin.write_all(&prompt_bytes).await;
            let _ = stdin.shutdown().await;
        });
    }

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let app_err = app.clone();
    let state_err = state.clone_arc_state();
    let stderr_handle = tokio::spawn(async move {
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
                            state_err.emit_log(&app_err, "bridge", "stderr", &line);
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

    let deadline = tokio::time::sleep(std::time::Duration::from_secs(timeout_secs.max(15)));
    tokio::pin!(deadline);

    let mut sent_any_text = false;
    let mut saw_terminal_result = false;
    let mut fallback_raw_stdout = String::new();
    let mut cancelled_or_timed_out = false;

    if let Some(stream) = stdout {
        let mut reader = BufReader::new(stream);
        let mut buf = Vec::with_capacity(2048);

        loop {
            buf.clear();
            tokio::select! {
                _ = &mut deadline => {
                    cancelled_or_timed_out = true;
                    if pid != 0 {
                        let _ = kill_process_tree(pid).await;
                    }
                    let _ = tx.send(BridgeChunk::Error(format!(
                        "Antigravity CLI request timed out after {timeout_secs}s."
                    ))).await;
                    break;
                }
                changed = cancel_rx.changed() => {
                    if changed.is_ok() && *cancel_rx.borrow() {
                        cancelled_or_timed_out = true;
                        if pid != 0 {
                            let _ = kill_process_tree(pid).await;
                        }
                        let _ = tx.send(BridgeChunk::Done {
                            finish_reason: "stop".to_string(),
                        }).await;
                        break;
                    }
                }
                read_res = reader.read_until(b'\n', &mut buf) => {
                    match read_res {
                        Ok(0) => break,
                        Ok(_) => {
                            let line = String::from_utf8_lossy(&buf)
                                .trim_end_matches(['\r', '\n'])
                                .to_string();
                            if line.trim().is_empty() {
                                continue;
                            }
                            if let Some(ev) = parse_cli_ndjson_line(&line) {
                                match ev {
                                    CliNdjsonEvent::Init { .. } | CliNdjsonEvent::StepUpdate { .. } => {}
                                    CliNdjsonEvent::DeltaText(delta) => {
                                        if !delta.is_empty() {
                                            sent_any_text = true;
                                            if tx.send(BridgeChunk::Content(delta)).await.is_err() {
                                                cancelled_or_timed_out = true;
                                                if pid != 0 {
                                                    let _ = kill_process_tree(pid).await;
                                                }
                                                break;
                                            }
                                        }
                                    }
                                    CliNdjsonEvent::DeltaThought(thought) => {
                                        if !thought.is_empty()
                                            && tx.send(BridgeChunk::Thought(thought)).await.is_err()
                                        {
                                            cancelled_or_timed_out = true;
                                            if pid != 0 {
                                                let _ = kill_process_tree(pid).await;
                                            }
                                            break;
                                        }
                                    }
                                    CliNdjsonEvent::Result {
                                        success,
                                        response,
                                        error,
                                        usage,
                                    } => {
                                        saw_terminal_result = true;
                                        if !success {
                                            let _ = tx.send(BridgeChunk::Error(
                                                error.unwrap_or_else(|| "agy CLI returned an error.".to_string())
                                            )).await;
                                            break;
                                        }
                                        if !sent_any_text && !response.is_empty() {
                                            sent_any_text = true;
                                            let _ = tx.send(BridgeChunk::Content(response)).await;
                                        }
                                        let _ = tx.send(BridgeChunk::Usage(usage)).await;
                                        let _ = tx.send(BridgeChunk::Done {
                                            finish_reason: "stop".to_string(),
                                        }).await;
                                        break;
                                    }
                                }
                            } else {
                                fallback_raw_stdout.push_str(&line);
                                fallback_raw_stdout.push('\n');
                            }
                        }
                        Err(_) => break,
                    }
                }
            }
        }
    }

    let exit_status = child.wait().await.ok();
    if pid != 0 {
        state.unregister_bridge_child_pid(pid);
    }
    let stderr_text = stderr_handle.await.unwrap_or_default();

    if cancelled_or_timed_out || saw_terminal_result {
        return;
    }

    let succeeded = exit_status.is_some_and(|s| s.success());
    if succeeded {
        let plain = strip_ansi(&fallback_raw_stdout).trim().to_string();
        if !sent_any_text && !plain.is_empty() {
            let _ = tx.send(BridgeChunk::Content(plain)).await;
        }
        let _ = tx
            .send(BridgeChunk::Done {
                finish_reason: "stop".to_string(),
            })
            .await;
    } else {
        let code = exit_status.and_then(|s| s.code()).unwrap_or(-1);
        let detail = stderr_text
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("agy CLI exited without returning a response");
        let _ = tx
            .send(BridgeChunk::Error(format!(
                "agy CLI failed (exit code {code}): {detail}"
            )))
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_agy_stream_json_lifecycle() {
        let init = parse_cli_ndjson_line(
            r#"{"event":"init","session_id":"conv_123","model":"gemini-4-neon"}"#,
        );
        assert_eq!(
            init,
            Some(CliNdjsonEvent::Init {
                session_id: Some("conv_123".to_string()),
                model: Some("gemini-4-neon".to_string()),
            })
        );

        let step = parse_cli_ndjson_line(
            r#"{"event":"step_update","state":"ACTIVE","step_type":"thinking"}"#,
        );
        assert_eq!(
            step,
            Some(CliNdjsonEvent::StepUpdate {
                state: "ACTIVE".to_string()
            })
        );

        let res = parse_cli_ndjson_line(
            r#"{"event":"result","status":"SUCCESS","response":"Hello traveler!","usage":{"input_tokens":420,"output_tokens":18,"thinking_tokens":64}}"#,
        );
        assert_eq!(
            res,
            Some(CliNdjsonEvent::Result {
                success: true,
                response: "Hello traveler!".to_string(),
                error: None,
                usage: UsageCounts {
                    input_tokens: Some(420),
                    output_tokens: Some(18),
                    thinking_tokens: Some(64),
                },
            })
        );
    }
}
