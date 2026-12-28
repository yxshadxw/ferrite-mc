#!/usr/bin/env bash
# Runs the official 26.3 server and Ferrite with the same data packs and compares what an official
# client makes of the registries and tags each one sends, at login and after `/reload`.
#
#   tools/pack_compare/compare.sh <ferrite-server binary> [parent folder]
#
# Needs JDK 25, vanilla/26.3 with its libraries, and an accepted EULA in
# vanilla/26.3/fixture-world/eula.txt. Everything runs on localhost in a new folder that is kept.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../.." && pwd)"
binary="$(realpath "$1")"
work="$(mktemp -d "${2:-${TMPDIR:-/tmp}}/compare.XXXXXX")"
echo "work folder: $work"
vanilla="$(realpath "$root/vanilla/26.3")"
port="${COMPARE_PORT:-25641}"
grep -q '^eula=true' "$vanilla/fixture-world/eula.txt"
mkdir -p "$work"/{official,ferrite,classes}
classpath="$vanilla/lib/server-26.3.jar:$(find "$vanilla/lib/libraries" -name '*.jar' | tr '\n' ':')"
javac -nowarn -d "$work/classes" -cp "$classpath" "$here/ClientView.java" 2> "$work/javac.log" ||
  { cat "$work/javac.log"; exit 1; }

for server in official ferrite; do
  cp "$vanilla/fixture-world/eula.txt" "$work/$server/"
  python3 "$here/make_pack.py" "$work/$server/world/datapacks/compare"
  mkfifo "$work/$server/console"
done
cat > "$work/official/server.properties" <<P
online-mode=false
server-port=$port
server-ip=127.0.0.1
level-type=minecraft\:flat
view-distance=2
simulation-distance=2
spawn-protection=0
max-tick-time=-1
white-list=false
P
cat > "$work/ferrite/ferrite.toml" <<P
bind-address = "127.0.0.1:$((port + 1))"
online-mode = false
view-distance = 2
world = "world"
storage = "anvil"
generator = "superflat"
threads = 2
P
(cd "$work/official" && exec java -Xmx2G -cp "$classpath" net.minecraft.server.Main --nogui < console > log.txt 2>&1) &
official=$!
(cd "$work/ferrite" && FERRITE_VANILLA_ROOT="$vanilla/generated" exec "$binary" --headless < console > log.txt 2>&1) &
ferrite=$!
exec 3> "$work/official/console" 4> "$work/ferrite/console"
stop() {
  echo stop >&3 || true
  echo stop >&4 || true
  exec 3>&- 4>&-
  for _ in $(seq 40); do
    kill -0 "$official" 2>/dev/null || kill -0 "$ferrite" 2>/dev/null || break
    sleep 0.5
  done
  kill "$official" "$ferrite" 2>/dev/null || true
}
trap stop EXIT
trap '' PIPE

join() { # server port
  for _ in $(seq 100); do
    if (exec 5<>"/dev/tcp/127.0.0.1/$2") 2>/dev/null; then break; fi
    sleep 0.5
  done
  sleep 2
  python3 "$here/capture.py" "$2" "$work/$1.json" --stay 14
}
join official "$port" > "$work/official.txt" 2>&1 &
first=$!
join ferrite "$((port + 1))" > "$work/ferrite.txt" 2>&1 &
second=$!
for server in official ferrite; do
  for _ in $(seq 120); do
    grep -q configured "$work/$server.txt" && break
    if ! kill -0 "${!server}"; then
      echo "the $server server stopped:"
      grep "Exception:" "$work/$server/log.txt" | cut -c1-400 | sort -u | head
      exit 1
    fi
    sleep 0.5
  done
  python3 "$here/make_pack.py" "$work/$server/world/datapacks/second"
done
sleep 3
# The official server enables a pack that turned up since the start when it reloads.
echo reload >&3
echo reload >&4
wait "$first" "$second" || true
cat "$work/official.txt" "$work/ferrite.txt"
java -cp "$work/classes:$classpath" ClientView \
  "$work/official.json" "$work/official.view.json" "$work/ferrite.json" "$work/ferrite.view.json" \
  > "$work/view.log" 2>&1 || { grep -v WARN "$work/view.log" | head -40; exit 1; }
python3 "$here/diff.py" "$work/official.view.json" "$work/ferrite.view.json"
