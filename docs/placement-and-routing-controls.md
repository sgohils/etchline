# Placement and routing controls

## Inspect unfinished nets

Call MCP `inspect` with `{"view":"ratsnest"}`. Add `"net":"SDA"` for one net. The reply gives a link count, affected net IDs, missing-pad net IDs, and a JSON report path. Each report entry contains placed pad groups and the suggested links between them, with endpoint IDs and coordinates in micrometers. A net with three placed groups needs two links. Unplaced endpoints appear separately. Etchline uses the same groups for the DRC `unconnected` issue, including plated pads, explicit tracks, vias, and electrical contacts from valid copper fills.

Add `"ratsnest":true` to MCP `export` for a dashed pink overlay on the default PNG or on a PCB SVG. The overlay shows both layers' logical connections, including when viewing a single face. A bottom-face view mirrors the overlay with the board.

```powershell
etchline inspect $project --ratsnest
etchline export $project 2 --svg --ratsnest
etchline export $project 2 --side bottom --ratsnest
```

## Review or move a component

Add `"courtyard":{"min":[-1,-1],"max":[3,1]}` to a native `footprint` edit or to KiCad import options to record an explicit rectangular courtyard. These are footprint-local millimeters. The board transforms the rectangle by mirroring local X on the bottom side, then applying clockwise rotation and translation. Positive-area overlaps on the same face and excursions outside the rectangular outline appear in placement reports and board DRC. Touching courtyard boundaries are allowed. Inspect reports which placed components lack courtyard data.

Call `inspect` with `{"view":"placement"}` for the current board. To preview a move without saving, send this request.

```json
{"view":"placement","revision":1,"movement":{"id":"U","at":[10,9],"rotation":0,"side":"top"}}
```

The JSON report includes candidate courtyard bounds and findings, moved pad and hole edge violations, net changes, and any pad attachments the move would break on locked copper. When the board has an outline, the response also links to an SVG of the candidate. Red courtyard outlines have a violation. To commit the move, send the same coordinates and side as a `move_component` edit in `apply` with the expected head revision. The move preserves the part revision, net assignments, and footprint-generated mechanical and legend geometry. A changed pad on a net with explicit copper makes that net stale until cleared or rerouted.

## Compare two revisions

Call `inspect` with `{"view":"compare","against":1,"revision":2}`. The reply describes the older selection under `before` and the selected revision under `after`. Both revision numbers may refer to historical snapshots. Omitting `revision` selects head. The report lists footprint additions, removals, and changes, before and after courtyard findings, and per-net link counts and signed length deltas.

The placement estimate is the minimum spanning tree of placed pad centers. The remaining estimate uses the same algorithm with each electrically connected group contracted to one node. An edge between groups uses their closest pair of pad centers under the integer octile distance `max(dx,dy) + floor(414 * min(dx,dy) / 1000)`, measured in micrometers. Equal-length candidates are ordered by pad ID, with the first group chosen by pad ID. Both estimates omit missing pads, obstacles, layer changes, and via costs.

Add `"trial_route":true` to reroute a disposable copy of each board using that revision's rules and locks. Both copies get the same fixed limits of 12 searched pairs per connection and 12,000 visited nodes per A* search, in addition to direct attempts. The report names nets that gained explicit copper and ended electrically complete, counts new vias including those on partially routed nets, and lists unresolved nets and remaining connections. Copper already joined by locks or a valid pour can be complete without adding copper. The trials need outlines.

The CLI accepts the same JSON inspect requests through `etchline inspect PROJECT --request REQUEST.json [ARTIFACT_DIR]`. For syntax at the tool, use `inspect` with a help topic such as `ratsnest`, `placement`, or `compare`. The CLI form is `etchline inspect PROJECT --help-topic compare`.

## Keep hand-routed copper fixed

Call `inspect` with `{"view":"copper","net":"3V3"}` to find stable IDs and lock status. Use IDs such as `track/feed` and `via/feed`, which distinguish objects with identical names. Lock or unlock them with revisioned edits.

```json
{"revision":2,"edits":[{"op":"lock_copper","objects":["track/feed","via/feed"]}]}
```

`clear_route` removes only unlocked tracks and vias on the specified net. The reply's `cleared_routes` lists retained IDs per net, with large reports returned by path. To replace locked copper, put `unlock_copper`, `delete_copper`, and the new track or via edit in order in one batch. A move that electrically detaches a pad from locked copper rejects the batch and returns component, pad, net, and locked object IDs under `details.locked_pad_conflicts`.

To clear and reroute selected nets in one operation, call `apply` with `{"revision":3,"route":"reroute SDA SCL"}` or run `etchline reroute PROJECT 3 SDA SCL`. Nets are deduplicated and routed in ID order. Existing copper on unselected nets and all locked copper stay fixed. For each selected net the router uses its effective trace, clearance, and via rules and can connect to reachable locked copper already attached to its pads. The copper pour is recalculated around the explicit route. If a later route splits a pour connection on a selected net, the reply reports the newly unresolved net. Review DRC after routing.

[Verification and eight-port sensor walkthrough](placement-controls-verification.md)
