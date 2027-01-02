"""Compares Ferrite with the official server tick by tick.

    python3 tools/mechanics_oracle/oracle.py cases --ferrite <server> [--only pattern]
    python3 tools/mechanics_oracle/oracle.py random --ferrite <server> --seed 0 --count 10000
    python3 tools/mechanics_oracle/oracle.py entities --ferrite <server>
    python3 tools/mechanics_oracle/oracle.py scenes --ferrite <server> --seed 0 --count 400

The same boxes run on several servers at once: the official one twice or more, and Ferrite. What
differs between the official runs is chance; from the tick it starts, that kind of thing is left
out of the comparison of that box.

An item that lies still only moves every fourth tick, and its entity id says which. The ids of two
servers have nothing to do with each other, so Ferrite runs four times, with ids that lie zero to
three further on, and each box is judged by the run that agrees longest.
"""
import argparse
import collections
import io
import json
import multiprocessing
import re
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import arena  # noqa: E402
import chance  # noqa: E402
from cases import CASES  # noqa: E402
from servers import ROOT  # noqa: E402

KINDS = ("blocks", "entities", "containers")
# How far a place and a motion may be apart. `--loose` allows for an item that came to rest a few ticks
# sooner or later: a slow one moves every fourth tick, and which that is hangs on its entity id.
APART = [1e-9, 1e-7]


def worker(kind, folder, program, shift, pipe):
    place = None
    try:
        place = arena.Arena(kind, folder, program, shift)
        pipe.send(("up", None))
        while (cases := pipe.recv()) is not None:
            pipe.send(("trace", place.run(cases)))
    except EOFError:
        pass
    except BaseException as error:  # noqa: BLE001
        import traceback
        pipe.send(("failed", f"{kind}: {error}\n{traceback.format_exc()}"))
    finally:
        if place:
            place.stop()


class Servers:
    """The official servers and Ferrite, each in a process of its own."""

    def __init__(self, folder, official, ferrite, runs=2, kind="official"):
        self.workers = []
        programs = [(kind, official, 0)] * runs
        if ferrite:
            programs += [("ferrite", ferrite, shift) for shift in range(4)]
        self.runs = runs
        for index, (kind, program, shift) in enumerate(programs):
            here, there = multiprocessing.Pipe()
            process = multiprocessing.Process(
                target=worker, args=(kind, f"{folder}/{kind}{index}", program, shift, there))
            process.start()
            there.close()
            self.workers.append((process, here))
        self.answers()

    def answers(self):
        found = []
        for _, pipe in self.workers:
            what, answer = pipe.recv()
            if what == "failed":
                self.stop()
                raise SystemExit(answer)
            found.append(answer)
        return found

    def run(self, cases):
        for _, pipe in self.workers:
            pipe.send(cases)
        traces = self.answers()
        official, ferrite = traces[:self.runs], traces[self.runs:]
        if not ferrite:
            return official
        return official + [[
            max((run[index] for run in ferrite), key=lambda trace: agreement([one[index] for one in official] + [trace]))
            for index in range(len(cases))]]

    def stop(self):
        for process, pipe in self.workers:
            try:
                pipe.send(None)
            except (BrokenPipeError, OSError):
                pass
        for process, _ in self.workers:
            process.join(60)


def close(a, b):
    """Whether two entities or numbers agree up to the last printed digits."""
    if isinstance(a, (list, tuple)) and isinstance(b, (list, tuple)):
        return len(a) == len(b) and all(close(x, y) for x, y in zip(a, b))
    if isinstance(a, dict) and isinstance(b, dict):
        return a.keys() == b.keys() and all(
            # The official server works angles out from a table.
            all(abs(x - y) < 0.02 for x, y in zip(a[key], b[key])) if key == "Rotation" else close(a[key], b[key])
            for key in a)
    if isinstance(a, float) and isinstance(b, float):
        return abs(a - b) < APART[0]
    if a == b:
        return True
    if isinstance(a, str) and isinstance(b, str) and a[:1] == b[:1] == "[":
        try:
            left, right = ([float(part.strip(" dfs")) for part in text.strip("[]").split(",")] for text in (a, b))
        except ValueError:
            return False
        return len(left) == len(right) and all(abs(x - y) < APART[1] for x, y in zip(left, right))
    return False


