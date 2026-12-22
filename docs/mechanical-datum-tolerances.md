# Assembly datum tolerance reports

Etchline stores the exact native coordinate and axis direction for each named assembly datum. A nominal tolerance is a separate design-review fact: it describes the expected positioning uncertainty around that nominal coordinate. Keep it in a review sidecar instead of changing the board outline, copper rules, or fabrication coordinates.

Use the local report builder to attach explicit, source-attributed nominal tolerances to a fresh Etchline mechanical inspection. It checks that every named component exists in that inspection and retains the observed feature geometry alongside each allowance. `board/stackup` maps to the report's observed board thickness.

```json
{
  "format": 1,
  "project_revision": 12,
  "tolerances": [
    {
      "feature": "board/stackup",
      "position_tolerance_um": [100, 150, 50],
      "source": "synthetic fixture drawing F-12 rev A"
    },
    {
      "feature": "component/R1",
      "position_tolerance_um": [75, 75, 100],
      "source": "synthetic package drawing P-08 rev B"
    }
  ]
}
```

Save the mechanical inspection as `mechanical.json`, save the input above as `tolerances.json`, then build and reopen the portable report:

```sh
python3 scripts/mechanical-tolerance-report.py mechanical.json tolerances.json mechanical-tolerance-report.json
python3 -c 'import json; r=json.load(open("mechanical-tolerance-report.json")); assert r["tolerances"][1]["observed"] == json.load(open("mechanical.json"))["components"]["R1"]'
```

The sidecar is not consumed by Etchline manufacturing exports. Record the project revision beside it so reviewers can identify the board state that the nominal allowances describe. DRC and Gerber output continue to be derived only from the project; changing or round-tripping this sidecar alone leaves both unchanged. These allowances are not guaranteed ranges or evidence that an enclosure, fixture, or assembly process fits.
