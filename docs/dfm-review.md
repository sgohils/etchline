# Local manufacturing review and sign-off

Use this workflow to record a review against one saved project revision. The DFM profile is informational; a recorded disposition documents a human decision and does not certify the board.

## Review a measured finding

1. Select a named process profile with a revisioned `dfm_preset` edit. Add only needed `dfm_rules` overrides and retain the resulting revision number.
2. Run `etchline inspect PROJECT REVISION --dfm` (or MCP `inspect` with `{"view":"dfm"}`). Review each finding's stable rule and item identity, actual measurement, minimum, units, and applicable limitations.
3. If geometry needs inspection, use the witness points in the measured finding to locate the copper, mask, or outline features. Confirm the measurement against the source board revision before recording an exception.
4. Add a `dfm_disposition` edit for the exact code and item list. Include `acknowledged`, `resolved`, or `deferred`, the selected revision, and a concise reviewer note. Etchline keys the decision by finding identity; similarly named findings remain separate.
5. Re-run the report. Dispositions include the current measurement when that exact finding remains, and report whether the selected profile or its overrides changed since review. A stale profile requires another review.

## Change a threshold and re-review

Change the preset or its overrides in a new revision, then compare the report with `etchline inspect PROJECT REVISION --dfm-compare`. The comparison evaluates profiles on one board snapshot, so any changed findings result from their rule values. Reopen affected findings, update or resolve their dispositions, and rerun the DFM report at the new revision.

The DFM report exposes disposition entries and rule and review-state facets so CLI and MCP consumers can present the same filter choices. Filtered views must retain the original finding identity and measurement. A disposition is not a waiver from DRC, a supplier approval, or proof that a profile covers every manufacturing constraint.

## Record a review outcome

Keep the project revision, selected preset, effective dimensions, finding identity, actual measurement, reviewer note, and final review state with the project package. Do not copy an acknowledgement onto a different item or treat a resolved status as proof without a fresh report. If an object is replaced, review the new finding identity explicitly.
