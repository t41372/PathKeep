#!/usr/bin/env bash
# The cross-version check ("C10" in docs/plan): the released PathKeep versions and this one, each
# run on a data folder another one wrote. README.md beside this file says what each step proves
# and how to read the result.
#
# Responsibilities: get and verify the released Linux packages, build or take this version's
# package, write the synthetic browsers, run every step in one sandbox (one Xvfb, one D-Bus
# session, a home and XDG folders of its own for the packaged apps), and write RESULT.txt with one
# line per check.
# Not responsible for: installing Node, Bun or Rust (README.md); the checkout's own build output
# (src-tauri/target, var/playwright), which it keeps warm for the next run.
set -uo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo=$(cd "$here/../.." && pwd)
UPSTREAM=https://github.com/t41372/PathKeep

usage() {
  cat <<'EOF'
usage: scripts/cross-version/run.sh [--deb FILE] [--old-packages DIR] [--out DIR] [--now MS]

  --deb FILE          this version's Linux package, already made by the release flow
                      (bun run release:build); without it the run makes one in this checkout
  --old-packages DIR  a folder with PathKeep_<version>_linux_amd64.deb for every version in
                      releases.txt; without it they are downloaded from the GitHub releases
  --out DIR           where the results go (default: artifacts/cross-version/<UTC time>)
  --now MS            the synthetic browsers' "now", in milliseconds since 1970, to repeat a
                      run (default: when the run starts; RESULT.txt records it)
EOF
}

args=("$@")
deb='' old_packages='' out='' now=''
while [ $# -gt 0 ]; do
  case $1 in
    --deb) deb=$(realpath -e "${2:?--deb needs a file}") || exit 2; shift 2 ;;
    --old-packages) old_packages=$(realpath -e "${2:?--old-packages needs a folder}") || exit 2; shift 2 ;;
    --out) out=$(realpath -m "${2:?--out needs a folder}"); shift 2 ;;
    --now) now=${2:?--now needs a number}; shift 2 ;;
    -h | --help) usage; exit 0 ;;
    *) echo "unknown argument: $1" >&2; usage >&2; exit 2 ;;
  esac
done
if [ -n "$now" ] && ! [[ $now =~ ^[0-9]+$ ]]; then
  echo "--now takes milliseconds since 1970" >&2
  exit 2
fi

# The system packages, then the rest of the run in one D-Bus session of its own: a worker command
# starts the app in the background as the archive's owner, and the app needs a display and a
# session bus. An owner a command started outlives the command and ends on its own once idle, so
# every step shares the one bus and the one display.
if [ -z "${CROSS_VERSION_SESSION:-}" ]; then
  for tool in node bun cargo git sudo; do
    command -v "$tool" >/dev/null || { echo "$tool is not on PATH; see README.md" >&2; exit 2; }
  done
  packages=(
    # To build this version and the released versions' own apps, as CI installs them.
    build-essential curl file git pkg-config libdbus-1-dev libglib2.0-dev libgtk-3-dev
    libayatana-appindicator3-dev libssl-dev libwebkit2gtk-4.1-dev libxdo-dev librsvg2-dev patchelf
    # To run the packaged apps without a desktop, and to look at what they left.
    dbus-daemon dbus-bin gnome-keyring xvfb xauth imagemagick sqlite3 jq unzip
  )
  echo "== installing the system packages"
  if ! { sudo apt-get update -qq &&
    sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq "${packages[@]}" >/dev/null; }; then
    echo "apt-get failed" >&2
    exit 2
  fi
  exec env CROSS_VERSION_SESSION=1 dbus-run-session -- bash "$0" "${args[@]}"
fi

