//! Local files mentioned by one UI input. Only an ordered image slot can be
//! satisfied by its model counterpart. These paths are never opened here.
use serde_json::Value;

#[derive(Debug)]
pub(crate) struct InputFile {
    pub path: String,
    pub image_slot: Option<usize>,
}

impl InputFile {
    fn push(files: &mut Vec<Self>, path: &Value, slot: Option<usize>) {
        if let Some(path) = path.as_str() {
            files.push(Self { path: path.into(), image_slot: slot });
        }
    }

    pub(crate) fn in_record(record: &Value) -> Vec<Self> {
        let mut files = Vec::new();
        if record["type"] != "event_msg" {
            return files;
        }
        let p = &record["payload"];
        if p["type"] == "item_completed" && p["item"]["type"] == "UserMessage" {
            let item = &p["item"];
            let mut slot = 0;
            for part in item["content"].as_array().into_iter().flatten() {
                match part["type"].as_str() {
                    Some("image") => slot += 1,
                    Some("local_image") => {
                        Self::push(&mut files, &part["path"], Some(slot));
                        slot += 1;
                    }
                    Some("local_audio") => Self::push(&mut files, &part["path"], None),
                    _ => {}
                }
            }
            for part in item["output"].as_array().into_iter().flatten() {
                if matches!(part["type"].as_str(), Some("local_image" | "local_audio")) {
                    Self::push(&mut files, &part["path"], None);
                }
            }
        } else if p["type"] == "user_message" {
            let ordered = legacy_images_are_local(p);
            for (i, path) in p["local_images"].as_array().into_iter().flatten().enumerate() {
                Self::push(&mut files, path, ordered.then_some(i));
            }
            for path in p["local_audio"].as_array().into_iter().flatten() {
                Self::push(&mut files, path, None);
            }
        }
        files
    }
}

/// The old event separates local paths from inline and uploaded images. Their
/// relative positions are recoverable from local_images alone in this case.
pub(crate) fn legacy_images_are_local(p: &Value) -> bool {
    ["images", "file_ids"].iter().all(|key| p[key].as_array().is_none_or(Vec::is_empty))
}
