# Follow-on roadmap acceptance record

This record summarizes the local evidence for roadmap items 501–1000. Each item has an ordered commit and a result row in the local follow-on ledger at `/home/shlok/.cache/etchline-roadmap-builds/roadmap-501-1000-results.tsv`. The original 001–500 ledger is `/home/shlok/.cache/etchline-roadmap-builds/roadmap-results.tsv`; its audit record is `initial-roadmap-audit.json` in the same cache directory.

## Roadmap and ledger audit

The follow-on roadmap is [`roadmap-501-1000.md`](roadmap-501-1000.md). It contains one item for each integer from 501 through 1000, in order, with a commit subject and an acceptance check. The local follow-on ledger was verified in sequence through item 999 at revision `09440e8e85c6d72cc511f74235b0e78ff1e417ad` before this final report was prepared. Item 1000's focused documentation change is the remaining ledger entry; the per-item verifier records it after formatting, Clippy, and the targeted documentation checks pass.

The original ledger contains 500 ordered results. Its recorded statuses include 414 `verified`, 64 `verified from command history`, and 22 `verified on archived revision`. The initial audit reports all 500 items, from `c6c7f49d8e4af053cb87ee78d9016e3cf8418922` through `d3b7d2974f6050fa54ce40d36b719a205fe2b057`, with 709 release tests passed and 23 ignored. These historical status labels preserve how the evidence was captured; they are not rewritten as fresh runs.

## Candidate evidence

The checked-in [`release-candidate.md`](release-candidate.md) records the detailed acceptance run at source revision `4bc8861a1460e7d074f8b719b1d25c7a809519fd`. It records formatting and Clippy, actionlint 1.7.12, 709 locked offline Rust tests (23 ignored), viewer JavaScript checks, KiCad 9.0.2 interchange checks, stripped offline build, packaged CLI and MCP export, historical formats 1–8, rollback, copied-project upgrade, offline fabrication replay, and documentation checks. The Linux package SHA-256 recorded there is `fffeb7038ac3f9be88f8d68edaeaf64bb85ac03368979b18ef691b42ea5d94a4`.

Items 501–1000 add incremental evidence for client compatibility, workspace publication, deterministic exports, cache behavior, scale measurements, and release packaging. Their result rows include each targeted test outcome. In particular, item 999 replays an offline design package across a prior-candidate upgrade and checks compatibility, geometry, and exact fabrication archive hashes.

## Environments and remaining gaps

| Environment or prerequisite | Recorded outcome |
| --- | --- |
| Ubuntu Linux x86_64 (`x86_64-unknown-linux-gnu`) | Local Rust checks, packaged CLI and fabrication acceptance were run; see the candidate record and per-item ledger. |
| KiCad 9.0.2 on Linux | Board, footprint, and pad-stack interchange checks passed in the original candidate acceptance run. |
| Node.js viewer checks | Keyboard and measurement checks passed in the original candidate acceptance run. |
| Windows native runner | Not run in this local Linux environment. The release workflow contains native package checks; a native CI result is still required before claiming Windows acceptance. |
| macOS arm64 and Intel native runners | Not run locally. Native runner identity checks are present in the release workflow; corresponding native CI artifacts are still required. |
| External readers Blender and FreeCAD | Not available/configured locally; the reader matrix reports unmet prerequisites rather than a pass. |
| Genuine multi-version historical upgrade | The local two-boundary replay uses archived package copies and validates the current migration path. A release workflow run against retained historical release tags is still needed to claim a genuine multi-version upgrade rehearsal. |
| Cross-target release index and ZIP comparison | Requires the native Windows and macOS artifacts and remains a workflow-level check. |

Do not interpret an unavailable environment or unmet prerequisite as a successful platform check. Use the release workflow and its generated evidence to close these gaps before making cross-platform claims.


## Recover a missing roadmap receipt

Use the previous receipt tip, the exact commit identity, its changed paths and
a completed local verification log to preview a missing receipt. The example
uses temporary Git history and a real local check whose result is captured in a
small log. Run a read-only preview first, then append only while the ledger
still ends at the supplied verified tip.

```sh etchline-verify
audit="$ETCHLINE_FIXTURES/../scripts/roadmap-audit.py"
git init -q
git config user.name "Roadmap Example"
git config user.email example@example.invalid
printf 'base\n' > design.txt
git add design.txt
git commit -qm 'chore(example): create a design'
base=$(git rev-parse HEAD)
cat > roadmap.md <<'PLAN'
| 1 | `feat(example): record the first design` | Check the first design. |
| 2 | `fix(example): finish the second design` | Check the second design. |
| 3 | `docs(example): record the last design` | Check the last design. |
PLAN
printf 'first\n' > design.txt
git add design.txt
git commit -qm 'feat(example): record the first design'
first=$(git rev-parse HEAD)
test "$(cat design.txt)" = first
printf 'item\trevision\tstatus\tchecks\tsubject\n1\t%s\tverified\tfirst check passed\tfeat(example): record the first design\n' "$first" > receipts.tsv
cp receipts.tsv original-prefix.tsv

printf 'second\n' > design.txt
git add design.txt
git commit -qm 'fix(example): finish the second design'
second=$(git rev-parse HEAD)
test "$(cat design.txt)" = second
printf 'test result: ok. 1 passed; 0 failed\n' > etchline-roadmap-2.log
python3 - "$second" <<'PYTHON'
import json
import sys
from pathlib import Path

Path("verification.json").write_text(json.dumps({
    "item": 2,
    "revision": sys.argv[1],
    "status": "verified",
    "checks": "second design check passed",
    "paths": ["design.txt"],
}))
PYTHON

python3 "$audit" recover-preview --roadmap roadmap.md --ledger receipts.tsv --base "$base" --logs . --evidence verification.json > preview.json
cmp original-prefix.tsv receipts.tsv
python3 "$audit" recover-append --roadmap roadmap.md --ledger receipts.tsv --base "$base" --logs . --evidence verification.json --expected-tip "$first" > recovered.json
cmp preview.json recovered.json
printf 'third\n' > design.txt
git add design.txt
git commit -qm 'docs(example): record the last design'
python3 "$audit" next --roadmap roadmap.md --ledger receipts.tsv --base "$base" > next.json
python3 - <<'PYTHON'
import json
from pathlib import Path

prefix = Path("original-prefix.tsv").read_bytes()
ledger = Path("receipts.tsv").read_bytes()
assert ledger.startswith(prefix)
assert len(ledger[len(prefix):].splitlines()) == 1
assert json.loads(Path("recovered.json").read_text())["item"] == "2"
assert json.loads(Path("next.json").read_text())["next_item"] == 3
PYTHON
```
