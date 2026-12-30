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
