# Routing intent review

Trace profiles record requested geometry for routing and review. A profile width is design intent; the measured track widths remain separate facts. A passing profile check does not claim fabrication capability, impedance, or bench behavior.

This local example starts from the LED connectivity fixture, adds one routed segment and a 0.35 mm profile, then revises the profile to 0.40 mm without changing the track. The rules report identifies the change as profile metadata only and retains the segment's measured 0.30 mm width.

```sh etchline-verify
cat > profile-v1.json <<'JSON'
[
  {"op":"net_class","name":"timing","revision":1,"trace_width":0.25,"clearance":0.2,"via_land":0.6,"via_drill":0.3,
   "trace_profile":{"revision":1,"layer":"top","trace_width_mm":0.35,"tolerance_mm":0.05,"permissible_layers":["top"]}},
  {"op":"assign_net_class","net":"LED","class":"timing"},
  {"op":"track","id":"T1","net":"LED","side":"top","from":[10,7],"to":[14,7],"width":0.3}
]
JSON
cat > profile-v2.json <<'JSON'
[{"op":"net_class","name":"timing","revision":2,"trace_width":0.25,"clearance":0.2,"via_land":0.6,"via_drill":0.3,
  "trace_profile":{"revision":2,"layer":"top","trace_width_mm":0.4,"tolerance_mm":0.05,"permissible_layers":["top"]}}]
JSON
cat > rules-request.json <<'JSON'
{"view":"rules","revision":3,"against":2,"rule_trace":"T1"}
JSON
etchline apply board.etch 0 "$ETCHLINE_FIXTURES/led.json"
etchline apply board.etch 1 profile-v1.json
etchline apply board.etch 2 profile-v2.json
etchline inspect board.etch --request rules-request.json > inspection.json
python3 - <<'PY'
import json
from pathlib import Path

reply = json.loads(Path("inspection.json").read_text())
report = json.loads(Path(reply["report"]).read_text())
diff = report["trace_profile_revision_diff"]
assert [row["track_id"] for row in diff["metadata_only_tracks"]] == ["T1"]
assert diff["changed_measurement_tracks"] == []
segment = report["regional_trace_segments"][0]
assert segment["actual_trace_width_um"] == 300
assert segment["profile_target_width_um"] == 400
print("Profile-only revision: T1 remains 300 um; target is 400 um.")
PY
```

The comparison is revision-scoped and local to the saved geometry and stated profile. Review the measured intervals, unresolved violations, stackup, and manufacturing requirements separately before making downstream decisions.
