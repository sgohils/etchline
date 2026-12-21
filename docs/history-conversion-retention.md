# Rehearse history conversion and retention

Run this drill from the repository root with `etchline` on `PATH`. It preserves the source project, creates a minimum-format copy, inspects a retained-history plan, and restores a backup to a fresh path.

```sh etchline-verify
DRILL_DIR="$(mktemp -d)"
PROJECT="$DRILL_DIR/source.etch"
RECOVERED="$DRILL_DIR/recovered.etch"
MINIMUM="$DRILL_DIR/minimum.etch"
RETAINED="$DRILL_DIR/retained"

cat > "$DRILL_DIR/first.json" <<JSON
[{"op":"outline","min":[0,0],"max":[20,15]}]
JSON
cat > "$DRILL_DIR/second.json" <<JSON
[{"op":"outline","min":[0,0],"max":[24,15]}]
JSON
cat > "$DRILL_DIR/retention.json" <<JSON
{"publications":[]}
JSON
cat > "$DRILL_DIR/compact.json" <<JSON
{"path":"$RETAINED","publications":[]}
JSON

etchline apply "$PROJECT" 0 "$ETCHLINE_FIXTURES/led.json"
etchline apply "$PROJECT" 1 "$DRILL_DIR/first.json"
etchline apply "$PROJECT" 2 "$DRILL_DIR/second.json"

etchline tx "$PROJECT" conversion-preview 1 > "$DRILL_DIR/conversion-preview.json"
python3 - "$DRILL_DIR/conversion-preview.json" <<PY
import json, sys
preview = json.load(open(sys.argv[1], encoding="utf-8"))
assert preview["compatible"] is True
assert preview["revision"] == 3
PY
etchline tx "$PROJECT" convert-minimum "$MINIMUM"
etchline tx "$MINIMUM" history > "$DRILL_DIR/minimum-history.json"
etchline tx "$PROJECT" history > "$DRILL_DIR/source-history.json"
diff -u "$DRILL_DIR/source-history.json" "$DRILL_DIR/minimum-history.json"

etchline tx "$PROJECT" retention-preview "$DRILL_DIR/retention.json" > "$DRILL_DIR/retention-preview.json"
etchline tx "$PROJECT" compact-copy "$DRILL_DIR/compact.json" > "$DRILL_DIR/retained-result.json"
etchline tx "$RETAINED/board.etch" status > "$DRILL_DIR/retained-status.json"
python3 - "$DRILL_DIR/retention-preview.json" "$RETAINED/retention.json" "$DRILL_DIR/retained-status.json" <<PY
import json, sys
preview = json.load(open(sys.argv[1], encoding="utf-8"))
manifest = json.load(open(sys.argv[2], encoding="utf-8"))
status = json.load(open(sys.argv[3], encoding="utf-8"))
assert manifest["plan"]["retained_revisions"] == preview["retained_revisions"]
assert manifest["revision_map"]
assert status["revision"] == manifest["revision_map"][str(preview["source_revision"])]
PY

etchline tx "$PROJECT" backup "$DRILL_DIR"
etchline tx "$RECOVERED" restore-backup "$DRILL_DIR/backup-r3.zip"
etchline tx "$RECOVERED" history > "$DRILL_DIR/recovered-history.json"
diff -u "$DRILL_DIR/source-history.json" "$DRILL_DIR/recovered-history.json"
```

`conversion-preview` reports blockers before writing. `convert-minimum` keeps the revision history in a detached file. `retention-preview` defines which revisions and verified publications survive in the compact copy; the saved `retention.json` records that plan and the resulting revision map. The backup restore creates a separate project, so an empty final diff confirms the original revision history remains recoverable.