export TZ=UTC
# release:build refuses any target folder but src-tauri/target; the dev bridges pick their own.
unset CARGO_TARGET_DIR
scratch=$repo/var/cross-version
out=${out:-$repo/artifacts/cross-version/$(date -u +%Y-%m-%dT%H-%M-%SZ)}
now=${now:-$(($(date +%s) * 1000))}
logs=$out/logs
result_file=$out/RESULT.txt
failures=0
rm -rf "$scratch" && mkdir -p "$scratch" "$logs" || exit 2
: >"$result_file"
exec > >(tee -a "$out/run.log") 2>&1

ok() { echo "ok    $*" | tee -a "$result_file"; }
fail() { echo "FAIL  $*" | tee -a "$result_file"; failures=$((failures + 1)); }
info() { echo "      $*" | tee -a "$result_file"; }
section() { printf '\n== %s\n' "$*" | tee -a "$result_file"; }
step() { printf '\n=== %s %s\n' "$(date -u +%H:%M:%S)" "$*"; df -h "$repo" | tail -1; }
words() { tr '\n' ' ' | sed 's/ *$//'; }
finish() {
  section "Summary"
  # The document portal the session bus started for the apps mounts itself in the sandbox's
  # runtime folder, and a mounted folder cannot be deleted.
  local doc=${sandbox:-$scratch/sandbox}/runtime/doc
  if mountpoint -q "$doc" 2>/dev/null; then
    fusermount3 -u -z "$doc" 2>/dev/null || fusermount -u -z "$doc"
  fi
  if [ "$failures" = 0 ]; then
    echo "PASS" | tee -a "$result_file"
    # The data folders and unpacked packages are kept only to look into a failure.
    rm -rf "$scratch" || echo "Could not delete all of $scratch"
  else
    echo "FAIL ($failures)" | tee -a "$result_file"
    echo "Kept for a look: $scratch"
  fi
  echo "Results: $out"
  exit $((failures > 0))
}
# A step without which the rest cannot run.
die() {
  fail "$*"
  finish
}
first_line() { grep -v '^\s*$' "$1" 2>/dev/null | head -1 | cut -c1-200; }
need_space() { # gigabytes, for what
  local free
  free=$(df -Pk "$scratch" | awk 'NR == 2 { print int($4 / 1048576) }')
  [ "$free" -ge "$1" ] || die "$2 needs $1 GB free, the disk has $free GB"
}

info "Cross-version check, $(date -u +%Y-%m-%dT%H:%M:%SZ)," \
  "$(sed -n 's/^PRETTY_NAME="\(.*\)"$/\1/p' /etc/os-release) $(uname -m)"
info "checkout $repo at $(git -C "$repo" rev-parse HEAD 2>/dev/null || echo 'no git commit')"

# --- Display, sandbox, and the processes this run starts --------------------------------------

Xvfb -displayfd 3 -screen 0 1280x800x24 -nolisten tcp 3>"$scratch/display" >"$logs/xvfb.log" 2>&1 &
xvfb=$!
trap 'kill "$xvfb" 2>/dev/null' EXIT
for _ in $(seq 1 50); do
  [ -s "$scratch/display" ] && break
  sleep 0.2
done
[ -s "$scratch/display" ] || die "Xvfb did not start (logs/xvfb.log)"
DISPLAY=":$(head -1 "$scratch/display")"
export DISPLAY WEBKIT_DISABLE_COMPOSITING_MODE=1 LIBGL_ALWAYS_SOFTWARE=1

# The packaged apps get a home, XDG folders and browsers of their own. A distribution build ignores
# the test keychain folder (CHB_TEST_KEYRING_DIR) and uses the Secret Service, so the bus starts
# that service, if anything asks for it, in the same home. The debug apps (dev bridge) keep this
# account's home, as the E2E suite runs them, because cargo and bun live there; they honor the
# test variables, which playwright.config.ts points at folders of the run's own.
sandbox=$scratch/sandbox
browsers=$scratch/browsers
mkdir -p "$sandbox/home" "$sandbox/data" "$sandbox/config" "$sandbox/cache" "$sandbox/state" \
  "$sandbox/keyring" "$sandbox/no-safari" || die "could not make the sandbox"
