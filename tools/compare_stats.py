"""Run the same protocol 777 scenario on two isolated localhost servers.

Pass an existing accepted fixture eula.txt. No acceptance is created.
With --extended, exercise all nine groups and a displayed jump objective.
The stdout JSON records mismatches, including keys present on one side only.
"""
import json
import math
import os
from pathlib import Path
import socket
import struct
import subprocess
import sys
import tempfile
import time

from pack_compare.capture import Client, read_varint, string, varint

ROOT = Path(__file__).resolve().parents[1]
DATA = ROOT / "vanilla/26.3"


def screen_stats(packets):
    """Decode AwardStats using the same 26.3 report on both sides."""
    registries = json.loads((DATA / "generated/reports/registries.json").read_text())
    names = {}

    def key(registry, value):
        if registry not in names:
            entries = registries["minecraft:" + registry]["entries"]
            names[registry] = {entry["protocol_id"]: name for name, entry in entries.items()}
        return names[registry][value]

    stats = {}
    for body in packets:
        count, at = read_varint(body, 0)
        for _ in range(count):
            category, at = read_varint(body, at)
            item, at = read_varint(body, at)
            value, at = read_varint(body, at)
            registry = ("block", "item", "item", "item", "item", "item",
                        "entity_type", "entity_type", "custom_stat")[category]
            stats[f'{key("stat_type", category)}/{key(registry, item)}'] = value
        if at != len(body):
            raise ValueError("unexpected AwardStats suffix")
    if not stats:
        raise ValueError("no AwardStats entries received")
    return stats


def scenario(port, console):
    client = Client(port)
    position = entity = None
    packets = []
    scores = []
    chickens = {}
    report = json.loads((DATA / "generated/reports/registries.json").read_text())
    chicken = report["minecraft:entity_type"]["entries"]["minecraft:chicken"]["protocol_id"]
    score_prefix = string("StatsProbe") + string("jumps")

    def drain(duration):
        nonlocal position, entity
        end = time.monotonic() + duration
        while message := client.read(end - time.monotonic()):
            packet, body = message
            if packet == 112 and body.startswith(score_prefix):
                scores.append(read_varint(body, len(score_prefix))[0])
            elif packet == 1:
                network_id, at = read_varint(body, 0)
                kind, at = read_varint(body, at + 16)
                if kind == chicken:
                    chickens[network_id] = struct.unpack_from(">ddd", body, at)
            elif packet == 3:
                packets.append(body)
            elif packet == 50:
                entity = struct.unpack_from(">i", body)[0]
            elif packet == 45:
                client.send(28, body)
            elif packet == 11:
                client.send(11, struct.pack(">f", 10))
            elif packet == 73:
                teleport, offset = read_varint(body, 0)
                position = struct.unpack_from(">ddd", body, offset)
                client.send(0, varint(teleport) + body[offset:offset + 24] + body[offset + 48:offset + 56])

    try:
        client.join("StatsProbe")
        for _ in range(60):
            drain(0.25)
            if position:
                break
        if not position:
            raise TimeoutError("no spawn position")
        client.send(44)
        if "--extended" in sys.argv:
            console.write("difficulty normal\ngamerule minecraft:mob_drops false\n"
                          "scoreboard objectives add jumps minecraft.custom:minecraft.jump\n"
                          "scoreboard objectives setdisplay sidebar jumps\n")
            console.flush()
        drain(2)
        x, y, z = position
        for step in range(21):
            client.send(30, struct.pack(">dddB", x + step / 10, y, z, 1))
            client.send(13)
            drain(0.06)
        for sprint in (True, False):
            client.send(42, varint(entity) + varint(1 if sprint else 2) + varint(0))
            client.send(43, bytes([65 if sprint else 33]))
            client.send(13)
            drain(.15)
            for _ in range(10):
                x += .1
                client.send(30, struct.pack(">dddB", x + 2, y, z, 1))
                client.send(13)
                drain(.06)
        client.send(43, bytes([0]))
        client.send(13)
        drain(.15)
        for height in (.42, .753, 1.001, 1.166, 1.249, 1.252, 1.177, 1.024, .797, .496, .122, 0):
            client.send(30, struct.pack(">dddB", x + 2, y + height, z, int(height == 0)))
            client.send(13)
            drain(0.06)
        console.write("give StatsProbe minecraft:stick 4\n")
        console.flush()
        drain(1)
        for status in (5, 4):
            client.send(41, varint(status) + struct.pack(">qBB", 0, 0, 0))
            drain(0.25)
        console.write("give StatsProbe minecraft:snowball 1\n")
        console.flush()
        drain(.5)
        client.send(67, varint(0) + varint(1) + struct.pack(">ff", 0, -15))
        client.send(13)
        drain(.5)
        if "--extended" in sys.argv:
            # Place a torch at the player's feet, mine it, then collect the drop.
            bx, by, bz = map(math.floor, (x + 2, y, z))
            console.write(f"setblock {bx} {by} {bz} minecraft:torch\n")
            console.flush()
            drain(.5)
            pos = ((bx & 0x3ffffff) << 38) | ((bz & 0x3ffffff) << 12) | (by & 0xfff)
            client.send(41, varint(0) + struct.pack(">QBB", pos, 1, 2))
            client.send(13)
            drain(1.5)
            console.write("clear StatsProbe\ngive StatsProbe minecraft:oak_log 1\n")
            console.flush()
            drain(.5)
            # Player inventory, hotbar 0 -> 2x2 grid -> craft result -> hotbar.
            for slot in (36, 1, 0, 36):
                client.send(18, struct.pack(">BBhBBBB", 0, 0, slot, 0, 0, 0, 0))
                client.send(13)
                drain(.15)
            console.write("clear StatsProbe\n"
                          "give StatsProbe minecraft:iron_sword[minecraft:damage=249] 1\n")
            chickens.clear()
            at = (bx + .5, by, bz + 2.5)
            console.write(f"summon minecraft:chicken {at[0]} {at[1]} {at[2]} {{NoAI:1b}}\n")
            console.flush()
            drain(1.5)
            victim = next((i for i, pos in chickens.items() if math.dist(at, pos) < 1), None)
            if victim is None:
                raise ValueError("no nearby chicken")
            client.send(1, varint(victim))
            client.send(13)
            drain(1.5)
            if not scores or scores[-1] != 1:
                raise ValueError(f"unexpected jump score history {scores}")
            console.write(f"summon minecraft:cow {at[0]} {at[1]} {at[2]} {{NoAI:1b}}\n")
            console.flush()
            drain(.75)
            console.write("damage StatsProbe 50 minecraft:mob_attack by @e[type=minecraft:cow,limit=1]\n")
        else:
            console.write("kill StatsProbe\n")
        console.flush()
        drain(.5)
        packets.clear()
        client.send(12, varint(1))
        drain(.75)
    finally:
        client.socket.close()
    return screen_stats(packets)


