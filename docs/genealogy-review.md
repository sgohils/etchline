# Manufacturing genealogy review

Genealogy reports use recorded serial, material, and placement identities from
the selected project revision.


## Reel parent resolution

Serial SN-1 has a recorded edge to reel R-9. The reel has yet to be
registered, so the report identifies the unresolved parent.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/genealogy/genealogy_01.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "genealogy_reel_edges",
    "genealogy_reel_edges": {"id": "genealogy_01"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["serial_id"] == "SN-1"
assert report["verified_source_count"] == 0
edge = report["edges"]["parent-reel"]
assert edge["input_source"] == {"serial_id":"SN-1","edge_id":"parent-reel","parent_id":"R-9"}
assert edge["status"] == "unresolved"
assert edge["source_verified"] is False
PYTHON
```
