#!/usr/bin/env bash
# A private Linux filesystem view, network, session bus and native keyring.
# The build runs outside this unit so Cargo can use the host's 16 GiB.
set -euo pipefail
[[ $(uname -s) == Linux ]]
repo=$(pwd -P)
source perf/tier.sh
[[ $(realpath -m "$data/$sources") == "$data/$sources" ]]
mkdir -p "$data"
readonly_mounts="$(realpath "$(command -v node)"):/opt/node/bin/node $repo:/opt/pathkeep $HOME/.cache/ms-playwright:/opt/playwright"
if [[ $1 != perf/sources.mjs && -d "$data/$sources" ]]; then
  # The next-day backup reads the same sources after one day of use, at the same path.
  readonly_mounts+=" $data/$sources:/work/$sources"
fi
sudo -n systemd-run --quiet --collect --pipe --wait \
  -p "User=$(id -un)" -p AllowedCPUs=0-3 -p MemoryMax=8G -p MemorySwapMax=0 \
  -p PrivateNetwork=yes -p PrivateTmp=yes -p ProtectHome=tmpfs \
  -p ProtectSystem=strict -p InaccessiblePaths=/run/user \
  -p "BindReadOnlyPaths=$readonly_mounts" \
  -p "BindPaths=$data:/work" -p ReadWritePaths=/work -p WorkingDirectory=/opt/pathkeep \
  /usr/bin/env -i PATH=/opt/node/bin:/usr/local/bin:/usr/bin:/bin LANG=C.UTF-8 TZ=UTC \
  PLAYWRIGHT_BROWSERS_PATH=/opt/playwright PATHKEEP_DEMO_ROOT=/work \
  PERF_TIER="$PERF_TIER" PERF_SOURCES="$PERF_SOURCES" PERF_VISITS="$PERF_VISITS" \
  PERF_CLAUDE_MB="$PERF_CLAUDE_MB" PERF_CODEX_MB="$PERF_CODEX_MB" \
  /bin/bash perf/session.sh "$@"
