# Assembly datum tolerance records

Etchline stores the exact native coordinate and axis direction for each named assembly datum. A nominal tolerance is a separate design-review fact: it describes the expected positioning uncertainty around that nominal coordinate. Keep it in a review sidecar instead of changing the board outline, copper rules, or fabrication coordinates.

This example records a fixture datum at the same exact native coordinate as the board's `jig` datum. The `position_tolerance_um` field is a symmetric nominal review allowance, not an Etchline DRC limit or a measured capability claim.

```json
{
  "format": 1,
  "project_revision": 12,
  "datum": "jig",
  "native_origin_um": [4000, 2000],
  "x_axis_deg": 90,
  "position_tolerance_um": [100, 150],
  "source": "synthetic fixture drawing F-12 rev A"
}
```

Round-trip the record with a JSON tool and compare the native datum against `etchline inspect PROJECT --view assembly`. A small Python check can enforce the relationship without editing the project:

```sh
python3 - <<'PY'
import json
from pathlib import Path

record = json.loads(Path("jig-datum-review.json").read_text())
round_trip = json.loads(json.dumps(record, sort_keys=True))
assert round_trip == record
assert round_trip["native_origin_um"] == [4000, 2000]
assert round_trip["position_tolerance_um"] == [100, 150]
assert round_trip["x_axis_deg"] == 90
PY
```

The sidecar is not consumed by Etchline manufacturing exports. Record the project revision beside it so reviewers can tell which board state the nominal allowance accompanies. DRC and Gerber output continue to be derived only from the project; changing or round-tripping this sidecar alone leaves both unchanged. Do not interpret the nominal allowance as a guaranteed range or as evidence that an enclosure, fixture, or assembly process fits.
