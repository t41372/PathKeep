#!/bin/bash
# Installs GNOME Shell and runs the 2026-11-14 GNOME window checks (Wayland, then X11) on the fixed build.
exec > /home/boxd/gnome-run.log 2>&1
rm -f /home/boxd/gnome-run.DONE
export DEBIAN_FRONTEND=noninteractive
sudo -E apt-get install -y gnome-shell mutter wmctrl
for spec in "wayland gnome-wl-fix1127" "x11 gnome-x11-fix1127"; do
  set -- $spec
  timeout 1500 dbus-run-session -- bash /home/boxd/gnomecheck.sh "$1" /home/boxd/pk "$2"
done
pkill -x gnome-shell; pkill -f '^Xvfb :99'
echo 0 > /home/boxd/gnome-run.DONE
