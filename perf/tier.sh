# The fixture a run measures (PERF_TIER, everyday by default), sourced by run.sh and linux.sh:
# where its data lives, the name of its sources, their sizes, and whether a sample works on a
# copy of the archive. The scale tiers cannot hold a copy, nor both modes at once, so they move
# the archive in and out and prepare one mode at a time (performance-tracking.md §2).
tier=${PERF_TIER:-everyday}
case $tier in
  everyday)
    data=/home/boxd/perf-data sources=everyday-v3 visits=1000000 claude_mb=2000 codex_mb=4090
    in_place=false ;;
  scale-agents)
    # Claude Code at the full size of the profiled shape, about 12.3 GB.
    data=/home/boxd/perf-data-scale-agents sources=scale-agents-v4 visits=1000000 claude_mb=17500
    codex_mb=4090 in_place=true ;;
  scale-browsing)
    data=/home/boxd/perf-data-scale-browsing sources=scale-browsing-v3 visits=14400000
    claude_mb=2000 codex_mb=4090 in_place=true ;;
  *)
    echo "Unknown PERF_TIER: $tier (everyday, scale-agents or scale-browsing)" >&2
    exit 2 ;;
esac
# Every tier runs alone on the machine, under one lock, and they share the in-app model.
shared=/home/boxd/perf-data
lock=$shared/perf.lock
export PERF_TIER=$tier PERF_SOURCES=$sources PERF_VISITS=$visits PERF_CLAUDE_MB=$claude_mb \
  PERF_CODEX_MB=$codex_mb
