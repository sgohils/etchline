# Release candidate acceptance

Tested source revision `4bc8861a1460e7d074f8b719b1d25c7a809519fd` on `x86_64-unknown-linux-gnu`.

| Check | Result |
| --- | --- |
| Rust formatting and Clippy | Passed |
| Checks and release workflow validation | Passed using actionlint 1.7.12 |
| Full locked offline Rust suite | 709 passed, 23 ignored |
| Viewer JavaScript keyboard and measurement checks | Passed |
| KiCad pad stacks, board and footprint interchange | Passed using the official KiCad 9.0.2 reader |
| Stripped locked offline build | Passed |
| Packaged CLI, MCP export, historical formats 1–8 and rollback | Passed |
| Offline USB-to-UART design-to-fabrication replay and archive inspection | Passed |
| Prior package copied-project upgrade | Passed after rebuilding tag `v0.1.0` at `daea20f824bcc1aee9289ee0b4d373ec2d6082ef` |
| Relative documentation links, marked commands and fixture provenance | Passed |

Archive `etchline-0.4.0-x86_64-unknown-linux-gnu.zip` had SHA-256 `fffeb7038ac3f9be88f8d68edaeaf64bb85ac03368979b18ef691b42ea5d94a4`.

This run covers the local target. The Windows and macOS packages, four-target release index, cross-target ZIP comparison and environment-gated readers require the [release workflow](../.github/workflows/release.yml) or the prerequisites in the [check inventory](release-check-inventory.md).


## Roadmap items 1001–2000

Locally qualified source revision `0ef42f1253d118e0bb7cdf2a99d3b1eb2577de30` (the parent of this
documentation commit), tested natively on `x86_64-unknown-linux-gnu`. The release
decision is to retain a local candidate pending cross-platform and factory
qualification.

The qualification checks cover Rust formatting, all-target Clippy, the
locked offline library, project and MCP test suites, Python receipt audit
tests, marked documentation examples and relative documentation links.
They use synthetic or recorded inputs for the electronics workflows,
including the independent solver comparison and the detached factory
handoff.

The pre-existing DFM test
`dfm::tests::fabrication_shares_one_fill_evaluation_across_copper_drc_and_dfm`
remains an unresolved failure and was filtered from this run. Default
ignored tests stayed ignored. Windows and macOS native package runs,
hardware measurements, physical factory station runs and external solver
execution are outstanding for this revision.

Run the [roadmap audit tool](../scripts/roadmap-audit.py) against the local
ledger and its base revision. The companion index contains relative receipt
paths and verifies their integrity after copying to an offline workspace.

A required release gate can name receipt fields that must be present before a
pass counts. For example, an artifact-index gate on linux-x86_64 may require
`artifact_index_sha256`. A pass receipt without it leaves that gate blocked
with `missing_receipt_field: artifact_index_sha256`.

Native Linux package evidence pairs linux-x86_64 with the x86_64 Linux GNU
runner target and linux-gnu-zip archive. The local verifier checks the candidate
revision, archive and log records. If evidence is unavailable, record that fact.
Synthetic outcomes and records for other hosts do not establish this native run.

Review the rehearsal stages in recorded order. A package stage marked not-run leaves publication pending.

Reader qualification requires one versioned reader receipt for each required artifact kind.

Evaluate the full dependency closure before accepting a publish gate. The closure includes each declared prerequisite once.

Workflow evidence binds its receipt, DRC JSON and fabrication ZIP to the same selected source revision.

Capture the digest of the selected tracked inputs before packaging and compare the same input set at package time. Tree drift invalidates the packaging gate.

Audit receipt fields and item statuses before evaluating the completion claim. A pending item keeps the audit incomplete.

Record each unrun native host with its reason. The evidence bundle distinguishes those disclosures from completed native host checks.

## Roadmap items 2001–3000 qualification

Run the [qualification tool](../scripts/release_qualification.py) after item
3000 has been committed and its verified receipt is in the ledger. Supply
the 2001–3000 ledger, the preceding ledger, verification logs, a receipt with
the tested revision and available native manifests, and a fresh output
directory to the `finalize` command. The decision includes the portable audit
digest, verified item count, source revision, native host results and every
explicit skip. A missing or incomplete item blocks the decision.

If a qualification failure required a follow-up commit, rerun the checks
on the corrected commit and pass its full commit ID as `--candidate`.
The candidate must be the current HEAD and follow item 3000 in a linear
commit history. The decision records the item-3000 revision separately
from the tested revision and includes the commits that connect them.

Copy the resulting directory and run `verify` against it to recheck the
receipts, any candidate ancestry, and copied native evidence offline.
Roadmap completion and cross-target release readiness are recorded
independently.
