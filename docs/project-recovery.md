# Rehearse project recovery

Run this drill from the repository root with `etchline` on your `PATH`. It uses a fresh directory and the checked-in LED board fixture. Keep the directory until you have compared the source and restored histories.

```sh
DRILL_DIR="$(mktemp -d)"
PROJECT="$DRILL_DIR/led.etch"
RESTORED="$DRILL_DIR/restored.etch"
ARTIFACT_DIR="$DRILL_DIR/artifacts"

cat > "$DRILL_DIR/first-edit.json" <<'JSON'
[{"op":"outline","min":[0,0],"max":[26,18]}]
JSON
cat > "$DRILL_DIR/divergent-edit.json" <<'JSON'
[{"op":"outline","min":[0,0],"max":[28,18]}]
JSON

etchline apply "$PROJECT" 0 fixtures/led.json
etchline tx "$PROJECT" checkpoint 1 led-baseline
etchline apply "$PROJECT" 1 "$DRILL_DIR/first-edit.json"
etchline tx "$PROJECT" undo 2
etchline apply "$PROJECT" 3 "$DRILL_DIR/divergent-edit.json"
```

The head is revision 4. Revision 2 retains the first edit, revision 3 contains the board restored by undo, and revision 4 branches from revision 3. The `led-baseline` checkpoint still points to revision 1.

```sh
etchline tx "$PROJECT" backup "$ARTIFACT_DIR"
BACKUP="$ARTIFACT_DIR/backup-r4.zip"
etchline tx "$PROJECT" verify-backup "$BACKUP"
etchline tx "$RESTORED" restore-backup "$BACKUP"

etchline tx "$PROJECT" history > "$DRILL_DIR/before.json"
etchline tx "$RESTORED" history > "$DRILL_DIR/after.json"
diff -u "$DRILL_DIR/before.json" "$DRILL_DIR/after.json"
```

Verification reports `"verified":true`. The restore creates a new project path and refuses an occupied destination. An empty diff confirms that the head, checkpoint, and branches survived the restore.

The backup contains the saved project and its revision history. Back up external catalogs and their model assets separately. The bundled checksum detects changes to the project member relative to the manifest. It does not establish the origin of the archive.

## Rehearse a change request dependency cycle

Run this in an empty directory. The example creates a synthetic project with
three change requests on one board. It saves their prerequisite links in
revision 1, then checks the approval decision and the evidence archive.

```sh etchline-verify
etchline tx dependency-demo.etch checkpoint 0 demo
python3 - <<'PYTHON'
from copy import deepcopy
import json
from pathlib import Path

path = Path("dependency-demo.etch")
project = json.loads(path.read_text())
board = deepcopy(project["revisions"][0]["board"])
requests = [
    {"board_id": "controller", "request_key": key}
    for key in ("A", "B", "C")
]
board["change_request_identities"] = requests
board["change_request_dependencies"] = [
    {"owner": requests[index], "prerequisites": [requests[(index + 1) % 3]]}
    for index in range(3)
]
project["revisions"].append({"parent": 0, "board": board})
project["head"] = 1
project["format"] = 50
path.write_text(json.dumps(project))
PYTHON
etchline tx dependency-demo.etch eco-dependencies 1 eco-evidence.zip > approval.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("approval.json").read_text())
assert report["revision"] == 1
assert report["approval_allowed"] is False
assert [entry["request_key"] for entry in report["blocked_requests"]] == ["A", "B", "C"]
with ZipFile("eco-evidence.zip") as archive:
    outcome = json.loads(archive.read("approval-outcome.json"))
    inputs = json.loads(archive.read("dependency-inputs.json"))
    assert outcome == report
    assert inputs["revision"] == report["revision"]
    assert len(inputs["dependencies"]) == 3
PYTHON
```

The report explains why the cycle blocks approval. To resolve the cycle,
remove or change a prerequisite in a later revision, then rerun
`eco-dependencies` for that revision. Keep the earlier archive if you need to
review the original decision.

## Rehearse retiring a baseline

Use an empty directory. This synthetic project records a frozen assembly BOM
and an active change request that still depends on it. The retirement report
explains the hold, and the evidence archive keeps a copy of the original BOM.

```sh etchline-verify
etchline tx retirement-demo.etch checkpoint 0 demo
etchline tx retirement-demo.etch snapshot-identity 0 > source.json
python3 - <<'PYTHON'
from copy import deepcopy
import json
from pathlib import Path

path = Path("retirement-demo.etch")
project = json.loads(path.read_text())
source = json.loads(Path("source.json").read_text())
board = deepcopy(project["revisions"][0]["board"])
request = {"board_id": "controller", "request_key": "R7"}
board["frozen_assembly_snapshots"] = [{
    "baseline_id": "pilot",
    "source_revision": source["revision"],
    "source_snapshot_sha256": source["snapshot_id"],
    "bom_csv": "part,library_revision,package,mounting,quantity,references",
}]
board["change_request_identities"] = [request]
board["baseline_retirements"] = [{
    "baseline_id": "pilot",
    "reason": "The production assembly baseline is ready.",
    "active_requests": [request],
}]
project["revisions"].append({"parent": 0, "board": board})
project["head"] = 1
project["format"] = 55
path.write_text(json.dumps(project))
PYTHON
etchline tx retirement-demo.etch baseline-retirement 1 pilot retirement.zip > retirement.json
etchline tx retirement-demo.etch baseline-assembly 1 pilot > assembly.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

outcome = json.loads(Path("retirement.json").read_text())
assembly = json.loads(Path("assembly.json").read_text())
assert outcome["status"] == "retained_for_active_requests"
assert outcome["retirement"]["active_requests"][0]["request_key"] == "R7"
assert assembly["outcome"] == "found"
with ZipFile("retirement.zip") as archive:
    assert json.loads(archive.read("retirement-outcome.json")) == outcome
    assert archive.read("bom.csv").decode() == assembly["assembly"]["bom_csv"]
PYTHON
```

Once no active request depends on the baseline, the retirement report changes
to `retirement_allowed`. Historical BOMs remain available for review.

## Rehearse replaying a schematic resolution

Run this in an empty directory. The synthetic fixture records a decision to
rename R1 to R9. It checks the decision against its reviewed ancestor, then
tries the same decision against a different ancestor.

```sh etchline-verify
cat > place.json <<'JSON'
[{"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"}]
JSON
cat > rename.json <<'JSON'
[{"op":"rename_component_reference","from":"R1","to":"R9"}]
JSON
etchline apply merge-demo.etch 0 place.json
etchline apply merge-demo.etch 1 rename.json
etchline tx merge-demo.etch undo 2
etchline tx merge-demo.etch snapshot-identity 1 > ancestor.json
python3 - <<'PYTHON'
from copy import deepcopy
import json
from pathlib import Path

path = Path("merge-demo.etch")
project = json.loads(path.read_text())
ancestor = json.loads(Path("ancestor.json").read_text())
project["revisions"][3]["parent"] = 1
board = deepcopy(project["revisions"][3]["board"])
board["symbol_rename_matches"] = [{
    "match_id": "resistor",
    "ancestor_revision": 1,
    "left_revision": 2,
    "right_revision": 3,
    "ancestor_reference": "R1",
    "left_reference": "R9",
    "right_reference": "R1",
}]
board["symbol_resolution_replays"] = [{
    "decision_id": "approved-rename",
    "match_id": "resistor",
    "ancestor_revision": ancestor["revision"],
    "ancestor_snapshot_sha256": ancestor["snapshot_id"],
    "selected_reference": "R9",
    "reviewer": "Example reviewer",
}]
project["revisions"].append({"parent": 3, "board": board})
project["head"] = 4
project["format"] = 60
path.write_text(json.dumps(project))
PYTHON
etchline tx merge-demo.etch merge-replay 4 approved-rename 1 > reviewed.json
etchline tx merge-demo.etch merge-replay 4 approved-rename 0 stale.zip > stale.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

reviewed = json.loads(Path("reviewed.json").read_text())
stale = json.loads(Path("stale.json").read_text())
assert reviewed["status"] == "replayable"
assert reviewed["replay_reference"] == "R9"
assert stale["status"] == "stale_ancestor"
assert stale["replay_reference"] is None
with ZipFile("stale.zip") as archive:
    assert json.loads(archive.read("replay-outcome.json")) == stale
PYTHON
```

A stale decision needs review against the new ancestor. The report explains
the difference and leaves the saved project unchanged.

## Rehearse a layout lock conflict

Run this in an empty directory. The example makes two branches from a saved
layout. One locks R1 in its original pose and the other rotates R1. The
report identifies both changes and explains why the rotation is blocked.

```sh etchline-verify
cat > place.json <<'JSON'
[{"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"}]
JSON
cat > lock.json <<'JSON'
[{"op":"set_component_lock","id":"R1","locked":true}]
JSON
cat > rotate.json <<'JSON'
[{"op":"move_component","id":"R1","at":[5,5],"rotation":90,"side":"top"}]
JSON
etchline apply layout-demo.etch 0 place.json
etchline apply layout-demo.etch 1 lock.json
etchline tx layout-demo.etch undo 2
etchline apply layout-demo.etch 3 rotate.json
python3 - <<'PYTHON'
import json
from pathlib import Path

path = Path("layout-demo.etch")
project = json.loads(path.read_text())
project["revisions"][3]["parent"] = 1
project["revisions"][4]["board"]["layout_lock_matches"] = [{
    "match_id": "rotation-review",
    "reference": "R1",
    "ancestor_revision": 1,
    "left_revision": 2,
    "right_revision": 4,
}]
project["format"] = 65
path.write_text(json.dumps(project))
PYTHON
etchline tx layout-demo.etch layout-lock 4 rotation-review lock-evidence.zip > lock-review.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("lock-review.json").read_text())
assert report["outcome"] == "rotation_blocked_by_lock"
assert report["left"]["locked"] is True
assert report["right"]["rotation_mdeg"] == 90000
assert report["blocking_changes"] == [{"lock_branch": "left", "rotation_branch": "right"}]
with ZipFile("lock-evidence.zip") as archive:
    assert json.loads(archive.read("lock-outcome.json")) == report
PYTHON
```

