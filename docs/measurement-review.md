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


## Presentation rounding

A presentation rule selects one reading, an increment in that reading's
unit, and a rounding mode. Half-up rounds ties away from zero. Half-even
chooses the even increment at a tie.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/measurement/measurement_03.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "measurement_readings",
    "measurement_readings": {"id": "measurement_03"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["readings"]["source"]["canonical_value"] == 1234500
assert report["presentation"]["input_source"]["literal"] == "1.2345"
assert report["presentation"]["increment_literal"] == "0.001"
assert report["presentation"]["rounding_mode"] == "half_up"
assert report["presentation"]["display_literal"] == "1.235"
assert report["presentation"]["unit"] == "V"
PYTHON
```


## Measurement key resolution

Two source runs can use different names for the same board endpoint.
The report keeps each original name and its run ID.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/measurement/measurement_04.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "measurement_keys",
    "measurement_keys": {"id": "measurement_04"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["by_endpoint"] == {"U1.VOUT":["OUT_V","vout_1"]}
assert report["keys"]["OUT_V"] == {"input_name":"OUT_V","run_id":"R-01","canonical_endpoint":"U1.VOUT"}
assert report["keys"]["vout_1"] == {"input_name":"vout_1","run_id":"R-02","canonical_endpoint":"U1.VOUT"}
PYTHON
```


## Batch consistency

Etchline checks each batch by run, channel, and timestamp. Readings
that disagree on the same key are reported together with their sample IDs.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/measurement/measurement_05.json" <<'PYTHON'
import json
import sys
from pathlib import Path

fixture = json.loads(Path(sys.argv[1]).read_text())
Path("calibration-edit.json").write_text(json.dumps(fixture.get("initial", []) + [fixture["edit"]]))
Path("calibration-inspect.json").write_text(json.dumps({
    "revision": 1,
    "view": "measurement_batch",
    "measurement_batch": {"id": "measurement_05"},
}))
PYTHON
"${ETCHLINE:-etchline}" apply calibration.etch 0 calibration-edit.json
"${ETCHLINE:-etchline}" inspect calibration.etch --request calibration-inspect.json > calibration-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("calibration-report.json").read_text())
assert report["source"]["revision"] == 1
assert report["batch_id"] == "B-13"
assert len(report["findings"]) == 1
finding = report["findings"][0]
assert finding["kind"] == "conflicting_key"
assert finding["key"] == {"run_id":"R-13","channel_id":"OUT","sample_time_us":15000}
assert finding["sample_ids"] == ["sample-70","sample-71"]
PYTHON
```
