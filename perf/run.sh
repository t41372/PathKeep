#!/usr/bin/env bash
# Outer coordinator. Cache eviction happens after copying and before starting the private unit.
# PERF_TIER picks the fixture (perf/tier.sh); everyday is the default.
set -euo pipefail
[[ $(uname -s) == Linux ]] || { echo "Run the harness on Linux (the pathkeep-perf machine)." >&2; exit 2; }
action=${1:?prepare, scenario or all}
shift
case "$action" in prepare|scenario|all) ;; *) echo "Unknown perf command: $action" >&2; exit 2 ;; esac
source perf/tier.sh
mkdir -p "$data/runs" "$shared"
[[ $(realpath -m "$data/runs") == "$data/runs" && ! -L "$lock" && ! -L "$data/current" ]]
exec 9>"$lock"
flock -n 9 || { echo 'A perf run already owns the data directory.' >&2; exit 1; }
# A run that stopped inside the next-day sample left the day in the sources.
journal="$data/next-day.journal"
[[ ! -e $journal ]] || node perf/next-day-apply.mjs revert "$journal" >&2
# A scale tier's sample works on the only archive of its mode; one that stopped without its
# trap (killed, or the machine went down) left it in the sample's place.
origin="$data/active.origin"
if [[ -f $origin ]]; then
  mv -- "$data/active" "$(cat "$origin")"
  rm -f -- "$origin"
