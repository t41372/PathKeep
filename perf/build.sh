#!/usr/bin/env bash
# Release binaries and minified Chromium assets. The native window opens an empty page.
set -euo pipefail
[[ $(uname -s) == Linux ]]
unset PATHKEEP_DISTRIBUTION
export NODE_ENV=production
export VITE_PATHKEEP_DEV_IPC_URL=http://127.0.0.1:43117
bun x vite build
target=$(rustc --print host-tuple)
bun run prepare:worker-sidecar --profile release
cargo_args=(--target-dir src-tauri/target --locked --release --manifest-path src-tauri/Cargo.toml --target "$target")
TAURI_CONFIG='{"build":{"devUrl":"http://127.0.0.1:1421","frontendDist":"../perf/native-window"}}' \
  cargo build "${cargo_args[@]}" -p pathkeep-desktop -p vault-worker \
  --bin pathkeep-desktop --bin pathkeep-worker --features devtools-bridge
cargo build "${cargo_args[@]}" -p agent-history --example backup_speed