def first_difference(a, b, kind):
    """The first tick at which two traces differ in a kind of thing."""
    at = KINDS.index(kind)
    for tick, (left, right) in enumerate(zip(a, b)):
        if left[at] != right[at] and not close(left[at], right[at]):
            return tick
    return None


def judge(traces):
    """(chance, differences): from which tick each kind is chance between the official runs, and
    the first tick before that at which Ferrite differs."""
    *official, ferrite = traces
    chance, found = {}, {}
    for kind in KINDS:
        ticks = [tick for other in official[1:]
                 if (tick := first_difference(official[0], other, kind)) is not None]
        if ticks:
            chance[kind] = min(ticks)
        tick = first_difference(official[0], ferrite, kind)
        if tick is not None and tick < chance.get(kind, 1 << 30):
            found[kind] = tick
    return chance, found


def agreement(traces):
    """The tick up to which Ferrite does the same."""
    return min(judge(traces)[1].values(), default=1 << 30)


def describe(a, b, kind, tick):
    left, right = a[tick][KINDS.index(kind)], b[tick][KINDS.index(kind)]
    lines = []
    if kind == "blocks":
        for at in sorted(left.keys() | right.keys()):
            one, two = left.get(at, 0), right.get(at, 0)
            if one != two:
                lines.append(f"{at[0] - 2} {at[1] - 1} {at[2] - 2}: {arena.state(one)} / {arena.state(two)}")
    elif kind == "containers":
        for at in sorted(left.keys() | right.keys()):
            one, two = left.get(at) or {}, right.get(at) or {}
            for key in sorted(one.keys() | two.keys()):
                if one.get(key) != two.get(key):
                    lines.append(f"{at[0] - 2} {at[1] - 1} {at[2] - 2} {key}: {one.get(key)} / {two.get(key)}")
    else:
        if [name for name, _ in left] != [name for name, _ in right]:
            lines.append(f"{[name for name, _ in left]} / {[name for name, _ in right]}")
        else:
            for (name, one), (_, two) in zip(left, right):
                for key in sorted(one.keys() | two.keys()):
                    if not close(one.get(key), two.get(key)):
                        lines.append(f"{name} {key}: {one.get(key)} / {two.get(key)}")
    return lines


def report(cases, results, out, show=6):
    """Prints what differs; `results` has the traces of every server."""
    same, chances, differing = 0, collections.Counter(), []
    for index, case in enumerate(cases):
        traces = [traces[index] for traces in results]
        chance, found = judge(traces)
        for kind in chance:
            chances[kind] += 1
        if not found:
            same += 1
            continue
        kind = min(found, key=lambda kind: (found[kind], KINDS.index(kind)))
        lines = describe(traces[0], traces[-1], kind, found[kind])
        differing.append({"name": case["name"], "tick": found[kind], "kind": kind, "found": found,
                          "chance": chance, "lines": lines})
        out.write(f"{case['name']}: tick {found[kind]} {kind}  {found} chance {chance}\n")
        for line in lines[:show]:
            out.write(f"    {line[:260]}\n")
    out.write(f"{same} of {len(cases)} the same; chance in {dict(chances)}\n")
    return same, differing


def small(servers, part, found, most):
    """Makes the first differing structures smaller and prints them."""
    by_name = {case["name"]: case for case in part}

    def differs(cases):
        results = servers.run(cases)
        return [judge([traces[index] for traces in results])[1] or None for index in range(len(cases))]

    least = chance.shrink(differs, [by_name[one["name"]] for one in found[:most]], arena.CELLS)
    _, again = report(least, servers.run(least), io.StringIO())
    again = {one["name"]: one for one in again}
    for case in least:
        one = again.get(case["name"])
        if one:
            one |= {"steps": case["steps"], "sort": chance.sort(case["steps"])}
            print(f"{one['name']}: {' / '.join(f'{tick}: {line}' for tick, line in case['steps'])}")
            print(f"    tick {one['tick']} {one['kind']}: {' ; '.join(one['lines'][:2])[:300]}")
    sys.stdout.flush()
    return [again.get(one["name"], one) for one in found]


