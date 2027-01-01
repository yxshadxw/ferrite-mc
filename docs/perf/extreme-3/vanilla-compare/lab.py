"""One server at a time, official or Ferrite, in a new folder with the same settings."""
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = next(path for path in Path(__file__).resolve().parents if (path / "AGENTS.md").is_file())
sys.path[:0] = [str(ROOT / "tools/mechanics_oracle"), str(ROOT / "docs/perf/extreme-2"), str(ROOT / "tools")]
from servers import Rcon, free_port  # noqa: E402
from storage import ready  # noqa: E402

FERRITE = Path(os.environ.get("FERRITE_BIN", ROOT / "target/release/ferrite-server"))
JAR = ROOT / "vanilla/26.3/server.jar"
JAVA = ["java", "-Xms1G", "-Xmx4G"]
DRAIN = os.environ.get("DRAIN_BIN", "/home/user/drain")
# Asked for by its id, because a selector would look through every entity of the load.
CLOCK = "00000000-0000-0000-0000-000000000001"
TICK = os.sysconf("SC_CLK_TCK")


class Lab:
    def __init__(self, kind, folder, flat=True, functions=None, view=10, keep=False, extra="",
                 java=None, players=2000):
        self.kind, self.folder, self.port, self.metrics = kind, Path(folder), free_port(), free_port()
        rcon = free_port()
        if not keep:
            shutil.rmtree(self.folder, ignore_errors=True)
        self.folder.mkdir(parents=True, exist_ok=True)
        (self.folder / "eula.txt").write_text("eula=true\n")  # The person agreed for these test servers.
        env = {k: v for k, v in os.environ.items() if k != "JAVA_TOOL_OPTIONS"}
        if kind == "vanilla":
            # Libraries are unpacked beforehand for both kinds of start.
            for part in ("libraries", "versions"):
                if not (self.folder / part).exists():
                    os.symlink(JAR.parent / part, self.folder / part)
            (self.folder / "server.properties").write_text(
                f"server-ip=127.0.0.1\nserver-port={self.port}\nonline-mode=false\n"
                f"level-type={'flat' if flat else 'normal'}\nlevel-seed=0\nview-distance={view}\n"
                f"simulation-distance=10\nspawn-protection=0\nmax-tick-time=-1\ngamemode=creative\n"
                f"force-gamemode=true\nwhite-list=false\nenforce-whitelist=false\nenforce-secure-profile=false\n"
                f"enable-rcon=true\nrcon.port={rcon}\nrcon.password=lab\nbroadcast-rcon-to-ops=false\n"
                f"pause-when-empty-seconds=-1\nmax-players={players}\n{extra}")
            command = [*(java or JAVA), "-jar", str(JAR), "nogui"]
            data = self.folder / "world"
        else:
            (self.folder / "server.properties").write_text("level-seed=0\n")
            (self.folder / "ferrite.toml").write_text(
                f'bind-address="127.0.0.1:{self.port}"\nonline-mode=false\nenforce-secure-profile=false\n'
                f'view-distance={view}\nmax-players={players}\ngamemode="creative"\n'
                f'metrics-bind="127.0.0.1:{self.metrics}"\n'
                + ('generator="superflat"\n' if flat else "") +
                f'rcon-bind="127.0.0.1:{rcon}"\nrcon-password="lab"\n{extra}')
            command = [str(FERRITE), "--headless"]
            env["FERRITE_VANILLA_ROOT"] = str(ROOT / "vanilla/26.3/generated")
            data = self.folder / "world-data"
        if functions:
            pack = data / "datapacks/load"
            (pack / "data/lab/function").mkdir(parents=True)
            (pack / "pack.mcmeta").write_text(
                '{"pack":{"description":"","min_format":[121,0],"max_format":[121,0]}}')
            for name, lines in functions.items():
                (pack / f"data/lab/function/{name}.mcfunction").write_text("\n".join(lines) + "\n")
        self.log = open(self.folder / "log.txt", "a")
        self.players = []
        began = time.monotonic()
        self.process = subprocess.Popen(command, cwd=self.folder, env=env, stdin=subprocess.PIPE,
                                        stdout=self.log, stderr=subprocess.STDOUT)
        try:
            ready(self.port, self.process)
            self.start_s = time.monotonic() - began
            self.used = time.monotonic()
            self.rcon_port = rcon
            self.rcon = Rcon(rcon, "lab")
        except BaseException:
            self.close()
            raise

    def run(self, command):
        if time.monotonic() - self.used > 10:  # Ferrite closes an RCON connection that stays quiet.
            self.rcon.socket.close()
            self.rcon = Rcon(self.rcon_port, "lab")
        answer = self.rcon.run(command)
        self.used = time.monotonic()
        return answer

    def join(self, name="Watcher", view=10):
        player = subprocess.Popen([DRAIN, str(self.port), name, str(view)], stdout=subprocess.PIPE, text=True)
        self.players.append(player)
        if player.stdout.readline() != "play\n":
            raise RuntimeError("the player could not join")
        end = time.monotonic() + 30
        while name not in self.run("list"):
            if time.monotonic() > end:
                raise RuntimeError("the player is not listed")
            time.sleep(0.05)

    def cpu(self):
        part = Path(f"/proc/{self.process.pid}/stat").read_text().rsplit(")", 1)[1].split()
        return (int(part[11]) + int(part[12])) / TICK

    def memory(self, field="VmRSS"):
        text = Path(f"/proc/{self.process.pid}/status").read_text()
        return int(re.search(field + r":\s+(\d+)", text)[1]) / 1024

    def age(self):
        found = re.search(r"data: (-?\d+)s", self.run(f"data get entity {CLOCK} Age"))
        return int(found[1]) if found else None

    def clock(self, place="80 200 80"):
        """An item that ages: its age counts the ticks of the part of the world it is in."""
        self.run(f"summon item {place} {{NoGravity:1b,Invulnerable:1b,UUID:[I;0,0,0,1],PickupDelay:32767,Age:-32000s,Tags:[clock],"
                 'Item:{id:"minecraft:stone",count:1}}')
        end = time.monotonic() + 20
        while (self.age() or -32000) < -31998:
            if time.monotonic() > end:
                raise RuntimeError("the clock does not run")
            time.sleep(0.05)

    def rewind(self):
        self.run("data merge entity " + CLOCK + " {Age:-32000s}")

    def window(self, seconds):
        """(ticks, wall seconds, CPU seconds) of a stretch of time."""
        self.rewind()
        time.sleep(0.05)
        cpu, age, began = self.cpu(), self.age(), time.monotonic()
        time.sleep(seconds)
        last, wall = self.age(), time.monotonic() - began
        return last - age, wall, self.cpu() - cpu

    def stretch(self, ticks):
        """Like `window`, for at least so many ticks."""
        done = wall = spent = 0
        while done < ticks:
            self.rewind()
            time.sleep(0.02)
            cpu, age, began = self.cpu(), self.age(), time.monotonic()
            goal, pause = age + min(ticks - done, 12000), 0.1
            # Few questions: each one costs the server time. The pauses follow the speed so far.
            while (now := self.age()) < goal:
                if now > age:
                    pause = (goal - now) * (time.monotonic() - began) / (now - age)
                time.sleep(min(max(pause, 0.01), 20))
            done, wall, spent = done + now - age, wall + time.monotonic() - began, spent + self.cpu() - cpu
        return done, wall, spent

    def stop(self):
        """Stops in order; the seconds until the process is gone."""
        for player in self.players:
            player.kill()
            player.wait()
        self.players = []
        began = time.monotonic()
        self.process.communicate(b"stop\n", timeout=300)
        self.log.close()
        return time.monotonic() - began

    def close(self):
        for player in self.players:
            player.kill()
            player.wait()
        if self.process.poll() is None:
            self.process.kill()
            self.process.wait()
        self.log.close()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()
