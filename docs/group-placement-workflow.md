# Placement group workflow

Placement groups collect two or more placed components under a named identity. Before moving a group, inspect its member references and the connected pads, tracks, and vias with `placement_group_external_connections`. This boundary report identifies copper that needs review outside the group.

## Preview a translation

Use `preview_placement_group_translate` with a group ID and a millimeter delta. The result includes each member's original and calculated integer-micrometer position, before and after connectivity boundaries, and any locked copper connections that would detach. The preview operates on a copy; it does not change the saved board. `repeated_translation_offsets` produces cumulative offsets on a specified grid when placing a repeated pattern.

For cabinet or board bounds, use `preview_group_bounds` with body rectangles and the allowed region. It lists each out-of-region component separately. For mechanical references, `resolve_placement_datum` accepts named `edge:*` and `screw:*` keys. `align_anchors_to_line` projects several anchor positions onto a shared line without changing the source positions.

## Apply and review

Group translations, rotations, and flips remain atomic: a locked component or a placement rule failure rejects the operation. A mirrored preview or apply must use `MirrorConsent::Approved`. `placement_review_svg` draws the selected members, pivot, bounds, and conflicts together.

If selected track endpoints move with a component, use `transform_group_track` with an explicit attached-endpoint mask. Its report lists external endpoints that stay fixed for manual review. Reviewed keepout intersections use `PlacementKeepoutException`, keyed to the keepout's original geometry; a changed keepout invalidates the exception.

## Repeat and compare patterns

Generate distinct references with `repeat_identifier_mapping`, then check each copy with `preview_group_bounds` before applying it. `distribute_fixed_spacing` retains the first anchor and rejects any move of a locked member. Compare saved group frames with `compare_group_revisions` to find changed membership, moved origins, and overridden local offsets. Existing project groups without copper membership remain readable and preserve their saved component placements.
