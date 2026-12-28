#!/usr/bin/env python3
"""Says where two files of ClientView.java differ. The order of registry entries may differ."""
import json
import sys

official, ferrite = (json.load(open(path)) for path in sys.argv[1:3])
problems = []
compared = 0


def walk(at, a, b):
    global compared
    if isinstance(a, dict) and isinstance(b, dict):
        for key in sorted(a.keys() | b.keys()):
            if key not in a or key not in b:
                problems.append(f"{at}/{key}: only {'Ferrite' if key in b else 'the official server'}")
            else:
                walk(f"{at}/{key}", a[key], b[key])
        return
    compared += 1
    if a != b:
        problems.append(f"{at}: official {json.dumps(a)[:300]} / Ferrite {json.dumps(b)[:300]}")


walk("registries", official["registries"], ferrite["registries"])
walk("tags at login", official["tags"][0], ferrite["tags"][0])
if len(official["tags"]) < 2 or len(ferrite["tags"]) < 2:
    problems.append(f"tag updates: {len(official['tags']) - 1} official, {len(ferrite['tags']) - 1} Ferrite")
else:
    walk("tags after reload", official["tags"][-1], ferrite["tags"][-1])
with_data = sum(value is not None for all in official["registries"].values() for value in all.values())
print(f"{compared} values compared, {with_data} entries sent with data, {len(problems)} differences")
for problem in problems[:60]:
    print(" ", problem)
sys.exit(bool(problems))