The command reports the conflict without changing either branch. Review the lock
with the owner before deciding how to reconcile the footprint pose.

## Rehearse approval on a copied design

Run this in an empty directory. The example creates a synthetic package with
one recorded approval, then exports a fresh design copy. The new project
keeps the assigned reviewer and review requirement. The recorded vote belongs
to the source project.

```sh etchline-verify
etchline tx approval-demo.etch checkpoint 0 demo
python3 - <<'PYTHON'
from copy import deepcopy
import json
from pathlib import Path

path = Path("approval-demo.etch")
project = json.loads(path.read_text())
board = deepcopy(project["revisions"][0]["board"])
board["reviewer_assignments"] = [{
    "package_id": "pilot", "reviewer_id": "example-reviewer", "disciplines": ["electrical"],
}]
board["approval_quorums"] = [{
    "package_id": "pilot", "required": {"electrical": 1},
    "approvals": [{"discipline": "electrical", "reviewer_id": "example-reviewer"}],
}]
project["revisions"].append({"parent": 0, "board": board})
project["head"] = 1
project["format"] = 67
path.write_text(json.dumps(project))
PYTHON
etchline tx approval-demo.etch snapshot-identity 1 > source.json
python3 - <<'PYTHON'
from copy import deepcopy
import json
from pathlib import Path

path = Path("approval-demo.etch")
project = json.loads(path.read_text())
source = json.loads(Path("source.json").read_text())
board = deepcopy(project["revisions"][1]["board"])
board["approval_transfers"] = [{
    "transfer_id": "pilot-copy", "package_id": "pilot",
    "source_revision": source["revision"], "source_snapshot_sha256": source["snapshot_id"],
}]
project["revisions"].append({"parent": 1, "board": board})
project["head"] = 2
project["format"] = 70
path.write_text(json.dumps(project))
PYTHON
etchline tx approval-demo.etch approval-transfer 2 pilot-copy approval-copy.zip > transfer.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("transfer.json").read_text())
assert report["outcome"] == "fresh_approval_required"
assert report["source"]["satisfied"] is True
assert report["copied"]["pending_disciplines"] == ["electrical"]
with ZipFile("approval-copy.zip") as archive:
    assert json.loads(archive.read("transfer-evidence.json")) == report
    copied = json.loads(archive.read("design.etch"))
    assert copied["head"] == 0
    assert copied["revisions"][0]["board"]["approval_quorums"][0]["approvals"] == []
    archive.extract("design.etch", "offline")
PYTHON
etchline tx offline/design.etch approval-reviewers 0 pilot
```

The archive identifies the exact source revision and includes the copied
project, which can be opened independently. Request new review on the copy
using its recorded assignments.

## Rehearse a pinned block update

Run this in an empty directory. The example pins a divider at library revision 7
with a 10,000 ohm default. It then changes the source template to 22,000 ohms and
checks that the pinned definition retains the original value.

```sh etchline-verify
cat > define.json <<'JSON'
[
  {"op":"define_sheet_template","id":"divider","name":"Divider"},
  {"op":"set_sheet_template_parameters","id":"divider","parameters":{"resistance":{"unit":"ohm","default":10000}}},
  {"op":"pin_block_version","id":"divider-v7","template":"divider","library_revision":7,"instance":"root/pinned"}
]
JSON
cat > update.json <<'JSON'
[
  {"op":"set_sheet_template_parameters","id":"divider","parameters":{"resistance":{"unit":"ohm","default":22000}}}
]
JSON
etchline apply block-demo.etch 0 define.json
etchline tx block-demo.etch block-version 1 divider-v7 > initial.json
etchline apply block-demo.etch 1 update.json
etchline tx block-demo.etch block-version 2 divider-v7 block-evidence.zip > current.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

before = json.loads(Path("initial.json").read_text())
after = json.loads(Path("current.json").read_text())
assert before["captured_templates"] == after["captured_templates"]
assert after["pin"]["library_revision"] == 7
captured = after["captured_templates"][after["pin"]["captured_template"]]
assert captured["parameters"]["resistance"] == {"unit": "ohm", "default": 10000}
project = json.loads(Path("block-demo.etch").read_text())
source = project["revisions"][2]["board"]["schematic"]["templates"]["divider"]
assert source["parameters"]["resistance"]["default"] == 22000
with ZipFile("block-evidence.zip") as archive:
    assert json.loads(archive.read("captured-definitions.json")) == after
PYTHON
```

The ZIP identifies the selected project revision and contains the captured
template graph. Keep it with the design record if the pinned definition needs
later review.

## Rehearse a failed block upgrade batch

Run this in an empty directory. The third child has a connected input with no
migration to the new port. The batch preview shows where the upgrade fails.
Applying the batch fails and preserves all three original copies.

```sh etchline-verify
python3 - <<'PYTHON'
import json
from pathlib import Path

children = ["first", "second", "third"]
edits = [
    {"op":"define_sheet_template","id":"host","name":"Host",
     "ports":[{"name":"FEED","net":"power","direction":"input"}]},
    {"op":"define_sheet_template","id":"cell-v1","name":"Cell v1",
     "ports":[{"name":"VIN","net":"old-input","direction":"input"}]},
    {"op":"define_sheet_template","id":"cell-v2","name":"Cell v2",
     "ports":[{"name":"VCC","net":"new-input","direction":"input"}]},
    {"op":"set_sheet_template_children","id":"host",
     "children":[{"name":child,"template":"cell-v1"} for child in children]},
    {"op":"set_sheet_template_bindings","id":"host",
     "bindings":[{"child":child,"port":"VIN","parent_net":"power"} for child in children]},
    {"op":"instantiate_sheet_template","path":"root/assembly","template":"host"},
]
for child in children:
    edits.append({"op":"set_block_port_migration","id":child,"migration":{
        "parent_template":"host","child":child,"source_template":"cell-v1",
        "target_template":"cell-v2","port_map":{} if child == "third" else {"VIN":"VCC"},
    }})
edits.append({"op":"set_block_upgrade_batch","id":"upgrade-all","migrations":children})
Path("setup.json").write_text(json.dumps(edits))
Path("upgrade.json").write_text(json.dumps([{"op":"apply_block_upgrade_batch","id":"upgrade-all"}]))
PYTHON
etchline apply upgrade-demo.etch 0 setup.json
cp upgrade-demo.etch original.etch
etchline tx upgrade-demo.etch block-upgrade-batch 1 upgrade-all rollback-evidence.zip > preview.json
if etchline apply upgrade-demo.etch 1 upgrade.json > rejected.json 2> rejected.log; then
    exit 1
fi
cmp original.etch upgrade-demo.etch
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

preview = json.loads(Path("preview.json").read_text())
assert preview["outcome"] == "rolled_back"
assert preview["prepared_on_copy"] == ["first", "second"]
assert preview["failed_migration"] == "third"
assert preview["persisted"] is False
project = json.loads(Path("upgrade-demo.etch").read_text())
children = project["revisions"][1]["board"]["schematic"]["templates"]["host"]["children"]
assert children == {"first":"cell-v1","second":"cell-v1","third":"cell-v1"}
with ZipFile("rollback-evidence.zip") as archive:
    assert json.loads(archive.read("upgrade-outcome.json")) == preview
PYTHON
```

The archive identifies the unchanged project revision and records the rejected
step. Correct the missing port mapping before retrying the batch.

## Export two aliases for the same bus bit

In an empty directory, define a descending bus and point both names at bit 7.
The evidence archive identifies the source revision and groups the aliases by
bus range and bit index.

```sh etchline-verify
cat > bus-edits.json <<'JSON'
[
  {"op":"define_bus_range","id":"data","prefix":"D","first":7,"last":0},
  {"op":"define_bus_bit_alias","id":"strobe","target":{"range":"data","index":7}},
  {"op":"define_bus_bit_alias","id":"sample","target":{"range":"data","index":7}}
]
JSON
etchline apply alias-demo.etch 0 bus-edits.json
etchline tx alias-demo.etch bus-aliases 1 aliases.zip > aliases.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("aliases.json").read_text())
assert report == {"revision": 1, "bits": [
    {"range": "data", "index": 7, "member": "D7",
     "aliases": ["sample", "strobe"], "outcome": "resolved"}
]}
with ZipFile("aliases.zip") as archive:
    assert json.loads(archive.read("bus-alias-source.json"))["revision"] == 1
    assert json.loads(archive.read("bus-alias-outcome.json")) == report
PYTHON
```

## Review a package migration with a missing ball

The old footprint has ball A1 and the replacement has only B1. Keep A1 in the
proposed mapping to see which signal requires reassignment, then open the
evidence archive to recover the source revision.

```sh etchline-verify
cat > package-edits.json <<'JSON'
[
  {"op":"footprint","id":"OLD","revision":1,"description":"Old package","source":"Example",
   "pads":{"A1":{"at":[0,0],"diameter":1}}},
  {"op":"footprint","id":"NEW","revision":1,"description":"New package","source":"Example",
   "pads":{"B1":{"at":[0,0],"diameter":1}}},
  {"op":"set_pin_package_migration","device":"FPGA1","id":"updated",
   "migration":{"source":{"part":"OLD","library_revision":1},
                "target":{"part":"NEW","library_revision":1},"balls":{"A1":"A1"}}}
]
JSON
etchline apply package-demo.etch 0 package-edits.json
etchline tx package-demo.etch pin-package-migration 1 FPGA1 updated pinplan.zip > pinplan.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("pinplan.json").read_text())
assert report["outcome"] == "reassignment_required"
assert report["mappings"] == [
    {"source_ball": "A1", "target_ball": "A1", "outcome": "missing_target_ball"}
]
with ZipFile("pinplan.zip") as evidence:
    assert json.loads(evidence.read("pinplan-source.json"))["revision"] == report["revision"] == 1
    assert json.loads(evidence.read("pinplan-outcome.json")) == report
PYTHON
```