def show(case, traces, ticks):
    """Prints what changes in every tick, on the official server and on Ferrite."""
    print("==", case["name"])
    for name, trace in zip(("official", "ferrite"), (traces[0], traces[-1])):
        before = ({}, [], {})
        for tick, now in enumerate(trace[:ticks + 1]):
            lines = describe([before], [now], "blocks", 0) + describe([before], [now], "containers", 0)
            lines = [line.partition(": ")[0] + " " + line.partition(" / ")[2] for line in lines]
            if tick == 0:
                lines = [line for line in lines if " -1 " not in line or not line.endswith(" stone")]
            for kind, data in now[1]:
                lines.append(f"{kind} " + " ".join(f"{key}={part}" for key, part in data.items()))
            if lines:
                print(f"  {name} {tick}: " + "\n      ".join(line[:200] for line in lines))
            before = now


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("what", choices=["cases", "random", "steps", "entities", "scenes"])
    parser.add_argument("--steps", metavar="FILE", help="structures as `random` prints them: `seed 1: 0: 2 0 2 R / 3: ...`")
    parser.add_argument("--official", default=str(ROOT / "vanilla/26.3/server.jar"))
    parser.add_argument("--ferrite", required=True)
    parser.add_argument("--against", metavar="SERVER", help="an earlier build of Ferrite in place of the official server")
    parser.add_argument("--folder", default="/tmp/mechanics-oracle")
    parser.add_argument("--only", default="", help="a pattern for the names")
    parser.add_argument("--runs", type=int, default=2)
    parser.add_argument("--seed", type=int, default=0, help="the first of the random structures")
    parser.add_argument("--count", type=int, default=arena.CELLS)
    parser.add_argument("--shrink", type=int, default=40, help="how many of a batch are made smaller")
    parser.add_argument("--batch", type=int, default=arena.CELLS, help="boxes at once; fewer are quicker where many entities are")
    parser.add_argument("--loose", action="store_true", help="allow for when an item comes to rest")
    parser.add_argument("--json")
    parser.add_argument("--show", type=int, metavar="TICKS", help="print the traces")
    options = parser.parse_args()
    if options.loose:
        APART[:] = 0.02, 0.006
    if options.what in ("entities", "scenes"):
        import entity_cases  # Before the servers start: it widens what is compared of an entity.
        known = entity_cases.HAND if options.what == "entities" else entity_cases.scenes(options.seed, options.count)
        chosen = [case for case in known if re.search(options.only, case["name"])]
    elif options.what == "random":
        chosen = [case for case in chance.cases(options.seed, options.count)
                  if re.search(options.only, case["name"])]
    elif options.what == "steps":
        chosen = [chance.parse(line) for line in Path(options.steps).read_text().splitlines()
                  if re.match(r"\S.*?: \d+: ", line) and re.search(options.only, line.partition(":")[0])]
    else:
        chosen = [case for case in CASES if re.search(options.only, case["name"])]
    servers = Servers(options.folder, options.against or options.official, options.ferrite, options.runs,
                      "ferrite" if options.against else "official")
    try:
        started = time.time()
        same, differing = 0, []
        for at in range(0, len(chosen), options.batch):
            part = chosen[at:at + options.batch]
            results = servers.run(part)
            if options.show is not None:
                for index, case in enumerate(part):
                    show(case, [traces[index] for traces in results], options.show)
                sys.stdout.flush()
            random = options.what == "random"
            more, found = report(part, results, io.StringIO() if random else sys.stdout)
            if random:
                print(f"seeds {options.seed + at}-{options.seed + at + len(part) - 1}: {more}/{len(part)}", flush=True)
            if random and found and options.shrink:
                found = small(servers, part, found, options.shrink)
            same += more
            differing += found
        if options.what == "random":
            groups = collections.Counter(one["sort"] for one in differing if "sort" in one)
            for name, count in groups.most_common(40):
                print(f"{count:5} {name}")
        print(f"total {same}/{len(chosen)} in {time.time() - started:.0f} s")
    finally:
        servers.stop()
    if options.json:
        Path(options.json).write_text(json.dumps({"same": same, "total": len(chosen), "differing": differing}, indent=1))


if __name__ == "__main__":
    main()
