"""List play serverbound packets from the vanilla 26.3 report that Ferrite does not decode."""
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
report = json.loads((ROOT / "vanilla/26.3/generated/reports/packets.json").read_text(encoding="utf-8"))
game = (ROOT / "crates/ferrite-net/src/game.rs").read_text(encoding="utf-8")

start = game.index("pub fn decode_play_after_id(")
end = game.index("\n}\n", start)
body = game[start:end]
handled = {int(m) for m in re.findall(r"^ {8}(\d+)\s*=>", body, re.M)}

serverbound = report["play"]["serverbound"]
rows = sorted(
    ((entry["protocol_id"], name) for name, entry in serverbound.items()),
    key=lambda row: row[0],
)
print("handled play ids:", len(handled), "of", len(rows))
for protocol_id, name in rows:
    if protocol_id not in handled:
        print(f"{protocol_id:3}  {name}")
print("handled but not in the report:", sorted(handled - {pid for pid, _ in rows}))