## Review a moved firmware interrupt

Record the GPIO map before and after moving the interrupt. Use a named
comparison to identify both input revisions and export the review.

```sh etchline-verify
cat > old.json <<'JSON'
[{"op":"set_firmware_gpio_map","id":"control",
  "map":{"device":"MCU1","signals":{"irq":"A1","standby":"C7"}}}]
JSON
cat > new.json <<'JSON'
[{"op":"set_firmware_gpio_map","id":"control",
  "map":{"device":"MCU1","signals":{"irq":"B2","standby":"C7"}}}]
JSON
cat > review.json <<'JSON'
[{"op":"set_firmware_map_comparison","id":"interrupt-review",
  "comparison":{"map_id":"control","from_revision":1,"to_revision":2}}]
JSON
etchline apply firmware-demo.etch 0 old.json
etchline apply firmware-demo.etch 1 new.json
etchline apply firmware-demo.etch 2 review.json
etchline tx firmware-demo.etch firmware-map-comparison 3 interrupt-review firmware.zip > comparison.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("comparison.json").read_text())
assert report["outcome"] == "changed"
assert report["changes"] == [{"signal": "irq", "old_pin": "A1", "new_pin": "B2"}]
with ZipFile("firmware.zip") as evidence:
    inputs = json.loads(evidence.read("firmware-inputs.json"))
    assert (inputs["from"]["revision"], inputs["to"]["revision"]) == (1, 2)
    assert json.loads(evidence.read("firmware-outcome.json")) == report
PYTHON
```

## Review a brownout recovery

In an empty directory, model a 50 µs dip followed by 300 µs above the threshold.
This authored sequence requires the controlling rail to stay stable for 5 ms.
The report shows the reset state at the end of the observed recovery.

```sh etchline-verify
cat > brownout.json <<'JSON'
[
  {"op":"set_rail_enable_dependencies","id":"boot","enable_dependencies":{"core":[]}},
  {"op":"set_rail_settling_intervals","id":"boot","settling_us":{"core":5000}},
  {"op":"set_reset_release","sequence_id":"boot","reset":"rst-n",
   "release":{"rail":"core","release_us":5000}},
  {"op":"set_brownout_case","sequence_id":"boot","id":"short",
   "case":{"reset":"rst-n","dip_us":50,"recovery_us":300}}
]
JSON
etchline apply power-demo.etch 0 brownout.json
etchline tx power-demo.etch power-brownout 1 boot short brownout.zip > outcome.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("outcome.json").read_text())
assert report["outcome"] == "reset_asserted"
assert report["remaining_us"] == 4700
assert report["transitions"] == [{"time_us": 0, "reset": "asserted"}]
with ZipFile("brownout.zip") as archive:
    assert json.loads(archive.read("brownout-source.json"))["revision"] == 1
    assert json.loads(archive.read("brownout-outcome.json")) == report
PYTHON
```

## Check supply headroom at a 101 mA load

Record the load current and supply rating in microamps. The report compares
the peak draw of the selected group against the saved rating.

```sh etchline-verify
cat > budget-edits.json <<'JSON'
[
  {"op":"set_power_operating_mode","budget_id":"main","mode_id":"active",
   "mode":{"currents_ua":{"load":101000}}},
  {"op":"set_power_load_group","budget_id":"main","id":"peak",
   "group":{"simultaneous_modes":["active"],"exclusive_modes":[]}},
  {"op":"set_power_supply_limit","budget_id":"main","id":"source",
   "supply":{"group_id":"peak","limit_ua":100000}}
]
JSON
etchline apply headroom-demo.etch 0 budget-edits.json
etchline tx headroom-demo.etch power-headroom 1 main source headroom.zip > outcome.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("outcome.json").read_text())
assert report["outcome"] == "exceeds_rating"
assert (report["peak_ua"], report["supply"]["limit_ua"], report["shortfall_ua"]) == (101000, 100000, 1000)
with ZipFile("headroom.zip") as evidence:
    assert json.loads(evidence.read("power-budget-source.json"))["revision"] == 1
    assert json.loads(evidence.read("power-budget-outcome.json")) == report
PYTHON
```

## Compare two battery idle draws

In an empty directory, enter the battery capacity and two constant idle
currents. The report applies the example's 80% usable-capacity fraction and
compares estimated whole seconds of operation.

```sh etchline-verify
cat > battery-edits.json <<'JSON'
[
  {"op":"set_battery_capacity","id":"main","capacity":{
    "nominal_capacity_uah":2000000,"nominal_voltage_mv":3700,"derating_ppm":800000}},
  {"op":"set_battery_runtime_scenario","battery_id":"main","id":"idle",
   "scenario":{"baseline_idle_ua":10000,"comparison_idle_ua":20000}}
]
JSON
etchline apply battery-demo.etch 0 battery-edits.json
etchline tx battery-demo.etch battery-runtime 1 main idle battery.zip > runtime.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("runtime.json").read_text())
assert report["outcome"] == "shorter"
assert report["baseline"]["runtime_seconds"] == 576000
assert report["comparison"]["runtime_seconds"] == 288000
with ZipFile("battery.zip") as evidence:
    assert json.loads(evidence.read("battery-runtime-source.json"))["revision"] == 1
    assert json.loads(evidence.read("battery-runtime-outcome.json")) == report
PYTHON
```

## Find a floating island in a DC network

The example has a branch with a prescribed supply voltage and an independent
branch between A and B. The review reports connectivity and prescribed source
potentials. Its floating nodes have null voltage values.

```sh etchline-verify
cat > dc-edits.json <<'JSON'
[
  {"op":"set_dc_copper_branch","network_id":"source","id":"feed","branch":{
    "from":"supply","to":"load","length_um":10000,"width_um":1000,
    "thickness_um":20,"resistivity_nano_ohm_m":20}},
  {"op":"set_dc_copper_branch","network_id":"source","id":"island","branch":{
    "from":"A","to":"B","length_um":10000,"width_um":1000,
    "thickness_um":20,"resistivity_nano_ohm_m":20}},
  {"op":"set_dc_island_study","network_id":"source","id":"review",
   "study":{"source_potentials_uv":{"supply":3300000}}}
]
JSON
etchline apply dc-demo.etch 0 dc-edits.json
etchline tx dc-demo.etch dc-island-study 1 source review islands.zip > outcome.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("outcome.json").read_text())
assert report["floating_count"] == 1
floating = next(component for component in report["components"] if component["outcome"] == "floating")
assert floating["node_voltages_uv"] == {"A": None, "B": None}
with ZipFile("islands.zip") as evidence:
    assert json.loads(evidence.read("dc-island-source.json"))["revision"] == 1
    assert json.loads(evidence.read("dc-island-outcome.json")) == report
PYTHON
```

## Review DC current balance at a source

Model a 1 V source, a fixed 1 A current sink, and a separate 1 Ω shunt.
The review compares the saved source current with the solved outgoing
branch currents. Each branch draws 1 A in this example.

```sh etchline-verify
cat > balance-edits.json <<'JSON'
[
  {"op":"set_dc_copper_branch","network_id":"main","id":"feed","branch":{
    "from":"supply","to":"load","length_um":100000,"width_um":1000,"thickness_um":20,"resistivity_nano_ohm_m":20}},
  {"op":"set_dc_copper_branch","network_id":"main","id":"shunt","branch":{
    "from":"supply","to":"ground","length_um":1000000,"width_um":1000,"thickness_um":20,"resistivity_nano_ohm_m":20}},
  {"op":"set_dc_island_study","network_id":"main","id":"power",
   "study":{"source_potentials_uv":{"supply":1000000}}},
  {"op":"set_dc_reference_selection","network_id":"main","id":"refs",
   "selection":{"study_id":"power","reference_nodes":["ground"]}},
  {"op":"set_dc_fixed_current_study","network_id":"main","id":"loaded",
   "study":{"selection_id":"refs","sinks_ua":{"load":1000000}}},
  {"op":"set_dc_current_balance_check","network_id":"main","id":"source-check",
   "check":{"study_id":"loaded","source_node":"supply","expected_ua":2000000,"tolerance_ua":1}}
]
JSON
etchline apply dc-balance.etch 0 balance-edits.json
etchline tx dc-balance.etch dc-current-balance 1 main source-check balance.zip > balance.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("balance.json").read_text())
assert report["outcome"] == "balanced"
assert abs(sum(report["branch_outgoing_ua"].values()) - report["check"]["expected_ua"]) < 0.001
with ZipFile("balance.zip") as evidence:
    assert json.loads(evidence.read("dc-balance-source.json"))["revision"] == 1
    assert json.loads(evidence.read("dc-balance-outcome.json")) == report
PYTHON
```

## Review a junction temperature with an unknown maximum

Use the example power and ambient values to estimate junction temperature.
With no maximum specified, the report records the estimate and leaves the
margin unknown.

```sh etchline-verify
cat > thermal-edits.json <<'JSON'
[
  {"op":"set_thermal_component_loss","id":"regulator",
   "loss":{"component":"U1","input_uw":3000000,"output_uw":2000000}},
  {"op":"set_thermal_ambient_scenario","id":"ambient","scenario":{
    "loss_id":"regulator","ambient_millic":25000,"junction_to_ambient_mk_per_w":45000}},
  {"op":"set_thermal_temperature_margin","id":"review","margin":{"scenario_id":"ambient"}}
]
JSON
etchline apply thermal-demo.etch 0 thermal-edits.json
etchline tx thermal-demo.etch thermal-temperature-margin 1 review margin.zip > margin.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("margin.json").read_text())
assert report["junction_millic"] == 70000
assert report["margin_mk"] is None
assert report["outcome"] == "unknown_margin"
with ZipFile("margin.zip") as evidence:
    assert json.loads(evidence.read("thermal-margin-source.json"))["revision"] == 1
    assert json.loads(evidence.read("thermal-margin-outcome.json")) == report
PYTHON
```

