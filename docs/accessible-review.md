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
