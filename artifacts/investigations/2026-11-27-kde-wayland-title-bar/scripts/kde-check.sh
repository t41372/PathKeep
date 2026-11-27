#!/bin/bash
# kde-check.sh TAG BIN: KWin (Plasma 5.27) as a Wayland compositor nested in Xvfb, PathKeep as a Wayland
# client (GDK_BACKEND=wayland) started through the dev demo, xterm through Xwayland as the control
# (KWin always decorates X11 clients). Screenshots plus KWin's own view of each window, before and
# after pressing the app's maximize button and dragging the window's bottom-right corner.
set -uo pipefail
TAG=$1; BIN=$2
OUT=/home/boxd/shots/$TAG; rm -rf $OUT; mkdir -p $OUT
rm -f /home/boxd/$TAG.DONE
exec > $OUT/log.txt 2>&1
export XDG_RUNTIME_DIR=/tmp/xdg-boxd; mkdir -p -m 700 $XDG_RUNTIME_DIR
# Match the app by its own path at the start of the command line: this script's arguments name it too.
pkill -f "^$BIN"; pkill -f dev-demo.mjs; pkill -f 'node.*vite'; pkill -x kwin_wayland; pkill -f '^Xvfb :99'; pkill -x xterm; sleep 2
Xvfb :99 -screen 0 1920x1200x24 >/dev/null 2>&1 &
sleep 2
DISPLAY=:99 KWIN_COMPOSE=Q timeout 900 dbus-run-session -- bash /home/boxd/kde-inner.sh "$OUT" "$BIN"
pkill -f "^$BIN"; pkill -f dev-demo.mjs; pkill -f 'node.*vite'; pkill -x xterm; sleep 2; pkill -x kwin_wayland; pkill -f '^Xvfb :99'
echo 0 > /home/boxd/$TAG.DONE
