#!/usr/bin/env python3
"""Says which part of the Paper API works, and which gaps hit the most plugins.

usage: python3 -I tools/plugin_compat/api_status.py PAPER_API.jar FERRITE.jar[:FERRITE2.jar] PLUGIN_DIR [OUT.tsv]

For every API method and event that a jar in PLUGIN_DIR refers to it looks for Ferrite's code:
  works    a method with a body of its own
  stub     a body that only returns a constant: it may be right, but nothing happens
  missing  only throws "not implemented", or no class implements the interface
Events count as `works` when some Ferrite code creates them. This only reads the code, so `works`
still needs a test of what the method does.
"""
import collections
import csv
import pathlib
import re
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from classfile import read_jar  # noqa: E402

API = ("org/bukkit/", "io/papermc/paper/", "com/destroystokyo/paper/", "org/spigotmc/")
INTERNALS = ("net/minecraft/", "org/bukkit/craftbukkit/", "com/mojang/authlib")
# Bodies of one constant and a return.
CONSTANTS = {bytes([load, back]) for load in range(1, 16) for back in range(0xAC, 0xB1)} | {b"\xb1"}

OBJECT = {
    ("getClass", "()Ljava/lang/Class;"),
    ("equals", "(Ljava/lang/Object;)Z"),
    ("hashCode", "()I"),
    ("toString", "()Ljava/lang/String;"),
}


class Api:
    def __init__(self, paper, ferrite):
        self.classes = {c.name: c for c in read_jar(paper) if c.name.startswith(API)}
        self.ours = {}
        for jar in ferrite.split(":"):
            for c in read_jar(jar):
                self.ours[c.name] = c
        self.created = set()
        for c in self.ours.values():
            self.created |= {owner for owner, name, _ in c.calls() if name == "<init>"}
        self.implementations = collections.defaultdict(list)
        # An abstract class of the API jar, such as `JavaPlugin`, is there for plugins to extend.
        ours = [c for c in self.ours.values() if not c.is_abstract]
        for c in [*ours, *self.classes.values()]:
            if not c.is_interface:
                for interface in self.interfaces(c.name):
                    self.implementations[interface].append(c)
        self.known = {}

    def find(self, name):
        return self.ours.get(name) or self.classes.get(name)

    def interfaces(self, name):
        found, todo = set(), [name]
        while todo:
            c = self.find(todo.pop())
            if c is None:
                continue
            for parent in [*c.interfaces, c.parent]:
                if parent and parent not in found:
                    found.add(parent)
                    todo.append(parent)
        return found

    def is_event(self, name):
        return name.endswith("Event") and "org/bukkit/event/Event" in self.interfaces(name)

    def is_abstract_event(self, name):
        return self.classes[name].is_abstract

    def event_status(self, name):
        if name in self.created:
            return "works"
        if self.is_abstract_event(name):
            children = (c for c in self.created if name in self.interfaces(c))
            return "works" if any(children) else "missing"
        return "missing"

    def method_status(self, owner, name, descriptor):
        key = owner, name, descriptor
        if key not in self.known:
            self.known[key] = self._method_status(*key)
        return self.known[key]

    def _method_status(self, owner, name, descriptor):
        c = self.find(owner)
        if c is None or (name, descriptor) in OBJECT:
            return None
        if not c.is_interface:
            return "works"  # Part of the API jar itself.
        if (name, descriptor) in c.methods and c.methods[name, descriptor][0] & 0x0008:
            return "works"  # Static.
        ours = [self._body(i, name, descriptor) for i in self.implementations[owner]]
        for status in ("works", "stub", "missing"):
            if status in ours:
                return status
        return "missing"

    def _body(self, c, name, descriptor):
        parents = []
        while c is not None:
            method = c.methods.get((name, descriptor))
            if method is not None and method[1] is not None:
                code = method[1]
                if "/Unsupported" in c.name or (code[-1] == 0xBF and len(code) < 16):
                    return "missing"
                return "stub" if code in CONSTANTS else "works"
            parents += c.interfaces
            c = self.find(c.parent)
        for name_ in parents:
            for interface in [name_, *self.interfaces(name_)]:
                found = self.find(interface)
                method = found and found.methods.get((name, descriptor))
                if method and method[1] is not None:
                    return "works"  # The interface's own body, which calls other methods.
        return "missing"


def plugin_use(path):
    """(uses server internals, API methods, events listened to) of a plugin."""
    internals, calls, events = False, set(), set()
    for c in read_jar(path):
        internals |= any(name.startswith(INTERNALS) for name in c.classes())
        if c.name.startswith(API):
            continue
        calls |= {call for call in c.calls() if call[0].startswith(API)}
        for name, descriptor in c.methods:
            single = re.fullmatch(r"\(L([^;]+Event);\)V", descriptor)
            if single and single[1].startswith(API) and name != "<init>":
                events.add(single[1])
    return internals, calls, events


def main():
    api = Api(*sys.argv[1:3])
    rows = collections.defaultdict(set)
    plugins = {}
    for path in sorted(pathlib.Path(sys.argv[3]).glob("*.jar")):
        internals, calls, events = plugin_use(path)
        gaps = 0
        for owner, name, descriptor in calls:
            status = api.method_status(owner, name, descriptor)
            if status:
                rows["method", f"{owner}#{name}{descriptor}", status].add(path.stem)
                gaps += status == "missing"
        for event in events:
            if event in api.classes and api.is_event(event):
                status = api.event_status(event)
                rows["event", event, status].add(path.stem)
                gaps += status == "missing"
        plugins[path.stem] = internals, len(calls), len(events), gaps
    if len(sys.argv) > 4:
        with open(sys.argv[4], "w", newline="") as file:
            table = csv.writer(file, delimiter="\t", lineterminator="\n")
            table.writerow(["kind", "api", "status", "plugins"])
            for (kind, name, status), users in sorted(rows.items(), key=lambda r: (-len(r[1]), r[0])):
                table.writerow([kind, name.replace("/", "."), status, len(users)])
    for kind in ("event", "method"):
        count = collections.Counter(status for k, _, status in rows if k == kind)
        used = collections.Counter()
        for (k, _, status), users in rows.items():
            if k == kind:
                used[status] += len(users)
        total = sum(used.values()) or 1
        for status in ("works", "stub", "missing"):
            print(f"{kind} {status}: {count[status]} ({used[status] * 100 / total:.1f}% of the uses)")
        gaps = [(len(u), n) for (k, n, s), u in rows.items() if k == kind and s == "missing"]
        for users, name in sorted(gaps, key=lambda gap: (-gap[0], gap[1]))[:60]:
            print(f"  {users:3} {name}")
    print("plugin: server internals, API methods, events, gaps")
    for name, (internals, calls, events, gaps) in sorted(plugins.items(), key=lambda p: p[1][3]):
        print(f"  {name}: {'internals' if internals else '-'} {calls} {events} {gaps}")


if __name__ == "__main__":
    main()