install -d -m 700 "$sandbox/runtime" || die "could not make the sandbox"
HOME_ENV=(HOME="$sandbox/home" XDG_DATA_HOME="$sandbox/data" XDG_CONFIG_HOME="$sandbox/config"
  XDG_CACHE_HOME="$sandbox/cache" XDG_STATE_HOME="$sandbox/state" XDG_RUNTIME_DIR="$sandbox/runtime")
PKG_ENV=("${HOME_ENV[@]}" CHB_CHROME_USER_DATA_DIR="$browsers/chrome-user-data"
  CHB_FIREFOX_PROFILES_DIR="$browsers/firefox/Profiles" CHB_SAFARI_ROOT="$sandbox/no-safari"
  CHB_AGENT_TOOLS_HOME="$sandbox/home" CHB_TEST_KEYRING_DIR="$sandbox/keyring")
dbus-update-activation-environment "${HOME_ENV[@]}" DISPLAY="$DISPLAY" ||
  die "could not give the session bus the sandbox's home"

# Processes are matched by the full path they were started from, and only in this run's own
# folders: Linux keeps 15 characters of a process name, so `pgrep -x pathkeep-desktop` never
# matches, and a later step would talk to the owner an earlier one left running.
re() { printf '%s' "$1" | sed 's/[][\.*^$+?(){}|]/\\&/g'; }
PK_PROCESS="^($(re "$scratch")|$(re "$repo")/(src-tauri|var))/[^ ]*pathkeep-(worker|desktop)[^ /]*( |$)"
# An owner a worker command started keeps running until it has been idle for two minutes. Wait
# for it to end on its own (it may still be writing), and stop it only after ten.
no_workers() {
  for _ in $(seq 1 600); do
    pgrep -f "$PK_PROCESS" >/dev/null || return 0
    sleep 1
  done
  echo "NOTE: a PathKeep process was still running after 10 minutes; stopping it"
  pkill -f "$PK_PROCESS"
  sleep 3
}

# --- What the checks read ---------------------------------------------------------------------

# Every file of an archive with its digest. Logs, crash reports, the schedule's logs and
# diagnostics are not archive content (docs/architecture/archive-compatibility.md); any run may
# add to them.
manifest() {
  (cd "$1" && find . -type f ! -path './logs/*' ! -path './crash-reports/*' \
    ! -path './schedule/logs/*' ! -path './diagnostics/*' -print0 | LC_ALL=C sort -z |
    xargs -0 -r sha256sum)
}
# What differs between two manifests, one file a line: +added, -removed, ~changed.
changes() {
  awk 'FNR == NR { before[substr($0, 69)] = substr($0, 1, 64); next }
    { path = substr($0, 69); if (!(path in before)) print "+" path
      else if (before[path] != substr($0, 1, 64)) print "~" path
      delete before[path] }
    END { for (path in before) print "-" path }' "$1" "$2" | LC_ALL=C sort
}
# Judges what a step did to an archive: any change but the ones named is a failure.
judge_changes() { # label before after allowed-change...
  local label=$1 before=$2 after=$3 all unexpected
  shift 3
  all=$(changes "$before" "$after")
  unexpected=$(printf '%s\n' "$all" | grep -v -x -F -f <(printf '%s\n' "$@") | grep .)
  if [ -n "$unexpected" ]; then
    fail "$label changed archive files: $(words <<<"$unexpected")"
  elif [ -n "$all" ]; then
    ok "$label changed no archive file but the ones it may: $(words <<<"$all")"
  else
    ok "$label changed no archive file"
  fi
}
dirs_of() { (cd "$1" && find . -type d | LC_ALL=C sort); }
stores() { (cd "$1" && find archive derived -maxdepth 1 -name '*.db' 2>/dev/null | LC_ALL=C sort); }
# Visits in the history database, counted on a copy so the count includes the log and the folder
# is not touched. Prints sqlite3's error for a database it cannot read.
visits() {
  local tmp
  tmp=$(mktemp -d)
  cp "$1"/archive/history-vault.db* "$tmp/" 2>/dev/null
  sqlite3 "$tmp/history-vault.db" 'select count(*) from visits' 2>&1 | head -1
  rm -rf "$tmp"
}
is_count() { [[ $1 =~ ^[0-9]+$ ]]; }

