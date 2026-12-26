#!/usr/bin/env bash
# Fresh same-host external comparison for v1.2.20:
# Ferrite release binary vs Paper, Folia, Purpur and Leaf (MC 26.3).
#
# Every server gets a clean world, online-mode=false, view-distance=8, seed 0,
# max-players=500 and runs on 127.0.0.1:25650. The same release `ferrite-bench`
# external bot client joins/walks 100 and 400 bots against each server.
#
# Usage: tools/bench_compare_v1_2_20.sh [OUT_DIR] [SERVER_FILTER] [BOTS_LIST]
#   SERVER_FILTER default: "ferrite paper folia purpur leaf"
#   BOTS_LIST default: "100 400"
set -u
ROOT="$PWD"
OUT="${1:-docs/perf/v1.2.20/raw/compare}"
FILTER="${2:-ferrite paper folia purpur leaf}"
BOT_LOADS="${3:-100 400}"
PORT=25650
BOTS_BIN="$ROOT/target/release/ferrite-bench"
WORK="${COMPARE_WORK:-$ROOT/.depot/compare-v1.2.20}"
FERRITE_BIN="$ROOT/target/release/ferrite-server"
JAVA="${JAVA_BIN:-java}"
WAIT_SECS=240
BOT_TIMEOUT=380
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
ulimit -n 65535
export FERRITE_VANILLA_ROOT="$ROOT/vanilla/26.3/generated"

port_open() {
  timeout 1 bash -c "exec 3<>/dev/tcp/127.0.0.1/$PORT" 2>/dev/null
}

stop_server() {
  local pid="$1"
  if ! kill -0 "$pid" 2>/dev/null; then return; fi
  kill "$pid" 2>/dev/null
  for _ in $(seq 1 20); do
    kill -0 "$pid" 2>/dev/null || return
    sleep 1
  done
  kill -9 "$pid" 2>/dev/null
  wait "$pid" 2>/dev/null || true
}

clean_world() {
  local name="$1" dir="$2"
  (
    cd "$dir" || exit 1
    if [ "$name" = ferrite ]; then
      rm -rf world world.fworld world.nether.fworld world.end.fworld world.anvil
    else
      rm -rf world world_nether world_the_end
    fi
    rm -rf logs
    mkdir -p logs
  ) || return 1
}

start_server() {
  local name="$1"
  local dir="$WORK/$name"
  local log="$OUT/server-$name-$bots.log"
  clean_world "$name" "$dir"
  local started_ns
  started_ns=$(date +%s%N)
  if [ "$name" = ferrite ]; then
    (cd "$dir" && exec env FERRITE_VANILLA_ROOT="$FERRITE_VANILLA_ROOT" "$FERRITE_BIN" --headless) >"$log" 2>&1 &
  else
    local jar
    case "$name" in
      paper) jar="$dir/paper.jar" ;;
      folia) jar="$dir/folia.jar" ;;
      purpur) jar="$dir/purpur.jar" ;;
      leaf) jar="$dir/leaf.jar" ;;
      *) echo "unknown server $name" >&2; return 1 ;;
    esac
    (cd "$dir" && exec "$JAVA" -Xms1G -Xmx4G -jar "$jar" --nogui) >"$log" 2>&1 &
  fi
  local pid=$!
  local ready=0
  for _ in $(seq 1 "$WAIT_SECS"); do
    if ! kill -0 "$pid" 2>/dev/null; then break; fi
    if [ "$name" = ferrite ]; then
      if grep -q "Ferrite listener started" "$log" 2>/dev/null; then ready=1; break; fi
    else
      if grep -q "Done (" "$log" 2>/dev/null; then ready=1; break; fi
    fi
    sleep 1
  done
  if [ "$ready" = 1 ]; then
    # Wait until the listener actually accepts connections.
    for _ in $(seq 1 30); do
      port_open && break
      sleep 1
    done
  fi
  local ready_ns
  ready_ns=$(date +%s%N)
  echo "$pid $ready $started_ns $ready_ns"
}

read_stat() {
  awk '{print $14+$15}' "/proc/$1/stat" 2>/dev/null || echo 0
}

read_status_kb() {
  awk -v key="$2:" '$1==key {print $2; found=1} END {if(!found) print 0}' "/proc/$1/status" 2>/dev/null
}

echo "comparison start $(date -u +%FT%TZ) load=$(cut -d' ' -f1-3 /proc/loadavg)"
for name in $FILTER; do
  for bots in $BOT_LOADS; do
    out_log="$OUT/$name-$bots.out"
    meta="$OUT/$name-$bots.meta"
    if port_open; then
      echo "port $PORT already in use; abort" >&2
      exit 1
    fi
    read -r pid ready started_ns ready_ns < <(start_server "$name")
    if [ "$ready" != 1 ]; then
      echo "$name $bots: server did not become ready (see $OUT/server-$name.log)" >&2
      kill -9 "$pid" 2>/dev/null
      wait "$pid" 2>/dev/null || true
      printf 'server=%s\nbots=%s\nstatus=boot_failed\nboot_s=0\nwall_s=0\nticks_before=0\nticks_after=0\nclk_tck=%s\nrss_ready_kb=0\nrss_peak_kb=0\nexit_code=1\n' "$name" "$bots" "$(getconf CLK_TCK)" >"$meta"
      continue
    fi
    boot_s=$(python3 -c "print(f'{($ready_ns-$started_ns)/1e9:.2f}')")
    rss_ready=$(read_status_kb "$pid" VmRSS)
    sleep 2
    t0=$(date +%s%N)
    ticks0=$(read_stat "$pid")
    env BOTS_ADDR="127.0.0.1:$PORT" BOTS_VIEW=8 BOTS_STAGGER_MS=5 BOTS_WALK_SECS=30 BOTS_SETTLE_SECS=10 \
      timeout "$BOT_TIMEOUT" "$BOTS_BIN" --cli "$bots" >"$out_log" 2>&1
    rc=$?
    t1=$(date +%s%N)
    ticks1=$(read_stat "$pid")
    rss_peak=$(read_status_kb "$pid" VmHWM)
    wall_s=$(python3 -c "print(f'{($t1-$t0)/1e9:.2f}')")
    status=ok
    if [ "$rc" = 124 ]; then status=timeout
    elif [ "$rc" != 0 ] || ! grep -q '^DONE:' "$out_log"; then status=failed
    fi
    stop_server "$pid"
    for _ in $(seq 1 20); do port_open || break; sleep 1; done
    printf 'server=%s\nbots=%s\nstatus=%s\nboot_s=%s\nwall_s=%s\nticks_before=%s\nticks_after=%s\nclk_tck=%s\nrss_ready_kb=%s\nrss_peak_kb=%s\nexit_code=%s\n' \
      "$name" "$bots" "$status" "$boot_s" "$wall_s" "$ticks0" "$ticks1" "$(getconf CLK_TCK)" "$rss_ready" "$rss_peak" "$rc" >"$meta"
    echo "done $name bots=$bots status=$status boot=${boot_s}s wall=${wall_s}s rss_peak=${rss_peak}kB"
    sleep 2
  done
done
echo "comparison end $(date -u +%FT%TZ)"
