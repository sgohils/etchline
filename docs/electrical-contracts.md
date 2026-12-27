# Review hierarchical electrical contracts

Use a contract to name required ports on a sheet template and identify expected
logical pins on those ports. Instantiation gives each contract port a qualified
path. After projecting the schematic, the report compares its expected board
nets with the assignments saved in the selected revision.

The example uses a synthetic two-pin swap. It checks both the saved report for
the swapped revision and the clean report after reconnecting the correct pads.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/intent/documented_flow.json" <<'PYTHON'
import json
from pathlib import Path
import sys

scenario = json.loads(Path(sys.argv[1]).read_text())
for step, edits in scenario.items():
    Path(step + ".json").write_text(json.dumps(edits))
PYTHON
etchline apply circuit.etch 0 start.json
etchline apply circuit.etch 1 swap.json
etchline inspect circuit.etch 2 --electrical-contracts
etchline export circuit.etch 2 review --electrical-contracts
etchline apply circuit.etch 2 restore.json
etchline export circuit.etch 3 review --electrical-contracts
python3 - <<'PYTHON'
import json
from pathlib import Path

reports = Path("review")
before = json.loads((reports / "electrical-contracts-r2.json").read_text())
after = json.loads((reports / "electrical-contracts-r3.json").read_text())
assert before["revision"] == 2 and after["revision"] == 3
assert len(before["finding_index"]) == 1
bad = before["finding_index"][0]["finding"]
assert bad["kind"] == "board_net_mismatch"
assert bad["schematic_path"] == "root/unit/J1.POS"
assert bad["board_path"] == "J1.POS"
assert bad["actual_board_net"] == "return"
assert bad["expected_board_net"] == "sheet-net-1"
assert after["finding_index"] == []
assert after["board_paths"]["J1.POS"][0]["actual_board_net"] == "sheet-net-1"
PYTHON
```

For offline review, run `etchline export circuit.etch 2 review
--electrical-contract-evidence`. The archive contains the source revision
identity, the selected native board snapshot, and the connectivity report.
Reopen the snapshot at revision 0 to reproduce the findings and use the
manifest to identify the original revision.
