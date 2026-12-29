#!/usr/bin/env python3
"""Joins an offline-mode server as a 26.3 client and keeps what it says about registries and tags.

    python3 capture.py <port> <out.json> [<name>] [--stay <seconds>]

Writes the bodies of the packets as hex, in order: `registry_data` and `update_tags` of the
configuration phase, and with `--stay` those of `PLAY` that come while the client stays.
"""
import json
import socket
import struct
import sys
import time
import uuid
import zlib

PROTOCOL = 777
PLAY = {133: "update_advancements", 136: "update_recipes", 137: "update_tags"}


def varint(value):
    value &= 0xFFFFFFFF
    out = b""
    while True:
        part = value & 0x7F
        value >>= 7
        if value:
            out += bytes([part | 0x80])
        else:
            return out + bytes([part])


def string(value):
    data = value.encode()
    return varint(len(data)) + data


def read_varint(data, at):
    value = shift = 0
    while True:
        byte = data[at]
        at += 1
        value |= (byte & 0x7F) << shift
        shift += 7
        if not byte & 0x80:
            return value, at


class Client:
    def __init__(self, port):
        self.port = port
        self.socket = socket.create_connection(("127.0.0.1", port), 10)
        self.buffer = b""
        self.threshold = None

    def send(self, packet, body=b""):
        data = varint(packet) + body
        if self.threshold is not None:
            if len(data) >= self.threshold:
                data = varint(len(data)) + zlib.compress(data)
            else:
                data = b"\0" + data
        self.socket.sendall(varint(len(data)) + data)

    def read(self, wait=30.0):
        """The next packet as (id, body), or None when nothing came."""
        end = time.time() + wait
        while True:
            try:
                size, at = read_varint(self.buffer, 0)
                if len(self.buffer) >= at + size:
                    break
            except IndexError:
                pass
            left = end - time.time()
            if left <= 0:
                return None
            self.socket.settimeout(left)
            try:
                data = self.socket.recv(1 << 18)
            except TimeoutError:
                return None
            if not data:
                raise SystemExit("the server closed the connection")
            self.buffer += data
        data, self.buffer = self.buffer[at:at + size], self.buffer[at + size:]
        if self.threshold is not None:
            size, at = read_varint(data, 0)
            data = zlib.decompress(data[at:]) if size else data[at:]
        packet, at = read_varint(data, 0)
        return packet, data[at:]

    def join(self, name, view=4):
        """Goes through login and configuration. Returns the registries and tags that came."""
        self.send(0, varint(PROTOCOL) + string("localhost") + struct.pack(">H", self.port) + varint(2))
        self.send(0, string(name) + uuid.uuid3(uuid.NAMESPACE_DNS, name).bytes)
        kept = []
        while True:
            packet, body = self.read()
            if packet == 3:
                self.threshold = read_varint(body, 0)[0]
            elif packet == 2:
                self.send(3)
                break
            else:
                raise SystemExit(f"login packet {packet}: {body[:200]}")
        self.send(0, string("en_us") + bytes([view]) + varint(0) + b"\1\x7f" + varint(1) + b"\0\1" + varint(0))
        while True:
            packet, body = self.read()
            if packet == 15:
                self.send(7, body)
            elif packet == 7:
                kept.append(["registry_data", body.hex()])
            elif packet == 14:
                kept.append(["update_tags", body.hex()])
            elif packet == 4:
                self.send(4, body)
            elif packet == 2:
                raise SystemExit(f"disconnected: {body[:300]}")
            elif packet == 3:
                self.send(3)
                break
        return kept


def main():
    port, out = int(sys.argv[1]), sys.argv[2]
    name = sys.argv[3] if len(sys.argv) > 3 and not sys.argv[3].startswith("--") else "Compare"
    stay = float(sys.argv[sys.argv.index("--stay") + 1]) if "--stay" in sys.argv else 0
    client = Client(port)
    kept = client.join(name)
    print("configured", flush=True)
    end = time.time() + stay
    while time.time() < end:
        found = client.read(end - time.time())
        if found is None:
            break
        packet, body = found
        if packet == 45:
            client.send(28, body)
        elif packet in PLAY:
            kept.append(["play_" + PLAY[packet], body.hex()])
            print(PLAY[packet], len(body), flush=True)
    with open(out, "w") as file:
        json.dump(kept, file)


if __name__ == "__main__":
    main()
