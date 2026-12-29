"""Clients that misbehave, to check that a Ferrite started for the test keeps serving the others.

They only ever connect to this machine: there is a port to choose and no address.

    python3 tools/hostile_load.py PORT --clients 50 --seconds 7200
"""
import argparse
import collections
import random
import socket
import struct
import threading
import time
import uuid
import zlib

HOST = "127.0.0.1"
PROTOCOL = 777


def varint(value):
    value &= 0xFFFFFFFF
    out = bytearray()
    while value > 0x7F:
        out.append(value & 0x7F | 0x80)
        value >>= 7
    out.append(value)
    return bytes(out)


def text(value):
    data = value.encode()
    return varint(len(data)) + data


class Client:
    def __init__(self, port):
        self.sock = socket.create_connection((HOST, port), timeout=10)
        self.sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        self.buffer = bytearray()
        self.compressed = False

    def close(self):
        self.sock.close()

    def frame(self, body):
        if self.compressed:
            body = (varint(len(body)) + zlib.compress(body, 1) if len(body) >= 256
                    else b"\0" + body)
        return varint(len(body)) + body

    def send(self, packet, body=b""):
        self.sock.sendall(self.frame(varint(packet) + body))

    def number(self, data, at):
        value = shift = 0
        while True:
            byte = data[at]
            at += 1
            value |= (byte & 0x7F) << shift
            if byte < 0x80:
                return value, at
            shift += 7

    def read(self):
        """The id and the body of the next packet."""
        while True:
            try:
                size, start = self.number(self.buffer, 0)
                if len(self.buffer) >= start + size:
                    body = bytes(self.buffer[start:start + size])
                    del self.buffer[:start + size]
                    if self.compressed:
                        whole, at = self.number(body, 0)
                        body = zlib.decompress(body[at:]) if whole else body[at:]
                    packet, at = self.number(body, 0)
                    return packet, body[at:]
            except IndexError:
                pass
            more = self.sock.recv(65536)
            if not more:
                raise ConnectionError("closed")
            self.buffer += more

    def handshake(self, intent=2):
        self.send(0, varint(PROTOCOL) + text("localhost") + struct.pack(">H", 25565)
                  + varint(intent))

    def login(self, name):
        self.handshake()
        self.send(0, text(name) + uuid.uuid4().bytes)
        while True:
            packet, body = self.read()
            if packet == 3:
                self.compressed = True
            elif packet == 2:
                break
            elif packet == 0:
                raise ConnectionError(body)
        self.send(3)
        self.send(0, text("en_us") + bytes([2, 0, 1, 127, 1, 0, 1, 0]))

    def join(self, name):
        self.login(name)
        while True:
            packet, body = self.read()
            if packet == 15:
                self.send(7, body)
            elif packet == 4:
                self.send(4, body)
            elif packet == 3:
                self.send(3)
                return

    def drain(self):
        """Throws away what the server sent, as a client does that only wants to send."""
        self.sock.setblocking(False)
        try:
            while self.sock.recv(1 << 20):
                pass
        except BlockingIOError:
            pass
        finally:
            self.sock.settimeout(10)


def odd_fields(rng, count):
    out = b""
    for _ in range(rng.randrange(count)):
        out += rng.choice([
            lambda: varint(rng.randrange(12)),
            lambda: varint(rng.choice([-1, 2**31 - 1, 2**31])),
            lambda: struct.pack(">d", rng.choice([0.5, 3e7, 1e308, float("nan"), float("-inf")])),
            lambda: struct.pack(">f", rng.choice([0, 90, 3e38, float("nan")])),
            lambda: struct.pack(">h", rng.choice([-32768, -999, -1, 0, 36, 45, 32767])),
            lambda: struct.pack(">q", rng.getrandbits(64) - 2**63),
            lambda: text(rng.choice(["", "/", "minecraft:stone", "a" * 300])),
            lambda: rng.randbytes(rng.randrange(20)),
        ])()
    return out


def garbage(client, rng, _):
    """Bytes that are no protocol."""
    client.sock.sendall(rng.randbytes(rng.choice([1, 5, 300, 70000])))
    client.sock.recv(100)


def false_length(client, rng, until):
    """A frame that says it is large, and never comes."""
    client.handshake()
    client.sock.sendall(varint(rng.choice([2**21, 200000, 2**31 - 1, -1])) + b"\0" * 100)
    time.sleep(min(5, until - time.monotonic()))


def slow(client, _, __):
    """A handshake a byte at a time."""
    for byte in client.frame(b"\0" + varint(PROTOCOL) + text("localhost")):
        client.sock.sendall(bytes([byte]))
        time.sleep(.3)


def pings(client, _, __):
    client.handshake(1)
    for _ in range(2000):
        client.send(0)
        client.send(1, b"\0" * 8)


def join_leave(client, rng, until):
    client.join(f"leaver{rng.randrange(10**6)}")


def half_login(client, rng, until):
    client.login(f"half{rng.randrange(10**6)}")
    for _ in range(rng.randrange(400)):
        client.send(rng.randrange(12), odd_fields(rng, 6))


def strange_play(client, rng, until):
    """Joins and sends well-formed frames whose contents make no sense, at a client's pace."""
    client.join(f"strange{rng.randrange(10**6)}")
    for _ in range(600):
        client.send(rng.randrange(75), odd_fields(rng, 10))
        client.drain()
        time.sleep(.02)


def flood(client, rng, until):
    client.join(f"flood{rng.randrange(10**6)}")
    move = client.frame(varint(33) + b"\1")
    for _ in range(300):
        client.sock.sendall(move * 200)
        client.drain()


def heavy(client, rng, until):
    """Large packets the server has to unpack: books, custom payloads, suggestions."""
    client.join(f"heavy{rng.randrange(10**6)}")
    big = 1 << 20
    for _ in range(40):
        packet, body = rng.choice([
            (24, varint(0) + varint(100) + text("x" * 1024) * 100 + b"\0"),
            (24, varint(0) + varint(2**31 - 1) + b"\1x" * big),
            (22, text("minecraft:brand") + b"\0" * big),
            (15, varint(1) + text("/" + "a" * 32000)),
        ])
        client.send(packet, body)
        client.drain()


def deaf(client, rng, until):
    """Joins and never reads."""
    client.join(f"deaf{rng.randrange(10**6)}")
    end = min(until, time.monotonic() + 40)
    while time.monotonic() < end:
        client.send(33, b"\1")
        time.sleep(.05)


WAYS = [garbage, false_length, slow, pings, join_leave, half_login, strange_play, flood, heavy, deaf]


def worker(port, until, seed, seen):
    rng = random.Random(seed)
    while time.monotonic() < until:
        way = rng.choice(WAYS)
        try:
            client = Client(port)
        except OSError:
            seen[way.__name__, "refused"] += 1
            time.sleep(.5)
            continue
        try:
            way(client, rng, until)
            seen[way.__name__, "finished"] += 1
        except (OSError, zlib.error):
            seen[way.__name__, "closed by the server"] += 1
        finally:
            client.close()
        time.sleep(rng.random() * .3)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("port", type=int)
    parser.add_argument("--clients", type=int, default=50)
    parser.add_argument("--seconds", type=int, default=60)
    parser.add_argument("--seed", type=int, default=0)
    args = parser.parse_args()
    seen = collections.Counter()
    until = time.monotonic() + args.seconds
    threads = [threading.Thread(target=worker, args=(args.port, until, args.seed + index, seen))
               for index in range(args.clients)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    for (way, end), count in sorted(seen.items()):
        print(f"{way}: {count} {end}")
