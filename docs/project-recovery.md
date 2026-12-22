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
