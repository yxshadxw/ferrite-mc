"""Runs an official or a Ferrite server frozen and steps it one tick at a time.

A spectator client keeps the blocks it is told of, so a step yields exactly what players would see
at the end of that tick. Entities and block entities are asked for with commands.
"""
import os
import re
import shutil
import socket
import struct
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/pack_compare"))
from capture import Client, read_varint  # noqa: E402

BLOCK, SECTION, CHAT = 8, 86, 124
KEEP_ALIVE, POSITION, BATCH_END, CHUNK = 45, 73, 11, 46


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


class Rcon:
    def __init__(self, port, password):
        for _ in range(1800):
            try:
                self.socket = socket.create_connection(("127.0.0.1", port), 5)
                break
            except OSError:
                time.sleep(0.1)
        self.socket.settimeout(60)
        self.socket.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        self.buffer = b""
        self.count = 0
        self.send(3, password)
        if self.receive()[0] == -1:
            raise RuntimeError("wrong RCON password")

    def send(self, kind, text):
        self.count += 1
        body = struct.pack("<ii", self.count, kind) + text.encode() + b"\0\0"
        self.socket.sendall(struct.pack("<i", len(body)) + body)
        return self.count

    def receive(self):
        while len(self.buffer) < 4 or len(self.buffer) < 4 + struct.unpack("<i", self.buffer[:4])[0]:
            # Without this every part of a long answer waits 40 ms for the last one's receipt.
            self.socket.setsockopt(socket.IPPROTO_TCP, socket.TCP_QUICKACK, 1)
            data = self.socket.recv(1 << 16)
            if not data:
                raise RuntimeError("the server closed RCON")
            self.buffer += data
        size = struct.unpack("<i", self.buffer[:4])[0]
        packet, self.buffer = self.buffer[4:4 + size], self.buffer[4 + size:]
        return struct.unpack("<i", packet[:4])[0], packet[8:-2].decode(errors="replace")

    def run(self, command):
        """The answer of one command. A long answer comes in parts of 4096 characters; what is
        asked after the first full part is answered after the last one."""
        ask = self.send(2, command)
        parts, end = [], None
        while True:
            number, text = self.receive()
            if number == end:
                return "".join(parts)
            parts.append(text)
            if end is None:
                if len(text.encode()) < 4090:
                    return text
                end = self.send(2, "time query gametime")
            else:
                assert number == ask, (number, ask)


class Watcher(threading.Thread):
    """The spectator. What it is told goes into `blocks`; marks in the chat order it."""

    def __init__(self, port):
        super().__init__(daemon=True)
        for _ in range(600):
            try:
                self.client = Client(port)
                break
            except OSError:
                time.sleep(0.1)
        self.client.join("Watcher", 12)
        self.changes = {}
        self.chunks = 0
        self.marks = {}
        self.wake = threading.Condition()
        self.failed = None
        self.start()

    def run(self):
        try:
            while True:
                found = self.client.read(60)
                if found:
                    self.handle(*found)
        except (SystemExit, Exception) as error:  # noqa: BLE001
            with self.wake:
                self.failed = error
                self.wake.notify_all()

    def handle(self, packet, body):
        if packet == BLOCK:
            place = struct.unpack(">Q", body[:8])[0]
            x, z, y = place >> 38, place >> 12 & 0x3FFFFFF, place & 0xFFF
            at = (x - (x >> 25 << 26), y - (y >> 11 << 12), z - (z >> 25 << 26))
            self.changes[at] = read_varint(body, 8)[0]
        elif packet == SECTION:
            place = struct.unpack(">Q", body[:8])[0]
            x, z, y = place >> 42, place >> 20 & 0x3FFFFF, place & 0xFFFFF
            x, y, z = x - (x >> 21 << 22), y - (y >> 19 << 20), z - (z >> 21 << 22)
            count, at = read_varint(body, 8)
            for _ in range(count):
                value, at = read_varint(body, at)
                local = value & 0xFFF
                self.changes[(x << 4 | local >> 8, y << 4 | local & 15, z << 4 | local >> 4 & 15)] = value >> 12
        elif packet == CHAT:
            found = re.search(rb"mark-(\d+)-", body)
            if found:
                with self.wake:
                    self.marks[int(found[1])], self.changes = self.changes, {}
                    self.wake.notify_all()
        elif packet == KEEP_ALIVE:
            self.client.send(28, body)
        elif packet == POSITION:
            at = read_varint(body, 0)[1]
            self.client.send(0, body[:at + 24] + body[at + 48:at + 56])
        elif packet == BATCH_END:
            self.client.send(11, struct.pack(">f", 64.0))
        elif packet == CHUNK:
            self.chunks += 1

    def until(self, mark):
        with self.wake:
            if not self.wake.wait_for(lambda: mark in self.marks or self.failed, 60) or self.failed:
                raise RuntimeError(f"the watcher missed mark {mark}: {self.failed}")
            return self.marks.pop(mark)


RULES = {
    "random_tick_speed": 0, "spawn_mobs": "false", "advance_time": "false", "advance_weather": "false",
    "send_command_feedback": "true", "log_admin_commands": "false", "max_command_sequence_length": 10000000,
    "max_block_modifications": 10000000, "spawn_wandering_traders": "false",
}


