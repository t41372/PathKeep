//! Positional authorship for annotated Codex model input. The rollout retains
//! the original blocks. This view only decides which belong in a person's prompt.
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum InputPart {
    Text,
    Media,
    Context,
    LegacyText,
    LegacyMedia,
    Unknown,
}

/// Borrow the parallel arrays so classifying an image never copies its data URL.
pub(crate) struct InputLabels<'a> {
    blocks: &'a [Value],
    kinds: &'a [Value],
    injected_context: bool,
}

impl<'a> InputLabels<'a> {
    pub fn read(item: &'a Value) -> Option<Self> {
        let blocks = item["content"].as_array()?;
        let kinds =
            item["internal_chat_message_metadata_passthrough"]["content_item_kinds"].as_array()?;
        let kind_at = |n: usize| kinds.get(n).and_then(Value::as_str);
        // All-unknown rows follow exactly the same reader and pairing paths as
        // rollouts written before labels, including the model-only EOF rule.
        if !(0..blocks.len()).any(|n| matches!(kind_at(n), Some(k) if k != "unknown")) {
            return None;
        }
        let has_fallback = (0..blocks.len()).any(|n| matches!(kind_at(n), None | Some("unknown")));
        let injected_context = has_fallback
            && blocks.iter().enumerate().any(|(n, b)| {
                !matches!(kind_at(n), Some("user.text" | "user.image" | "user.audio"))
                    && b["type"] == "input_text"
                    && b["text"].as_str().is_some_and(injected)
            });
        Some(Self { blocks, kinds, injected_context })
    }

    pub fn part(&self, n: usize) -> InputPart {
        use InputPart::*;
        let Some(block) = self.blocks.get(n) else { return Unknown };
        match self.kinds.get(n).and_then(Value::as_str) {
            Some("user.text") if block["type"] == "input_text" => {
                if self.delimiter(n) {
                    Context
                } else {
                    Text
                }
            }
            Some("user.image") if block["type"] == "input_image" => Media,
            Some("user.audio") if block["type"] == "input_audio" => Media,
            Some("user.text" | "user.image" | "user.audio") => Unknown,
            None | Some("unknown") if self.injected_context => Context,
            None | Some("unknown") => match block["type"].as_str() {
                Some("input_text") if self.legacy_image_delimiter(n) => Context,
                Some("input_text") => LegacyText,
                Some(
                    "input_image" | "image" | "local_image" | "input_audio" | "local_audio"
                    | "audio",
                ) => LegacyMedia,
                Some("mention" | "skill") => Context,
                _ => Unknown,
            },
            Some(_) => Context,
        }
    }

    fn legacy_image_delimiter(&self, n: usize) -> bool {
        image_envelope(&self.blocks[n..])
            || n.checked_sub(2).is_some_and(|start| image_envelope(&self.blocks[start..]))
    }

    fn delimiter(&self, n: usize) -> bool {
        let Some(text) = self.blocks[n]["text"].as_str() else { return false };
        let wraps = |i: usize, media, label| {
            self.blocks.get(i).is_some_and(|b| b["type"].as_str() == Some(media))
                && self
                    .kinds
                    .get(i)
                    .and_then(Value::as_str)
                    .is_none_or(|k| k == label || k == "unknown")
        };
        match text {
            "</image>" => n.checked_sub(1).is_some_and(|i| wraps(i, "input_image", "user.image")),
            "</audio>" => n.checked_sub(1).is_some_and(|i| wraps(i, "input_audio", "user.audio")),
            s if s == "<image>" || s.starts_with("<image name=") && s.ends_with('>') => {
                wraps(n + 1, "input_image", "user.image")
            }
            s if s == "<audio>" || s.starts_with("<audio name=") && s.ends_with('>') => {
                wraps(n + 1, "input_audio", "user.audio")
            }
            _ => false,
        }
    }
}

/// A literal tag typed by a person is text. Only the native triple around
/// an actual image block proves these two model-input spans are delimiters.
pub(crate) fn image_envelope(blocks: &[Value]) -> bool {
    let [open, image, close, ..] = blocks else { return false };
    if open["type"] != "input_text"
        || image["type"] != "input_image"
        || close["type"] != "input_text"
        || close["text"].as_str() != Some("</image>")
    {
        return false;
    }
    open["text"].as_str().is_some_and(|s| {
        s == "<image>"
            || s.strip_prefix("<image name=").and_then(|name| name.strip_suffix('>')).is_some()
    })
}

/// Legacy Codex user-role fragments generated as turn context.
pub(crate) fn injected(text: &str) -> bool {
    let s = text.trim_start();
    [
        "environment_context",
        "turn_aborted",
        "external_codex_apps_open_page",
        "recommended_plugins",
        "permissions",
        "permissions instructions",
        "developer_instructions",
        "user_instructions",
        "hook_context",
        "skill",
        "subagent_notification",
    ]
    .iter()
    .any(|tag| s.starts_with(&format!("<{tag}>")) && s.contains(&format!("</{tag}>")))
        || (s.starts_with("<user_action>")
            && s.contains("<context>User initiated a review task")
            && s.contains("<action>review</action>")
            && s.trim_end().ends_with("</user_action>"))
        || (s.starts_with("# AGENTS.md instructions for ")
            && s.contains("\n<INSTRUCTIONS>")
            && s.contains("</INSTRUCTIONS>"))
}
