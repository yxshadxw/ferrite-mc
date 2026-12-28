"""Run the same protocol 777 scenario on two isolated localhost servers.

Pass an existing accepted fixture eula.txt. No acceptance is created.
"""
import json
import os
from pathlib import Path
import socket
import struct
import subprocess
import sys
import tempfile
import time

from pack_compare.capture import Client, read_varint, varint

ROOT = Path(__file__).resolve().parents[1]
DATA = ROOT / "vanilla/26.3"


def scenario(port, console):
    client = Client(port)
    position = entity = None

    def drain(duration):
        nonlocal position, entity
        end = time.monotonic() + duration
        while message := client.read(end - time.monotonic()):
            packet, body = message
            if packet == 50:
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
        console.write("kill StatsProbe\n")
        console.flush()
        drain(1)
    finally:
        client.socket.close()


def run(folder, eula, command):
    folder.mkdir()
    (folder / "eula.txt").symlink_to(eula)
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    (folder / "server.properties").write_text(f"""online-mode=false
white-list=false
server-port={port}
server-ip=127.0.0.1
level-type=flat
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
world = "world"
storage = "anvil"
generator = "rust"
threads = 2
[worldgen]
seed = "1"
""")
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
            scenario(port, process.stdin)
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
    path, = folder.glob("**/stats/*.json")
    stats = json.loads(path.read_text())
    return {f"{category}/{name}": count for category, group in stats["stats"].items()
            for name, count in group.items()} | {"DataVersion": stats["DataVersion"]}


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
    print(json.dumps({key: {"official": official.get(key), "ferrite": ferrite.get(key),
                            "equal": official.get(key) == ferrite.get(key)}
                      for key in sorted(official.keys() | ferrite.keys())}, indent=2))


if __name__ == "__main__":
    main()