## Share only permitted SPICE models

Declare local model paths and their redistribution flags. The archive contains
permitted files with available dependencies, plus the input snapshot identity
and the selection report.

```sh etchline-verify
mkdir models
printf '* Example shareable model\n' > models/main.lib
printf '* Example restricted model\n' > models/private.lib
cat > spice-share.json <<'JSON'
[
  {"op":"set_spice_local_model_file","id":"main","model":{"relative_path":"models/main.lib"}},
  {"op":"set_spice_local_model_file","id":"private","model":{"relative_path":"models/private.lib"}},
  {"op":"set_spice_include_graph","id":"share","graph":{"includes":{"main":[],"private":[]}}},
  {"op":"set_spice_model_redistribution","model_id":"main","redistribution":"shareable"},
  {"op":"set_spice_model_redistribution","model_id":"private","redistribution":"restricted"}
]
JSON
etchline apply spice-demo.etch 0 spice-share.json
etchline tx spice-demo.etch spice-share 1 share models.zip > outcome.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("outcome.json").read_text())
assert report["included_models"] == ["main"]
assert report["models"]["private"]["outcome"] == "restricted"
with ZipFile("models.zip") as evidence:
    assert evidence.read("model-files/models/main.lib") == Path("models/main.lib").read_bytes()
    assert "model-files/models/private.lib" not in evidence.namelist()
    assert json.loads(evidence.read("spice-model-source.json"))["revision"] == 1
    assert json.loads(evidence.read("spice-model-outcome.json")) == report
PYTHON
```

## Review SPICE simulation exclusions

Save an exclusion when a mechanical feature needs an explanation in the
simulation evidence. The review records the hole as geometry and lists the
electrical device lines separately. The ZIP carries the source revision,
snapshot identity and review result.

```sh etchline-verify
cat > simulation-edits.json <<'JSON'
[
  {"op":"hole","id":"H1","at":[10,10],"diameter":3},
  {"op":"set_spice_simulation_exclusion","id":"mounting","exclusion":{"target":"mechanical_hole","target_id":"H1","reason":"Enclosure mounting"}}
]
JSON
etchline apply simulation.etch 0 simulation-edits.json
etchline tx simulation.etch spice-exclusion-review 1 simulation.zip > review.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("review.json").read_text())
assert report["revision"] == 1
assert report["exclusions"] == [{
    "id": "mounting",
    "outcome": "geometry_only",
    "record": {
        "target": "mechanical_hole",
        "target_id": "H1",
        "reason": "Enclosure mounting",
    },
}]
assert report["controlled_sources"] == report["subcircuits"] == []
with ZipFile("simulation.zip") as evidence:
    assert json.loads(evidence.read("spice-exclusions-source.json"))["revision"] == 1
    assert json.loads(evidence.read("spice-exclusions-outcome.json")) == report
PYTHON
```

## Preserve completed experiment jobs on cancellation

Record the completed job IDs for a parameter plan before cancelling the rest.
The run keeps a copy of the plan used to identify its jobs. Inspect the
cancellation revision or publish it with the source snapshot identity.

```sh etchline-verify
cat > experiment-start.json <<'JSON'
[
  {"op":"set_experiment_parameter_plan","id":"bias","plan":{"corners":["typical"],"parameter_values":{"bias_mv":[10,20]}}},
  {"op":"record_experiment_run","id":"batch","plan_id":"bias","completed_jobs":["typical/bias_mv=10"]}
]
JSON
cat > experiment-cancel.json <<'JSON'
[
  {"op":"cancel_experiment_run","id":"batch","reason":"Bench unavailable"}
]
JSON
etchline apply experiment.etch 0 experiment-start.json
etchline apply experiment.etch 1 experiment-cancel.json
etchline tx experiment.etch experiment-run 2 batch batch.zip > result.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

result = json.loads(Path("result.json").read_text())
assert result["outcome"] == "cancelled"
assert result["cancellation_reason"] == "Bench unavailable"
assert {item["job"]["id"]: item["status"] for item in result["jobs"]} == {
    "typical/bias_mv=10": "completed",
    "typical/bias_mv=20": "cancelled",
}
with ZipFile("batch.zip") as evidence:
    assert json.loads(evidence.read("experiment-run-source.json"))["revision"] == 2
    assert json.loads(evidence.read("experiment-run-outcome.json")) == result
PYTHON
```

## Align two waveform traces at their triggers

Save a crossing for each trace and select the two crossings for alignment.
Etchline translates the reference by the difference between the first matching
observed and reference trigger times. The report records the offset and shifted
reference sample times in picoseconds.

```sh etchline-verify
cat > traces.json <<'JSON'
[
  {"op":"set_voltage_trace","id":"reference","trace":{"unit":"V","samples":[{"time_ns":10,"value":0},{"time_ns":20,"value":1}]}},
  {"op":"set_voltage_trace","id":"observed","trace":{"unit":"V","samples":[{"time_ns":0,"value":0},{"time_ns":10,"value":1}]}},
  {"op":"set_waveform_crossing","id":"reference-edge","crossing":{"trace_id":"reference","threshold_uv":500000,"edge":"rising"}},
  {"op":"set_waveform_crossing","id":"observed-edge","crossing":{"trace_id":"observed","threshold_uv":500000,"edge":"rising"}},
  {"op":"set_waveform_alignment","id":"trigger","alignment":{"reference_crossing_id":"reference-edge","observed_crossing_id":"observed-edge"}}
]
JSON
etchline apply traces.etch 0 traces.json
etchline tx traces.etch waveform-alignment 1 trigger alignment.zip > alignment.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("alignment.json").read_text())
assert report["outcome"] == "aligned"
assert report["reference_trigger_ps"] == 15000
assert report["aligned_reference_trigger_ps"] == report["observed_trigger_ps"] == 5000
assert report["offset_ps"] == -10000
assert report["aligned_reference_sample_times_ps"] == [0, 10000]
with ZipFile("alignment.zip") as evidence:
    assert json.loads(evidence.read("waveform-alignment-source.json"))["revision"] == 1
    assert json.loads(evidence.read("waveform-alignment-outcome.json")) == report
PYTHON
```

## Record tolerance study yield

Save each observed case as pass or fail. Inspect the totals at the revision
that supplied the cases. The ZIP contains both the outcome and the identity
of the source revision. The yield in parts per million is rounded down.

```sh etchline-verify
cat > yield.json <<'JSON'
[
  {"op":"set_tolerance_yield_study","id":"pilot","study":{"cases":{
    "A01":"pass","A02":"pass","A03":"pass","A04":"fail","A05":"pass",
    "A06":"pass","A07":"pass","A08":"pass","A09":"fail","A10":"pass"
  }}}
]
JSON
etchline apply pilot.etch 0 yield.json
etchline tx pilot.etch tolerance-yield 1 pilot yield.zip > report.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("report.json").read_text())
assert report["total"] == 10
assert report["passes"] == 8
assert report["failures"] == 2
assert report["yield_ppm"] == 800000
assert [name for name, outcome in report["cases"].items() if outcome == "fail"] == ["A04", "A09"]
with ZipFile("yield.zip") as evidence:
    assert json.loads(evidence.read("tolerance-yield-source.json"))["revision"] == 1
    assert json.loads(evidence.read("tolerance-yield-outcome.json")) == report
PYTHON
```

## Inspect a clock domain crossing

Record the signal, source domain and destination domain. An absent
synchronizer produces an unsynchronized finding. A declared synchronizer
appears as a reference in the review. The evidence ZIP preserves the finding
and its source revision.

```sh etchline-verify
cat > crossing.json <<'JSON'
[
  {"op":"set_clock_domain_crossing","id":"ready","crossing":{"signal":"READY","from_domain":"sensor","to_domain":"core"}}
]
JSON
etchline apply clocks.etch 0 crossing.json
etchline tx clocks.etch clock-domain-crossing 1 ready crossing.zip > report.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("report.json").read_text())
assert report["outcome"] == "unsynchronized"
assert report["inputs"]["from_domain"] == "sensor"
assert report["inputs"]["to_domain"] == "core"
assert "from sensor to core" in report["message"]
with ZipFile("crossing.zip") as evidence:
    assert json.loads(evidence.read("clock-crossing-source.json"))["revision"] == 1
    assert json.loads(evidence.read("clock-crossing-outcome.json")) == report
PYTHON
```

## Review uncertainty in a differential channel budget

Enter each measured delay range in femtoseconds. Use null for an unavailable
contribution. An unavailable package delay leaves the upper bound unknown,
so the budget remains unresolved when the known lower bound is within the
limit.

```sh etchline-verify
cat > channel.json <<'JSON'
[
  {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
  {"op":"connect","net":"DP","pads":["P.POS"]},
  {"op":"connect","net":"DN","pads":["P.GND"]},
  {"op":"differential_pair","id":"lane","nets":["DP","DN"],"spacing_mm":0.3,"width_mm":0.2},
  {"op":"set_channel_uncertainty","id":"timing","budget":{"pair_id":"lane","limit_fs":1000,"contributions_fs":{
    "connectors":{"lower_fs":200,"upper_fs":300},"package":null
  }}}
]
JSON
etchline apply channel.etch 0 channel.json
etchline tx channel.etch channel-uncertainty 1 timing timing.zip > review.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("review.json").read_text())
assert report["outcome"] == "unknown_bounds"
assert report["missing_terms"] == ["package"]
assert report["total_upper_fs"] is None
assert report["inputs"]["pair_id"] == "lane"
with ZipFile("timing.zip") as evidence:
    assert json.loads(evidence.read("channel-uncertainty-source.json"))["revision"] == 1
    assert json.loads(evidence.read("channel-uncertainty-outcome.json")) == report
PYTHON
```

