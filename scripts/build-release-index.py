"""Validate artifact checksums and record one archive per release matrix target."""
from hashlib import sha256
import json
import re
from pathlib import Path
import sys
from zipfile import ZipFile

targets = {"x86_64-pc-windows-msvc", "aarch64-apple-darwin",
           "x86_64-apple-darwin", "x86_64-unknown-linux-gnu"}
root, output = map(Path, sys.argv[1:])
records = {}
for archive in root.glob("etchline-*/etchline-*.zip"):
    target = next((name for name in targets if archive.name.endswith(f"-{name}.zip")), None)
    if target is None or target in records:
        raise SystemExit(f"unexpected or duplicate archive {archive.name}")
    digest = sha256(archive.read_bytes()).hexdigest()
    sidecar = archive.with_suffix(".zip.sha256")
    if sidecar.read_text(encoding="ascii").strip() != f"{digest}  {archive.name}":
        raise SystemExit(f"invalid checksum sidecar for {archive.name}")
    with ZipFile(archive) as bundle:
        provenance = json.loads(bundle.read("BUILD.json"))
    if provenance["target"] != target:
        raise SystemExit(f"incorrect target provenance for {archive.name}")
    records[target] = {"archive": archive.name, "sha256": digest,
                       "bytes": archive.stat().st_size, "provenance": provenance}
if set(records) != targets:
    raise SystemExit(f"missing targets: {sorted(targets - records.keys())}")
sources = {record["provenance"]["source_revision"] for record in records.values()}
if len(sources) != 1 or not re.fullmatch(r"[0-9a-fA-F]{40}", next(iter(sources)) or ""):
    raise SystemExit("archives must share one recorded source revision")
output.write_text(json.dumps(records, indent=2, sort_keys=True) + "\n", encoding="utf-8")
