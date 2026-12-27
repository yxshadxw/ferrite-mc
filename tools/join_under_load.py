"""Join one client under CPU hogs and report how its chunks arrive.

usage: join_under_load.py SERVER_BIN VANILLA_ROOT RUNS [HOGS]
Prints per run: chunks received, seconds to the last one and the longest gap. On a gap over
STALL_S it also prints which server threads used CPU during one second and where they wait.
"""

import glob
import os
import socket
import struct
import subprocess
import sys
import tempfile
import time
import zlib

PORT = 25651
VIEW = 6
WANT = (2 * VIEW + 1) ** 2
STALL_S = 3.0


def varint(n):
    n &= 0xFFFFFFFF
    out = bytearray()
    while True:
        b = n & 0x7F
        n >>= 7
        out.append(b | (0x80 if n else 0))
        if not n:
            return bytes(out)


def read_varint(buf, i):
    n = shift = 0
    while True:
        b = buf[i]
        i += 1
        n |= (b & 0x7F) << shift
        shift += 7
        if not b & 0x80:
            return n, i


def string(s):
    return varint(len(s.encode())) + s.encode()


class Client:
    def __init__(self):
        self.sock = socket.create_connection(("127.0.0.1", PORT), timeout=60)
        self.sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        self.buf = bytearray()
        self.compressed = False

    def send(self, pid, body=b""):
        data = varint(pid) + body
        if self.compressed:
            data = varint(0) + data
        self.sock.sendall(varint(len(data)) + data)

    def frame(self, timeout):
        """One (id, body), or None when nothing came within `timeout` seconds."""
        end = time.monotonic() + timeout
        while True:
            try:
                length, i = read_varint(self.buf, 0)
                if len(self.buf) >= i + length:
                    data = bytes(self.buf[i : i + length])
                    del self.buf[: i + length]
                    break
            except IndexError:
                pass
            left = end - time.monotonic()
            if left <= 0:
                return None
            self.sock.settimeout(left)
            try:
                got = self.sock.recv(1 << 20)
            except socket.timeout:
                return None
            if not got:
                raise ConnectionError("server closed")
            self.buf += got
        if self.compressed:
            size, i = read_varint(data, 0)
            data = zlib.decompress(data[i:]) if size else data[i:]
        pid, i = read_varint(data, 0)
        return pid, data[i:]


def join(client):
    client.send(0, varint(777) + string("localhost") + struct.pack(">H", PORT) + varint(2))
    client.send(0, string("Stall") + bytes(16))
    while True:
        pid, _ = client.frame(60)
        if pid == 3:
            client.compressed = True
        elif pid == 2:
            break
    client.send(3)
    info = string("en_us") + bytes([VIEW]) + varint(0) + bytes([1, 0x7F]) + varint(1) + bytes([0, 1]) + varint(0)
    client.send(0, info)
    while True:
        pid, body = client.frame(60)
        if pid == 15:
            client.send(7, body)
        elif pid == 3:
            break
    client.send(3)


def threads(pid):
    """(name, state, cpu ticks, wchan) of every thread."""
    out = {}
    for task in glob.glob(f"/proc/{pid}/task/*"):
        try:
            stat = open(f"{task}/stat").read()
            name = stat[stat.index("(") + 1 : stat.rindex(")")]
            rest = stat[stat.rindex(")") + 2 :].split()
            out[task] = (name, rest[0], int(rest[11]) + int(rest[12]), open(f"{task}/wchan").read())
        except OSError:
            pass
    return out


def run(server, hogs_n):
    here = os.path.dirname(os.path.abspath(__file__))
    with tempfile.TemporaryDirectory(dir=here) as world:
        with open(f"{world}/ferrite.toml", "w") as f:
            f.write(
                f'bind-address = "127.0.0.1:{PORT}"\nonline-mode = false\n'
                f"enforce-secure-profile = false\nview-distance = {VIEW}\n"
            )
        with open(f"{world}/eula.txt", "w") as f:
            f.write("eula=true\n")
        hogs = [subprocess.Popen([sys.executable, "-I", "-c", "while True: pass"]) for _ in range(hogs_n)]
        log = open(f"{world}/server.log", "w")
        proc = subprocess.Popen([server, "--headless"], cwd=world, stdout=log, stderr=log)
        try:
            for _ in range(600):
                try:
                    socket.create_connection(("127.0.0.1", PORT), timeout=1).close()
                    break
                except OSError:
                    time.sleep(0.1)
            client = Client()
            join(client)
            start = last = time.monotonic()
            chunks = set()
            gap = 0.0
            dumped = None
            while len(chunks) < WANT and time.monotonic() - start < 90:
                got = client.frame(0.5)
                if dumped is None and time.monotonic() - last > STALL_S:
                    if dumped is None:
                        idle = time.monotonic() - last
                        before = threads(proc.pid)
                        time.sleep(1)
                        busy = [
                            f"{v[0]}:{v[1]} +{v[2] - before.get(k, v)[2]} {v[3]}"
                            for k, v in threads(proc.pid).items()
                            if v[0].startswith("ferrite") or v[2] != before.get(k, v)[2]
                        ]
                        dumped = f"    after {idle:.1f} s without a chunk ({len(chunks)}/{WANT}):\n      "
                        dumped += "\n      ".join(busy)
                if got is None:
                    continue
                pid, body = got
                if pid == 46:
                    now = time.monotonic()
                    gap = max(gap, now - last)
                    last = now
                    chunks.add(body[:8])
                elif pid == 11:
                    client.send(11, struct.pack(">f", 64.0))
                elif pid == 73:
                    teleport, i = read_varint(body, 0)
                    client.send(0, varint(teleport) + body[i : i + 24] + bytes(8))
                elif pid == 45:
                    client.send(28, body)
            if len(chunks) < WANT:
                gap = max(gap, time.monotonic() - last)
            client.sock.close()
            return len(chunks), last - start, gap, dumped
        except ConnectionError as e:
            text = open(f"{world}/server.log").read()
            return -1, 0.0, 0.0, f"{e}; server log tail:\n" + text[-2500:]
        finally:
            proc.kill()
            proc.wait()
            for h in hogs:
                h.kill()
                h.wait()


if __name__ == "__main__":
    server, vanilla, runs = sys.argv[1], sys.argv[2], int(sys.argv[3])
    hogs_n = int(sys.argv[4]) if len(sys.argv) > 4 else os.cpu_count()
    os.environ["FERRITE_VANILLA_ROOT"] = os.path.abspath(vanilla)
    for i in range(runs):
        n, took, gap, dumped = run(os.path.abspath(server), hogs_n)
        print(f"run {i + 1}: chunks={n}/{WANT} took={took:.1f}s max_gap={gap:.1f}s", flush=True)
        if dumped:
            print(dumped, flush=True)