## Locate stiffener overlap with a bend zone

Supply the flat rectangular bounds in millimeters. The review reports the
positive-area intersection of the stiffener footprint and bend zone in
micrometers. The archive records which revision supplied the bounds.

```sh etchline-verify
cat > flex.json <<'JSON'
[
  {"op":"set_flex_region","id":"hinge","bounds_mm":{"min":[5,3],"max":[15,8]},
    "bend_zone_mm":{"min":[8,3],"max":[12,8]}},
  {"op":"set_flex_stiffener","id":"plate","region_id":"hinge","side":"bottom",
    "bounds_mm":{"min":[6,4],"max":[9,7]}}
]
JSON
etchline apply flex.etch 0 flex.json
etchline tx flex.etch flex-stiffener 1 plate plate.zip > review.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("review.json").read_text())
assert report["region_id"] == "hinge"
assert report["stiffener_id"] == "plate"
assert report["outcome"] == "bend_zone_overlap"
assert report["overlap_um"] == {"min": [8000, 4000], "max": [9000, 7000]}
assert report["overlap_area_um2"] == 3000000
with ZipFile("plate.zip") as evidence:
    assert json.loads(evidence.read("flex-stiffener-source.json"))["revision"] == 1
    assert json.loads(evidence.read("flex-stiffener-outcome.json")) == report
PYTHON
```

## Recover flat coordinates from a saved fold pose

Select the markers from a saved pose. The report evaluates the original
angles and a second pose with all angles set to zero. This inspection leaves
the saved pose and project revision intact.

```sh etchline-verify
cat > fold.json <<'JSON'
[
  {"op":"set_flex_region","id":"hinge","bounds_mm":{"min":[5,3],"max":[15,8]},
    "bend_zone_mm":{"min":[8,3],"max":[12,8]}},
  {"op":"set_flex_bend_axis","id":"axis","region_id":"hinge","endpoints_mm":[[11,3],[11,8]]},
  {"op":"set_fold_hinge_graph","id":"assembly","graph":{"hinges":{"tab":{"bend_axis_id":"axis"}}}},
  {"op":"set_fold_pose","id":"folded","pose":{"graph_id":"assembly","angles_mdeg":{"tab":90000},
    "markers":{"tip":{"hinge_id":"tab","flat_um":[13000,5000,0]}}}},
  {"op":"set_fold_flat_recovery","id":"flat","recovery":{"pose_id":"folded","marker_ids":["tip"]}}
]
JSON
etchline apply fold.etch 0 fold.json
etchline tx fold.etch fold-flat-recovery 1 flat flat.zip > review.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("review.json").read_text())
assert report["outcome"] == "restored"
marker = report["markers"][0]
assert marker["folded_um"] == [11000, 5000, -2000]
assert marker["restored_um"] == marker["flat_um"] == [13000, 5000, 0]
assert marker["matches_flat"] is True
with ZipFile("flat.zip") as evidence:
    assert json.loads(evidence.read("fold-flat-source.json"))["revision"] == 1
    assert json.loads(evidence.read("fold-flat-outcome.json")) == report
PYTHON
```

## Review via fill beneath a declared ball land

Associate a via with a solder ball land and record its fill state. The
inspection checks that the via reaches the land face and that its center lies
inside the land. When the recorded fill state is open, the report requests
review and includes the via and ball IDs.

```sh etchline-verify
cat > hdi.json <<'JSON'
[
  {"op":"footprint","id":"BALL","revision":1,"description":"Synthetic ball land","source":"Etchline",
    "assembly":"smd","pads":{"A1":{"at":[0,0],"diameter":0.8}}},
  {"op":"place","id":"U1","part":"BALL","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
  {"op":"connect","net":"SIGNAL","pads":["U1.A1"]},
  {"op":"via","id":"V1","net":"SIGNAL","at":[5,5],"diameter":0.5,"drill":0.2},
  {"op":"set_hdi_via_fill_requirement","id":"under-ball","requirement":{"via_id":"V1","ball_pad":"U1.A1","fill":"open"}}
]
JSON
etchline apply hdi.etch 0 hdi.json
etchline tx hdi.etch hdi-via-fill 1 under-ball fill.zip > review.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("review.json").read_text())
assert report["inputs"]["via_id"] == "V1"
assert report["inputs"]["ball_pad"] == "U1.A1"
assert report["under_ball"] is True
assert report["outcome"] == "needs_review"
with ZipFile("fill.zip") as evidence:
    assert json.loads(evidence.read("hdi-via-fill-source.json"))["revision"] == 1
    assert json.loads(evidence.read("hdi-via-fill-outcome.json")) == report
PYTHON
```

## Preview coupon removal outside the product outline

Choose a boundary within the reserved rail and around a named coupon. The
inspection compares the boundary with the product outline bounds and shows
the remaining coupon footprints. Its ZIP records the source snapshot and
before and after geometry.

```sh etchline-verify
cat > coupon.json <<'JSON'
[
  {"op":"outline","min":[0,0],"max":[20,10]},
  {"op":"set_coupon_rail","id":"north","reserved":true,"bounds_mm":{"min":[0,12],"max":[20,16]},
    "coupons_mm":{"witness":{"min":[2,13],"max":[8,15]}}},
  {"op":"set_coupon_removal_boundary","id":"trim","rail_id":"north","coupon_id":"witness",
    "bounds_mm":{"min":[1,12],"max":[9,16]}}
]
JSON
etchline apply coupon.etch 0 coupon.json
etchline tx coupon.etch coupon-removal 1 trim coupon.zip > review.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("review.json").read_text())
assert report["outcome"] == "coupon_removed"
assert report["before"]["product_outline_um"] == report["after"]["product_outline_um"]
assert report["before"]["product_profile"] == report["after"]["product_profile"]
assert "witness" in report["before"]["coupons"]
assert report["after"]["coupons"] == {}
with ZipFile("coupon.zip") as evidence:
    assert json.loads(evidence.read("coupon-removal-source.json"))["revision"] == 1
    assert json.loads(evidence.read("coupon-removal-outcome.json")) == report
PYTHON
```

## Retire a rejected board serial

Choose the batch and its zero-based slot, then record the inspection reason.
The project preserves retirement records when restoring or undoing a design
revision. A new panel assignment for a retired number is rejected.

```sh etchline-verify
cat > batch.json <<'JSON'
[
  {"op":"outline","min":[0,0],"max":[10,10]},
  {"op":"set_board_serial_batch","id":"pilot","batch":{"prefix":"LOT","first":7,"count":3,"minimum_width":5}}
]
JSON
cat > reject.json <<'JSON'
[
  {"op":"retire_board_serial","id":"reject","batch_id":"pilot","slot":1,"reason":"Failed inspection"}
]
JSON
cat > reassign.json <<'JSON'
[
  {"op":"set_panel_serial_mapping","id":"new-panel","panel":{
    "batch_id":"pilot","rows":1,"columns":1,"rotations_deg":{},"slots":{"R01C01":1}
  }}
]
JSON
etchline apply serials.etch 0 batch.json
etchline apply serials.etch 1 reject.json
if etchline apply serials.etch 2 reassign.json > rejection.log 2>&1; then
  exit 1
fi
grep -q "retired serial cannot reenter panel allocation" rejection.log
etchline tx serials.etch serial-retirement 2 reject retirement.zip > review.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("review.json").read_text())
assert report["record"]["serial"] == "LOT-00008"
assert report["outcome"] == "retired"
assert report["reentry_blocked"] is True
with ZipFile("retirement.zip") as evidence:
    assert json.loads(evidence.read("serial-retirement-source.json"))["revision"] == 2
    assert json.loads(evidence.read("serial-retirement-outcome.json")) == report
PYTHON
```

## Compare probe setup costs

Use common cost units for the candidate setups. Each selected setup is charged
once and can cover several nominated pads. The checker finds the least
expensive combination that covers every required pad. This example uses
synthetic costs of 10 units for either individual setup and 12 for the shared
setup.

```sh etchline-verify
cat > probes.json <<'JSON'
[
  {"op":"place","id":"P1","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
  {"op":"set_probe_selection","id":"split","plan":{
    "required_pads":["P1.GND","P1.POS"],"setups":{
      "ground-only":{"cost_units":10,"pads":["P1.GND"]},
      "power-only":{"cost_units":10,"pads":["P1.POS"]}
    }
  }},
  {"op":"set_probe_selection","id":"shared-option","plan":{
    "required_pads":["P1.GND","P1.POS"],"setups":{
      "ground-only":{"cost_units":10,"pads":["P1.GND"]},
      "power-only":{"cost_units":10,"pads":["P1.POS"]},
      "shared":{"cost_units":12,"pads":["P1.GND","P1.POS"]}
    }
  }}
]
JSON
etchline apply probes.etch 0 probes.json
etchline tx probes.etch probe-selection 1 split > split.json
etchline tx probes.etch probe-selection 1 shared-option selection.zip > shared.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

split = json.loads(Path("split.json").read_text())
shared = json.loads(Path("shared.json").read_text())
assert split["total_cost_units"] == 20
assert len(split["selected_setups"]) == 2
assert shared["total_cost_units"] == 12
assert [setup["setup_id"] for setup in shared["selected_setups"]] == ["shared"]
assert shared["outcome"] == "covered"
with ZipFile("selection.zip") as evidence:
    assert json.loads(evidence.read("probe-selection-source.json"))["revision"] == 1
    assert json.loads(evidence.read("probe-selection-outcome.json")) == shared
PYTHON
```

## Export a fixture drill chart

A fixture chart uses the selected spring records and the requested drill
diameter for each probe. It reports hole positions in board coordinates in
micrometers. Numbering follows the probe identifiers. The ZIP records the
project snapshot identity and the chart for offline review.

