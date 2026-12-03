//! Image slots for Codex user-message pairing. Digests can corroborate transformed
//! inputs; inline positions keep the original attachment keys for byte reads.
use crate::adapters::codex::{
    input_files::InputFile,
    user_content::{InputLabels, InputPart},
};
use serde_json::Value;
use sha2::{Digest, Sha256};

type Digest32 = [u8; 32];

struct Image {
    path: Option<Digest32>,
    reference: Option<Digest32>,
    inline_index: Option<usize>,
}

/// Image paths and references are compared within this capture only.
#[derive(Default)]
pub(in super::super) struct Images {
    items: Vec<Image>,
    /// Text left after model-side local image read errors are replaced by their paths.
    pub(super) prepared_text: Option<Digest32>,
}

impl Images {
    pub(super) fn prepared(blocks: &[Value], labels: Option<&InputLabels<'_>>) -> Self {
        let mut images = Vec::new();
        let mut inline = 0;
        let mut prepared_text = Sha256::new();
        let mut has_text = false;
        let mut has_error = false;
        for (n, part) in blocks.iter().enumerate() {
            let kind = labels.map(|labels| labels.part(n));
            if matches!(kind, Some(InputPart::Text | InputPart::LegacyText)) {
                // A failed local read becomes text in the model copy. Only a UI
                // local_image in this position can confirm this interpretation.
                if let Some(path) = part["text"]
                    .as_str()
                    .and_then(|s| s.strip_prefix("Codex could not read the local image at `"))
                    .and_then(|s| s.rsplit_once("`: ").map(|(path, _)| path))
                {
                    has_error = true;
                    images.push(Image {
                        path: digest(Some(path)),
                        reference: None,
                        inline_index: None,
                    });
                } else if let Some(text) = part["text"].as_str() {
                    prepared_text.update(text.as_bytes());
                    has_text = true;
                }
            }
            if part["type"] != "input_image"
                || !matches!(kind, None | Some(InputPart::Media | InputPart::LegacyMedia))
            {
                continue;
            }
            let url = part["image_url"].as_str();
            let inline_index = url
                .and_then(|u| u.strip_prefix("data:"))
                .and_then(|u| u.split_once(','))
                .filter(|(header, _)| header.ends_with(";base64"))
                .and_then(|(_, data)| {
                    // Keep the reader's native slot even when a damaged data URL
                    // cannot supply the local file. Validation uses bounded memory.
                    let index = inline;
                    inline += 1;
                    supplies_bytes(data).then_some(index)
                });
            let path = n
                .checked_sub(1)
                .and_then(|i| blocks[i]["text"].as_str())
                .and_then(|s| s.strip_prefix("<image name="))
                .and_then(|s| s.split_once(" path=\""))
                .and_then(|(_, s)| s.strip_suffix("\">"));
            images.push(Image {
                path: labels.and_then(|_| digest(path)),
                reference: labels.and_then(|_| digest(url.or(part["file_id"].as_str()))),
                inline_index,
            });
        }
        Self {
            items: images,
            prepared_text: (has_error && has_text).then(|| prepared_text.finalize().into()),
        }
    }

    pub(super) fn displayed(content: &Value) -> Self {
        let images = content
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|part| match part["type"].as_str() {
                Some("local_image") => Some(Image {
                    path: digest(part["path"].as_str()),
                    reference: None,
                    inline_index: None,
                }),
                Some("image") => Some(Image {
                    path: None,
                    reference: digest(part["image_url"].as_str().or(part["file_id"].as_str())),
                    inline_index: None,
                }),
                _ => None,
            })
            .collect();
        Self { items: images, prepared_text: None }
    }

    pub(super) fn heap_bytes(&self) -> usize {
        self.items.capacity() * size_of::<Image>()
    }

    /// After the message pair is confirmed, the nth UI image uses the nth
    /// image position in the model input, a failed read included, as in
    /// `pair`. Missing slots still need their files.
    pub(super) fn answer_input_files(&self, files: &mut Vec<InputFile>) {
        let mut slots = self.items.iter().enumerate();
        files.retain(|file| {
            let Some(slot) = file.image_slot else { return true };
            slots.find(|(i, _)| *i == slot).is_none_or(|(_, image)| image.inline_index.is_none())
        });
    }

    pub(super) fn pair(&self, ui: &Self) -> Option<Vec<(usize, usize)>> {
        if self.items.is_empty() || self.items.len() != ui.items.len() {
            return None;
        }
        let mut local_images = Vec::new();
        for (slot, (model, shown)) in self.items.iter().zip(&ui.items).enumerate() {
            if model.path.is_some() && model.path == shown.path {
                if let Some(index) = model.inline_index {
                    local_images.push((slot, index));
                }
            } else if model.reference.is_none() || model.reference != shown.reference {
                return None;
            }
        }
        Some(local_images)
    }
}

fn digest(value: Option<&str>) -> Option<Digest32> {
    value.map(|s| Sha256::digest(s.as_bytes()).into())
}

fn supplies_bytes(data: &str) -> bool {
    let mut decoded = base64::read::DecoderReader::new(
        data.as_bytes(),
        &base64::engine::general_purpose::STANDARD,
    );
    std::io::copy(&mut decoded, &mut std::io::sink()).is_ok_and(|bytes| bytes > 0)
}
