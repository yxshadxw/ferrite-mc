"""Exercise operator checks and rejected play packets on a fresh local Ferrite world."""
import json
import math
from pathlib import Path
import struct
import sys
import tempfile
import time

from compare_stats import DATA, ROOT, Client, read_varint, run, string, varint


def exercise(port, console):
    for packet in (16, 23, 25, 27, 51, 56, 59, 60, 61, 63, 64, 65, 68):
        bad = Client(port)
        try:
            bad.join(f"Malformed{packet}")
            bad.send(packet, {23: b"\x01\x10", 51: b"\x02"}.get(packet, b"\x80"))
            deadline = time.monotonic() + 4
            try:
                while bad.read(deadline - time.monotonic()):
                    pass
            except (ConnectionResetError, SystemExit):
                continue
            raise AssertionError(f"malformed packet {packet} kept the connection open")
        finally:
            bad.socket.close()
    client = Client(port)
    tags = {}
    statuses = []
    tabs = []
    cameras = []
    blocks = {}
    carts = {}
    report = json.loads((DATA / "generated/reports/registries.json").read_text())
    cart = report["minecraft:entity_type"]["entries"]["minecraft:command_block_minecart"]["protocol_id"]
    entity = position = None

    def drain(seconds=.4):
        nonlocal entity, position
        end = time.monotonic() + seconds
        while message := client.read(end - time.monotonic()):
            packet, body = message
            if packet == 1:
                network, at = read_varint(body, 0)
                if read_varint(body, at + 16)[0] == cart:
                    carts[network] = body[at:at+16]
            elif packet == 8:
                blocks[body[:8]] = read_varint(body, 8)[0]
            elif packet == 50:
                entity = struct.unpack_from(">i", body)[0]
            elif packet == 73:
                teleport, at = read_varint(body, 0)
                position = struct.unpack_from(">ddd", body, at)
                client.send(0, varint(teleport) + body[at:at+24] + body[at+48:at+56])
            elif packet == 11:
                client.send(11, struct.pack(">f", 10))
            elif packet == 45:
                client.send(28, body)
            elif packet == 126:
                transaction, at = read_varint(body, 0)
                tags[transaction] = body[at:]
            elif packet == 129:
                statuses.append(body)
            elif packet == 87:
                tabs.append(body)
            elif packet == 95:
                cameras.append(body)

    def command(text):
        console.write(text + "\n")
        console.flush()
        drain(.6)

    try:
        client.join("StatsProbe")
        drain(2)
        assert position and entity is not None
        client.send(44)
        drain(1)
        x, y, z = map(math.floor, position)
        z += 2
        pos = struct.pack(">Q", ((x & 0x3ffffff) << 38) | ((z & 0x3ffffff) << 12) | (y & 0xfff))
        client.send(68, string("test:ok") + b"\x01\x00")
        client.send(51, b"\x00" + string("minecraft:story/root"))
        client.send(25, varint(1) + varint(entity))
        client.send(63, varint(entity + 1))
        drain()
        assert 1 not in tags and not cameras
        assert b"\x01" + string("minecraft:story/root") in tabs, tabs
        command("gamemode creative StatsProbe")
        command(f"setblock {x} {y} {z} minecraft:test_block")
        client.send(61, pos + b"\x01" + string("denied"))
        drain()
        command(f"summon minecraft:command_block_minecart {x + 1.5} {y} {z + .5}")
        assert carts, "no minecart"
        target = next(iter(carts))
        client.send(56, varint(target) + string("say denied") + bytes([1]))
        drain()
        command("op StatsProbe")
        client.send(25, varint(2) + varint(entity))
        client.send(2, varint(3) + pos)
        drain()
        assert tags.get(2, b"").startswith(b"\x0a"), tags
        assert 3 in tags and b"denied" not in tags[3]
        client.send(25, varint(21) + varint(target))
        drain()
        assert 21 in tags and b"say denied" not in tags[21]
        client.send(56, varint(target) + string("say accepted") + bytes([1]))
        drain()
        client.send(25, varint(22) + varint(target))
        drain()
        assert b"say accepted" in tags.get(22, b""), tags.get(22)
        for index, (kind, packet, body, marker) in enumerate([
            ("test_block", 61, b"\x01" + string("allowed"), b"allowed"),
            ("jigsaw", 59, string("test:piece") + string("test:target") +
             string("minecraft:empty") + string("minecraft:air") + string("aligned") + bytes(2), b"test:piece"),
            ("structure_block", 60, bytes(2) + string("test:house") +
             bytes([0, 1, 0, 1, 1, 1, 0, 0]) + string("") + struct.pack(">fBB", 1, 0, 1), b"test:house"),
        ], 4):
            command(f"setblock {x} {y} {z} minecraft:{kind}")
            client.send(packet, pos + body)
            drain()
            client.send(2, varint(index) + pos)
            drain()
            assert marker in tags.get(index, b""), (kind, tags.get(index))
            if packet == 59:
                # An empty pool must not replace the source connector.
                client.send(27, pos + bytes([1, 0]))
                drain()
                client.send(2, varint(23) + pos)
                drain()
                assert marker in tags.get(23, b"")
            if packet == 60:
                above = struct.pack(">Q", (int.from_bytes(pos, "big") & ~4095) | ((y + 1) & 4095))
                command(f"setblock {x} {y+1} {z} minecraft:gold_block")
                gold = blocks[above]
                client.send(60, pos + bytes([1, 0]) + body[2:])
                drain()
                command(f"setblock {x} {y+1} {z} minecraft:air")
                assert blocks[above] != gold
                client.send(60, pos + bytes([2, 1]) + body[2:])
                drain()
                assert blocks[above] == gold, "saved template was not restored"
        command(f"setblock {x} {y} {z} minecraft:test_instance_block")
        client.send(65, pos + bytes([1, 0, 1, 1, 1, 0, 1, 0, 0]))
        drain()
        assert statuses, "no test instance status"
        command("gamemode spectator StatsProbe")
        cameras.clear()
        client.send(63, varint(target + 1))
        drain()
        assert varint(target) in cameras, cameras
        client.send(64, carts[target])
        drain()
        assert math.dist(position, (x + 1.5, y, z + .5)) < 1, position
        print("PASS: malformed frames, advancement tab, spectator denial, op queries and local editor writes")
    finally:
        client.socket.close()


if __name__ == "__main__":
    fixture = Path(sys.argv[1]).resolve(strict=True)
    if "eula=true" not in fixture.read_text().splitlines():
        raise SystemExit("an existing accepted fixture is required")
    folder = Path(tempfile.mkdtemp(dir=ROOT / "target")) / "ferrite"
    print(folder, flush=True)
    run(folder, fixture, [ROOT / "target/release/ferrite-server", "--headless"], probe=exercise)
