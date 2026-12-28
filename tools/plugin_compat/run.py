#!/usr/bin/env python3
"""Starts Ferrite with each public plugin in turn and reports what went wrong.

usage: python3 -I tools/plugin_compat/run.py SERVER_BINARY JAR_DIR [SLUG...] [--logs DIR] [--jobs N]

Without slugs it takes the ones in `plugins.txt`. For each it starts a server with that plugin and
the ones it needs, lets a player join, type the commands listed for it, and leave, then stops the
server. The code of these plugins is not ours, so each server runs in a `bwrap` sandbox: no network,
and nothing writable but its own temporary directory.
"""
import argparse
import concurrent.futures
import json
import os
import pathlib
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import time

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent.parent
sys.path.insert(0, str(HERE.parent / "pack_compare"))
from capture import Client, string  # noqa: E402

PORT = 25565
CHAT_COMMAND = 7


def listed():
    """slug -> (needed slugs, commands)"""
    found = {}
    for line in (HERE / "plugins.txt").read_text().splitlines():
        line = line.split("#")[0].strip()
        if line:
            slug, needs, commands = [part.strip() for part in (line + "||").split("|")[:3]]
            found[slug] = needs.split(), [c.strip() for c in commands.split(";") if c.strip()]
    return found


def newest(directory, prefix):
    jars = [j for j in directory.glob(prefix + "*.jar") if "-sources" not in j.name]
    return str(max(jars, key=lambda j: j.stat().st_mtime))


def write_server(work, jars):
    (work / "plugins").mkdir()
    for jar in jars:
        shutil.copy(jar, work / "plugins" / jar.name)
    java = ROOT / "java"
    libraries = java / "ferrite-api-impl/build/server-libraries"
    classpath = [
        newest(java / "ferrite-api-impl/build/libs", "ferrite-api-impl"),
        newest(java / "ferrite-nms/build/libs", "ferrite-nms"),
        str(libraries / "*"),
    ]
    host = newest(java / "ferrite-host/build/libs", "ferrite-host")
    (work / "ferrite.toml").write_text(
        f"""bind-address = "127.0.0.1:{PORT}"
online-mode = false
generator = "superflat"
gamemode = "creative"
view-distance = 4
threads = 2

[plugins]
enabled = true
dynamic-plugins = false
auto-convert-native = false
dir = "plugins"
data-dir = "plugins"
host-jar = {json.dumps(host)}
runtime-classpath = {json.dumps(classpath)}
api-impl-class = "dev.ferrite.api.FerriteHostApi"
start-timeout-ms = 60000
call-timeout-ms = 30000
"""
    )
    (work / "eula.txt").write_text("eula=true\n")
    (work / "ops.json").write_text("[]")


def play(commands):
    """Runs inside the sandbox: a player joins, types the commands and leaves."""
    client = Client(PORT)
    client.join("Tester")
    print("joined", flush=True)

    def stay(seconds):
        end = time.time() + seconds
        while (left := end - time.time()) > 0:
            packet = client.read(left)
            if packet is None:
                return
            if packet[0] == 45:
                client.send(28, packet[1])
            elif packet[0] == 11:
                client.send(11, struct.pack(">f", 64.0))

    stay(4)
    for command in commands:
        client.send(CHAT_COMMAND, string(command))
        stay(1.5)
    stay(2)
    print("left", flush=True)


def inside(binary, commands):
    """Runs inside the sandbox: the server and the player."""
    with open("server.log", "wb") as log:
        server = subprocess.Popen(
            [binary, "--headless"], stdin=subprocess.PIPE, stdout=log, stderr=subprocess.STDOUT
        )
        end = time.time() + 180
        ready = False
        while time.time() < end and server.poll() is None and not ready:
            time.sleep(0.5)
            try:
                Client(PORT).socket.close()
                ready = True
            except OSError:
                pass
        joined = False
        if ready:
            time.sleep(1)
            server.stdin.write(b"op Tester\n")
            server.stdin.flush()
            player = subprocess.run(
                [sys.executable, "-I", __file__, "--play", json.dumps(commands)],
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
                timeout=120,
            )
            pathlib.Path("player.log").write_text(player.stdout)
            joined = "left" in player.stdout
        try:
            server.stdin.write(b"stop\n")
            server.stdin.flush()
            stopped = server.wait(60) == 0
        except (OSError, subprocess.TimeoutExpired):
            stopped = False
            server.kill()
    pathlib.Path("result.json").write_text(
        json.dumps({"ready": ready, "joined": joined, "stopped": stopped})
    )


