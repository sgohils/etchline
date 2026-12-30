# Reliability review

These examples calculate summaries from recorded test observations. Each report
retains the population and exposure inputs used in its calculation.


## Cohort selection

Select revision 4 and profile H together. The report lists each
matching unit and its source run.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/reliability/reliability_01.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "reliability_cohort_selection",
    "reliability_cohort_selection": {"id": "reliability_01"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["filters"] == {"design_revision":4,"profile_id":"H"}
assert report["included_unit_count"] == 2
assert report["included_unit_ids"] == ["U-4H-A","U-4H-B"]
assert report["included_run_ids"] == ["run-4-H"]
PYTHON
```


## Exposure aggregation

Three intervals recorded 20 unit-hours each and completed. The report
lists the canceled 10-hour interval separately.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/reliability/reliability_02.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "reliability_exposure_intervals",
    "reliability_exposure_intervals": {"id": "reliability_02"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["eligible_unit_hours"] == 60
assert report["eligible_interval_ids"] == ["interval-A","interval-B","interval-C"]
assert report["excluded_interval_ids"] == ["interval-D"]
assert report["excluded_unit_hours"] == 10
PYTHON
```


## Failure rate estimate

This recorded campaign has one qualifying event over 50 eligible
unit-hours. The separate fixture fault does not enter the numerator.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/reliability/reliability_03.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "reliability_rate_estimate",
    "reliability_rate_estimate": {"id": "reliability_03"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["qualifying_event_count"] == 1
assert report["eligible_unit_hours"] == 50
assert report["rate_per_unit_hour"] == 0.02
assert report["qualifying_event_ids"] == ["product-event"]
assert report["excluded_event_ids"] == ["fixture-event"]
PYTHON
```


## Zero-event confidence bound

For zero events in T eligible unit-hours, the one-sided Poisson upper
bound is `-ln(1 - confidence) / T`. At 95% confidence and 100 unit-hours,
the result is approximately 0.02996 events per unit-hour.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/reliability/reliability_04.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "reliability_confidence_bound",
    "reliability_confidence_bound": {"id": "reliability_04"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["observed_events"] == 0
assert report["confidence_level_ppm"] == 950000
assert report["eligible_unit_hours"] == 100
assert report["lower_per_unit_hour"] == 0
assert abs(report["upper_per_unit_hour"] - 0.02995732273553991) < 1e-12
PYTHON
```


## Temperature strata

Keep observations from different temperatures in separate groups. Each
group reports the recorded event count and exposure for each design revision.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/reliability/reliability_05.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "reliability_stratified_comparison",
    "reliability_stratified_comparison": {"id": "reliability_05"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert set(report["strata"]) == {"temp-25C","temp-50C"}
for label, hours, counts in (("temp-25C", 50, [1,0]), ("temp-50C", 100, [2,1])):
    stratum = report["strata"][label]
    assert stratum["input_source"]["design_revision_ids"] == [3,4]
    assert [stratum["revisions"][revision]["exposure_unit_hours"] for revision in ("3","4")] == [hours,hours]
    assert [stratum["revisions"][revision]["qualifying_events"] for revision in ("3","4")] == counts
PYTHON
```