class Server:
    """`kind` is `official` or `ferrite`; `functions` are the lines of functions by name."""

    def __init__(self, kind, folder, program, functions=None, rate=1000):
        self.kind, self.folder = kind, Path(folder)
        shutil.rmtree(self.folder, ignore_errors=True)
        self.folder.mkdir(parents=True)
        shutil.copyfile(ROOT / "vanilla/eula.txt", self.folder / "eula.txt")
        port, rcon = free_port(), free_port()
        pack = self.folder / "world/datapacks/oracle"
        (pack / "data/oracle/function").mkdir(parents=True)
        (pack / "pack.mcmeta").write_text(
            '{"pack":{"description":"","min_format":[121,0],"max_format":[121,0]}}')
        for name, lines in (functions or {}).items():
            (pack / f"data/oracle/function/{name}.mcfunction").write_text("\n".join(lines) + "\n")
        env = dict(os.environ)
        if kind == "official":
            (self.folder / "server.properties").write_text(
                f"server-ip=127.0.0.1\nserver-port={port}\nonline-mode=false\nlevel-type=flat\n"
                "level-seed=1\nview-distance=12\nsimulation-distance=12\nspawn-protection=0\n"
                "generate-structures=false\nmax-tick-time=-1\ngamemode=spectator\nforce-gamemode=true\n"
                f"white-list=false\nenforce-whitelist=false\nenable-rcon=true\nrcon.port={rcon}\nrcon.password=oracle\nbroadcast-rcon-to-ops=false\n"
                "pause-when-empty-seconds=-1\nsync-chunk-writes=false\n")
            command = ["java", "-XX:ActiveProcessorCount=3", "-Xmx2g", "-jar", str(Path(program).resolve()), "nogui"]
        else:
            (self.folder / "ferrite.toml").write_text(
                f'bind-address = "127.0.0.1:{port}"\nonline-mode = false\nview-distance = 12\n'
                f'generator = "superflat"\ngamemode = "creative"\nstorage = "anvil"\nworld = "world"\n'
                f'rcon-bind = "127.0.0.1:{rcon}"\nrcon-password = "oracle"\n')
            command = [str(Path(program).resolve()), "--headless"]
            env["RUST_LOG"] = "warn"
            env["FERRITE_VANILLA_ROOT"] = str(ROOT / "vanilla/26.3/generated")
        self.log = open(self.folder / "log.txt", "w")
        self.process = subprocess.Popen(command, cwd=self.folder, env=env, stdin=subprocess.PIPE,
                                        stdout=self.log, stderr=subprocess.STDOUT)
        try:
            self.rcon = Rcon(rcon, "oracle")
            self.watcher = Watcher(port)
            self.marked, self.ticker = 0, False
            for rule, value in RULES.items():
                answer = self.run(f"gamerule minecraft:{rule} {value}")
                if "is now set" not in answer and "already" not in answer:
                    raise RuntimeError(f"{kind}: {rule}: {answer}")
            self.run("gamemode spectator Watcher")
            self.run(f"tick rate {rate}")
        except BaseException:
            self.stop()
            raise

    def run(self, command):
        return self.rcon.run(command)

    def time(self):
        for _ in range(20):
            answer = self.run("time query gametime")
            if found := re.search(r"(\d+)", answer):
                return int(found[1])
            time.sleep(0.1)
        raise RuntimeError(f"{self.kind}: no time: {answer!r}")

    def mark(self):
        """The blocks that changed since the last mark."""
        self.marked += 1
        self.run(f'tellraw Watcher "mark-{self.marked}-"')
        return self.watcher.until(self.marked)

    def freeze(self):
        self.run("tick freeze")
        before = None
        while (now := self.time()) != before:
            before = now
            time.sleep(0.02)
        self.now = now

    def step(self, ticks=1):
        """Goes on by some ticks and returns the blocks that changed."""
        self.run(f"tick step {ticks}")
        self.now += ticks
        end = time.time() + 60
        while (now := self.time()) < self.now:
            if time.time() > end:
                raise RuntimeError(f"{self.kind}: stuck at {now}, not {self.now}")
        assert now == self.now, (self.kind, now, self.now)
        if self.ticker:
            # The regions of Ferrite tick on their own: an item that ages shows how far they are.
            self.age += ticks
            while (age := self.item_age()) < self.age:
                if time.time() > end:
                    raise RuntimeError(f"{self.kind}: the regions are stuck at {age}, not {self.age}")
            assert age == self.age, (self.kind, age, self.age)
            time.sleep(0.004)
        return self.mark()

    def clock(self):
        """Starts to watch how far the regions are."""
        if self.kind == "ferrite":
            self.run("summon item 0 125 0 {NoGravity:1b,PickupDelay:32767,Age:0s,Tags:[clock],"
                     'Item:{id:"minecraft:stone",count:1}}')
            end = time.time() + 10
            while (age := self.item_age()) is None:
                if time.time() > end:
                    raise RuntimeError("the clock did not appear")
            # Commands see the item before its region has taken it in, and only then does it age.
            time.sleep(0.2)
            self.age, self.ticker = self.item_age(), True

    def item_age(self):
        found = re.search(r"data: (-?\d+)s", self.run("execute as @e[tag=clock] run data get entity @s Age"))
        return int(found[1]) if found else None

    def stop(self):
        if self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(30)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
        self.log.close()
