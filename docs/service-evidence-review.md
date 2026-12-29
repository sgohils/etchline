# Service evidence review

Service records connect a case to project-local unit and evidence identities.
Use inspection to see which recorded inputs support a review result.


## Case and unit identity

Case C-17 links serial S9 to assembly revision 4. Inspect the case in
its owning project to find the exact assembly.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/service/service_01.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "service_case_link",
    "service_case_link": {"id": "service_01"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["matched_unit_count"] == 1
assert report["outcome"] == "resolved"
assert report["input_source"] == {"case_id":"C-17","unit_serial":"S9","assembly_revision":4,
                                  "assembly_id":"assembly-A"}
PYTHON
```
