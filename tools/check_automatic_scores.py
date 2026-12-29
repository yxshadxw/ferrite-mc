"""Check protocol 777 score updates with two local offline players on a fresh world."""
from pathlib import Path
import struct
import sys
import tempfile
import time

from compare_stats import ROOT, Client, read_varint, run, varint


def read_string(body, offset):
    size, offset = read_varint(body, offset)
    return body[offset:offset + size].decode(), offset + size


def exercise(port, console):
    clients = []
    scores = {}
    criteria = {
        "hearts": "health", "food": "food", "breath": "air", "armor": "armor",
        "xp": "xp", "level": "level", "deaths": "deathCount",
        "players": "playerKillCount", "total": "totalKillCount",
        "red": "teamkill.red", "blue": "killedByTeam.blue",
        "player_stat": "minecraft.killed:minecraft.player",
        "death_stat": "minecraft.killed_by:minecraft.player",
    }

    def pump(seconds):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            for client in clients:
                until = time.monotonic() + .04
                while message := client.read(until - time.monotonic()):
                    packet, body = message
                    if packet == 73:
                        teleport, at = read_varint(body, 0)
                        client.send(0, varint(teleport) + body[at:at+24] + body[at+48:at+56])
                        client.send(44)
                    elif packet == 11:
                        client.send(11, struct.pack(">f", 10))
                    elif packet == 45:
                        client.send(28, body)
                    elif packet == 112 and client is clients[0]:
                        name, at = read_string(body, 0)
                        objective, at = read_string(body, at)
                        scores[name, objective] = read_varint(body, at)[0]

    def commands(*lines):
        console.write("".join(line + "\n" for line in lines))
        console.flush()
        pump(1)

    def expect(name, values):
        for key, value in values.items():
            if scores.get((name, key)) != value:
                raise AssertionError((name, key, value, scores))

    try:
        for name in ("Archer", "Guard"):
            client = Client(port)
            clients.append(client)
            client.join(name)
            pump(1.5)
        commands(*(f"scoreboard objectives add {key} {value}" for key, value in criteria.items()))
        expect("Archer", {"hearts": 20, "food": 20, "breath": 300, "armor": 0, "xp": 0, "level": 0})
        commands("team add attackers", "team modify attackers color blue", "team join attackers Archer",
                 "team add defenders", "team modify defenders color red", "team join defenders Guard",
                 "experience add Archer 7 points",
                 "item replace entity Archer armor.chest with minecraft:iron_chestplate")
        expect("Archer", {"level": 1, "xp": 7, "armor": 6})
        commands("damage Guard 50 minecraft:player_attack by Archer")
        expect("Guard", {"hearts": 0, "deaths": 1, "blue": 1, "death_stat": 1})
        expect("Archer", {"players": 1, "total": 1, "red": 1, "player_stat": 1})
        print("PASS: vitals, experience, death, player and total kills, team colors and both statistics")
    finally:
        for client in clients:
            client.socket.close()


if __name__ == "__main__":
    fixture = Path(sys.argv[1]).resolve(strict=True)
    if "eula=true" not in fixture.read_text().splitlines():
        raise SystemExit("an existing accepted fixture is required")
    folder = Path(tempfile.mkdtemp(dir=ROOT / "target")) / "ferrite"
    print(folder, flush=True)
    run(folder, fixture, [ROOT / "target/release/ferrite-server", "--headless"], probe=exercise)
