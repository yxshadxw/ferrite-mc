"""Local transfer, localized conduct and resource pack negotiation without fetching a URL."""
from pathlib import Path
import struct
import sys
import tempfile
import uuid

from compare_stats import ROOT, Client, read_varint, run, string, varint


def setup(folder):
    conduct = folder / "codeofconduct"
    conduct.mkdir()
    (conduct / "ko_kr.txt").write_text("테스트 안내", encoding="utf-8")
    (conduct / "en_us.txt").write_text("Test notice")
    with (folder / "config/server.properties").open("a") as properties:
        properties.write('''accepts-transfers=true
enable-code-of-conduct=true
resource-pack=https://example.invalid/test.zip
resource-pack-prompt={"text":"test prompt","color":"red"}
require-resource-pack=true
''')


def negotiate(port, enabled, action):
    client = Client(port)
    try:
        client.send(0, varint(777) + string("localhost") + struct.pack(">H", port) + varint(3))
        if not enabled:
            packet, body = client.read(5)
            assert packet == 0 and b"transfers_disabled" in body, body
            return
        client.send(0, string("PolicyProbe") + uuid.uuid4().bytes)
        packet, body = client.read(5)
        if packet == 3:
            client.threshold = read_varint(body, 0)[0]
            packet, body = client.read(5)
        assert packet == 2, body
        client.send(3)
        client.send(0, string("ko_kr") + bytes([4, 0, 1, 127, 1, 0, 1, 0]))
        accepted = False
        offered = False
        while True:
            packet, body = client.read(10)
            if packet == 15:
                client.send(7, body)
            elif packet == 20:
                assert body == string("테스트 안내"), body
                client.send(9)
                accepted = True
            elif packet == 9:
                assert accepted and b"test prompt" in body and b"red" in body, body
                offered = True
                client.send(6, body[:16] + varint(action))
            elif packet == 2:
                assert offered and action == 1 and b"requires" in body, body
                return
            elif packet == 4:
                client.send(4, body)
            elif packet == 3:
                assert offered and action == 0
                client.send(3)
                return
    finally:
        client.socket.close()


if __name__ == "__main__":
    fixture = Path(sys.argv[1]).resolve(strict=True)
    if "eula=true" not in fixture.read_text().splitlines():
        raise SystemExit("an existing accepted fixture is required")
    for enabled, action in ((False, 0), (True, 1), (True, 0)):
        folder = Path(tempfile.mkdtemp(dir=ROOT / "target")) / "ferrite"
        print(folder, flush=True)
        run(folder, fixture, [ROOT / "target/release/ferrite-server", "--headless"],
            probe=lambda port, _: negotiate(port, enabled, action), prepare=setup if enabled else None)
    print("PASS: transfer policy, localized conduct and styled required pack decline/success")
