#!/usr/bin/env python3
"""Goes to dimensions of a data pack on a running server, builds there, restarts it and looks again.

    python3 tools/pack_compare/dimensions.py <ferrite-server binary> <vanilla/26.3/generated> [port]

Everything runs on localhost in a new temporary folder that is kept.
"""
import atexit
import json
import pathlib
import struct
import subprocess
import sys
import tempfile
import time

from capture import Client, read_varint

LOGIN, RESPAWN, CHUNK, KEEP_ALIVE, POSITION, BATCH_END = 50, 84, 46, 45, 73, 11


def text(data, at):
    size, at = read_varint(data, at)
    return data[at:at + size].decode(), at + size


class Server:
    def __init__(self, binary, folder, vanilla):
        self.log = folder / "log.txt"
        self.out = open(self.log, "a")
        self.seen = self.log.stat().st_size
        self.process = subprocess.Popen(
            [binary, "--headless"], cwd=folder, stdin=subprocess.PIPE, stdout=self.out,
            stderr=subprocess.STDOUT, env={"FERRITE_VANILLA_ROOT": vanilla}, text=True)
        atexit.register(self.process.kill)

    def say(self, line):
        self.process.stdin.write(line + "\n")
        self.process.stdin.flush()

    def wait_for(self, words, client=None, wait=60):
        end = time.time() + wait
        while time.time() < end:
            new = self.log.read_text()[self.seen:]
            if words in new:
                return new
            if self.process.poll() is not None:
                raise SystemExit(f"the server stopped:\n{new[-3000:]}")
            if client:
                client.look(0.2)
            else:
                time.sleep(0.2)
        raise SystemExit(f"no {words!r} in the log:\n{new[-3000:]}")

    def stop(self):
        self.say("stop")
        if self.process.wait(60):
            raise SystemExit("the server did not stop cleanly")


class Player(Client):
    """A client that answers what it must and remembers where it is."""

    def __init__(self, port):
        for _ in range(200):
            try:
                super().__init__(port)
                break
            except OSError:
                time.sleep(0.2)
        self.dimension, self.type, self.chunks, self.known = None, None, 0, []
        self.join("Traveller")

    def look(self, wait):
        end = time.time() + wait
        while time.time() < end:
            found = self.read(max(end - time.time(), 0.01))
            if found is None:
                return
            packet, body = found
            if packet == KEEP_ALIVE:
                self.send(28, body)
            elif packet == POSITION:
                # The id, the place and the turn, without the speed between them.
                at = read_varint(body, 0)[1]
                self.send(0, body[:at + 24] + body[at + 48:at + 56])
            elif packet == BATCH_END:
                self.send(11, struct.pack(">f", 20.0))
            elif packet == CHUNK:
                self.chunks += 1
            elif packet == RESPAWN:
                self.type, at = read_varint(body, 0)
                self.dimension, self.chunks = text(body, at)[0], 0
            elif packet == LOGIN:
                count, at = read_varint(body, 5)
                self.known = []
                for _ in range(count):
                    name, at = text(body, at)
                    self.known.append(name)
                for _ in range(3):
                    _, at = read_varint(body, at)
                self.type, at = read_varint(body, at + 3)
                self.dimension = text(body, at)[0]

    def expect(self, dimension, chunks=9, wait=60):
        end = time.time() + wait
        while time.time() < end:
            self.look(0.2)
            if self.dimension == dimension and self.chunks >= chunks:
                return
        raise SystemExit(f"in {self.dimension} with {self.chunks} chunks, not in {dimension}")


def write_pack(root):
    noise = {"type": "minecraft:noise", "settings": "minecraft:overworld", "biome_source": {
        "type": "minecraft:fixed", "biome": "minecraft:cherry_grove"}}
    flat = {"type": "minecraft:flat", "settings": {
        "biome": "minecraft:desert", "structure_overrides": [],
        "layers": [{"block": "minecraft:bedrock", "height": 1},
                   {"block": "minecraft:sandstone", "height": 63}]}}
    files = {
        "dimension/grove": {"type": "minecraft:overworld", "generator": noise},
        "dimension/deep/sand": {"type": "minecraft:the_nether", "generator": flat},
    }
    for name, value in files.items():
        path = root / "data/test" / f"{name}.json"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(value))
    meta = {"pack": {"description": "t", "min_format": 121, "max_format": 121}}
    (root / "pack.mcmeta").write_text(json.dumps(meta))


def main():
    binary, vanilla = (str(pathlib.Path(path).resolve()) for path in sys.argv[1:3])
    port = int(sys.argv[3]) if len(sys.argv) > 3 else 25645
    folder = pathlib.Path(tempfile.mkdtemp(prefix="dimensions."))
    print("work folder:", folder)
    (folder / "eula.txt").write_text("eula=true\n")
    write_pack(folder / "world/datapacks/test")
    (folder / "ferrite.toml").write_text(
        f'bind-address = "127.0.0.1:{port}"\nonline-mode = false\nview-distance = 3\n'
        'world = "world"\nstorage = "anvil"\ngenerator = "rust"\ngamemode = "creative"\nthreads = 4\n')

    server = Server(binary, folder, vanilla)
    player = Player(port)
    player.expect("minecraft:overworld", 1)
    assert {"test:grove", "test:deep/sand"} <= set(player.known), player.known
    for dimension, at in (("test:grove", "40 200 40"), ("test:deep/sand", "8 70 8")):
        server.say(f"execute in {dimension} run tp Traveller {at}")
        player.expect(dimension)
        print("went to", dimension, "- chunks:", player.chunks)
    server.say("execute in test:deep/sand run setblock 9 66 9 minecraft:gold_block")
    server.say("execute in test:deep/sand if block 9 66 9 gold_block if block 9 63 9 sandstone "
               "if block 9 0 9 bedrock if biome 9 66 9 desert run say built")
    server.wait_for("built", player)
    player.look(1)
    server.stop()
    print("restarting")

    server = Server(binary, folder, vanilla)
    player = Player(port)
    player.expect("test:deep/sand")
    print("came back to", player.dimension, "- chunks:", player.chunks)
    server.say("execute in test:deep/sand if block 9 66 9 gold_block if block 9 63 9 sandstone run say kept")
    server.wait_for("kept", player)
    server.say("execute as Traveller at @s if dimension test:deep/sand run say here")
    server.wait_for("here", player)
    server.say("execute in minecraft:overworld run tp Traveller 0 200 0")
    player.expect("minecraft:overworld")
    server.stop()
    print("ok")


main()