# --- Running the packaged apps ------------------------------------------------------------------

worker() { # bin root name args...
  local bin=$1 root=$2 name=$3 code=0
  shift 3
  timeout 900 env "${PKG_ENV[@]}" CHB_PROJECT_ROOT="$root" "$bin" "$@" \
    >"$logs/$name.out" 2>"$logs/$name.err" || code=$?
  echo "$code" >"$logs/$name.code"
  no_workers
  echo "$name: exit $code"
}
desktop() { # bin root name
  local bin=$1 root=$2 name=$3 app
  env "${PKG_ENV[@]}" CHB_PROJECT_ROOT="$root" "$bin" >"$logs/$name.out" 2>"$logs/$name.err" &
  app=$!
  sleep 30
  import -display "$DISPLAY" -window root "$logs/$name.png" 2>/dev/null
  if kill -0 "$app" 2>/dev/null; then
    echo running >"$logs/$name.state"
    kill "$app"
    wait "$app" 2>/dev/null
  else
    wait "$app"
    echo "$?" >"$logs/$name.state"
  fi
  no_workers
  echo "$name: $(cat "$logs/$name.state")"
}
# This version's doctor, as an open of the archive: it must pass every check.
this_version_doctor() { # root name
  worker "$new/pathkeep-worker" "$1" "$2" doctor
  local code failed
  code=$(cat "$logs/$2.code")
  failed=$(jq -r '[.checks[] | select(.ok | not) | .code] | join(" ")' "$logs/$2.out" 2>/dev/null)
  if [ "$code" != 0 ]; then
    fail "doctor: exit $code: $(first_line "$logs/$2.err")"
  elif [ -n "$failed" ]; then
    fail "doctor: checks not passed: $failed (logs/$2.out)"
  else
    ok "doctor: every check passed ($(jq '.checks | length' "$logs/$2.out"))"
  fi
}

# What a released version may change in an archive it refuses, and nothing else:
#   - archive/.pk-owner.lock holds the pid of whichever process last took the owner lock;
#   - v0.4.0 creates stronghold-salt.txt when it starts, a file this version knows.
# Both are in archive-compatibility.md ("What is proven").
allowed_on_refusal() { # version
  echo "~archive/.pk-owner.lock"
  if [ "$1" = 0.4.0 ]; then echo "+stronghold-salt.txt"; fi
}

# Each released version, from its own package, on an archive it must refuse: worker ping, doctor,
# backup and backup --due-only must fail, the desktop app must stop, and no archive file may change
# beyond what allowed_on_refusal names.
released_versions_on() { # root label name
  local root=$1 label=$2 name=$3 v n args code state allowed
  for v in "${versions[@]}"; do
    step "$v on $label"
    info "v$v on $label:"
    manifest "$root" >"$logs/$v-on-$name.before"
    dirs_of "$root" >"$logs/$v-on-$name.dirs-before"
    for args in ping doctor backup "backup --due-only"; do
      n="$v-on-$name-${args// /}"
      # shellcheck disable=SC2086 # the words are the command's arguments
      worker "$scratch/old/$v/usr/bin/pathkeep-worker" "$root" "$n" $args
      code=$(cat "$logs/$n.code")
      if [ "$code" = 0 ]; then
        fail "$v worker $args: exit 0, it did not refuse"
      else
        ok "$v worker $args: exit $code: $(first_line "$logs/$n.err")"
      fi
    done
    n="$v-on-$name-desktop"
    desktop "$scratch/old/$v/usr/bin/pathkeep-desktop" "$root" "$n"
    state=$(cat "$logs/$n.state")
    case $state in
      running) fail "$v desktop: still running after 30 s, it did not stop at the archive (logs/$n.png)" ;;
      0) fail "$v desktop: exited 0 (logs/$n.err)" ;;
      *) ok "$v desktop: exited $state: $(grep -i -m1 -E 'error|refus|config' "$logs/$n.err" | cut -c1-200)" ;;
    esac
    manifest "$root" >"$logs/$v-on-$name.after"
    dirs_of "$root" >"$logs/$v-on-$name.dirs-after"
    mapfile -t allowed < <(allowed_on_refusal "$v")
    judge_changes "$v" "$logs/$v-on-$name.before" "$logs/$v-on-$name.after" "${allowed[@]}"
    LC_ALL=C comm -13 "$logs/$v-on-$name.dirs-before" "$logs/$v-on-$name.dirs-after" \
      >"$logs/$v-on-$name.dirs-made"
    if [ -s "$logs/$v-on-$name.dirs-made" ]; then
      info "$v made empty folders: $(words <"$logs/$v-on-$name.dirs-made")"
    fi
  done
}

