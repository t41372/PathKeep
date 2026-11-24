//! HTTP router for the dev-only IPC bridge.
//!
//! ## Responsibilities
//!
//! - Build the localhost HTTP routes used by browser automation.
//! - Decode JSON request bodies into `serde_json::Value` before dispatch.
//! - Shape HTTP-level error envelopes for invalid JSON and command failures.
//!
//! ## Not responsible for
//!
//! - Choosing which desktop command names exist.
//! - Calling worker bridge implementations directly.
//! - Starting the TCP listener or deciding whether the bridge is enabled.
//!
//! ## Dependencies
//!
//! - `axum` for the feature-gated local HTTP surface.
//! - `tower-http` CORS middleware for the local browser allow-list.
//! - Parent-module dispatch/state types for the command mirror.
//!
//! ## Performance notes
//!
//! The bridge serves every connection from one thread. Each command runs on
//! the blocking pool, as the desktop app runs every command through
//! `run_blocking_command`, so a long import or rebuild does not hold up other
//! requests or the event streams while it runs.

use anyhow::{Context, Result};
use axum::{
    Router,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderValue, Method, StatusCode},
    routing::{get, post},
};
use serde_json::{Value, json};
use tower_http::cors::{AllowOrigin, Any, CorsLayer};

use super::{DevIpcBridgeState, config::DevIpcBridgeConfig, dispatch::dispatch_command};
use crate::PRODUCT_DISPLAY_NAME;

/// Builds the health, command and event routes for the local browser mirror.
///
/// Invalid CORS origins fail startup rather than weakening the localhost-only
/// development boundary. The returned router carries cloned bridge state for
/// each request; it does not own any long-running task execution.
pub(super) fn build_router(
    state: DevIpcBridgeState,
    config: &DevIpcBridgeConfig,
) -> Result<Router> {
    let allowed_origins = config
        .allowed_origins
        .iter()
        .map(|origin| HeaderValue::from_str(origin))
        .collect::<Result<Vec<_>, _>>()
        .context("parsing PathKeep dev IPC allowed origins")?;

    let cors = CorsLayer::new()
        .allow_methods([Method::GET, Method::POST])
        .allow_headers(Any)
        .allow_origin(AllowOrigin::list(allowed_origins));

    Ok(Router::new()
        .route("/health", get(bridge_health))
        .route("/previews/{stream_id}/events", get(super::preview::events))
        .route("/events", get(super::events::events))
        .route("/searches/{session_id}/events", get(super::search::events))
        .route("/commands/{command}", post(bridge_invoke))
        .layer(cors)
        .with_state(state))
}

/// Returns a tiny readiness payload for browser automation.
///
/// The health route intentionally exposes only product/runtime/port metadata,
/// not archive status or user data, because it is meant to identify the dev
/// transport rather than become another read model. The process id lets an E2E
/// spec stop this app the way a crash would, and see the restarted one answer.
async fn bridge_health(
    State(state): State<DevIpcBridgeState>,
) -> Result<axum::Json<Value>, (StatusCode, axum::Json<Value>)> {
    Ok(axum::Json(json!({
        "ok": true,
        "productName": PRODUCT_DISPLAY_NAME,
        "runtime": "browser-desktop-bridge",
        "port": state.port,
        "pid": std::process::id(),
    })))
}

/// Accepts one mirrored desktop command invocation from a local browser.
///
/// Empty request bodies map to an empty JSON object so no-argument commands can
/// use the same endpoint as typed commands. Malformed JSON is rejected before
/// dispatch. Command failures carry the native error envelope and its legacy message alias.
///
/// The command runs on the blocking pool, like a desktop command: run on the
/// bridge's one thread, an import answered nothing else until it was done, so a
/// test could neither read the import's progress nor see its events. The
/// command still runs inside this runtime's `block_on`, so work that builds or
/// drops a runtime of its own keeps its own hop in `dispatch`.
async fn bridge_invoke(
    State(state): State<DevIpcBridgeState>,
    Path(command): Path<String>,
    body: Bytes,
) -> Result<axum::Json<Value>, (StatusCode, axum::Json<Value>)> {
    let payload = if body.is_empty() {
        Value::Object(Default::default())
    } else {
        serde_json::from_slice(&body)
            .map_err(|error| bad_request(format!("Invalid JSON payload: {error}")))?
    };

    let runtime = tokio::runtime::Handle::current();
    let name = command.clone();
    tokio::task::spawn_blocking(move || {
        runtime.block_on(dispatch_command(&state, &command, payload))
    })
    .await
    .unwrap_or_else(|error| {
        Err(crate::command_error::CommandError::internal(format!("{name} join failed: {error}")))
    })
    .map(axum::Json)
    .map_err(internal_error)
}

/// Shapes client-side request decoding failures as JSON.
fn bad_request(message: String) -> (StatusCode, axum::Json<Value>) {
    (StatusCode::BAD_REQUEST, axum::Json(json!({ "error": message })))
}

/// Preserve the native command error and expose its message under the legacy HTTP alias.
fn internal_error(error: crate::command_error::CommandError) -> (StatusCode, axum::Json<Value>) {
    let mut body = json!(error);
    body["error"] = Value::String(error.message);
    (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::SessionState;

    fn bridge_state() -> DevIpcBridgeState {
        DevIpcBridgeState::without_app(SessionState::default(), 43117)
    }

    fn bridge_config() -> DevIpcBridgeConfig {
        DevIpcBridgeConfig {
            port: 43117,
            allowed_origins: vec!["http://127.0.0.1:1420".to_string()],
        }
    }

    #[test]
    fn command_error_body_matches_native_serialization_plus_error_alias() {
        use crate::command_error::CommandError;
        use vault_store::{Db, Error, OpenStage, StoreOpenFailure};

        let cause = Error::AccessUnavailable(std::sync::Arc::new(StoreOpenFailure {
            role: Db::AgentHistoryEvidence,
            path: "archive/agent-history.db".into(),
            stage: OpenStage::Read,
            cause: Error::Io(std::io::ErrorKind::PermissionDenied.into()),
        }));
        let error = CommandError::from_backend(&cause.into());
        // Keep this fixture exhaustive when CommandError gains another field.
        assert!(matches!(
            &error,
            CommandError {
                message: _,
                code: Some(_),
                action_hint: Some(_),
                retry_hint: Some(_),
                affected_file: Some(_),
                ..
            }
        ));
        let mut expected = serde_json::to_value(&error).unwrap();
        expected["error"] = json!(error.message);
        let (status, axum::Json(body)) = internal_error(error);
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(body, expected);
    }

    #[test]
    fn build_router_rejects_invalid_cors_origins() {
        let mut config = bridge_config();
        config.allowed_origins = vec!["not a valid origin\n".to_string()];

        let error = build_router(bridge_state(), &config).expect_err("origin should fail");

        assert!(error.to_string().contains("allowed origins"));
    }
}
