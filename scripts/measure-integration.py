"""Build integration tests once and measure three serial runs of each suite."""
import json
from pathlib import Path
import statistics
import subprocess
import sys
import time

compiled = subprocess.run(
    ["cargo", "test", "--locked", "--tests", "--no-run", "--message-format=json"],
    check=True, stdout=subprocess.PIPE, text=True,
)
targets = {}
for line in compiled.stdout.splitlines():
    entry = json.loads(line)
    target = entry.get("target", {})
    if entry.get("executable") and target.get("kind") == ["test"]:
        targets[target["name"]] = entry["executable"]
if not targets:
    raise SystemExit("no compiled integration suites found")
results = {}
for name, binary in sorted(targets.items()):
    trials = []
    for _ in range(3):
        start = time.monotonic()
        subprocess.run([binary, "--quiet"], check=True)
        trials.append(time.monotonic() - start)
    results[name] = {"seconds": trials, "median_seconds": statistics.median(trials)}
Path(sys.argv[1]).write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
print(json.dumps(dict(sorted(results.items(), key=lambda pair: -pair[1]["median_seconds"]))))