```sh etchline-verify
cat > plate.json <<'JSON'
[
  {"op":"place","id":"P1","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
  {"op":"set_fixture_spring_check","id":"pin-a","check":{
    "pad":"P1.POS","free_height_um":6000,"working_height_um":5300,
    "minimum_compression_um":500,"maximum_compression_um":1100
  }},
  {"op":"set_fixture_spring_check","id":"pin-b","check":{
    "pad":"P1.GND","free_height_um":6000,"working_height_um":5300,
    "minimum_compression_um":500,"maximum_compression_um":1100
  }},
  {"op":"set_fixture_drill_chart","id":"pilot","chart":{"probe_diameters_um":{"pin-b":850,"pin-a":700}}}
]
JSON
etchline apply plate.etch 0 plate.json
etchline tx plate.etch fixture-drill-chart 1 pilot plate.zip > chart.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

chart = json.loads(Path("chart.json").read_text())
assert chart["outcome"] == "holes_numbered"
assert [(hole["number"], hole["probe_id"], hole["diameter_um"]) for hole in chart["holes"]] == [
    (1, "pin-a", 700), (2, "pin-b", 850),
]
with ZipFile("plate.zip") as evidence:
    assert json.loads(evidence.read("fixture-drill-source.json"))["revision"] == 1
    assert json.loads(evidence.read("fixture-drill-outcome.json")) == chart
PYTHON
```

## Plan a flying probe isolation check

The planner resolves the nominated pads through the project's electrical net
identities. Two distinct nets produce a planned isolation measurement. Two
pads on the same resolved net are reported separately. The archive captures
the input revision and the model outcome for offline review.

```sh etchline-verify
cat > isolation.json <<'JSON'
[
  {"op":"place","id":"P1","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
  {"op":"place","id":"P2","part":"POWER-2","library_revision":1,"at":[8,4],"rotation":0,"side":"top"},
  {"op":"connect","net":"POWER","pads":["P1.POS","P2.POS"]},
  {"op":"connect","net":"RETURN","pads":["P2.GND"]},
  {"op":"set_flying_probe_isolation","id":"separate","check":{"first_pad":"P1.POS","second_pad":"P2.GND"}},
  {"op":"set_flying_probe_isolation","id":"shared","check":{"first_pad":"P1.POS","second_pad":"P2.POS"}}
]
JSON
etchline apply isolation.etch 0 isolation.json
etchline tx isolation.etch flying-isolation 1 separate isolation.zip > separate.json
etchline tx isolation.etch flying-isolation 1 shared > shared.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

separate = json.loads(Path("separate.json").read_text())
shared = json.loads(Path("shared.json").read_text())
assert separate["measurement"] == {"kind": "isolation", "pads": ["P1.POS", "P2.GND"], "nets": ["POWER", "RETURN"]}
assert separate["outcome"] == "isolation_pair_planned"
assert shared["outcome"] == "same_resolved_net"
assert shared["measurement"] is None
with ZipFile("isolation.zip") as evidence:
    assert json.loads(evidence.read("flying-isolation-source.json"))["revision"] == 1
    assert json.loads(evidence.read("flying-isolation-outcome.json")) == separate
PYTHON
```

## Withhold an unsafe boundary scan drive vector

The boundary scan output state record lists each nominated pad as driven high,
driven low, or uncontrolled. The resolver produces a drive vector only when
every listed output is controlled and no resolved net is driven by more than
one pad. Otherwise the unsafe vector is withheld. The archive records the
input snapshot identity alongside the reported outcome.

```sh etchline-verify
cat > outputs.json <<'JSON'
[
  {"op":"place","id":"U1","part":"R-0805","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
  {"op":"place","id":"U2","part":"R-0805","library_revision":1,"at":[8,4],"rotation":0,"side":"top"},
  {"op":"connect","net":"SCAN_LINK","pads":["U1.2","U2.1"]},
  {"op":"set_boundary_scan_chain","id":"primary","chain":{"devices":[
    {"component":"U1","tdi_pad":"1","tdo_pad":"2"},
    {"component":"U2","tdi_pad":"1","tdo_pad":"2"}
  ]}},
  {"op":"set_boundary_scan_output_states","id":"unsafe","states":{
    "chain_id":"primary","by_pad":{"U1.1":"high","U2.2":"uncontrolled"}
  }}
]
JSON
etchline apply outputs.etch 0 outputs.json
etchline tx outputs.etch boundary-output-states 1 unsafe outputs.zip > unsafe.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("unsafe.json").read_text())
assert report["states_id"] == "unsafe"
assert report["outcome"] == "unsafe_drive_withheld"
assert report["drive_vector"] is None
assert report["uncontrolled_pads"] == ["U2.2"]
with ZipFile("outputs.zip") as evidence:
    assert json.loads(evidence.read("boundary-output-states-source.json"))["revision"] == 1
    assert json.loads(evidence.read("boundary-output-states-outcome.json")) == report
PYTHON
```

## Schedule supply shutdown after an aborted functional run

A functional cleanup record names the supplies and the action required after
the recorded run status. When the run is aborted, every listed supply step is
scheduled even though the normal test sequence did not complete. The report
and the archived evidence identify the cleanup record and the source revision.

```sh etchline-verify
cat > cleanup.json <<'JSON'
[
  {"op":"place","id":"P1","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
  {"op":"set_functional_cleanup_steps","id":"pilot","cleanup":{
    "run_status":"aborted",
    "supplies":{"supply-5v":"shutdown","supply-3v3":"discharge"}
  }}
]
JSON
etchline apply cleanup.etch 0 cleanup.json
etchline tx cleanup.etch functional-cleanup 1 pilot cleanup.zip > cleanup-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("cleanup-report.json").read_text())
assert report["cleanup_id"] == "pilot"
assert report["run_status"] == "aborted"
assert report["outcome"] == "shutdown_scheduled"
assert {"supply": "supply-5v", "action": "shutdown"} in report["scheduled_steps"]
with ZipFile("cleanup.zip") as evidence:
    assert json.loads(evidence.read("functional-cleanup-source.json"))["revision"] == 1
    assert json.loads(evidence.read("functional-cleanup-outcome.json")) == report
PYTHON
```

## Follow a repaired unit through both test runs

A retest lineage record links the unit serial to its original run and the run
that verified the repair. The report and the archived evidence identify both
runs without modifying the project revision.

```sh etchline-verify
cat > retest.json <<'JSON'
[
  {"op":"set_retest_lineage","id":"repair-1","record":{
    "unit_serial":"unit-042","original_run":"run-100","retest_run":"run-205"
  }}
]
JSON
etchline apply retests.etch 0 retest.json
etchline tx retests.etch test-results-retest 1 repair-1 retests.zip > retest-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("retest-report.json").read_text())
assert report["record_id"] == "repair-1"
assert report["outcome"] == "runs_linked"
assert [run["run_id"] for run in report["runs"]] == ["run-100", "run-205"]
with ZipFile("retests.zip") as evidence:
    assert json.loads(evidence.read("test-results-source.json"))["revision"] == 1
    assert json.loads(evidence.read("test-results-outcome.json")) == report
PYTHON
```

## Keep a shared feeder loaded across jobs

A changeover count compares the feeders loaded for two consecutive jobs. Any
feeder present in both jobs stays loaded, and the report lists the added and
removed feeders alongside the archived source revision.

```sh etchline-verify
cat > changeover.json <<'JSON'
[
  {"op":"set_changeover_count","id":"pilot","record":{
    "line":"line-a","first_job":"job-100","second_job":"job-200",
    "first_feeders":["feeder-8","feeder-3"],
    "second_feeders":["feeder-8","feeder-5"]
  }}
]
JSON
etchline apply changeover.etch 0 changeover.json
etchline tx changeover.etch line-changeover 1 pilot changeover.zip > changeover-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("changeover-report.json").read_text())
assert report["record_id"] == "pilot"
assert report["outcome"] == "shared_feeder_retained"
assert report["retained_feeders"] == ["feeder-8"]
assert report["added_feeders"] == ["feeder-5"]
assert report["removed_feeders"] == ["feeder-3"]
with ZipFile("changeover.zip") as evidence:
    assert json.loads(evidence.read("line-source.json"))["revision"] == 1
    assert json.loads(evidence.read("line-outcome.json")) == report
PYTHON
```

## Resolve a measured print deposit to its aperture

A print inspection record correlates a measured paste deposit on a pad with
its stencil aperture. The report and the archived evidence preserve the input
revision and the aperture resolution.

```sh etchline-verify
cat > inspection.json <<'JSON'
[
  {"op":"place","id":"P1","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
  {"op":"set_print_inspection","id":"inspect-1","record":{
    "pad":"P1.POS","aperture":"aperture-3","measured_deposit_nl":180
  }}
]
JSON
etchline apply inspection.etch 0 inspection.json
etchline tx inspection.etch print-inspection 1 inspect-1 printing.zip > inspection-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("inspection-report.json").read_text())
assert report["record_id"] == "inspect-1"
assert report["aperture"] == "aperture-3"
assert report["outcome"] == "aperture_resolved"
with ZipFile("printing.zip") as evidence:
    assert json.loads(evidence.read("printing-source.json"))["revision"] == 1
    assert json.loads(evidence.read("printing-outcome.json")) == report
PYTHON
```

## Keep a reflow profile below the lowest component ceiling

A peak temperature review compares the measured reflow peak against the
ceilings of every component on the board. The lowest ceiling governs, and
the archived evidence preserves both the source revision and the outcome.

```sh etchline-verify
cat > reflow.json <<'JSON'
[
  {"op":"set_peak_temperature_review","id":"peak-1","record":{
    "profile":"profile-a","measured_peak_c":245,
    "ceilings":[
      {"component":"U1","ceiling_c":260},
      {"component":"U2","ceiling_c":240},
      {"component":"U3","ceiling_c":250}
    ]
  }}
]
JSON
etchline apply reflow.etch 0 reflow.json
etchline tx reflow.etch peak-temperature-review 1 peak-1 reflow-evidence.zip > reflow-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("reflow-report.json").read_text())
assert report["review_id"] == "peak-1"
assert report["governing_component"] == "U2"
assert report["lowest_ceiling_c"] == 240
assert report["outcome"] == "ceiling_exceeded"
with ZipFile("reflow-evidence.zip") as evidence:
    assert json.loads(evidence.read("reflow-source.json"))["revision"] == 1
    assert json.loads(evidence.read("reflow-outcome.json")) == report
PYTHON
```