def test(binary, jars, slug, needs, commands, logs):
    with tempfile.TemporaryDirectory(prefix="plugin-compat-") as directory:
        work = pathlib.Path(directory)
        write_server(work, [jars / f"{name}.jar" for name in [slug, *needs]])
        # What a plugin would download when it starts, which it cannot in there; see fetch.py.
        for name in [slug, *needs]:
            if (jars / "files" / name).is_dir():
                shutil.copytree(jars / "files" / name, work, dirs_exist_ok=True)
        vanilla = ROOT / "vanilla/26.3/generated"
        command = ["bwrap", "--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc"]
        # The accounts and keys of whoever runs this are nobody's business in there.
        home = pathlib.Path.home()
        for private in (".ssh", ".codex", ".claude", ".config", ".aws", ".git-credentials"):
            path = home / private
            if path.is_dir():
                command += ["--tmpfs", str(path)]
            elif path.exists():
                command += ["--ro-bind", "/dev/null", str(path)]
        command += ["--tmpfs", "/tmp", "--bind", directory, "/tmp/server", "--chdir", "/tmp/server"]
        command += ["--ro-bind", str(binary), "/tmp/ferrite-server"]
        command += ["--unshare-net", "--unshare-pid", "--unshare-ipc", "--die-with-parent"]
        command += ["--clearenv", "--setenv", "PATH", "/usr/bin:/bin", "--setenv", "HOME", "/tmp"]
        for name in ("JAVA_HOME",):
            if name in os.environ:
                command += ["--setenv", name, os.environ[name]]
        command += ["--setenv", "FERRITE_VANILLA_DATA", str(vanilla)]
        command += ["--setenv", "JAVA_TOOL_OPTIONS", f"-Dferrite.vanilla.generated={vanilla}"]
        command += [sys.executable, "-I", str(HERE / "run.py"), "--inside", "/tmp/ferrite-server"]
        command += [json.dumps(commands)]
        done = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        log = work / "server.log"
        text = log.read_text(errors="replace") if log.exists() else done.stdout
        result = work / "result.json"
        states = json.loads(result.read_text()) if result.exists() else {}
        if logs:
            logs.mkdir(parents=True, exist_ok=True)
            player = work / "player.log"
            (logs / f"{slug}.log").write_text(
                text + "\n--- player\n" + (player.read_text() if player.exists() else "")
            )
    text = re.sub(r"\x1b\[[0-9;]*m", "", text)
    enabled = len(re.findall(r"plugin enabled", text)) >= 1 + len(needs)
    missing = sorted(set(re.findall(r"([\w.]+#\w+)[^\n]{0,20} is not implemented", text)))
    errors = collections_of_errors(text)
    return slug, enabled, states, missing, errors


# What a plugin says when it cannot reach its maker's site, which it cannot from the sandbox.
NETWORK = re.compile(r"UnknownHost|ConnectException|UnresolvedAddress|NoRouteToHost|SocketException")


def collections_of_errors(text):
    """The exceptions in a log, each once."""
    found = []
    for error in re.findall(r"((?:[a-z]\w*\.)+[A-Z]\w*(?:Exception|Error)\b[^\n]{0,160})", text):
        if error not in found and not NETWORK.search(error):
            found.append(error)
    return found


def main():
    if sys.argv[1] == "--play":
        return play(json.loads(sys.argv[2]))
    if sys.argv[1] == "--inside":
        return inside(sys.argv[2], json.loads(sys.argv[3]))
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=pathlib.Path)
    parser.add_argument("jars", type=pathlib.Path)
    parser.add_argument("slugs", nargs="*")
    parser.add_argument("--logs", type=pathlib.Path)
    parser.add_argument("--jobs", type=int, default=3)
    options = parser.parse_args()
    known = listed()
    slugs = options.slugs or list(known)
    failed = 0
    with concurrent.futures.ThreadPoolExecutor(options.jobs) as pool:
        waiting = [
            pool.submit(test, options.binary.resolve(), options.jars.resolve(), slug,
                        *known.get(slug, ([], [])), options.logs)
            for slug in slugs
        ]
        for one in waiting:
            slug, enabled, states, missing, errors = one.result()
            good = enabled and all(states.get(s) for s in ("ready", "joined", "stopped"))
            good = good and not errors and not missing
            failed += not good
            states = " ".join(name for name, value in states.items() if not value)
            print(f"{'ok  ' if good else 'FAIL'} {slug}"
                  + ("" if enabled else " [not enabled]")
                  + (f" [not {states}]" if states else ""))
            for line in [*(f"missing {name}" for name in missing), *errors[:6]]:
                print(f"       {line[:200]}")
    print(f"{len(slugs) - failed} of {len(slugs)} plugins without a problem")
    return failed != 0


if __name__ == "__main__":
    sys.exit(main())