# --- Running a version's own app with its dev bridge ------------------------------------------

play() { # checkout name spec NAME=value...
  local checkout=$1 name=$2 spec=$3 code=0
  shift 3
  rm -rf "$scratch/bridge/$name" && mkdir -p "$scratch/bridge/$name" "$out/$name"
  (cd "$checkout" && env "$@" CROSS_VERSION_SPEC="$spec" CROSS_VERSION_ROOT="$scratch/bridge/$name" \
    CROSS_VERSION_BROWSERS="$browsers" CROSS_VERSION_OUT="$out/$name" \
    node node_modules/@playwright/test/cli.js test --config scripts/cross-version/playwright.config.ts) \
    >"$logs/$name.log" 2>&1 || code=$?
  no_workers
  echo "$name: exit $code"
  return "$code"
}

# The source of a released version: from this checkout's git when it has the commit, otherwise
# fetched from the public repository by its tag. Either way, the commit releases.txt names.
release_source() { # version commit folder
  local version=$1 commit=$2 dir=$3 git_dir=$scratch/upstream.git git
  rm -rf "$dir" && mkdir -p "$dir" || return 1
  if git -C "$repo" cat-file -e "$commit^{commit}" 2>/dev/null; then
    git=(git -C "$repo")
  else
    git=(git --git-dir "$git_dir")
    [ -d "$git_dir" ] || git init -q --bare "$git_dir" || return 1
    "${git[@]}" fetch -q --depth 1 "$UPSTREAM.git" "refs/tags/v$version:refs/tags/v$version" ||
      return 1
    if [ "$("${git[@]}" rev-parse "v$version^{commit}")" != "$commit" ]; then
      echo "tag v$version names another commit than releases.txt ($commit)"
      return 1
    fi
  fi
  "${git[@]}" archive "$commit" | tar -x -C "$dir"
}

# --- 1. The released packages, and the synthetic browsers -------------------------------------

section "Inputs"
step "the released packages"
versions=() commits=()
while read -r version commit sha256; do
  case $version in '' | '#'*) continue ;; esac
  versions+=("$version")
  commits+=("$commit")
  file=PathKeep_${version}_linux_amd64.deb
  if [ -n "$old_packages" ]; then
    package=$old_packages/$file
  else
    package=$scratch/pkg/$file
    mkdir -p "$scratch/pkg"
    curl -fsSL --retry 3 -o "$package" "$UPSTREAM/releases/download/v$version/$file" ||
      die "could not download $file"
  fi
  echo "$sha256  $package" | sha256sum -c --quiet - || die "$file is not the released package"
  mkdir -p "$scratch/old/$version" || die "could not make $scratch/old/$version"
  dpkg-deb -x "$package" "$scratch/old/$version" || die "could not unpack $file"
  ok "v$version: $file, SHA-256 as released"
done <"$here/releases.txt"

