# Procurement review

These local scenarios describe recorded job requirements and supplier
assumptions. Inspect each saved revision to review its planning results.


## Scenario demand

Scenario S12 includes job A at 80 units and job B at 120 units. An
inactive option retains its authored 50 units and contributes zero.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/procurement/procurement_01.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "procurement_demand",
    "procurement_demand": {"id": "procurement_01"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["scenario_id"] == "S12"
assert report["included_job_ids"] == ["A", "B"]
assert report["demand_units"] == 200
assert report["rows"]["option"]["authored_units"] == 50
assert report["rows"]["option"]["contributed_units"] == 0
PYTHON
```
