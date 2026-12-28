"""Usage: python3 tools/paper_event_audit.py paper-api.jar > audit.tsv

Static evidence only. A constructed event may still lack cancellation or writeback.
"""
from pathlib import Path
import re
import sys
import zipfile

root = Path(__file__).resolve().parents[1]
api = root / "java/ferrite-api-impl/src/main/java"
manager = (api / "dev/ferrite/api/plugin/FerritePluginManager.java").read_text()
mask = dict(re.findall(r"hasListeners\(([\w.]+)\.getHandlerList\(\)\)\)\s*\{\s*mask.set\((\d+)\)", manager))
sources = "\n".join(p.read_text() for p in api.rglob("*.java"))
constructors = set(re.findall(r"\bnew\s+(?:[\w.]+\.)?(\w+Event)\s*\(", sources))
with zipfile.ZipFile(sys.argv[1]) as jar:
    events = sorted(name[:-6].replace("/", ".") for name in jar.namelist()
                    if "/event/" in name and name.endswith("Event.class") and "$" not in name)
print("event\tlistener_bit\tconstructor_candidate\tstatus")
for event in events:
    found = event.split(".")[-1] in constructors
    status = "partial" if found or event in mask else "no-evidence"
    print(event, mask.get(event, "-"), int(found), status, sep="\t")
