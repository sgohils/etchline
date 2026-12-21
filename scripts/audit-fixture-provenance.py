"""Verify that release-generated coupons have local provenance and replay commands."""
import json
from pathlib import Path

fixtures = Path(__file__).resolve().parents[1] / "fixtures"
manifest = json.loads((fixtures / "provenance.json").read_text(encoding="utf-8"))
discovered = {item.name for item in fixtures.glob("*-render.json")}
discovered.update({"studio-package-audit.json", "congested-routing.json"})
problems = []
for name in sorted(discovered | manifest.keys()):
    record = manifest.get(name, {})
    source = record.get("generator")
    if (not (fixtures / name).is_file() or record.get("kind") != "generated"
            or not source or not (fixtures / source).is_file() or not record.get("replay")):
        problems.append(name)
if problems:
    raise SystemExit("missing generation or replay provenance for " + ", ".join(problems))
print(f"Verified provenance for {len(discovered)} generated release fixtures")
