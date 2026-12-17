#!/bin/bash
# Fresh machine: the Tauri build packages, KWin (Wayland) with the Breeze decorations, Xvfb, Rust 1.96,
# Node 24, Bun; then unpack the tree and build the debug app with the dev bridge.
set -euo pipefail
exec > /home/boxd/kde-setup.log 2>&1
rm -f /home/boxd/kde-setup.DONE
trap 'echo FAILED; echo 1 > /home/boxd/kde-setup.DONE' ERR
export DEBIAN_FRONTEND=noninteractive
sudo -E apt-get update
sudo -E apt-get install -y build-essential curl file pkg-config libdbus-1-dev libglib2.0-dev libgtk-3-dev \
  libayatana-appindicator3-dev libssl-dev libwebkit2gtk-4.1-dev libxdo-dev librsvg2-dev patchelf \
  dbus-x11 gnome-keyring wget xvfb x11-utils xdotool xz-utils imagemagick xterm \
  kwin-wayland breeze qdbus-qt5
dpkg -l | grep -E "^ii  (kwin|breeze)" | awk '{print $2, $3}'
ls /usr/lib/x86_64-linux-gnu/qt5/plugins/org.kde.kdecoration2/ || true
curl -fsSL https://sh.rustup.rs | sh -s -- -y --default-toolchain 1.96.0 --profile minimal
V=$(curl -fsSL https://nodejs.org/dist/index.json | python3 -c "import json,sys;print([r['version'] for r in json.load(sys.stdin) if r['version'].startswith('v24.')][0])")
curl -fsSL https://nodejs.org/dist/$V/node-$V-linux-x64.tar.xz -o /tmp/node.tar.xz
sudo tar -xJf /tmp/node.tar.xz -C /opt && sudo ln -sf /opt/node-$V-linux-x64/bin/* /usr/local/bin/
curl -fsSL https://bun.sh/install | bash
export PATH=$HOME/.cargo/bin:$HOME/.bun/bin:$PATH
mkdir -p /home/boxd/pk && tar -xzf /home/boxd/tree.tgz -C /home/boxd/pk
cd /home/boxd/pk
bun install --frozen-lockfile
export CARGO_TARGET_DIR=/home/boxd/pk-target
bun run prepare:worker-sidecar --profile debug
cargo build --manifest-path src-tauri/Cargo.toml --features devtools-bridge
ls -la $CARGO_TARGET_DIR/debug/pathkeep-desktop
echo OK; echo 0 > /home/boxd/kde-setup.DONE
