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
