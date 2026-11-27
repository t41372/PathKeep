#!/bin/bash
# Rebuilds the debug app after the fix; then runs the check on the old build and on the new one.
exec > /home/boxd/rebuild.log 2>&1
rm -f /home/boxd/rebuild.DONE
export PATH=$HOME/.cargo/bin:$HOME/.bun/bin:$PATH CARGO_TARGET_DIR=/home/boxd/pk-target
cd /home/boxd/pk && cargo build --manifest-path src-tauri/Cargo.toml --features devtools-bridge && cp $CARGO_TARGET_DIR/debug/pathkeep-desktop /home/boxd/pathkeep-desktop-after
code=$?
if [ $code = 0 ]; then
  bash /home/boxd/kde-check.sh before2 /home/boxd/pathkeep-desktop-before
  bash /home/boxd/kde-check.sh after /home/boxd/pathkeep-desktop-after
fi
echo $code > /home/boxd/rebuild.DONE
