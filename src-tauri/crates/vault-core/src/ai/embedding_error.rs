//! Responsibilities: identify failures at an embedding service boundary through anyhow contexts.
//! Not responsible for: retry timing, queue outcomes or configuration errors.

/// Lets workers pause an unavailable service without guessing from translated error text.
#[derive(Debug, thiserror::Error)]
#[error("embedding service unavailable")]
pub struct EmbeddingServiceError {
    #[source]
    source: anyhow::Error,
    /// Keep the service's reply separate from the diagnostic chain used for logging.
    pub message: Option<String>,
    pub model_error: Option<crate::EmbeddingModelError>,
}

impl EmbeddingServiceError {
    #[cfg(not(test))]
    pub(super) fn wrap(source: anyhow::Error) -> anyhow::Error {
        Self::new(source).into()
    }

    pub(super) fn new(source: anyhow::Error) -> Self {
        Self { source, message: None, model_error: None }
    }

    pub(super) fn reply(source: anyhow::Error, message: String) -> Self {
        Self { message: Some(message), ..Self::new(source) }
    }
}
