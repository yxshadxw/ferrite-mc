"""Build disposable Java fixtures and compare Ferrite against 26.3 --forceUpgrade.

Provide local official jars, a previously accepted eula.txt and the Rust
binaries. Never modifies the jar directory or writes a new acceptance statement.
"""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import time


def digest(world):
    h = hashlib.sha256()
    for path in sorted(world.rglob("*")):
        if path.is_file():
            h.update(path.relative_to(world).as_posix().encode())
            h.update(b"\0")
            with path.open("rb") as stream:
                h.update(hashlib.file_digest(stream, "sha256").digest())
    return h.hexdigest()


def terrain_slots(world):
    """Read only Anvil location tables, retaining the dimension in every key."""
    slots = set()
    for region in world.rglob("r.*.*.mca"):
        if region.parent.name != "region":
            continue
        root = region.parent.parent.relative_to(world).as_posix()
        dimension = {".": "minecraft/overworld", "DIM-1": "minecraft/the_nether",
                     "DIM1": "minecraft/the_end"}.get(root, root.removeprefix("dimensions/"))
        _, x, z, _ = region.name.split(".")
        with region.open("rb") as f:
            header = f.read(4096)
        for i in range(1024):
            if int.from_bytes(header[4*i:4*i+3], "big"):
                slots.add((dimension, 32*int(x) + i % 32, 32*int(z) + i // 32))
    return slots


def coverage(source, reference, converted):
    original, oracle, output = map(terrain_slots, (source, reference, converted))
    return {"source": len(original), "reference": len(oracle), "converted": len(output),
            "missing_source_slots": sorted(original - output),
            "only_generated_by_oracle": sorted(oracle - original - output),
            "missing_from_oracle": sorted(original - oracle),
            "added_by_converter": sorted(output - original)}


def server(args, folder, jar, commands, *, force=False):
    folder.mkdir(exist_ok=True)
    shutil.copyfile(args.eula, folder / "eula.txt")
    (folder / "server.properties").write_text(
        "server-ip=127.0.0.1\nserver-port=0\nonline-mode=false\nlevel-seed=1234\n"
        "level-type=flat\nview-distance=2\nsimulation-distance=2\nspawn-protection=0\n"
        f"generate-structures={str(args.rich_117).lower()}\n"
    )
    command = [args.java, "-XX:ActiveProcessorCount=2", "-Xmx1200m", "-jar", str(jar.resolve()), "nogui"]
    if force:
        command.append("--forceUpgrade")
    return run_console(folder, command, "Done (", commands)


def ferrite(args, folder, commands):
    shutil.copyfile(args.eula, folder / "eula.txt")
    # Use the generated registry reports from the current checkout. Never
    # start the network setup path in a test that lacks the required data.
    generated = Path("vanilla/26.3/generated")
    if not generated.is_dir():
        raise RuntimeError("missing vanilla/26.3/generated")
    shutil.copytree(generated, folder / generated)
    (folder / "ferrite.toml").write_text(
        'bind-address = "127.0.0.1:0"\nonline-mode = false\nview-distance = 2\nstorage = "anvil"\n'
    )
    command = [str(args.ferrite.resolve()), "--threads", "2", "--anvil",
               "--generator", "superflat", "--lang", "en"]
    return run_console(folder, command, "listener started", commands)


def run_console(folder, command, ready, commands):
    log = folder / "run.log"
    with log.open("w") as stream:
        process = subprocess.Popen(command, cwd=folder, stdin=subprocess.PIPE, stdout=stream,
                                   stderr=subprocess.STDOUT, text=True)
        try:
            deadline = time.monotonic() + 300
            while ready not in log.read_text(errors="replace"):
                if process.poll() is not None or time.monotonic() > deadline:
                    raise RuntimeError(log.read_text(errors="replace")[-3000:])
                time.sleep(0.5)
            process.stdin.write("forceload add 0 0\n")
            process.stdin.flush()
            # A loaded block can precede entity activation by several ticks.
            # Probe only the copied worlds, never repeat fixture creation.
            if commands.startswith("data get block"):
                deadline = time.monotonic() + 30
                while "Armor Stand has" not in log.read_text(errors="replace"):
                    if process.poll() is not None or time.monotonic() >= deadline:
                        raise RuntimeError("armor stand unavailable after loading spawn")
                    process.stdin.write("data get entity @e[type=armor_stand,limit=1]\n")
                    process.stdin.flush()
                    time.sleep(1)
            else:
                time.sleep(3)
            process.communicate(commands + "\nstop\n", timeout=120)
            if process.returncode:
                raise RuntimeError(log.read_text(errors="replace")[-3000:])
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
    return log.read_text(errors="replace")


def compare(args, root, jar):
    original = root / "original"
    if args.rich_117:
        from upgrade_fixture_117 import populate
        populate(lambda commands: server(args, original, jar, commands), original / "world")
    else:
        server(args, original, jar,
               'setworldspawn 0 72 0\n'
               'setblock 1 70 1 minecraft:chest{Items:[{Slot:0b,id:"minecraft:apple",count:3,Count:3b}]}\n'
               'summon minecraft:armor_stand 2 71 2 {NoGravity:1b,Tags:["test"]}\n'
               'scoreboard objectives add upgrade dummy\nscoreboard players set Test upgrade 5')
    source = original / "world"
    before = digest(source)
    reference = root / "reference"
    shutil.copytree(source, reference / "world")
    queries = ("data get block 1 70 1\ndata get entity @e[type=armor_stand,limit=1]\n"
               "scoreboard players get Test upgrade")
    server(args, reference, args.target, queries, force=True)
    converted = root / "converted"
    converted.mkdir()
    world = converted / "world"
    subprocess.run([args.ferrite, "convert", "upgrade", source, world], check=True)
    if digest(source) != before:
        raise RuntimeError("source changed")
    report = json.loads(subprocess.check_output([args.compare, reference / "world", world]))
    report["coverage"] = coverage(source, reference / "world", world)
    if args.repeat:
        repeat = root / "repeat"
        shutil.copytree(source, repeat / "world")
        server(args, repeat, args.target, queries, force=True)
        report["repeat"] = json.loads(subprocess.check_output(
            [args.compare, reference / "world", repeat / "world"]))
    subprocess.run([args.check, world], check=True)
    report["source_sha256"] = before
    report["issues"] = [json.loads(line) for line in
                        (world / "ferrite-upgrade.jsonl").read_text().splitlines()[1:]]
    other = root / "ferrite"
    shutil.copytree(world, other / "world")
    report["checks"] = {"source chunks preserved": not report["coverage"]["missing_source_slots"]}
    for engine, log in (("Ferrite", ferrite(args, other, queries)),
                        ("Java", server(args, converted, args.target, queries))):
        for marker in ("minecraft:apple", "count: 3", "Armor Stand has", "Test has 5"):
            report["checks"][f"{engine} {marker}"] = marker in log
        report["checks"][f"{engine} clean log"] = "ERROR" not in log
    return report


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--eula", required=True, type=Path)
    cli.add_argument("--target", default=Path("vanilla/26.3/server.jar"), type=Path)
    cli.add_argument("--rich-117", action="store_true", help="1.17.1 village, dimensions and items (needs nbtlib)")
    cli.add_argument("--repeat", action="store_true", help="compare two independent force upgrades")
    cli.add_argument("--java", default="java")
    cli.add_argument("--ferrite", default=Path("target/debug/ferrite-server"), type=Path)
    cli.add_argument("--compare", default=Path("target/debug/examples/compare_upgrade"), type=Path)
    cli.add_argument("--check", default=Path("target/debug/examples/check_upgrade_fixture"), type=Path)
    cli.add_argument("--reports", default=Path("vanilla/upgrade-reports"), type=Path)
    cli.add_argument("jars", nargs="+", type=Path, help="version-named local source server jars")
    args = cli.parse_args()
    if "eula=true" not in args.eula.read_text().splitlines():
        cli.error("expected an already accepted EULA file")
    args.reports.mkdir(parents=True, exist_ok=True)
    failed = False
    for jar in args.jars:
        with tempfile.TemporaryDirectory(dir=args.reports) as folder:
            try:
                result = compare(args, Path(folder), jar)
                failed |= not all(result["checks"].values())
            except Exception as exc:
                failed = True
                result = {"error": str(exc)}
            (args.reports / (jar.stem + ".json")).write_text(json.dumps(result, indent=2))
    raise SystemExit(int(failed))


if __name__ == "__main__":
    main()
