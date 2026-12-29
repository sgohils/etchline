# Calibration review

A fixture profile records the fixture, channel, signed raw reading, and selected
correction. Etchline stores readings and correction offsets in integer microvolts.
To compare two calibrations, keep the CH2 input constant and select a different
profile in a new revision.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/calibration/calibration_01.json" <<'PYTHON'
import json
import sys
from pathlib import Path

record = json.loads(Path(sys.argv[1]).read_text())["edit"]
for profile, revision in (("CAL-A", 1), ("CAL-B", 2)):
    record["record"]["profile_id"] = profile
    Path(f"cal-{revision}.json").write_text(json.dumps([record]))
    Path(f"inspect-{revision}.json").write_text(json.dumps({
        "revision": revision,
        "view": "calibration_profile",
        "calibration_profile": {"id": "calibration_01"},
    }))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 cal-1.json
"${ETCHLINE:-etchline}" apply calibration.etch 1 cal-2.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request inspect-1.json > report-1.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request inspect-2.json > report-2.json
python3 - <<'PYTHON'
import json
from pathlib import Path

for revision, profile, corrected in ((1, "CAL-A", 1002000), (2, "CAL-B", 1005000)):
    report = json.loads(Path(f"report-{revision}.json").read_text())
    assert report["source"]["revision"] == revision
    assert report["input_source"] == {"fixture_id":"F-17","channel_id":"CH2","profile_id":profile}
    assert report["raw_uv"] == 1000000
    assert report["corrected_uv"] == corrected
PYTHON
```


## Reference point correction

The correction is the reference voltage minus the measured voltage. A
1.000 V reference that reads 0.996 V gives a +4000 µV correction.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/calibration/calibration_02.json" <<'PYTHON'
import json
import sys
from pathlib import Path

record = json.loads(Path(sys.argv[1]).read_text())["edit"]
Path("reference-edit.json").write_text(json.dumps([record]))
Path("reference-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "calibration_reference",
    "calibration_reference": {"id": "calibration_02"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply reference.etch 0 reference-edit.json
"${ETCHLINE:-etchline}" inspect reference.etch --request reference-inspect.json > reference-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("reference-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["input_source"]["reference_id"] == "REF-2"
assert report["inputs"]["measured_voltage_uv"] == 996000
assert report["correction_uv"] == 4000
assert report["corrected_uv"] == 1000000
PYTHON
```


## Range uncertainty

For independent standard uncertainties, Etchline takes the square root of
the sum of the squared contributions. The example rounds the result to one
microvolt, which is 0.001 mV.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/calibration/calibration_03.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "calibration_uncertainty",
    "calibration_uncertainty": {"id": "calibration_03"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["input_source"] == {"range_id":"R-MV","contributors":["meter","reference"]}
assert report["precision_uv"] == 1
assert report["combined_standard_uncertainty_uv"] == 3606
PYTHON
```


## Fixture channel mapping

Fixture FIX-B associates its channel identifiers with electrical pads on
the board. This example selects CH2 and inspects its mapped endpoint.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/calibration/calibration_04.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "calibration_channel_mapping",
    "calibration_channel_mapping": {"id": "calibration_04"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["input_source"] == {"fixture_id":"FIX-B","channel_id":"CH2","endpoint_id":"U3.4"}
assert report["endpoint_id"] == "U3.4"
assert report["inputs"]["channels"]["CH1"]["endpoint_id"] == "U1.2"
PYTHON
```


## Calibration temperature range

Use the range of the calibration to check whether it applies at the
recorded temperature. The example has a 10–40 °C range for CH2.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/calibration/calibration_05.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "calibration_applicability",
    "calibration_applicability": {"id": "calibration_05"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["input_source"]["range_id"] == "CH2-ambient"
assert report["runs"]["hot-run"] == {
    "temperature_millicelsius": 45000, "can_evaluate": False, "outcome": "outside_range",
}
assert report["runs"]["nominal-run"] == {
    "temperature_millicelsius": 25000, "can_evaluate": True, "outcome": "within_range",
}
PYTHON
```