step "the synthetic browsers"
node --input-type=module -e '
  import { pathToFileURL } from "node:url"
  const [generator, root, now] = process.argv.slice(1)
  const { writeSyntheticBrowsers } = await import(pathToFileURL(generator).href)
  const made = writeSyntheticBrowsers(root, { now: Number(now), seed: 7 })
  console.log(JSON.stringify({ seed: 7, now: Number(now), counts: made.counts }))
' "$repo/scripts/fixtures/synthetic-browsers.mjs" "$browsers" "$now" >"$out/fixture.json" ||
  die "could not write the synthetic browsers"
info "synthetic browsers (scripts/fixtures/synthetic-browsers.mjs, seed 7, now $now, TZ UTC):" \
  "$(jq -r '.counts | "Chrome \(.personal) + \(.work) visits, Firefox \(.firefox)"' "$out/fixture.json")"

# --- 2. This version's package ----------------------------------------------------------------

step "this version's package"
head_commit=$(git -C "$repo" rev-parse HEAD 2>/dev/null)
# Read before the build, which rewrites src-tauri/gen/schemas itself.
dirty=$(git -C "$repo" status --porcelain --untracked-files=no 2>/dev/null)
if [ -z "$deb" ]; then
  need_space 12 "the release build"
  # As the release flow makes an unsigned preview: no updater artifacts, nothing signed.
  printf '%s\n' '{ "bundle": { "createUpdaterArtifacts": false } }' >"$scratch/ci.unsigned.conf.json"
  if ! (cd "$repo" && bun install --frozen-lockfile &&
    bun run release:build --no-sign --config "$scratch/ci.unsigned.conf.json" --bundles deb) \
    >"$logs/this-version-package.log" 2>&1; then
    tail -40 "$logs/this-version-package.log"
    die "the release build failed (logs/this-version-package.log)"
  fi
  built=("$repo"/src-tauri/target/release/bundle/deb/*.deb)
  [ "${#built[@]}" = 1 ] && [ -f "${built[0]}" ] || die "the release build left no single .deb"
  deb=${built[0]}
  ok "made $(basename "$deb") in this checkout: bun run release:build --no-sign --bundles deb"
fi
info "this version's package: $deb, version $(dpkg-deb -f "$deb" Version)," \
  "SHA-256 $(sha256sum "$deb" | cut -d' ' -f1)"
mkdir -p "$scratch/this-version" || die "could not make $scratch/this-version"
dpkg-deb -x "$deb" "$scratch/this-version" || die "could not unpack $deb"
new=$scratch/this-version/usr/bin
for binary in pathkeep-worker pathkeep-desktop; do
  env "${PKG_ENV[@]}" "$new/$binary" --build-identity >"$out/this-version-$binary-identity.json" 2>&1
  if jq -e '.classification == "distribution"' "$out/this-version-$binary-identity.json" >/dev/null; then
    ok "$binary is a distribution build"
  else
    fail "$binary is not a distribution build: $(head -c 300 "$out/this-version-$binary-identity.json")"
  fi
done
# The debug steps build this checkout, so a package from other source would leave them testing
# other code than the package. The desktop records the commit it was built from.
if [ -z "$head_commit" ]; then
  fail "this checkout has no git commit, so nothing says whether the package was built from it"
elif grep -a -q -F "$head_commit" "$new/pathkeep-desktop"; then
  ok "the package was built from this checkout's commit $head_commit"
else
  fail "the package does not name this checkout's commit $head_commit; check out the commit it was built from"
fi
if [ -n "$dirty" ]; then
  info "this checkout has uncommitted changes, which the debug steps build: $(cut -c4- <<<"$dirty" | words)"
fi

# --- 3. Archives the released versions made, opened by this version's package -----------------

section "The released versions' archives, opened by this version's package"
for v in "${versions[@]}"; do
  r=$scratch/archives/made-by-$v
  step "$v makes an archive"
  rm -rf "$r" && mkdir -p "$r"
  # The one file the released version does not write: its own config format, before setup.
  printf '%s\n' '{"initialized":true,"archiveMode":"Plaintext","selectedProfileIds":["chrome:Default","chrome:Profile 1"]}' \
    >"$r/config.json"
  worker "$scratch/old/$v/usr/bin/pathkeep-worker" "$r" "$v-makes" backup
  made=$(visits "$r")
  if [ "$(cat "$logs/$v-makes.code")" = 0 ] && is_count "$made" && [ "$made" -gt 0 ]; then
    ok "v$v made an archive with its own backup: $made visits, archiveMode $(jq -c .archiveMode "$r/config.json")"
  else
    fail "v$v made no archive: exit $(cat "$logs/$v-makes.code"), visits $made ($(first_line "$logs/$v-makes.err"))"
    continue
  fi
  stores "$r" >"$logs/$v-made.stores"
  manifest "$r" >"$logs/$v-made.manifest"

  step "this version opens what $v made"
  info "this version's package on the archive v$v made:"
  this_version_doctor "$r" "this-version-opens-$v"
  after=$(visits "$r")
  if [ "$after" = "$made" ]; then
    ok "every visit kept: $after"
  else
    fail "the visit count changed when it opened the archive: $made before, $after after"
  fi
  if jq -e '.archiveMode | type == "object"' "$r/config.json" >/dev/null 2>&1; then
    ok "stamped: archiveMode $(jq -c .archiveMode "$r/config.json")"
  else
    fail "not stamped: archiveMode $(jq -c .archiveMode "$r/config.json" 2>&1)"
  fi
  stores "$r" >"$logs/$v-upgraded.stores"
  added=$(LC_ALL=C comm -13 "$logs/$v-made.stores" "$logs/$v-upgraded.stores" | words)
  gone=$(LC_ALL=C comm -23 "$logs/$v-made.stores" "$logs/$v-upgraded.stores" | words)
  if [ "$added" = "archive/agent-history.db derived/agent-history-read-model.db" ] && [ -z "$gone" ]; then
    ok "the two agent-history stores added: $added"
  else
    fail "stores added: ${added:-none}; stores gone: ${gone:-none}"
  fi
  leftovers=$(cd "$r" && find staging archive -maxdepth 1 \( -path 'staging/creating-*' -o \
    -path archive/.pk-install-v2.json \) 2>/dev/null | words)
  if [ -z "$leftovers" ]; then
    ok "nothing of the bring-up left"
  else
    fail "the bring-up left $leftovers"
  fi
  manifest "$r" >"$logs/$v-upgraded.manifest"
  changes "$logs/$v-made.manifest" "$logs/$v-upgraded.manifest" >"$logs/$v-upgrade.changes"
  info "the open: $(grep -c '^+' "$logs/$v-upgrade.changes") files added," \
    "$(grep -c '^~' "$logs/$v-upgrade.changes") changed, $(grep -c '^-' "$logs/$v-upgrade.changes")" \
    "removed (logs/$v-upgrade.changes)"

  # The same browsers again: the backup must work on the upgraded archive and find nothing new.
  worker "$new/pathkeep-worker" "$r" "this-version-backs-up-$v" backup
  code=$(cat "$logs/this-version-backs-up-$v.code")
  after=$(visits "$r")
  if [ "$code" = 0 ] && [ "$after" = "$made" ]; then
    ok "backup: exit 0, $after visits"
  else
    fail "backup: exit $code, $after visits (was $made): $(first_line "$logs/this-version-backs-up-$v.err")"
  fi
  manifest "$r" >"$logs/$v-backed-up.manifest"

  # The bring-up happens once. Another open may rewrite the owner lock and let Insights catch up
  # (derived/intelligence.db, made from the archive); nothing else.
  this_version_doctor "$r" "this-version-opens-$v-again"
  manifest "$r" >"$logs/$v-opened-again.manifest"
  judge_changes "another open" "$logs/$v-backed-up.manifest" "$logs/$v-opened-again.manifest" \
    "~archive/.pk-owner.lock" "~derived/intelligence.db"

  released_versions_on "$r" "the archive this version upgraded from $v" "upgraded-from-$v"
done

# --- 4. Archives this version's own app made --------------------------------------------------

section "This version's own archives (its debug app, with the dev bridge)"
need_space 6 "this version's debug app"
(cd "$repo" && bun install --frozen-lockfile) >"$logs/this-version-install.log" 2>&1 ||
  die "bun install failed in this checkout (logs/this-version-install.log)"
move_file=$out/this-version-Encrypted/move-file.pathkeep
for mode in Encrypted Plaintext; do
  name=this-version-$mode
  step "this version makes an archive ($mode)"
  extra=()
  [ "$mode" = Encrypted ] && extra=(CROSS_VERSION_MOVE_FILE="$move_file")
  if ! play "$repo" "$name" this-version.spec.ts CROSS_VERSION_MODE="$mode" "${extra[@]}" ||
    ! [ -f "$out/$name/made.json" ]; then
    fail "this version did not make the $mode archive (logs/$name.log)"
    continue
  fi
  p=$scratch/bridge/$name/project-root
  total=$(jq -r .total "$out/$name/made.json")
  ok "this version ($(jq -r .version "$out/$name/made.json")) made an archive ($mode): $total visits," \
    "archiveMode $(jq -c .archiveMode "$p/config.json")"
  plain=$(visits "$p")
  if [ "$mode" = Encrypted ]; then
    if is_count "$plain"; then
      fail "plain SQLite reads the encrypted history database: $plain visits"
    else
      ok "plain SQLite cannot read its history database: $plain"
    fi
  elif [ "$plain" = "$total" ]; then
    ok "plain SQLite reads its history database: $plain visits"
  else
    fail "plain SQLite on its history database: $plain, History said $total"
  fi
  released_versions_on "$p" "this version's $mode archive" "this-version-$mode"
done

# --- 5. This version's move file, given to the released versions -----------------------------

section "This version's move file, given to the released versions' own apps (debug, with the dev bridge)"
if [ -s "$move_file" ]; then
  format=$(unzip -p "$move_file" pathkeep-export-manifest.json | jq -r .formatVersion)
  ok "this version exported its encrypted archive as a move file: format $format"
  for i in "${!versions[@]}"; do
    v=${versions[$i]}
    src=$scratch/src-v$v
    name=v$v-given-the-move-file
    step "v$v's own app is given the move file"
    need_space 12 "v$v's debug app"
    if ! release_source "$v" "${commits[$i]}" "$src" >"$logs/v$v-source.log" 2>&1; then
      fail "could not get v$v's source (logs/v$v-source.log)"
      continue
    fi
    if ! (cd "$src" && bun install --frozen-lockfile) >"$logs/v$v-install.log" 2>&1; then
      fail "bun install failed in v$v's source (logs/v$v-install.log)"
      rm -rf "$src"
      continue
    fi
    mkdir -p "$src/scripts/cross-version" &&
      cp "$here/playwright.config.ts" "$here/bridge.ts" "$here/older-import.spec.ts" \
        "$src/scripts/cross-version/"
    if play "$src" "$name" older-import.spec.ts CROSS_VERSION_EXPECT_VERSION="$v" \
      CROSS_VERSION_MOVE_FILE="$move_file"; then
      ok "v$v refused it at the check:" \
        "$(jq -r '"\(.status) \(.reply.message // .reply)"' "$out/$name/replies/preview_app_data_import-later.json")," \
        "and kept its $(jq -r .reply.total "$out/$name/replies/query_history-total-after.json") visits"
    else
      fail "v$v given the move file: see logs/$name.log"
    fi
    # Each version's debug build is several GB; the disk need not hold two.
    rm -rf "$src"
  done
else
  fail "this version made no move file, so the released versions could not be given one"
fi

finish