## Expire an inspection exception when the footprint changes

A false positive waiver records the footprint revision that justified it.
When the current footprint revision advances beyond that baseline, the old
exception expires and the archived evidence preserves the revision and
outcome.

```sh etchline-verify
cat > false-positive.json <<'JSON'
[
  {"op":"set_false_positive_disposition","id":"disposition-1","record":{
    "waiver":"waiver-1","footprint_revision":1,"current_footprint_revision":2
  }}
]
JSON
etchline apply false-positive.etch 0 false-positive.json
etchline tx false-positive.etch false-positive-disposition 1 disposition-1 false-positive.zip > false-positive-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("false-positive-report.json").read_text())
assert report["record_id"] == "disposition-1"
assert report["waiver"] == "waiver-1"
assert report["outcome"] == "exception_expired"
assert report["active"] is False
with ZipFile("false-positive.zip") as evidence:
    assert json.loads(evidence.read("aoi-source.json"))["revision"] == 1
    assert json.loads(evidence.read("aoi-outcome.json")) == report
PYTHON
```

## Round an inspection lot up to at least one sample

An inspection sampling rule converts a lot size and sampling percentage to
a sample count. Small lots still yield at least one sample, and archived
evidence preserves the source revision and outcome.

```sh etchline-verify
cat > xray-sampling.json <<'JSON'
[
  {"op":"set_inspection_sampling_rule","id":"sampling-1","record":{
    "lot":"lot-2026-01","lot_size":3,"sampling_percent":10,"defect_limit":1
  }}
]
JSON
etchline apply xray-sampling.etch 0 xray-sampling.json
etchline tx xray-sampling.etch inspection-sampling-rule 1 sampling-1 xray-evidence.zip > xray-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("xray-report.json").read_text())
assert report["rule_id"] == "sampling-1"
assert report["lot"] == "lot-2026-01"
assert report["lot_size"] == 3
assert report["sample_count"] == 1
assert report["outcome"] == "partial_lot_sample"
with ZipFile("xray-evidence.zip") as evidence:
    assert json.loads(evidence.read("xray-source.json"))["revision"] == 1
    assert json.loads(evidence.read("xray-outcome.json")) == report
PYTHON
```

## Limit a recall to units using the affected lot

A recall scope lists each unit and the lots it consumed. Only units using
the affected lot appear in the scope, and archived evidence preserves the
source revision and outcome.

```sh etchline-verify
cat > recall.json <<'JSON'
[
  {"op":"set_recall_scope","id":"recall-1","record":{
    "affected_lot":"lot-a",
    "units":[
      {"unit":"U1","lots":["lot-a","lot-b"]},
      {"unit":"U2","lots":["lot-b"]},
      {"unit":"U3","lots":["lot-a"]}
    ]
  }}
]
JSON
etchline apply recall.etch 0 recall.json
etchline tx recall.etch recall-scope 1 recall-1 lots-evidence.zip > recall-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("recall-report.json").read_text())
assert report["scope_id"] == "recall-1"
assert report["affected_lot"] == "lot-a"
assert report["affected_units"] == ["U1", "U3"]
assert report["affected_count"] == 2
assert report["outcome"] == "recall_limited"
with ZipFile("lots-evidence.zip") as evidence:
    assert json.loads(evidence.read("lots-source.json"))["revision"] == 1
    assert json.loads(evidence.read("lots-outcome.json")) == report
PYTHON
```

## Export evidence for a projected shortage

A shortage projection compares delivery arrival days with job due days.
A delivery that arrives after an earlier job's due day leaves that job
short even when later jobs receive the delivery. Archived evidence keeps
the input revision and recorded projection.

```sh etchline-verify
cat > shortage.json <<'JSON'
[
  {"op":"set_shortage_dates","id":"shortage-1","record":{
    "item":"part-a","on_hand":0,
    "deliveries":[{"delivery":"delivery-1","arrival_day":5,"quantity":10}],
    "jobs":[
      {"job":"job-a","due_day":3,"quantity":5},
      {"job":"job-b","due_day":6,"quantity":5}
    ]
  }}
]
JSON
etchline apply shortage.etch 0 shortage.json
etchline tx shortage.etch shortage-dates 1 shortage-1 inventory-evidence.zip > shortage-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("shortage-report.json").read_text())
assert report["shortage_id"] == "shortage-1"
assert report["item"] == "part-a"
assert report["short_jobs"] == ["job-a"]
assert report["shortfall_units"] == 5
assert report["outcome"] == "shortage_projected"
assert report["schedule"][0]["due_day"] == 3
assert report["schedule"][0]["fulfilled_units"] == 0
assert report["schedule"][1]["fulfilled_units"] == 5
with ZipFile("inventory-evidence.zip") as evidence:
    assert json.loads(evidence.read("inventory-source.json"))["revision"] == 1
    assert json.loads(evidence.read("inventory-outcome.json")) == report
PYTHON
```

## Compare sourcing lead-time alternatives

A lead-time alternative records a baseline cost and schedule together with
named options. The resolver selects the faster option and keeps its additional
cost in the total, so an expedited choice does not appear free. The evidence
archive preserves both the source revision and the recorded outcome.

```sh etchline-verify
cat > lead-time.json <<'JSON'
[
  {"op":"set_lead_time_alternatives","id":"lead-time-1","record":{
    "item":"part-a","baseline_lead_time_days":10,"baseline_cost_minor":1000,
    "alternatives":[
      {"id":"standard","lead_time_days":10,"additional_cost_minor":0},
      {"id":"expedite","lead_time_days":3,"additional_cost_minor":250}
    ]
  }}
]
JSON
etchline apply sourcing.etch 0 lead-time.json
etchline tx sourcing.etch lead-time 1 lead-time-1 sourcing-evidence.zip > lead-time-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("lead-time-report.json").read_text())
assert report["alternatives_id"] == "lead-time-1"
assert report["selected_option"] == "expedite"
assert report["lead_time_days"] == 3
assert report["additional_cost_minor"] == 250
assert report["total_cost_minor"] == 1250
with ZipFile("sourcing-evidence.zip") as evidence:
    source = json.loads(evidence.read("sourcing-source.json"))
    assert source["revision"] == report["revision"] == 1
    assert json.loads(evidence.read("sourcing-outcome.json")) == report
PYTHON
```

## Record post-repair continuity checks

Save a continuity result against a named installation. When a connector is
replaced, use its new installation identity: the saved result remains visible
and continuity is marked pending until a fresh check is recorded. Evidence
contains the input revision and resolved outcome.

```sh etchline-verify
cat > post-repair.json <<'JSON'
[
  {"op":"set_post_repair_check","id":"connector-check","check":{
    "installation":"J1-original","continuity_result":"pass: J1.1 to J1.2"
  }}
]
JSON
etchline apply repair.etch 0 post-repair.json
etchline tx repair.etch repair-post-check 1 connector-check J1-replacement post-repair-evidence.zip > post-repair-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("post-repair-report.json").read_text())
assert report["revision"] == 1
assert report["inputs"]["installation"] == "J1-original"
assert report["continuity_pending"] is True
assert report["outcome"] == "replacement_requires_recheck"
with ZipFile("post-repair-evidence.zip") as evidence:
    source = json.loads(evidence.read("post-repair-check-source.json"))
    outcome = json.loads(evidence.read("post-repair-check-outcome.json"))
    assert source["revision"] == outcome["revision"] == 1
    assert outcome["inputs"]["continuity_result"] == "pass: J1.1 to J1.2"
    assert outcome == report
PYTHON
```

## Select a procedure for an older service unit

Service revision applicability ties a named procedure to its owner, unit ID,
and exact unit revision. When a replacement has a newer procedure, the older
unit still selects the instructions authored for its own revision. The ZIP
evidence carries the saved project revision and the selected outcome.

```sh etchline-verify
cat > applicability-v1.json <<'JSON'
[
  {"op":"set_service_procedure","id":"replace-display-v1","procedure":{
    "required_tools":["insulated-driver"],
    "steps":["Disconnect power","Replace display module","Run display check"]
  }},
  {"op":"set_service_procedure","id":"replace-display-v2","procedure":{
    "required_tools":["insulated-driver"],
    "steps":["Disconnect power","Release revised display latch","Run display check"]
  }},
  {"op":"set_service_revision_applicability","id":"display-service-v1","applicability":{
    "owner_id":"assembly-main","unit_id":"display-module","unit_revision":1,
    "procedure_id":"replace-display-v1"
  }},
  {"op":"set_service_revision_applicability","id":"display-service-v2","applicability":{
    "owner_id":"assembly-main","unit_id":"display-module","unit_revision":2,
    "procedure_id":"replace-display-v2"
  }}
]
JSON
etchline apply service.etch 0 applicability-v1.json
etchline tx service.etch service-revision-applicability 1 assembly-main display-module 1 service-evidence.zip > service-report.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("service-report.json").read_text())
assert report["owner_id"] == "assembly-main"
assert report["unit_id"] == "display-module"
assert report["unit_revision"] == 1
assert report["procedure_id"] == "replace-display-v1"
assert report["steps"] == [
    "Disconnect power", "Replace display module", "Run display check"
]
assert report["outcome"] == "matching_procedure_selected"
with ZipFile("service-evidence.zip") as evidence:
    source = json.loads(evidence.read("service-source.json"))
    outcome = json.loads(evidence.read("service-outcome.json"))
    assert source["revision"] == report["revision"] == 1
    assert outcome == report
PYTHON
```


## Review corrective action closure

