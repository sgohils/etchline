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


## Unit placement history

A project revision records the selected manufacturing placement revision.
For SN-12, selecting placement revision 1 resolves U1 to RA and R2 to RB.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/genealogy/genealogy_02.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "genealogy_placement_history",
    "genealogy_placement_history": {"id": "genealogy_02"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["serial_id"] == "SN-12"
assert report["selected_placement_revision"] == 1
assert set(report["placements"]) == {"U1", "R2"}
assert report["placements"]["U1"]["reel_id"] == "RA"
assert report["placements"]["R2"]["reel_id"] == "RB"
PYTHON
```


## Hold propagation

Hold H-A starts at reel R-PARENT. The recorded split connects it to the
reels used by SN-3 and SN-4. The example also checks the independent serial
SN-5, whose reel RC has no hold in the selected scope.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/genealogy/genealogy_03.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "genealogy_hold_scope",
    "genealogy_hold_scope": {"id": "genealogy_03"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["hold_id"] == "H-A"
assert report["affected_serials"] == ["SN-3", "SN-4"]
assert report["eligible_serials"] == ["SN-5"]
path = report["serials"]["SN-3"]["hold_paths"][0]
assert path["root_reel_id"] == "R-PARENT"
assert path["splits"] == [{"split_id":"split-A","from_reel_id":"R-PARENT","to_reel_id":"RA"}]
PYTHON
```


## Hold decision conflict

Hold-H and release-J take effect at event 12. The release has no
supersession link, so R7 remains held pending disposition.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/genealogy/genealogy_04.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "genealogy_hold_timeline",
    "genealogy_hold_timeline": {"id": "genealogy_04"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["reel_id"] == "R7"
assert report["selected_event"] == 12
assert report["conflicting_decision_ids"] == ["hold-H", "release-J"]
assert report["outcome"] == "held_pending_disposition"
assert report["is_held"] is True
PYTHON
```


## Release evidence completeness

Release R9 requires the recorded inspection I9 and verified retest T9.
The example contains only the inspection, so the report names T9 as missing.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/genealogy/genealogy_05.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "genealogy_release_evidence",
    "genealogy_release_evidence": {"id": "genealogy_05"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["release_id"] == "R9"
assert report["outcome"] == "release_blocked"
assert report["missing_evidence_ids"] == ["T9"]
assert report["evidence_sources"]["I9"]["record"]["signature_record_id"] == "signed-I9"
assert report["evidence_sources"]["T9"]["required_kind"] == "verified_retest"
PYTHON
```
