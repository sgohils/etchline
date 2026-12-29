# Production measurement review

Record the original decimal literal and unit alongside the run and channel.
Etchline reports normalized values as integers and keeps the original reading
available for review.


## Raw reading provenance

R-01 and R-02 both have a channel named OUT. Use the run ID and channel
to find each sample after normalization.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/measurement/measurement_01.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "measurement_readings",
    "measurement_readings": {"id": "measurement_01"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["by_run"] == {"R-01":{"OUT":["sample-one"]},"R-02":{"OUT":["sample-two"]}}
assert report["readings"]["sample-one"]["canonical_value"] == 999000
second = report["readings"]["sample-two"]
assert second["input_source"] == {"run_id":"R-02","channel_id":"OUT","literal":"1002","unit":"mV"}
assert second["canonical_value"] == 1002000
PYTHON
```


## Unit conversion

Etchline compares voltage in microvolts and current in microamperes. In
this example the two source voltage units resolve to the same voltage.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/measurement/measurement_02.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "measurement_readings",
    "measurement_readings": {"id": "measurement_02"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["readings"]["volts"]["canonical_value"] == 1000000
assert report["readings"]["millivolts"]["canonical_value"] == 1000000
assert report["comparison"]["outcome"] == "equal"
assert report["comparison"]["canonical_unit"] == "uV"
assert report["readings"]["current"]["dimension"] == "current"
assert report["readings"]["current"]["canonical_unit"] == "uA"
PYTHON
```
