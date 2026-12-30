"""Linux 종료 회귀 시험. 임시 본문 쓰기가 시작된 뒤 SIGKILL하고 마지막 변경을 읽는다."""
import os
from pathlib import Path
import select
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools/mechanics_oracle"))
from servers import Rcon, free_port


def check(binary, work):
    port = free_port()
    (work / "vanilla").symlink_to(ROOT / "vanilla")
    (work / "eula.txt").write_text("eula=true\n")
    (work / "ferrite.toml").write_text(
        f'bind-address="127.0.0.1:{free_port()}"\nonline-mode=false\n'
        f'generator="superflat"\nrcon-bind="127.0.0.1:{port}"\nrcon-password="local"\n'
    )
    tmp = work / "world.fworld.tmp"
    for restart in (False, True):
        server = subprocess.Popen(
            [binary, "--headless", "--compression", "none"], cwd=work, stdin=subprocess.PIPE
        )
        try:
            client = Rcon(port, "local")
            client.run("forceload add 0 0 95 95")
            deadline = time.monotonic() + 30
            for x in range(6):
                for z in range(6):
                    while "passed" not in client.run(f"execute if loaded {16*x} 100 {16*z}"):
                        assert time.monotonic() < deadline
                        time.sleep(0.05)
            if restart:
                assert "passed" in client.run("execute if block 3 100 3 obsidian")
                server.communicate(b"stop\n", timeout=30)
                assert server.returncode == 0
                print("PASS")
                return
            assert "Saved" in client.run("save-all")
            assert "passed" in client.run("execute if block 3 100 3 air")
            client.run("setblock 3 100 3 obsidian")
            assert "passed" in client.run("execute if block 3 100 3 obsidian")
            # 비압축 본문은 파이프보다 크므로 첫 네 바이트만 읽으면 쓰기가 끝날 수 없다.
            os.mkfifo(tmp)
            fd = os.open(tmp, os.O_RDONLY | os.O_NONBLOCK)
            try:
                server.stdin.write(b"stop\n")
                server.stdin.flush()
                assert select.select([fd], [], [], 30)[0]
                assert os.read(fd, 4) == b"FWRD"
                server.kill()
                assert server.wait(timeout=10) == -9
            finally:
                os.close(fd)
                tmp.unlink()
        finally:
            if server.poll() is None:
                server.kill()
                server.wait()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as folder:
        check(Path(sys.argv[1]).resolve(), Path(folder))
