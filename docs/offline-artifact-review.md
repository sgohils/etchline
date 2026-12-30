# Offline artifact review


## Artifact manifest inventory

Prepare the two authored bundle members beside the project, then inspect
their declared and observed lengths with the native manifest view.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/offline/offline_01.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
root = Path(fixture["edit"]["record"]["relative_root"])
root.mkdir(parents=True, exist_ok=True)
for name, content in fixture["files"].items():
    member = root / name
    member.parent.mkdir(parents=True, exist_ok=True)
    member.write_bytes(content.encode())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "offline_manifest",
    "offline_manifest": {"id": "offline_01"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["bundle_id"] == "B7"
assert report["members"]["json-member"]["declared_bytes"] == 2
assert report["members"]["json-member"]["observed_bytes"] == 2
assert report["members"]["csv-member"]["declared_bytes"] == 5
assert report["members"]["csv-member"]["observed_bytes"] == 5
assert all(member["status"] == "matches" for member in report["members"].values())
PYTHON
```
