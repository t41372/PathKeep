//! Responsibilities: review and free the owner's retained conversation embeddings.
//! Not responsible for: granting permission to search or call a provider.
use super::{Empty, Refusal, backups, job, pages};
use crate::VaultSession;
use anyhow::Result;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use vault_core::{AiCapability, ControlGate, Vault, ai::conversation_vectors as vectors};

struct Preview {
    id: uuid::Uuid,
    owner: Weak<vault_store::Store>,
    kept: vectors::KeptIndex,
    expires: Instant,
}
static PREVIEW: Mutex<Option<Preview>> = Mutex::new(None);

pub use crate::data_kinds::ConfirmFreeIndex as Confirm;

/// Keep the Agent publication in the shared review even after its provider stops matching.
pub(crate) fn review(v: &Vault) -> Option<(Value, vectors::KeptIndex)> {
    let kept = vectors::review_index(v)?;
    let cfg = v.config();
    let generation = kept.generation.as_ref();
    let serving =
        generation.is_some_and(|g| super::chosen(cfg).is_some_and(|p| g.matches_config(p)));
    let entry = json!({
        "id": "agent",
        "kind": "agent",
        "providerId": generation.map(|g| &g.provider),
        "model": generation.map(|g| &g.model),
        "configured": generation.map(|g| cfg.ai.embedding_providers.iter().any(|p| p.id == g.provider)),
        "bytes": kept.bytes.to_string(),
        "pages": null,
        "urlRows": null,
        "passages": generation.map(|g| g.passages),
        "role": if serving { "serving" } else { "unused" },
        "chosen": false,
        "serving": serving,
        "buildState": null,
        "deleteBlockedBy": blocked(v, cfg).map(|r| r.code()),
    });
    Some((entry, kept))
}

/// A mixed selection must pass Agent's Free checks before any browsing files are removed.
pub(crate) fn check_off(v: &Vault) -> Result<()> {
    let cfg = crate::data_kinds::admitted_config(v.paths())?;
    if let Some(reason) = blocked(v, &cfg) {
        return Err(reason.into());
    }
    Ok(())
}

/// Both Settings dialogs offer removal under the same consent and build rules.
fn blocked(v: &Vault, cfg: &vault_core::AppConfig) -> Option<Refusal> {
    if cfg.agent_viewer.build_semantic_index
        && vault_core::ensure_ai_capability_enabled(cfg, AiCapability::SemanticIndex).is_ok()
    {
        return Some(Refusal::ActionUnavailable);
    }
    if job(v).is_some_and(|j| {
        matches!(j.state.lock().unwrap().phase, "running" | "paused" | "cancelling")
    }) {
        return Some(Refusal::Busy);
    }
    None
}
pub fn preview(s: &VaultSession, _: Empty) -> Result<Value> {
    let (v, _) = backups::admitted(s, true)?;
    let _gate = ControlGate::acquire(v.paths());
    check_off(&v)?;
    let kept = vectors::kept_index(v.agent_history()?.as_ref())?;
    let id = uuid::Uuid::new_v4();
    let receipt = json!({"previewId":id,"keptBytes":kept.bytes.to_string()});
    *PREVIEW.lock().unwrap() = Some(Preview {
        id,
        kept,
        owner: Arc::downgrade(v.store()),
        expires: Instant::now() + Duration::from_secs(300),
    });
    Ok(receipt)
}
pub fn free(s: &VaultSession, q: Confirm) -> Result<Value> {
    if !q.confirm {
        return Err(Refusal::InvalidRequest.into());
    }
    let (v, _) = backups::admitted(s, true)?;
    let _gate = ControlGate::acquire(v.paths());
    check_off(&v)?;
    let p = PREVIEW.lock().unwrap().take_if(|p| p.id == q.preview_id).ok_or(Refusal::Expired)?;
    if p.expires <= Instant::now() || !p.owner.ptr_eq(&Arc::downgrade(v.store())) {
        return Err(Refusal::Expired.into());
    }
    remove(&v, &p.kept)?;
    Ok(json!({"freedBytes":p.kept.bytes.to_string(),"keptBytes":"0"}))
}

/// Invalidate live rankings whenever either dialog frees the publication.
pub(crate) fn remove(v: &Vault, kept: &vectors::KeptIndex) -> Result<()> {
    if !vectors::free_kept_index(v.agent_history()?.as_ref(), kept)? {
        return Err(Refusal::Expired.into());
    }
    pages::forget(&v.paths().app_root);
    Ok(())
}
