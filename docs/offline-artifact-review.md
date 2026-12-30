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


## Content digest verification

The copied CSV has five bytes, matching its declared length. Its
ordinary SHA-256 digest differs. The neighboring JSON member verifies.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/offline/offline_02.json" <<'PYTHON'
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
    "offline_manifest": {"id": "offline_02"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
csv = report["members"]["csv-member"]
assert csv["observed_bytes"] == csv["declared_bytes"] == 5
assert csv["integrity"]["status"] == "digest_mismatch"
assert csv["integrity"]["declared"] != csv["integrity"]["observed"]
assert report["members"]["json-member"]["integrity"]["status"] == "matches"
PYTHON
```


## Partial bundle diagnosis

Prepare the local file that is present. The manifest records two
optional attachments and a required index. Inspection reports their
absences separately.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/offline/offline_03.json" <<'PYTHON'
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
    "offline_manifest": {"id": "offline_03"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["membership"]["required_missing"] == ["index"]
assert report["membership"]["optional_missing"] == ["details", "photo"]
assert report["membership"]["complete"] is False
assert report["members"]["index"]["input_source"]["relative_path"] == "evidence/index.json"
PYTHON
```


## Detached note merge

Save both detached revisions of packet B10 and inspect their
explicit merge. Shared note N1 retains its originally authored revision.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/offline/offline_04.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "offline_note_merge",
    "offline_note_merge": {"id": "offline_04"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["packet_id"] == "B10"
assert report["complete"] is True
assert set(report["notes"]) == {"N1", "N2", "N3"}
assert report["notes"]["N1"]["originating_revision"] == 1
assert not report["conflicts"]
PYTHON
```


## Portable workspace links

Prepare a nested review file with local evidence and a sibling measurement
file under the same workspace root. Move the workspace before inspecting it
so the relative link inputs resolve in the new location.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/offline/offline_05.json" <<'PYTHON'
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
    "view": "offline_portable_links",
    "offline_portable_links": {"id": "offline_05"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
mkdir 'moved workspace'
mv calibration.etch review-workspace 'moved workspace/'
"${ETCHLINE:-etchline}" inspect 'moved workspace/calibration.etch' --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["relative_root"] == "review-workspace"
assert report["links"]["local"]["target_bytes"] == 2
assert report["links"]["sibling"]["target_bytes"] == 5
assert report["links"]["sibling"]["input_source"]["relative_target"] == "sibling/samples.csv"
assert all(link["status"] == "resolved" for link in report["links"].values())
PYTHON
```
