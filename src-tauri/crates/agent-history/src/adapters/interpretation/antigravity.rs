//! Responsibilities: classify decoded step content for authored search and turn summaries.
//! Not responsible for: deciding child ownership before the session links are resolved.

use super::*;

pub(super) fn classify(row: &mut RecordInterpretation, value: &Value) {
    let decoded;
    let value = if value["type"] == "blob" {
        decoded = crate::adapters::antigravity::from_cell(value, row.locator.ordinal.0);
        &decoded.payload
    } else {
        value
    };
    let kind = value["kind"].as_str().unwrap_or("unknown_step_payload");
    if kind.starts_with("unknown_") {
        row.unknown(0);
        return;
    }
    let message = &value["message"];
    let role = message["role"].as_str();
    row.native_id = string(&message["id"]);
    if let Some(parts) = message["content"].as_array() {
        for (n, part) in parts.iter().enumerate() {
            match (role, part["type"].as_str()) {
                (Some("user"), Some("text")) => row.text(n, AuthoredClass::User, &part["text"]),
                (Some("assistant"), Some("text")) => {
                    row.text(n, AuthoredClass::Agent, &part["text"])
                }
                (Some("assistant"), Some("thinking")) => {
                    row.text(n, AuthoredClass::Thinking, &part["thinking"])
                }
                _ => row.cold(n),
            }
        }
        row.media_only_prompt = role == Some("user")
            && parts.iter().all(crate::read_model::parts::media_block)
            && (!parts.is_empty() || value["hasMediaReference"] == true);
    }
}
