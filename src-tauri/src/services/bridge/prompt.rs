use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum MessageContent {
    Text(String),
    Parts(Vec<ContentPart>),
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct ContentPart {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub image_url: Option<ImageUrlPart>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct ImageUrlPart {
    pub url: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: String,
    pub content: MessageContent,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum StopSequences {
    Single(String),
    Multiple(Vec<String>),
}

impl StopSequences {
    pub fn into_vec(self) -> Vec<String> {
        match self {
            StopSequences::Single(s) => {
                if s.is_empty() {
                    Vec::new()
                } else {
                    vec![s]
                }
            }
            StopSequences::Multiple(list) => list.into_iter().filter(|s| !s.is_empty()).collect(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChatCompletionRequest {
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub messages: Vec<ChatMessage>,
    #[serde(default)]
    pub stream: bool,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub stop: Option<StopSequences>,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    #[serde(default)]
    pub temperature: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptBlock {
    Text(String),
    Image { mime_type: String, data_base64: String },
}

pub fn normalize_effort(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "low" | "minimal" | "none" => Some("low"),
        "medium" | "med" => Some("medium"),
        "high" => Some("high"),
        "xhigh" | "extra" | "max" => Some("xhigh"),
        _ => None,
    }
}

/// Resolves `(model_id, effort)` from OpenAI `model` (supporting `:low`/`:medium`/`:high`/`:xhigh` suffixes),
/// SillyTavern's `reasoning_effort` body parameter, and bridge defaults.
pub fn parse_model_and_effort(
    requested_model: &str,
    body_effort: Option<&str>,
    default_model: &str,
    default_effort: &str,
) -> (String, String) {
    let trimmed = requested_model.trim();
    let (model_base, suffix_effort) = if let Some((left, right)) = trimmed.rsplit_once(':') {
        if let Some(eff) = normalize_effort(right) {
            (left.trim(), Some(eff))
        } else {
            (trimmed, None)
        }
    } else {
        (trimmed, None)
    };

    let model = if model_base.is_empty() {
        default_model.trim().to_string()
    } else {
        model_base.to_string()
    };

    let effort = suffix_effort
        .or_else(|| body_effort.and_then(normalize_effort))
        .or_else(|| normalize_effort(default_effort))
        .unwrap_or("medium")
        .to_string();

    (model, effort)
}

/// Parses a `data:image/<type>;base64,<payload>` URL into `(mime_type, base64_data)`.
pub fn parse_base64_image_data_url(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("data:")?;
    let (meta, data) = rest.split_once(',')?;
    if !meta.ends_with(";base64") {
        return None;
    }
    let mime = meta.strip_suffix(";base64")?.trim();
    if !mime.starts_with("image/") || data.trim().is_empty() {
        return None;
    }
    Some((mime.to_string(), data.trim().to_string()))
}

fn extract_message_text_and_images(msg: &ChatMessage) -> (String, Vec<(String, String)>) {
    match &msg.content {
        MessageContent::Text(s) => (s.clone(), Vec::new()),
        MessageContent::Parts(parts) => {
            let mut texts = Vec::new();
            let mut images = Vec::new();
            for p in parts {
                match p.kind.as_str() {
                    "text" => {
                        if let Some(t) = p.text.as_deref() {
                            texts.push(t.to_string());
                        }
                    }
                    "image_url" => {
                        if let Some(img) = &p.image_url {
                            if let Some(parsed) = parse_base64_image_data_url(&img.url) {
                                images.push(parsed);
                            }
                        }
                    }
                    _ => {}
                }
            }
            (texts.join("\n"), images)
        }
    }
}

/// Formats an OpenAI `messages[]` array into clean structured RP prompt blocks (for ACP) and plain text (for CLI stdin).
pub fn format_messages_for_rp(messages: &[ChatMessage]) -> (Vec<PromptBlock>, String) {
    let mut system_sections: Vec<String> = Vec::new();
    let mut dialogue_entries: Vec<(String, String)> = Vec::new();
    let mut images: Vec<(String, String)> = Vec::new();

    for msg in messages {
        let (text, mut msg_imgs) = extract_message_text_and_images(msg);
        images.append(&mut msg_imgs);

        let role = msg.role.trim().to_ascii_lowercase();
        if role == "system" || role == "developer" {
            if !text.trim().is_empty() {
                system_sections.push(text.trim().to_string());
            }
        } else {
            let speaker = if let Some(name) = msg.name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                format!("{role} ({name})")
            } else {
                match role.as_str() {
                    "assistant" => "Assistant".to_string(),
                    "user" => "User".to_string(),
                    other => other.to_string(),
                }
            };
            dialogue_entries.push((speaker, text));
        }
    }

    let trailing_prefill = if messages
        .last()
        .is_some_and(|m| m.role.eq_ignore_ascii_case("assistant"))
    {
        dialogue_entries.pop().map(|(_, text)| text)
    } else {
        None
    };

    let mut out = String::new();

    if !system_sections.is_empty() {
        out.push_str("=== SYSTEM & SCENARIO INSTRUCTIONS ===\n");
        out.push_str(&system_sections.join("\n\n"));
        out.push_str("\n\n");
    }

    if !dialogue_entries.is_empty() {
        out.push_str("=== CONVERSATION TRANSCRIPT ===\n");
        for (speaker, text) in &dialogue_entries {
            out.push_str(speaker);
            out.push_str(":\n");
            out.push_str(text);
            out.push_str("\n\n");
        }
    }

    if let Some(prefill) = trailing_prefill {
        out.push_str("=== CONTINUE FROM ASSISTANT PREFILL ===\n");
        out.push_str("Continue seamlessly from the partial assistant response below without repeating it:\n");
        out.push_str(&prefill);
    } else {
        out.push_str("=== RESPONSE ===\nWrite only the next in-character Assistant reply.");
    }

    let mut blocks = vec![PromptBlock::Text(out.clone())];
    for (mime_type, data_base64) in images {
        blocks.push(PromptBlock::Image {
            mime_type,
            data_base64,
        });
    }

    (blocks, out)
}

/// Formats only the newly appended user message(s) for a Smart Sticky Session turn.
pub fn format_delta_for_sticky_turn(delta: &[ChatMessage]) -> (Vec<PromptBlock>, String) {
    let mut parts = Vec::new();
    let mut images = Vec::new();
    for msg in delta {
        let (text, mut msg_imgs) = extract_message_text_and_images(msg);
        images.append(&mut msg_imgs);
        if !text.trim().is_empty() {
            parts.push(text);
        }
    }
    let combined = parts.join("\n\n");
    let mut blocks = vec![PromptBlock::Text(combined.clone())];
    for (mime_type, data_base64) in images {
        blocks.push(PromptBlock::Image {
            mime_type,
            data_base64,
        });
    }
    (blocks, combined)
}

/// Determines whether `next` is a pure user-turn continuation of `prev` (allowing ACP session reuse).
/// Returns `None` on ANY edit, swipe, deletion, Lorebook change, or assistant prefill.
pub fn compute_sticky_delta(prev: &[ChatMessage], next: &[ChatMessage]) -> Option<Vec<ChatMessage>> {
    if prev.is_empty() || next.len() <= prev.len() {
        return None;
    }
    if next[..prev.len()] != *prev {
        return None;
    }
    let tail = &next[prev.len()..];
    if tail.iter().all(|m| m.role.eq_ignore_ascii_case("user")) {
        Some(tail.to_vec())
    } else {
        None
    }
}

/// Truncates text at the earliest matching stop sequence, returning `(trimmed_text, hit_stop)`.
pub fn apply_stop_sequences(text: &str, stops: &[String]) -> (String, bool) {
    let mut earliest: Option<usize> = None;
    for stop in stops {
        if stop.is_empty() {
            continue;
        }
        if let Some(pos) = text.find(stop.as_str()) {
            earliest = Some(match earliest {
                Some(prev) => prev.min(pos),
                None => pos,
            });
        }
    }
    match earliest {
        Some(idx) => (text[..idx].to_string(), true),
        None => (text.to_string(), false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(role: &str, text: &str) -> ChatMessage {
        ChatMessage {
            role: role.to_string(),
            content: MessageContent::Text(text.to_string()),
            name: None,
        }
    }

    #[test]
    fn parses_model_and_effort_precedence() {
        assert_eq!(
            parse_model_and_effort("gemini-4-neon:high", Some("low"), "gemini-4-hydrogen", "medium"),
            ("gemini-4-neon".to_string(), "high".to_string())
        );
        assert_eq!(
            parse_model_and_effort("gemini-4-carbon", Some("max"), "gemini-4-neon", "medium"),
            ("gemini-4-carbon".to_string(), "xhigh".to_string())
        );
        assert_eq!(
            parse_model_and_effort("", None, "gemini-4-neon", "low"),
            ("gemini-4-neon".to_string(), "low".to_string())
        );
    }

    #[test]
    fn formats_rp_messages_with_prefill_and_multimodal_images() {
        let messages = vec![
            msg("system", "Character: Aria, a tavern keeper."),
            ChatMessage {
                role: "user".to_string(),
                content: MessageContent::Parts(vec![
                    ContentPart {
                        kind: "text".to_string(),
                        text: Some("Look at this map.".to_string()),
                        image_url: None,
                    },
                    ContentPart {
                        kind: "image_url".to_string(),
                        text: None,
                        image_url: Some(ImageUrlPart {
                            url: "data:image/png;base64,iVBORw0KGgo=".to_string(),
                        }),
                    },
                ]),
                name: None,
            },
            msg("assistant", "*Aria leans over the counter*"),
        ];

        let (blocks, plain) = format_messages_for_rp(&messages);
        assert!(plain.contains("SYSTEM & SCENARIO INSTRUCTIONS"));
        assert!(plain.contains("Character: Aria"));
        assert!(plain.contains("Look at this map."));
        assert!(plain.contains("CONTINUE FROM ASSISTANT PREFILL"));
        assert!(plain.contains("*Aria leans over the counter*"));
        assert_eq!(blocks.len(), 2);
        assert_eq!(
            blocks[1],
            PromptBlock::Image {
                mime_type: "image/png".to_string(),
                data_base64: "iVBORw0KGgo=".to_string()
            }
        );
    }

    #[test]
    fn sticky_delta_detects_append_vs_edit_or_swipe() {
        let base = vec![
            msg("system", "Lore"),
            msg("user", "Hi"),
            msg("assistant", "Hello traveler!"),
        ];
        let appended = vec![
            msg("system", "Lore"),
            msg("user", "Hi"),
            msg("assistant", "Hello traveler!"),
            msg("user", "Pour me an ale."),
        ];
        let delta = compute_sticky_delta(&base, &appended).expect("strict append should match");
        assert_eq!(delta.len(), 1);
        assert_eq!(delta[0], msg("user", "Pour me an ale."));

        // Lorebook changed -> must invalidate sticky session
        let edited_lore = vec![
            msg("system", "Lore + New World Info"),
            msg("user", "Hi"),
            msg("assistant", "Hello traveler!"),
            msg("user", "Pour me an ale."),
        ];
        assert!(compute_sticky_delta(&base, &edited_lore).is_none());

        // Swipe (last assistant removed) -> shorter -> must invalidate
        let swiped = vec![msg("system", "Lore"), msg("user", "Hi")];
        assert!(compute_sticky_delta(&base, &swiped).is_none());
    }

    #[test]
    fn applies_stop_sequences_cleanly() {
        let (trimmed, hit) = apply_stop_sequences(
            "Hello there!\nUser: Wait",
            &["\nUser:".to_string(), "END".to_string()],
        );
        assert!(hit);
        assert_eq!(trimmed, "Hello there!");
    }
}