fi
target=src-tauri/target/x86_64-unknown-linux-gnu/release
build_id() {
  {
    sha256sum "$target"/pathkeep-{desktop,worker} "$data/$sources/facts.json" perf/{prepare,runtime,history-expectations}.mjs perf/{linux,session,tier}.sh
    find dist -type f -print0 | sort -z | xargs -0 sha256sum
  } | sha256sum | cut -d' ' -f1
}
# The box helper syncs files without .git. Include actual build inputs so an edited
# checkout at the same commit cannot silently run yesterday's binary.
input_id() {
  {
    rustc -Vv
    bun --version
    node --version
    find src public src-tauri scripts .cargo perf/native-window \
      -type d \( -name target -o -path src-tauri/gen -o -path src-tauri/binaries -o -path src-tauri/artifacts \) -prune -o \
      -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum
    sha256sum index.html package.json bun.lock vite.config.ts rust-toolchain.toml perf/build.sh perf/sources.mjs
  } | sha256sum | cut -d' ' -f1
}
# A scale tier's first backup of one mode. Other builds' archives and the other mode's go
# first: the disk holds one. Each step returns on failure itself: under `if !` set -e does
# not apply.
prepare_mode() {
  local mode=$1 dir
  for dir in "$data"/*/; do
    dir=${dir%/}
    if [[ ${dir##*/} =~ ^[0-9a-f]{64}$ && ${dir##*/} != "$revision" ]]; then rm -rf -- "$dir" || return; fi
  done
  rm -rf -- "$data/$revision/encrypted/archive" "$data/$revision/unencrypted/archive" || return
  rm -rf -- "$data/$revision/$mode" || return
  bash perf/linux.sh perf/prepare.mjs "$revision" "$requested" "$mode" >&2
}
if [[ $action != scenario ]]; then
  inputs=$(input_id)
  requested=${PERF_REVISION:-$(git rev-parse --verify HEAD 2>/dev/null || echo "$inputs")}
  [[ $requested =~ ^[0-9a-f]{40,64}$ ]]
  reuse_build=false
  if [[ -f "$data/current" ]]; then
    read -r revision commit build previous_inputs < "$data/current"
    if [[ $requested == "$commit" && $inputs == "$previous_inputs" && $(build_id) == "$build" ]]; then
      reuse_build=true
    fi
  fi
  if [[ $reuse_build == false ]]; then
    bash perf/build.sh >&2
    bash perf/linux.sh perf/sources.mjs >&2
    build=$(build_id)
    revision=$(echo "$requested $build" | sha256sum | cut -d' ' -f1)
  fi
  # A scale tier prepares each mode inside the run, one at a time (below).
  if [[ $in_place == false && ( ! -f "$data/$revision/encrypted/prepared.json" || ! -f "$data/$revision/unencrypted/prepared.json" ) ]]; then
    # A preparation holds both first-backup archives, about 21 GB at the everyday tier, and the
    # disk fits two: an unfinished one goes, and of the finished ones only the newest stays, so
    # two builds can still be measured in turn (performance-tracking.md §4).
    kept=0
    for dir in $(ls -1dt "$data"/*/); do
      dir=${dir%/}
      [[ ${dir##*/} =~ ^[0-9a-f]{64}$ ]] || continue
      if [[ ${dir##*/} != "$revision" && -f $dir/encrypted/prepared.json && -f $dir/unencrypted/prepared.json && $kept == 0 ]]; then
        kept=1
      else
        rm -rf -- "$dir"
      fi
    done
    bash perf/linux.sh perf/prepare.mjs "$revision" "$requested" >&2
  fi
  echo "$revision $requested $build $inputs" > "$data/current.tmp"
  mv "$data/current.tmp" "$data/current"
  if [[ $action == prepare && $in_place == true ]]; then
    # `prepare <mode>`: one mode's archive, for `scenario` runs on it.
    mode=${1:?a scale tier prepares one mode: encrypted or unencrypted}
    [[ $mode == encrypted || $mode == unencrypted ]]
    if [[ ! -f "$data/$revision/$mode/prepared.json" || ! -d "$data/$revision/$mode/archive" ]]; then
      prepare_mode "$mode"
    fi
  fi
fi
[[ $action != prepare ]] || exit 0
read -r revision commit build inputs < "$data/current"
[[ $revision =~ ^[0-9a-f]{64}$ ]]
if [[ $action == scenario && ( $(build_id) != "$build" || ${PERF_REVISION:-$commit} != "$commit" ) ]]; then
  echo 'The artifacts changed since prepare. Run perf:prepare for this build.' >&2
  exit 1
fi
run=$(date -u +%Y%m%dT%H%M%S)-$$
folder="$data/runs/$run"
mkdir "$folder"
sample() {
  local scenario=$1 mode=$2
  shift 2
  [[ $mode == encrypted || $mode == unencrypted ]]
  [[ ! -e "$data/active" && ! -L "$data/active" ]]
  local prepared="$data/$revision/$mode/archive"
  if [[ $in_place == true ]]; then
    # No room for a copy: the prepared archive itself goes in, and back out whatever happens.
    echo "$prepared" > "$origin"
    mv -- "$prepared" "$data/active"
    trap "mv -- '$data/active' '$prepared'; rm -f -- '$origin'; [[ ! -e '$journal' ]] || node perf/next-day-apply.mjs revert '$journal' >&2" EXIT
  else
    trap 'rm -rf -- "$data/active"; [[ ! -e $journal ]] || node perf/next-day-apply.mjs revert "$journal" >&2' EXIT
    # A full disk fails the copy file by file and every scenario after it; say so once instead.
    # Leftovers of earlier experiments filled it twice (2026-12-12, 2026-12-13).
    local need free
    need=$(du -s --block-size=1 "$prepared" | cut -f1)
    free=$(df --output=avail -B1 "$data" | tail -1)
    if (( free < need + (2 << 30) )); then
      echo "Not enough disk for the $mode archive: $((need >> 30)) GiB to copy, $((free >> 30)) GiB free." >&2
      exit 1
    fi
    cp -a --reflink=auto "$prepared" "$data/active"
  fi
  if [[ $scenario == semantic-search || $scenario == semantic-update ]]; then
    # The in-app model as a finished download leaves it: the unit has no network.
    local model
    model=$(node perf/model.mjs "$shared/models")
    mkdir -p "$data/active/pathkeep-dev/models"
    cp -a --reflink=auto "$model" "$data/active/pathkeep-dev/models/"
  fi
  if [[ $scenario == next-day-backup || $scenario == semantic-update ]]; then
    # Named by the script that wrote it, so an edited day is generated again; older days go.
    local day=$sources-next-$(cat perf/next-day.mjs scripts/fixtures/synthetic-agents/*.mjs scripts/fixtures/synthetic-agents/*/*.mjs | sha256sum | cut -c1-16)
    if [[ ! -d "$data/$day" ]]; then
      for old in "$data/$sources"-next-*; do [[ ! -d $old ]] || rm -rf -- "$old"; done
      node perf/next-day.mjs "$data/$sources" "$data/$day" >&2
    fi
    # PathKeep refuses a copied source folder, so the day goes into the sources themselves.
    node perf/next-day-apply.mjs apply "$data/$sources" "$data/$day" "$journal" >&2
  fi
  sync
  local cache=--process-cold-only
  if echo 3 | sudo -n tee /proc/sys/vm/drop_caches >/dev/null; then cache=--dropped-cache; fi
  bash perf/linux.sh perf/scenario.mjs "$scenario" "$mode" "$revision" "$run" "$cache" "$@"
  if [[ $in_place == true ]]; then
    mv -- "$data/active" "$prepared"
    rm -f -- "$origin"
  else
    rm -rf -- "$data/active"
  fi
  [[ ! -e $journal ]] || node perf/next-day-apply.mjs revert "$journal" >&2
  trap - EXIT
}
if [[ $action == scenario ]]; then
  sample "$@"
  exit
fi
[[ $action == all ]]
failed=0
# Cold numbers follow how fast the disk answers a read the cache does not hold, and that
# differs between wakes: an encrypted open took 1.86 s on one wake and 0.48 s on the next
# (2026-12-13). A cold sample reads an archive copied just before the drop, so the
# calibration reads a file written just before the drop too. Reading the same file again
# halves the time: the host below the machine keeps what was read.
probe="$data/calibration-probe"
head -c $((1 << 30)) /dev/urandom > "$probe"
sync
probe_cache=kept
if echo 3 | sudo -n tee /proc/sys/vm/drop_caches >/dev/null; then probe_cache=dropped; fi
bash perf/linux.sh perf/calibrate-run.mjs "$run" calibration-probe "$probe_cache"
rm -f -- "$probe"
# The archives change from writes on, so those scenarios come last.
scenarios=(open-unlock home history-search agent-search insights agent-chats writes next-day-backup semantic-search)
# It needs the day not backed up yet, and a scale tier's next-day-backup backs it up in place.
[[ $in_place == true ]] || scenarios+=(semantic-update)
# Records a failure in $failed instead of returning it: called as `measure ... || ...`, bash
# would ignore set -e inside the sample as well, and a failed scenario would pass.
measure() {
  local scenario=$1 mode=$2 stem="$folder/$2-$1" status
  echo "$scenario $mode" >&2
  set +e
  (set -e; sample "$scenario" "$mode") > "$stem.pending" 2> "$stem.log"
  status=$?
  set -e
  if [[ $status == 0 ]]; then
    mv "$stem.pending" "$stem.json"
  else
    rm -f "$stem.pending"
    tail -n 20 "$stem.log" >&2
    failed=1
  fi
}
if [[ $in_place == false ]]; then
  for scenario in "${scenarios[@]}"; do
    for mode in encrypted unencrypted; do measure "$scenario" "$mode"; done
  done
else
  # One mode at a time: its first backup, its scenarios, then its archive goes (the record of
  # the first backup stays for the report). A failure is recorded and the run goes on, since
  # the next mode needs the disk: semantic search at this size may run out of memory.
  for mode in encrypted unencrypted; do
    if [[ ! -f "$data/$revision/$mode/prepared.json" || ! -d "$data/$revision/$mode/archive" ]]; then
      if ! prepare_mode "$mode"; then
        echo "The $mode first backup failed, so its scenarios did not run." >&2
        failed=1
        continue
      fi
    fi
    for scenario in "${scenarios[@]}"; do measure "$scenario" "$mode"; done
    rm -rf -- "$data/$revision/$mode/archive"
  done
fi
PERF_SCENARIOS="${scenarios[*]}" node perf/report.mjs "$folder" "$data/$revision" "$commit"
mkdir -p artifacts/perf
cp -a "$folder" "artifacts/perf/$run"
echo "artifacts/perf/$run/report.md"
exit "$failed"
