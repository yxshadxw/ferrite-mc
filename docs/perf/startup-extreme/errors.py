"""Compare startup diagnostics of two local release servers from the repository root."""

import re
import shutil
import socket
import subprocess
import sys
import tempfile
from pathlib import Path


def run(binary, directory, case):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    config = f'bind-address="127.0.0.1:{port}"\nonline-mode=false\n'
    if case == "config":
        config = "bad=\n"
    (directory / "ferrite.toml").write_text(config)
    if case == "world":
        (directory / "world.fworld").write_bytes(b"NOT_VALID")
    elif case == "truncated":
        (directory / "world.fworld").write_bytes(b"FWRD\x00\x04\x04\x01" + bytes(15) + b"\x01" + bytes(8))
    elif case == "pack":
        path = directory / "world-data/datapacks/check/data/test/enchantment/broken.json"
        path.parent.mkdir(parents=True)
        path.write_text("{}")
    result = subprocess.run(
        [binary.resolve(), "--headless"],
        cwd=directory,
        input="stop\n",
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        timeout=30,
    )
    if case == "pack":
        assert result.returncode == 0, result.stdout
        message = re.findall(r"a data pack file cannot be used.*", result.stdout)
        assert message and "test:broken" in message[0], result.stdout
    else:
        assert result.returncode != 0 and "Error:" in result.stdout, result.stdout
        message = result.stdout.partition("Error:")[2].strip()
    return result.returncode, message


def check(binary, case):
    with tempfile.TemporaryDirectory(dir="target") as tmp:
        directory = Path(tmp)
        shutil.copyfile("target/frozen/eula.txt", directory / "eula.txt")
        (directory / "vanilla").symlink_to(Path("vanilla").resolve())
        return run(binary, directory, case)


if __name__ == "__main__":
    before, after = map(Path, sys.argv[1:])
    for case in ("config", "world", "truncated", "pack"):
        expected = check(before, case)
        actual = check(after, case)
        assert expected == actual, (case, expected, actual)
        print(case, actual)
