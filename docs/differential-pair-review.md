# Differential pair routing review

Etchline keeps pair polarity explicit from the endpoint definition through route planning. Define the positive and negative nets and identify both ends by pad reference. The router preserves this mapping even when pad names do not contain polarity suffixes.

## Review route continuity

`plan_coupled_pair` returns common-layer sections, matched transitions, terminal breakouts, and discontinuities. A discontinuity is classified as a layer change, a geometry gap, or a permitted terminal breakout. Reviewers can inspect each member's common length, transition count, and breakout length with `score_coupled_plan`.

The `pair_review_svg` helper renders the positive and negative members in a stable order, labels their copper layers, and marks transitions. Reviewed separation windows appear as dashed lines with their review IDs. Treat a geometry gap as a failure unless a `PairSeparationWindow` names the exception, records a review note, and matches the measured endpoint geometry key. Moving either endpoint changes that key and expires the approval.

## Preview and apply changes

Use `preview_coupled_plan` to validate both members and physical rules on a cloned board. It reports candidate track and via counts without changing the live board. For edits that involve several pair plans, `apply_coupled_plan_group` applies all plans to a candidate board and publishes the result only if every plan passes.

`PairGroupTuningReport` carries accepted, rejected, and skipped group results. Rejected results include a reason, and rollback order is explicit. `pair_member_lengths_um` includes locked and generated copper so reports can compare the actual positive and negative routes.

## Reference and manufacturing checks

Record reference support along each member using ordered `PairReferenceSample` positions. `pair_reference_gaps` reports the intervals and member indices that lose support. Compare physical spacing measurements to a declared tolerance with `PairSpacingMeasurement`; the check reports the deviation and rejects measurements beyond that tolerance.

Before routing, Etchline checks explicit terminal ownership and reports both pair IDs when definitions claim the same contact. Keep endpoint mapping, geometry-keyed separation approval, spacing tolerance, and reference-support measurements with the review record so a later copper change can be checked against the same criteria.
