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


## Symptom check mapping

The reset-on-load route contains two active checks and one retired
check. Audio noise follows a separate route.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/service/service_02.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "service_symptom_review",
    "service_symptom_review": {"id": "service_02"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["symptom_id"] == "reset-on-load"
assert [check["check_id"] for check in report["selected_checks"]] == ["reset-line", "supply-sag"]
assert [check["check_id"] for check in report["retired_checks"]] == ["reset-legacy"]
assert report["selected_checks"][0]["input_source"]["tree_id"] == "service-diagnostics"
PYTHON
```


## Evidence freshness

C-18 reviews design revision 10. The saved observations have their own
design revision numbers, separate from the project revision used for inspection.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/service/service_03.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "service_evidence_freshness",
    "service_evidence_freshness": {"id": "service_03"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["case_id"] == "C-18"
assert report["design_revision"] == 10
assert report["observations"]["measurement-8"]["status"] == "historical"
assert report["observations"]["measurement-10"]["status"] == "current"
assert report["current_observation_ids"] == ["measurement-10"]
PYTHON
```


## Disposition prerequisites

Return R-9 has a recorded failure class. Its rework verification remains
pending, and the report names the prerequisite that blocks disposition.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/service/service_04.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "service_disposition_review",
    "service_disposition_review": {"id": "service_04"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["case_id"] == "R-9"
assert report["failure_class"] == "dead-output"
assert report["outcome"] == "blocked"
assert report["blocked_by"] == ["completed_rework_verification"]
assert report["predicate_sources"]["completed_rework_verification"]["verification_id"] == "rework-R9"
PYTHON
```


## Review rationale

RV-4 has confirmed recorded evidence. The review still requires a
rationale and exposes that field in the inspection report.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/service/service_05.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "service_review_decision",
    "service_review_decision": {"id": "service_05"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["decision_id"] == "RV-4"
assert report["inputs"]["evidence_confirmed"] is True
assert report["outcome"] == "pending"
assert report["pending_requirements"] == ["rationale"]
assert report["input_source"]["rationale_pointer"] == "/inputs/rationale"
assert report["inputs"]["rationale"] == ""
PYTHON
```
