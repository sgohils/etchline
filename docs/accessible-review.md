# Accessible local review


## Semantic report structure

Apply the review document fixture and inspect its saved revision. Open the
returned `document` locally in a browser. Use Tab to navigate the section links,
and Enter to move into the corresponding heading.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/review/review_01.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "accessible_review",
    "accessible_review": {"id": "review_01"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert [node["name"] for node in report["headings"]] == ["Summary", "Findings", "Evidence"]
assert [node["section_id"] for node in report["headings"]] == ["summary", "findings", "evidence"]
assert all(node["level"] == 2 for node in report["headings"])
assert report["finding_count"] == 3
assert Path(report["document"]).is_file()
PYTHON
```


## Keyboard finding navigation

Open the review document. Press Tab twice to reach the first finding,
then Down Arrow to select F-2. Press Enter to open its details and move
focus to the details heading.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/review/review_02.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "accessible_review",
    "accessible_review": {"id": "review_02"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
import os
import shutil
import subprocess
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert [row["finding_id"] for row in report["findings"]] == ["F-1", "F-2"]
if shutil.which("node"):
    root = Path(os.environ["ETCHLINE_FIXTURES"]).parent
    run = subprocess.run(
        ["node", str(root / "tests/support/access-review.mjs"),
         report["document"], "[{\"keypress\": \"Tab\"}, {\"keypress\": \"Tab\"}, {\"keypress\": \"ArrowDown\"}, {\"keypress\": \"Enter\"}]"], capture_output=True, text=True)
    if run.returncode != 77 or os.environ.get("ETCHLINE_REQUIRE_REVIEW_BROWSER"):
        assert run.returncode == 0, run.stderr
        browser = json.loads(run.stdout)
        assert browser["state"]["openFinding"] == "F-2"
        assert browser["dom"]["active"]["id"] == "detail-heading-F-2"
elif os.environ.get("ETCHLINE_REQUIRE_REVIEW_BROWSER"):
    raise RuntimeError("Node is required to verify keyboard review")
PYTHON
```


## Finding status announcements

Open the review document and focus Review F-2. Press Enter to mark it
reviewed. The summary changes and the polite status region announces F-2
reviewed while focus stays on the same button.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/review/review_03.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "accessible_review",
    "accessible_review": {"id": "review_03"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
import os
import shutil
import subprocess
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["status_form"]["finding_state"] == "pending"
assert report["status_form"]["live_region_id"] == "review-status"
if shutil.which("node"):
    root = Path(os.environ["ETCHLINE_FIXTURES"]).parent
    run = subprocess.run(
        ["node", str(root / "tests/support/access-review.mjs"),
         report["document"], "[{\"focus\": \"review-status-action\"}, {\"keypress\": \"Enter\"}]"], capture_output=True, text=True)
    if run.returncode != 77 or os.environ.get("ETCHLINE_REQUIRE_REVIEW_BROWSER"):
        assert run.returncode == 0, run.stderr
        browser = json.loads(run.stdout)
        assert browser["state"]["status"] == "F-2 reviewed"
        assert browser["dom"]["active"]["id"] == "review-status-action"
        assert [event["text"] for event in browser["state"]["events"]] == ["F-2 reviewed"]
elif os.environ.get("ETCHLINE_REQUIRE_REVIEW_BROWSER"):
    raise RuntimeError("Node is required to verify keyboard review")
PYTHON
```


## Manual decision controls

Open decision D9. While the reason is empty, focus Accept F-2 and
press Enter. The form announces the error and moves focus to Reason for
acceptance. An acceptance can then be recorded with the native
`accept_accessible_review_decision` edit and its reviewed reason.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/review/review_04.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "accessible_review",
    "accessible_review": {"id": "review_04"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
import os
import shutil
import subprocess
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["decision_form"]["decision_id"] == "D9"
assert report["decision_form"]["accepted"] is False
if shutil.which("node"):
    root = Path(os.environ["ETCHLINE_FIXTURES"]).parent
    run = subprocess.run(
        ["node", str(root / "tests/support/access-review.mjs"),
         report["document"], "[{\"focus\": \"decision-form-dimension-review-accept\"}, {\"keypress\": \"Enter\"}]"], capture_output=True, text=True)
    if run.returncode != 77 or os.environ.get("ETCHLINE_REQUIRE_REVIEW_BROWSER"):
        assert run.returncode == 0, run.stderr
        browser = json.loads(run.stdout)
        assert browser["state"]["decision"] == "rejected"
        assert browser["dom"]["active"]["id"] == report["decision_form"]["reason_id"]
        assert browser["dom"]["active"]["associated"]["aria-describedby"] == [report["decision_form"]["error_id"]]
elif os.environ.get("ETCHLINE_REQUIRE_REVIEW_BROWSER"):
    raise RuntimeError("Node is required to verify keyboard review")
PYTHON
```


## Returning to findings

Open F-5 from the scrollable findings list. Press Escape from the
details heading to return to F-5 with the active ordering and scroll position
preserved. If the row leaves the visible results, the next visible finding
receives focus.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/review/review_05.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "accessible_review",
    "accessible_review": {"id": "review_05"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
import os
import shutil
import subprocess
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["focus_context"]["initiating_finding_id"] == "F-5"
assert report["focus_context"]["fallback_focus_target"] == "finding-F-6"
assert report["finding_sort"] == "authored"
if shutil.which("node"):
    root = Path(os.environ["ETCHLINE_FIXTURES"]).parent
    run = subprocess.run(
        ["node", str(root / "tests/support/access-review.mjs"),
         report["document"], "[{\"focus\": \"finding-F-5\"}, {\"keypress\": \"Enter\"}, {\"keypress\": \"Escape\"}]"], capture_output=True, text=True)
    if run.returncode != 77 or os.environ.get("ETCHLINE_REQUIRE_REVIEW_BROWSER"):
        assert run.returncode == 0, run.stderr
        browser = json.loads(run.stdout)
        assert browser["dom"]["active"]["id"] == "finding-F-5"
        assert browser["state"]["sort"] == report["finding_sort"]
        assert browser["state"]["findingScroll"] > 0
elif os.environ.get("ETCHLINE_REQUIRE_REVIEW_BROWSER"):
    raise RuntimeError("Node is required to verify keyboard review")
PYTHON
```

## Check incomplete nets before fabrication

Open the USB-UART project in the local viewer at the reviewed revision.
The ratsnest review groups each incomplete net into connected groups.
A lone `DBG_RX` result indicates its two pad groups still need a connection.
Reviewing the groups does not publish changes to the project.

## Compare a placement between saved revisions

Use the native `inspect` compare view with `against` set to 2 and
`revision` set to 3. The generated report identifies both revisions and
lists the changed footprints. The signed displacement table records
`U1: [400, 0]` in micrometers for a 0.4 mm move along X.

## Route the reviewed UART signal

The local routing fixture provides TX between `U1.3` and `J1.1` and a
separate GND trace. From revision 2, run
`etchline route uart-route.etch 2 TX --checkpoint`. Reopen revision 3 and
confirm that the 0.25 mm TX route completes on the top face. The GND
geometry remains at its original coordinates.

## Create manufacturing output

From the clean, routed USB-UART revision 2, run
`etchline export usb-uart.etch 2 out --fab --release --member-digests --verification-report`.
The ZIP contains the revision-2 manifest, copper, mask, silkscreen, drill
and DRC members. Verify the manufacturing bundle before using its contents.

## Resume a named review checkpoint

Open a pinned project with `project/open` and select revision 2. Save
`review-2` using the native checkpoint transaction. After restarting the
client, pass `checkpoint: "review-2"` and `revision: 2` to `project/open`.
This reopens the checkpoint's board and does not create a restore revision.

## Find a part in an offline catalog

Run `etchline --catalog libraries/lab.json find usb-uart.etch --batch
find-part.json` with a request such as `{"queries":["FT232RL"],"exact":true,"verification":"source_checked","source":true}`.
Check the qualified part identity and manufacturer in the result. The
lookup reads the local catalog and leaves the selected project revision
unchanged.

## Compare placement visuals in one frame

The viewer's placement comparison accepts baseline and target revisions,
a copper layer, and viewport dimensions. For the fit fixture at 1200 ×
900 pixels, both layers use the same 28 × 27 mm native viewBox and the
overlay marks the moved C1.

For a selected component and connected net, open the design guide with
`etchline tx usb-uart.etch design-guide 2 U1 TX`.
The result identifies the objects and snapshot to use with the next action,
`inspect`.