A corrective action identifies its incident and required verifications. A
pending or failed verification keeps the action open. The archive preserves
the source project revision and the recorded result for offline review.

```sh etchline-verify
cat > case.json <<'JSON'
[
  {"op":"set_incident_intake","id":"incident-1","record":{"source":"bench-a","summary":"Intermittent status LED"}},
  {"op":"set_corrective_closure","id":"status-led-fix","closure":{
    "incident_id":"incident-1","verifications":{"inspection":"passed","bench-replay":"pending"}
  }}
]
JSON
etchline apply case.etch 0 case.json
etchline tx case.etch corrective-closure 1 status-led-fix case.zip > report.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("report.json").read_text())
assert report["outcome"] == "open"
assert report["inputs"]["incident_id"] == "incident-1"
assert report["unresolved_verifications"] == ["bench-replay"]
with ZipFile("case.zip") as archive:
    assert json.loads(archive.read("closure-source.json"))["revision"] == 1
    assert json.loads(archive.read("closure-outcome.json")) == report
PYTHON
```


## Compare reliability campaigns by exposure

A campaign comparison keeps raw failure counts next to their exposure in
unit-hours. The synthetic candidate below recorded three failures over 75
unit-hours. The baseline recorded four over 200 unit-hours.

```sh etchline-verify
cat > campaign.json <<'JSON'
[
  {"op":"set_campaign_comparison","id":"campaign-review","comparison":{
    "baseline_campaign_id":"baseline-run","candidate_campaign_id":"candidate-run",
    "baseline":{"failures":4,"exposure_unit_hours":200},
    "candidate":{"failures":3,"exposure_unit_hours":75}
  }}
]
JSON
etchline apply campaign.etch 0 campaign.json
etchline tx campaign.etch reliability-campaign 1 campaign-review > report.json
python3 - <<'PYTHON'
import json
from pathlib import Path

report = json.loads(Path("report.json").read_text())
assert report["baseline"]["raw_failures"] == 4
assert report["baseline"]["exposure_unit_hours"] == 200
assert report["candidate"]["raw_failures"] == 3
assert report["candidate"]["exposure_unit_hours"] == 75
assert report["exposure_equal"] is False
assert report["outcome"] == "campaigns_compared"
PYTHON
```


## Preserve local search provenance

Saved search provenance records every query field, its source revision, and
owner IDs. A result is checked against the source revision in the same local
project. The ZIP carries the input revision and outcome so it can be moved and
reviewed in a fresh workspace without accessing a catalog or network.

```sh etchline-verify
cat > search.json <<'JSON'
[
  {"op":"set_resistance_query","id":"pullup","query":{
    "expected":{"value":1,"unit":"kiloohm"},
    "candidates":{"R1":{"value":1000,"unit":"ohm"},"R2":{"value":2000000,"unit":"milliohm"}}
  }},
  {"op":"set_search_provenance","id":"saved-search","provenance":{
    "source_revision":1,"owner_ids":["owner-a","owner-b"],"query_id":"pullup",
    "query":{"expected":{"value":1,"unit":"kiloohm"},"candidates":{"R1":{"value":1000,"unit":"ohm"},"R2":{"value":2000000,"unit":"milliohm"}}}
  }}
]
JSON
etchline apply local.etch 0 search.json
cat > changed-query.json <<'JSON'
[
  {"op":"set_resistance_query","id":"pullup","query":{
    "expected":{"value":2,"unit":"kiloohm"},
    "candidates":{"R1":{"value":1000,"unit":"ohm"},"R2":{"value":2000000,"unit":"milliohm"}}
  }}
]
JSON
etchline apply local.etch 1 changed-query.json
etchline tx local.etch search-provenance-archive 2 saved-search search.zip > search-result.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

result = json.loads(Path("search-result.json").read_text())
assert result["source_revision"] == 1
assert result["outcome"] == "stale_source_revision"
assert result["stale"] is True
with ZipFile("search.zip") as archive:
    inputs = json.loads(archive.read("search-input.json"))
    outcome = json.loads(archive.read("search-outcome.json"))
assert inputs["input_revision"] == 2
assert inputs["owner_ids"] == ["owner-a", "owner-b"]
assert inputs["query"]["expected"] == {"value": 1, "unit": "kiloohm"}
assert outcome == result
PYTHON
```


## Audit approved drawings before distribution

A disclosure audit compares recorded member names with the drawing files
allowed by the selected profile. Missing, unexpected, or duplicate names
block the audit. The evidence archive is for internal review and records
the original project snapshot and the audit result.

```sh etchline-verify
cat > audit.json <<'JSON'
[
  {"op":"set_disclosure_profile","id":"supplier-profile","record":{
    "recipient":"supplier-a","approved_layers":["top"]
  }},
  {"op":"set_disclosure_audit","id":"preflight","audit":{
    "profile_id":"supplier-profile","observed_members":["drawing-L1.gbr","private-model.step"]
  }}
]
JSON
etchline apply review.etch 0 audit.json
etchline tx review.etch disclosure-audit 1 preflight evidence.zip > audit-result.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

report = json.loads(Path("audit-result.json").read_text())
assert report["expected_members"] == ["drawing-L1.gbr"]
assert report["unexpected_members"] == ["private-model.step"]
assert report["outcome"] == "distribution_blocked"
with ZipFile("evidence.zip") as archive:
    assert json.loads(archive.read("disclosure-source.json"))["revision"] == 1
    assert json.loads(archive.read("disclosure-outcome.json")) == report
PYTHON
```


## Rehearse a returned unit trace

This synthetic example connects a returned serial and its affected lot to a
recorded corrective change. Verification status comes from the saved
corrective action record.

```sh etchline-verify
cat > recall.json <<'JSON'
[
  {"op":"set_incident_intake","id":"incident-1","record":{
    "source":"bench-a","summary":"Intermittent status LED"
  }},
  {"op":"set_corrective_closure","id":"status-led-fix","closure":{
    "incident_id":"incident-1","verifications":{"bench-replay":"passed"}
  }},
  {"op":"set_recall_scope","id":"recall-1","record":{
    "affected_lot":"lot-a","units":[{"unit":"U1","lots":["lot-a"]},{"unit":"U2","lots":["lot-b"]}]
  }},
  {"op":"set_field_recall_rehearsal","id":"case","field_recalls":{
    "owner_id":"field-team","scope_id":"recall-1","returned_unit":"U1",
    "corrective_change_id":"status-led-fix"
  }}
]
JSON
etchline apply recall.etch 0 recall.json
etchline tx recall.etch field-recall-rehearsal 1 case recall-evidence.zip > outcome.json
python3 - <<'PYTHON'
import json
from pathlib import Path
from zipfile import ZipFile

result = json.loads(Path("outcome.json").read_text())
assert result["returned_unit"] == "U1"
assert result["corrective_change"]["change_id"] == "status-led-fix"
with ZipFile("recall-evidence.zip") as archive:
    assert json.loads(archive.read("recall-rehearsal-source.json"))["revision"] == 1
    assert json.loads(archive.read("recall-rehearsal-outcome.json")) == result
PYTHON
```

## Compare two pending recovery files

Run the example in a fresh directory. Each pending file starts from the same
revision. Both branches change the outline, and the second branch adds one more
revision.

```sh etchline-verify
etchline tx comparison.etch checkpoint 0 origin
cp comparison.etch comparison.etch.pending-10-1
cp comparison.etch comparison.etch.pending-10-2
printf '%s\n' '[{"op":"outline","min":[0,0],"max":[26,18]}]' > left.json
printf '%s\n' '[{"op":"outline","min":[0,0],"max":[28,18]}]' > right.json
etchline apply comparison.etch.pending-10-1 0 left.json
etchline apply comparison.etch.pending-10-2 0 right.json
etchline apply comparison.etch.pending-10-2 1 left.json
cp comparison.etch.pending-10-1 before-left.etch
cp comparison.etch.pending-10-2 before-right.etch
etchline tx comparison.etch compare-pending comparison.etch.pending-10-1 comparison.etch.pending-10-2 > comparison.json
cmp before-left.etch comparison.etch.pending-10-1
cmp before-right.etch comparison.etch.pending-10-2
python3 - <<'PYTHON'
import json
from pathlib import Path

comparison = json.loads(Path("comparison.json").read_text())
assert comparison["shared_revisions"] == [0, 1]
assert comparison["divergent_revisions"] == [1]
assert comparison["left_only_revisions"] == []
assert comparison["right_only_revisions"] == [2]
PYTHON
```

Shared revision numbers can identify different board states. Here revision 1
appears in both files and the comparison identifies its divergent content.

## Retry a previewed edit after the project advances

Run this example in an empty directory. The first plan previews an outline
edit on revision 0. Another edit advances the project before that plan is
applied.

```sh etchline-verify
printf '%s\n' '[{"op":"outline","min":[0,0],"max":[20,15]}]' > first.json
printf '%s\n' '[{"op":"outline","min":[0,0],"max":[24,18]}]' > planned.json

etchline apply retry.etch 0 planned.json --dry-run > initial-preview.json
etchline apply retry.etch 0 first.json > first-result.json
if etchline --json-errors apply retry.etch 0 planned.json > stale.stdout 2> stale.json; then
    exit 1
fi
test ! -s stale.stdout
etchline apply retry.etch 1 planned.json --dry-run > updated-preview.json
etchline apply retry.etch 1 planned.json > final-result.json

python3 - <<'PYTHON'
import json
from pathlib import Path

def read(name):
    return json.loads(Path(name).read_text())

assert read("initial-preview.json")["candidate_revision"] == 1
assert read("first-result.json")["revision"] == 1
stale = read("stale.json")
assert stale["code"] == "stale_revision"
assert stale["expected_revision"] == 0
assert stale["current_revision"] == 1
assert read("updated-preview.json")["candidate_revision"] == 2
assert read("final-result.json")["revision"] == 2
PYTHON
```

Use `current_revision` from the stale reply to review and preview the same
edit against the current project before saving it.
