"""Run from the repository root after copying both release bots into target/."""
import csv
import os
from pathlib import Path
import re
import statistics
import subprocess
import sys

env = {k: v for k, v in os.environ.items() if not k.startswith("BOTS_")}
env.update(BOTS_ONLY_SUPERFLAT="1", BOTS_PROBES="0", BOTS_WALK_SECS="20",
           BOTS_VIEW="8", BOTS_SERVER_VIEW="8", BOTS_STAGGER_MS="4")
samples = {"before": [], "after": []}
writer = csv.writer(sys.stdout, lineterminator="\n")
writer.writerow(["pair", "build", "avg_mspt", "p99_mspt", "samples"])
for pair in range(1, 6):
    for key in samples:
        output = subprocess.check_output([f"target/{key}", "400"], env=env,
                                         stderr=subprocess.STDOUT, text=True)
        Path(f"target/{pair}-{key}.log").write_text(output)
        if "joined=400/400, walked_to_deadline=400/400" not in output:
            raise RuntimeError(f"incomplete workload in {pair}-{key}")
        match = re.search(r"bots=400, avg_mspt=([\d.]+), p99_mspt=([\d.]+), .*samples=(\d+)", output)
        writer.writerow([pair, key, *match.groups()])
        sys.stdout.flush()
        samples[key].append(float(match[1]))
for key, values in samples.items():
    print(key, min(values), statistics.median(values), max(values), file=sys.stderr)
print((statistics.median(samples["after"]) / statistics.median(samples["before"]) - 1) * 100,
      file=sys.stderr)
