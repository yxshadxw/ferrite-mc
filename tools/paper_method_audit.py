"""Compare method descriptors for selected Paper interfaces and Ferrite adapters.

Usage: python3 tools/paper_method_audit.py paper-api.jar build/classes/java/main
"""
import csv
import re
import subprocess
import sys

TYPES = [
    ("org.bukkit.Server", "server.FerriteServer", "server.UnsupportedServerBase"),
    ("org.bukkit.World", "world.FerriteWorld", "world.UnsupportedWorldBase"),
    ("org.bukkit.entity.Player", "entity.FerritePlayer", "entity.UnsupportedPlayerBase"),
    ("org.bukkit.scheduler.BukkitScheduler", "scheduler.FerriteScheduler", "scheduler.UnsupportedBukkitSchedulerBase"),
    ("io.papermc.paper.threadedregions.scheduler.RegionScheduler", "scheduler.FerriteRegionScheduler", None),
    ("io.papermc.paper.threadedregions.scheduler.EntityScheduler", "scheduler.FerriteEntityScheduler", None),
    ("io.papermc.paper.threadedregions.scheduler.GlobalRegionScheduler", "scheduler.FerriteGlobalRegionScheduler", None),
    ("io.papermc.paper.threadedregions.scheduler.AsyncScheduler", "scheduler.FerriteAsyncScheduler", None),
]


def declared_methods(classpath, name):
    listing = subprocess.check_output(
        ["javap", "-classpath", classpath, "-public", "-s", name], text=True
    )
    methods = {}
    pending = None
    for line in listing.splitlines():
        signature = re.match(r"  public (.+) ([\w$]+)\(", line)
        if signature:
            pending = signature.groups()
        elif pending and line.strip().startswith("descriptor: ("):
            qualifiers, method = pending
            if "static" not in qualifiers.split():
                methods[(method, line.split(": ", 1)[1])] = "default" in qualifiers.split()
            pending = None
    return methods


def main(api, ferrite):
    report = csv.writer(sys.stdout, delimiter="\t", lineterminator="\n")
    report.writerow(["interface", "method", "descriptor", "status", "evidence"])
    for interface, adapter, stub in TYPES:
        base = "dev.ferrite.api."
        api_methods = declared_methods(api, interface)
        overrides = declared_methods(ferrite, base + adapter)
        stubs = declared_methods(ferrite, base + stub) if stub else {}
        # Generated stub classes also declare inherited interface methods.
        candidates = {**stubs, **api_methods}
        for (method, descriptor), default in sorted(candidates.items()):
            key = method, descriptor
            if key in overrides:
                status, evidence = "partial", "concrete override; needs behavior test"
            elif key in stubs:
                status, evidence = "missing", "unsupported base stub"
            elif default:
                status, evidence = "partial", "Paper default implementation"
            else:
                status, evidence = "unknown", "possible inherited implementation"
            report.writerow([interface, method, descriptor, status, evidence])


if __name__ == "__main__":
    main(*sys.argv[1:])
