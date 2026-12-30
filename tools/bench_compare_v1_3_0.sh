#!/usr/bin/env bash
# Same-host comparison for v1.3.0: an external server process and the same external bot
# client for Ferrite 1.3.0, Ferrite 1.2.23, Paper, Folia, Purpur and Leaf (MC 26.3).
#
# Fresh world, online-mode=false, view-distance 8, seed 0, 127.0.0.1:25650. For Ferrite the
# server's own tick p99 (/metrics, last 10 s) is polled every second, until 15 s after the
# bots leave, so a stall while they all disconnect is counted: *.mspt is the global tick, which
# both versions report, *.region the average and p99 of the slowest region (1.3.0 only).
#
# Usage: BASE_SERVER=/path/to/1.2.23/ferrite-server JAVA_SERVERS=$HOME \
#          tools/bench_compare_v1_3_0.sh OUT_DIR "SERVERS" "BOTS" [RUN_SUFFIX]
# JAVA_SERVERS holds mc-paper/, mc-folia/, mc-purpur/ and mc-leaf/ with their jars.
set -u
ROOT="$PWD"
OUT="$1"
SERVERS="$2"
BOT_LOADS="$3"
SUFFIX="${4:-}"
PORT=25650
METRICS_PORT=9199
BOTS_BIN="$ROOT/target/release/ferrite-bench"
WORK="${COMPARE_WORK:?scratch directory for server worlds}"
export FERRITE_VANILLA_ROOT="$ROOT/vanilla/26.3/generated"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
ulimit -n 65535 || echo "open file limit stays $(ulimit -n)" >&2

port_open() { timeout 1 bash -c "exec 3<>/dev/tcp/127.0.0.1/$PORT" 2>/dev/null; }

prepare() { # name dir
  local name="$1" dir="$2"
  rm -rf "$dir"
  mkdir -p "$dir"
  if [[ "$name" == ferrite* ]]; then
    printf 'bind-address = "127.0.0.1:%s"\nonline-mode = false\nenforce-secure-profile = false\nview-distance = 8\nmax-players = 500\nmetrics-bind = "127.0.0.1:%s"\n' \
      "$PORT" "$METRICS_PORT" >"$dir/ferrite.toml"
    echo "eula=true" >"$dir/eula.txt"
  else
    local src="${JAVA_SERVERS:?}/mc-$name"
    cp -r "$src/$name.jar" "$dir/"
    for part in libraries versions cache; do [ -d "$src/$part" ] && cp -r "$src/$part" "$dir/"; done
    # Leaf exits on its first boot until this file exists.
    [ "$name" = leaf ] && mkdir -p "$dir/config" && cp "$src/config/leaf-loader.yml" "$dir/config/"
    echo "eula=true" >"$dir/eula.txt"
    printf 'server-port=%s\nonline-mode=false\nenforce-secure-profile=false\nview-distance=8\nmax-players=500\nlevel-seed=0\nwhite-list=false\nenforce-whitelist=false\n' \
      "$PORT" >"$dir/server.properties"
  fi
}

for bots in $BOT_LOADS; do
  for name in $SERVERS; do
    dir="$WORK/$name"
    id="$name-$bots$SUFFIX"
    port_open && { echo "port $PORT already in use; abort" >&2; exit 1; }
    prepare "$name" "$dir"
    started=$(date +%s%N)
    case "$name" in
      ferrite) (cd "$dir" && exec "$ROOT/target/release/ferrite-server" --headless) >"$OUT/server-$id.log" 2>&1 & ;;
      ferrite1223) (cd "$dir" && exec "${BASE_SERVER:?}" --headless) >"$OUT/server-$id.log" 2>&1 & ;;
      *) (cd "$dir" && exec java -Xms1G -Xmx4G -jar "$name.jar" --nogui) >"$OUT/server-$id.log" 2>&1 & ;;
    esac
    pid=$!
    ready=0
    for _ in $(seq 1 12000); do
      kill -0 "$pid" 2>/dev/null || break
      if [[ "$name" == ferrite* ]]; then port_open && ready=1; else grep -q "Done (" "$OUT/server-$id.log" && ready=1; fi
      [ "$ready" = 1 ] && break
      sleep 0.02
    done
    if [ "$ready" != 1 ]; then
      echo "$id: server did not become ready" >&2
      kill -9 "$pid" 2>/dev/null
      continue
    fi
    boot_s=$(python3 -c "print(f'{($(date +%s%N)-$started)/1e9:.2f}')")
    sleep 2
    : >"$OUT/$id.mspt"
    : >"$OUT/$id.region"
    if [[ "$name" == ferrite* ]]; then
      (while :; do
        curl -s -m 1 "http://127.0.0.1:$METRICS_PORT/metrics" | awk -v g="$OUT/$id.mspt" -v r="$OUT/$id.region" '
          /^ferrite_mspt_10s\{stat="p99"\}/{print $2 >>g}
          /^ferrite_region_mspt_10s\{stat="avg"\}/{a=$2}
          /^ferrite_region_mspt_10s\{stat="p99"\}/{print a, $2 >>r}'
        sleep 1
      done) &
      poller=$!
    fi
    t0=$(date +%s%N)
    ticks0=$(awk '{print $14+$15}' "/proc/$pid/stat")
    env BOTS_ADDR="127.0.0.1:$PORT" BOTS_VIEW=8 BOTS_STAGGER_MS=5 BOTS_WALK_SECS=30 BOTS_SETTLE_SECS=10 \
      timeout 380 "$BOTS_BIN" --cli "$bots" >"$OUT/$id.out" 2>&1
    rc=$?
    t1=$(date +%s%N)
    ticks1=$(awk '{print $14+$15}' "/proc/$pid/stat" 2>/dev/null || echo 0)
    rss_peak=$(awk '$1=="VmHWM:"{print $2}' "/proc/$pid/status" 2>/dev/null)
    status=ok
    if [ "$rc" = 124 ]; then status=timeout
    elif [ "$rc" != 0 ] || ! grep -q '^DONE:' "$OUT/$id.out"; then status=failed; fi
    if [[ "$name" == ferrite* ]]; then
      sleep 15
      kill "$poller" 2>/dev/null
      wait "$poller" 2>/dev/null
    fi
    kill "$pid" 2>/dev/null
    for _ in $(seq 1 40); do kill -0 "$pid" 2>/dev/null || break; sleep 0.5; done
    kill -9 "$pid" 2>/dev/null
    wait "$pid" 2>/dev/null
    printf 'server=%s\nbots=%s\nstatus=%s\nboot_s=%s\nwall_s=%s\nticks_before=%s\nticks_after=%s\nclk_tck=%s\nrss_peak_kb=%s\nload=%s\n' \
      "$name" "$bots" "$status" "$boot_s" "$(python3 -c "print(f'{($t1-$t0)/1e9:.2f}')")" \
      "$ticks0" "$ticks1" "$(getconf CLK_TCK)" "${rss_peak:-0}" "$(cut -d' ' -f1 /proc/loadavg)" >"$OUT/$id.meta"
    echo "done $id status=$status boot=${boot_s}s rss_peak=${rss_peak:-0}kB"
    rm -rf "$dir"
    sleep 3
  done
done
