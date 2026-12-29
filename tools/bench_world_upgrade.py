"""Linux memory and restart check on cloned 1.18 terrain. No Java required.

Pass a stopped vanilla 1.18 source with a single-sector chunk at (1, 0).
Only generated fixtures inside a private temporary directory are written.
"""
import argparse
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import time
import zlib

from check_world_upgrade import digest


def template(world):
    with (world / "region/r.0.0.mca").open("rb") as f:
        f.seek(4)
        offset = int.from_bytes(f.read(3), "big")
        f.seek(offset * 4096)
        size, encoding = struct.unpack(">IB", f.read(5))
        if not offset or encoding != 2:
            raise ValueError("expected zlib chunk (1,0)")
        raw = bytearray(zlib.decompress(f.read(size - 1)))
    offsets = []
    for key, old in [(b"xPos", 1), (b"zPos", 0)]:
        prefix = b"\x03\x00\x04" + key
        if raw.count(prefix) != 1:
            raise ValueError("missing or ambiguous chunk coordinates")
        pos = raw.index(prefix) + len(prefix)
        if struct.unpack_from(">i", raw, pos)[0] != old:
            raise ValueError("unexpected chunk coordinates")
        offsets.append(pos)
    return raw, offsets


def populate(folder, source, regions):
    raw, (x, z) = template(source)
    (folder / "region").mkdir(parents=True)
    shutil.copyfile(source / "level.dat", folder / "level.dat")
    header = b"".join(struct.pack(">I", ((i + 2) << 8) | 1) for i in range(1024))
    for region in range(regions):
        if shutil.disk_usage(folder).free < 12 * 2**30:
            raise RuntimeError("insufficient disk space")
        with (folder / f"region/r.{region}.0.mca").open("xb") as f:
            f.write(header + bytes(4096))
            for i in range(1024):
                struct.pack_into(">i", raw, x, 32 * region + i % 32)
                struct.pack_into(">i", raw, z, i // 32)
                data = zlib.compress(raw, 1)
                if len(data) > 4091:
                    raise ValueError("select a simpler template")
                f.write(struct.pack(">IB", len(data) + 1, 2) + data + bytes(4091 - len(data)))


def measure(cmd, work, interrupt=False):
    start = time.monotonic()
    p = subprocess.Popen(cmd)
    try:
        if interrupt:
            while p.poll() is None:
                completed = list(work.glob(".*.upgrade/*/report"))
                if len(completed) >= 12 and len(list(work.glob(".*.upgrade/*/tree/**/r.*.mca"))) >= 12:
                    p.terminate()
                    break
                time.sleep(0.1)
        _, status, usage = os.wait4(p.pid, 0)
        p.returncode = os.waitstatus_to_exitcode(status)
        if p.returncode != (-15 if interrupt else 0):
            raise RuntimeError(f"unexpected status {p.returncode}")
        print(cmd[-1], round(time.monotonic() - start, 2), "seconds",
              usage.ru_maxrss, "KiB peak RSS", flush=True)
    finally:
        if p.poll() is None:
            p.kill()
            p.wait()


def run(source, binary, regions):
    with tempfile.TemporaryDirectory(dir="vanilla") as name:
        work = Path(name)
        src, dst = work / "source", work / "dest"
        populate(src, source, regions)
        before = digest(src)
        cmd = [binary, "convert", "upgrade", src, dst]
        if regions >= 100:
            measure(cmd, work, True)
            assert not dst.exists()
            completed = {p.name: p.stat().st_ino for p in work.glob(".*.upgrade/*/tree/**/r.*.mca")
                         if not any(part.endswith(".tmp") for part in p.parts)}
            print("checkpoints", len(completed), flush=True)
            cmd.append("--resume")
        measure(cmd, work)
        result = dst / "dimensions/minecraft/overworld/region"
        count = 0
        for p in result.glob("*.mca"):
            with p.open("rb") as f:
                count += sum(value != 0 for value, in struct.iter_unpack(">I", f.read(4096)))
        assert count == regions * 1024 and before == digest(src)
        if regions >= 100:
            reused = sum((result / k).stat().st_ino == ino for k, ino in completed.items())
            print("reused", reused, flush=True)
            assert reused >= 4
        print("verified", count, "chunks and source digest", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("--binary", type=Path, default=Path("target/debug/ferrite-server"))
    args = parser.parse_args()
    for size in [10, 100]:
        run(args.source, args.binary, size)
