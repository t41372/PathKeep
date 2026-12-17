#!/usr/bin/env bash
# Xvfb, the session bus and the native keyring belong to this unit alone.
set -euo pipefail
[[ -d /opt/pathkeep && ! -e /home/boxd/pk && -d /work ]]
umask 077
session_dir=$(mktemp -d /work/session-XXXXXXXX)
trap 'rm -r -- "$session_dir"' EXIT
# env supplies HOME to the subprocess only. Keep the caller's home untouched.
mkdir -p "$session_dir"/{home,runtime,tmp} /work/empty
exec 3>&1 1>&2
env HOME="$session_dir/home" XDG_RUNTIME_DIR="$session_dir/runtime" TMPDIR="$session_dir/tmp" \
  xvfb-run -a dbus-run-session -- bash -ec '
    printf "%s" "everyday-keyring" | gnome-keyring-daemon --unlock --components=secrets >/dev/null
    gdbus call --session --dest org.freedesktop.secrets --object-path /org/freedesktop/secrets \
      --method org.freedesktop.Secret.Service.ReadAlias default >/dev/null
    exec node --disable-warning=ExperimentalWarning "$@" >&3
  ' perf "$@"
