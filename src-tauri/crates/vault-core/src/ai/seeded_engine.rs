//! Responsibilities: an embedding service for tests and fixtures that gives every text its own
//! fixed direction, and a build of the browsing semantic index that uses it as the queue would.
//! Not responsible for: what any test asserts, or meaning: unrelated texts get unrelated vectors.
//! Failure modes: a text gets a different vector on another run or in another process, a
//! vector is not unit length, or the build takes a path the queue's build doesn't.
use crate::ai::{
    AiProviderRuntime, EmbeddingDescriptor, EmbeddingDtype, EmbeddingPooling, EmbeddingProvider,
    EmbeddingRole,
};
use anyhow::Result;
use sha2::{Digest, Sha256};

/// A unit vector of `dim` pointing somewhere unrelated to every other seed's.
pub(crate) fn vector(mut seed: u64, dim: usize) -> Vec<f32> {
    seed |= 1;
    let mut row = (0..dim)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 40) as f32 / (1_u32 << 23) as f32 - 1.
        })
        .collect::<Vec<_>>();
    let norm = row.iter().map(|x| x * x).sum::<f32>().sqrt();
    row.iter_mut().for_each(|x| *x /= norm);
    row
}

/// An embedding service that gives each text its own direction, the same every time. Texts
/// end up as unrelated as different searches mostly are, so linkage does the work it does on
/// a real archive, and no model runs.
pub(crate) struct Seeded {
    pub provider: String,
    pub model: String,
    pub dim: usize,
    /// Stands for an engine in this process, like the in-app model, rather than a service a
    /// build keeps the answers of.
    pub in_process: bool,
}

impl EmbeddingProvider for Seeded {
    async fn embed(&self, texts: &[String], _role: EmbeddingRole) -> Result<Vec<Vec<f32>>> {
        Ok(texts
            .iter()
            .map(|text| {
                let digest = Sha256::digest(text.as_bytes());
                vector(u64::from_le_bytes(digest[..8].try_into().unwrap()), self.dim)
            })
            .collect())
    }
    fn model_id(&self) -> &str {
        &self.model
    }
    fn in_process(&self) -> bool {
        self.in_process
    }
    fn descriptor(&self) -> EmbeddingDescriptor {
        EmbeddingDescriptor {
            provider_id: self.provider.clone(),
            model_id: self.model.clone(),
            effective_dim: Some(self.dim),
            dtype: EmbeddingDtype::Float32,
            normalized: true,
            pooling: EmbeddingPooling::Unknown,
            instruction_template: None,
        }
    }
}

/// Builds `provider`'s index as the queue does, with seeded vectors of `dim`: everything but
/// the service is real. `rebuild` makes every vector again.
pub async fn build_seeded(
    vault: &crate::Vault,
    provider: &AiProviderRuntime,
    dim: usize,
    rebuild: bool,
) -> Result<crate::AiIndexReport> {
    let engine = Seeded {
        provider: provider.config.id.clone(),
        model: provider.config.default_model.clone(),
        dim,
        in_process: true,
    };
    let request = crate::AiIndexRequest { full_rebuild: rebuild, ..Default::default() };
    crate::ai::indexing::build_ai_index_on(vault, provider, engine, &request, None, None).await
}

/// The same build for fixtures in other crates, which have no async runtime of their own.
#[cfg(feature = "test-fixtures")]
pub fn build_seeded_blocking(
    vault: &crate::Vault,
    provider: &AiProviderRuntime,
    dim: usize,
    rebuild: bool,
) -> Result<crate::AiIndexReport> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(build_seeded(vault, provider, dim, rebuild))
}