def run(folder, eula, command, probe=scenario, prepare=None):
    folder.mkdir()
    (folder / "eula.txt").symlink_to(eula)
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = listener.getsockname()[1]
    (folder / "server.properties").write_text(f"""online-mode=false
white-list=false
server-port={port}
server-ip=127.0.0.1
level-type=flat
difficulty=normal
level-seed=1
view-distance=2
simulation-distance=2
spawn-protection=0
""")
    if folder.name == "ferrite":
        (folder / "config").mkdir()
        (folder / "server.properties").rename(folder / "config/server.properties")
    (folder / "ferrite.toml").write_text(f"""bind-address = "127.0.0.1:{port}"
online-mode = false
view-distance = 2
difficulty = 2
world = "world"
storage = "anvil"
generator = "rust"
threads = 2
[worldgen]
seed = "1"
""")
    if prepare is not None:
        prepare(folder)
    with (folder / "log").open("w") as log:
        process = subprocess.Popen(command, cwd=folder, stdin=subprocess.PIPE,
                                   stdout=log, stderr=subprocess.STDOUT, text=True,
                                   env=dict(os.environ, FERRITE_VANILLA_ROOT=str(DATA / "generated")))
        try:
            for _ in range(240):
                if process.poll() is not None:
                    raise RuntimeError(f"startup failed, see {folder}/log")
                try:
                    with socket.create_connection(("127.0.0.1", port), .25):
                        break
                except OSError:
                    time.sleep(.5)
            else:
                raise TimeoutError(folder)
            screen = probe(port, process.stdin)
            time.sleep(2)
        finally:
            if process.poll() is None:
                try:
                    process.communicate("stop\n", timeout=60)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
                    raise
    if process.returncode:
        raise RuntimeError(f"shutdown failed, see {folder}/log")
    if screen is None:
        return
    path, = folder.glob("world/players/stats/*.json")
    stats = json.loads(path.read_text())
    recorded = {f"{category}/{name}": count for category, group in stats["stats"].items()
            for name, count in group.items()} | {"DataVersion": stats["DataVersion"]}
    # Timers keep running between the request and disconnect.
    for key, value in recorded.items():
        if key == "DataVersion" or key.split("/")[-1] in {
            "minecraft:play_time", "minecraft:total_world_time", "minecraft:time_since_rest",
            "minecraft:time_since_death", "minecraft:leave_game",
        }:
            continue
        if screen.get(key) != value:
            raise ValueError(f"{folder.name} {key} screen={screen.get(key)}, file={value}")
    return recorded


def main():
    eula = Path(sys.argv[1]).resolve(strict=True)
    if "eula=true" not in eula.read_text().splitlines():
        raise SystemExit("an existing accepted fixture is required")
    work = Path(tempfile.mkdtemp(dir=ROOT / "target"))
    print(work, file=sys.stderr, flush=True)
    jars = [DATA / "lib/server-26.3.jar", *sorted((DATA / "lib/libraries").rglob("*.jar"))]
    official = run(work / "official", eula, ["java", "-Xmx2G", "-cp", os.pathsep.join(map(str, jars)),
                                             "net.minecraft.server.Main", "--nogui"])
    ferrite = run(work / "ferrite", eula, [ROOT / "target/release/ferrite-server", "--headless"])
    if "--extended" in sys.argv:
        expected = {"mined", "crafted", "used", "broken", "picked_up",
                    "dropped", "killed", "killed_by", "custom"}
        observed = {key.split("/")[0].removeprefix("minecraft:") for key in official}
        if expected - observed:
            raise ValueError(f"missing official categories {expected - observed}")
    print(json.dumps({key: {"official": official.get(key), "ferrite": ferrite.get(key),
                            "equal": official.get(key) == ferrite.get(key)}
                      for key in sorted(official.keys() | ferrite.keys())}, indent=2))


if __name__ == "__main__":
    main()
