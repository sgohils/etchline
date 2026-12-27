# Placement and routing controls

## Preview an edit batch

Run `etchline apply PROJECT REVISION BATCH.json --dry-run` or add `"dry_run":true` to an MCP `apply` request. CLI `route` and `reroute` also accept a trailing `--dry-run`. The preview validates the expected revision and runs the same edit and routing logic against a snapshot. It returns added and removed ERC, DRC, and placement findings, plus before and after ratsnest counts and distances. The reply keeps the snapshot's revision and reports whether the board would change. It identifies changed tracks and vias by stable IDs, with a `copper.by_net` breakdown for affected nets, newly stale and cleared routes, and per-net connectivity changes. The preview creates no project, lock, or report files. A later apply still checks its expected revision.

## Add circular copper tracks

Use `arc_track` for an outer copper face or `inner_arc_track` for a configured inner layer. Each edit gives `from`, `mid`, and `to` points in millimeters plus the track width. All three points must define a non-degenerate circle on the native micrometer grid. Geometry checks, connectivity, routing obstacles, and previews use deterministic tessellation with at most 10 µm chord sagitta. Strokes expand by that bound so checks remain conservative; near-boundary connectivity and clearance can therefore report up to 10 µm of extra overlap. Fabrication Gerber output preserves arcs with circular interpolation when the center fits the 4.6 coordinate grid; unrepresentable centers fail with a diagnostic. KiCad board export still rejects boards with arc tracks until it can preserve them.

## Inspect unfinished nets

Call MCP `inspect` with `{"view":"ratsnest"}`. Add `"net":"SDA"` for one net. The reply gives a link count, affected net IDs, missing-pad net IDs, and a JSON report path. Each report entry contains placed pad groups and the suggested links between them, with endpoint IDs and coordinates in micrometers. A net with three placed groups needs two links. Unplaced endpoints appear separately. Etchline uses the same groups for the DRC `unconnected` issue, including plated pads, explicit tracks, vias, and electrical contacts from valid copper fills.

Add `"ratsnest":true` to MCP `export` for a dashed pink overlay on the default PNG or on a PCB SVG. The overlay shows both layers' logical connections, including when viewing a single face. A bottom-face view mirrors the overlay with the board.

## Preview initial placement

Call MCP `inspect` with `{"view":"auto_place","max_placements":8}` or pass the same request to CLI `inspect --request`. The read-only preview scans a deterministic 5 mm grid and returns suggested `place_component` edits for up to 32 unplaced parts. Candidates must fit board boundaries and cutouts, avoid existing courtyards and routing keepouts, and avoid pad-level board-edge, keepout, copper-clearance, and drill conflicts. Existing placements, including locked components, remain fixed. Restrict candidates with `sides` and `rotations`, for example `{"view":"auto_place","sides":["top"],"rotations":[0,180]}`. The response includes constraints and lists parts with no valid candidate under `unsatisfied_restrictions`; parts skipped after the placement or evaluation limit appear under `unsearched_unplaced`. The search caps at 2,048 tested poses. Candidates minimize net proximity: each new pad uses the nearest already placed pad on its net, measured by `max(dx,dy) + floor(414 * min(dx,dy) / 1000)` µm. Equal scores keep the first grid, side, and rotation order. To apply candidates atomically against the expected revision, call MCP `apply` with `{"revision":4,"auto_place":{"max_placements":8,"sides":["top"],"rotations":[0,180]}}` or CLI `apply PROJECT 4 --auto-place-options OPTIONS.json` with the same object. Add `dry_run:true` or `--dry-run` to preview the transaction. The response lists placed, remaining, and unsatisfied references. This option cannot be combined with manual edits or routing.

```powershell
etchline inspect $project --ratsnest
etchline export $project 2 --svg --ratsnest
etchline export $project 2 --side bottom --ratsnest
```

## Keepouts

Use `apply` with a `keepout` edit to reserve routing and copper space. The original rectangle shorthand accepts `min` and `max` in millimeters. Add a simple polygon with `polygon` as a point list; repeat the first point or omit the repeated closing vertex. Polygon coordinates are stored as native top-view micrometers and must be simple, non-self-intersecting, and free of zero-length or overlapping edges. Concave polygons keep their openings usable because routing and DRC use the actual contour rather than its bounding box.

```json
{"revision":1,"edits":[{"op":"keepout","id":"notch","polygon":[[4,2],[8,2],[8,4],[6,4],[6,8],[4,8]]}]}
```

Optional `restrictions` fields default to `true`. Set `tracks`, `vias`, or `pads` to `false` to let that copper class cross or occupy the keepout; DRC, routing, and via stitching honor these settings. Set `pours:false` to let copper pours fill through the shape. Set `components:false` to exclude the keepout from full-courtyard placement checks. Omit `layers` to apply a rule on the entire stack. To limit the rule, list `top`, `bottom`, or configured inner copper layer names. Component restrictions require at least one outer face. Replace the geometry, restrictions, and layers of an existing keepout with `replace:true`.

Run `etchline inspect PROJECT --help-topic keepout` or use MCP `inspect` with `{"topic":"keepout"}` for the edit schema and examples. PNG previews hatch keepouts. SVG previews hatch polygonal and layer-scoped keepouts. A preview of a single layer shows its applicable keepouts.

### Reserve an inner layer from via drilling

Save this batch as `via-keepout.json`. The rectangle blocks vias whose span reaches `signal`. The trace can still cross that layer, and a blind via spanning `plane` to `bottom` stays outside the restriction.

```json
[
  {"op":"outline","min":[0,0],"max":[24,16]},
  {"op":"set_copper_layers","inner":["signal","plane"]},
  {"op":"place","id":"J1","part":"POWER-2","library_revision":1,"at":[3,3],"rotation":0,"side":"top"},
  {"op":"connect","net":"GND","pads":["J1.POS"]},
  {"op":"keepout","id":"no-signal-via","min":[8,5],"max":[16,11],
   "layers":["signal"],"restrictions":{"tracks":false,"vias":true,"pads":false,"pours":false,"components":false}},
  {"op":"inner_track","id":"crossing","net":"GND","layer":"signal","from":[6,8],"to":[18,8],"width":0.25},
  {"op":"via","id":"reaches-signal","net":"GND","at":[10,8],"diameter":0.6,"drill":0.3,
   "span":{"from":"top","to":"signal"}},
  {"op":"via","id":"below-signal","net":"GND","at":[14,8],"diameter":0.6,"drill":0.3,
   "span":{"from":"plane","to":"bottom"}}
]
```

```sh
etchline apply via-keepout.etch 0 via-keepout.json
etchline inspect via-keepout.etch 1 artifacts
etchline export via-keepout.etch 1 artifacts --svg --inner-layer signal
```

The inspection report lists one `keepout` finding, for `via/reaches-signal` and `no-signal-via`. Applying a batch can save copper with DRC findings for review. The router and via stitching use the layer restriction when choosing candidate paths and positions.

## Review or move a component

KiCad footprint import preserves closed line loops, rectangles, and straight-sided polygons on `F.CrtYd` and `B.CrtYd`. Import preview identifies open contours and unsupported primitives such as arcs and circles. For an explicit rectangular courtyard, set `courtyard` in footprint-local millimeters on a native footprint or in KiCad import options.

Placing a part on the bottom mirrors local X and swaps the courtyard faces. Rotation and translation then position each contour on the board. Placement reports and DRC flag positive-area overlaps on a face and enforce 0.25 mm from the board edge and each cutout. Courtyards may touch each other. The placement report lists components with missing courtyard data. It also reports `courtyard_keepout` when a courtyard crosses, touches, or lies inside a routing keepout; polygon keepouts use their actual concave contour rather than their bounds.

Use `{"op":"set_component_lock","id":"U","locked":true}` to keep a placed component's anchor, side, and rotation fixed. A move or move preview that changes the locked pose fails. Unlock with `"locked":false` before moving it. Lock edits are revisioned, and placement reports list locked references. The KiCad board export reports that Etchline placement locks are omitted.

Call `inspect` with `{"view":"placement"}` for the current board. To preview a move without saving, send this request.

```json
{"view":"placement","revision":1,"movement":{"id":"U","at":[10,9],"rotation":0,"side":"top"}}
```

The JSON report includes candidate courtyard bounds and findings, moved pad and hole edge violations, net changes, and any pad attachments the move would break on locked copper. When the board has an outline, the response also links to an SVG of the candidate. Red courtyard outlines have a violation. To commit the move, send the same coordinates and side as a `move_component` edit in `apply` with the expected head revision. The move preserves the part revision, net assignments, and footprint-generated mechanical and legend geometry. PCB component angles accept degrees from 0 up to 360 with millidegree precision. Legacy quarter turns keep their original serialized integer values; arbitrary poses store an optional millidegree angle and a local geometry snapshot so repeated moves do not accumulate rounding drift. Schematic symbols retain quarter-turn angles. A changed pad on a net with explicit copper makes that net stale until cleared or rerouted.

## Compare two revisions

Call `inspect` with `{"view":"compare","against":1,"revision":2}`. The reply describes the older selection under `before` and the selected revision under `after`. Both revision numbers may refer to historical snapshots. Omitting `revision` selects head. The report lists footprint additions, removals, and changes, before and after courtyard findings, and per-net link counts and signed length deltas. Add `"copper_diff":"top"`, `"bottom"`, or a named inner layer to create a deterministic SVG overlay and report added, removed, or modified tracks, vias, pads, drill openings, and filled-pour regions. Offset drill centers appear in pad drill geometry. The board outline and selected physical layer must match across the revisions. The SVG uses green for additions, red for removals, and amber for changes. The CLI shortcut is `etchline inspect PROJECT REVISION --copper-diff AGAINST LAYER [ARTIFACT_DIR]`.

Add `"silk_diff":"top"` or `"bottom"` to compare silkscreen lines and text strokes. The deterministic SVG and report use the same addition, removal, and modification colors. Silkscreen comparisons also require unchanged board outline geometry. CLI syntax: `etchline inspect PROJECT REVISION --silk-diff AGAINST SIDE [ARTIFACT_DIR]`.

Set `"schematic_diff":true` to create a deterministic before-and-after schematic SVG and a structured symbol/net change report. This preserves each revision's own layout, so the two sheets appear side by side. CLI syntax: `etchline inspect PROJECT REVISION --schematic-diff AGAINST [ARTIFACT_DIR]`.

## Differential-pair definitions

Define a pair with `{"op":"differential_pair","id":"USB","nets":["DP","DM"],"spacing_mm":0.2,"width_mm":0.25,"max_length_mm":100,"max_skew_mm":0.05}`. List the positive net first. Pair width becomes the minimum trace width used by routing and DRC for both nets; undersized tracks report `differential_pair_width` with measured and required micrometers. Spacing is measured copper edge to copper edge, and becomes a minimum clearance between the pair nets during routing and DRC. Violations report `differential_pair_spacing` with measured and required micrometers, pair ID, and affected copper. The optional length limit applies to each leg, and skew limits the difference between leg lengths. Both nets must exist and may each belong to only one pair. Use `delete_differential_pair` with the same ID before redefining a pair or deleting either net. CLI `inspect --rules` and MCP `inspect` with `view:"rules"` list the saved values in micrometers. Fully connected, unbranched routed legs are checked using straight centerline lengths and native arc lengths, summed and rounded to the nearest micrometer. Branches include same-layer track endpoints that meet the interior of a straight or arc track. Branched legs and legs with detached same-net tracks report `differential_pair_route_ambiguous` with affected track IDs and do not produce length or skew values. DRC reports `differential_pair_max_length` or `differential_pair_skew` with measured and allowed lengths plus the pair and track IDs. Checks are omitted while either leg is stale, disconnected, unavailable, or unrouted. These are geometric lengths, not propagation-delay estimates.

To route both nets together, add or select the pair and run `etchline route PROJECT REVISION pair USB` or MCP `apply` with `"route":"route pair USB"`. The router plans both legs against the same candidate, applies the stored widths and inter-net clearance, and commits only when both connect and share at least one copper layer. If either leg fails, neither candidate leg is saved. The router plans the legs sequentially, so this does not guarantee a constant gap along bends; DRC reports clearance violations. Paired via transitions and automatic length tuning remain unsupported; use the pair length/skew checks to inspect the resulting routes.

The router searches all configured copper layers and creates through vias by default. Use `{"op":"set_via_spans","net":"SDA","spans":[{"from":"top","to":"signal"}]}` to restrict new automatic vias for a net. Each partial span allows transitions between its named endpoints, with lands on every layer in its inclusive interval. Include `{"from":"top","to":"bottom"}` to also allow through vias, or pass an empty list to restore the default. Where a listed partial span and a through via both address the same transition, the router chooses the partial span. Stackup inspection reports the saved rules. Manual via placement continues to accept any valid span.

The placement estimate is the minimum spanning tree of placed pad centers. The remaining estimate uses the same algorithm with each electrically connected group contracted to one node. An edge between groups uses their closest pair of pad centers under the integer octile distance `max(dx,dy) + floor(414 * min(dx,dy) / 1000)`, measured in micrometers. Equal-length candidates are ordered by pad ID, with the first group chosen by pad ID. Both estimates omit missing pads, obstacles, layer changes, and via costs.

## Plane via stitching

Add deterministic through vias to filled top and bottom pours with `{"op":"stitch_vias","id_prefix":"GND-STITCH","net":"GND","pitch_mm":5,"clearance_mm":0.25,"edge_setback_mm":1,"avoid_keepouts":true}`. Stitching requires a matching pour for the net on both outer copper layers and a permitted through-via span. Candidate points follow the board-origin pitch grid and are kept only where both resolved fills contain the point, board-edge setback and copper clearances pass, and (by default) no via-restricting keepout intersects the via. Via land and drill use the net's configured routing-via dimensions. IDs use the requested prefix and a stable increasing suffix. If no candidate qualifies, the edit fails atomically. Stitching does not generate links between inner-layer planes or choose blind/buried vias.

## Local board viewer

Run `etchline view PROJECT` to start the offline viewer on `127.0.0.1:8765`, or pass a port and artifact directory. The page shows any declared copper layer, a selected schematic sheet (enter its sheet ID, or `root`), and copper, silkscreen, or schematic diffs for selected saved revisions. Its **3D preview** opens `/3d` and draws the current supported GLB mesh with a bundled flat-shaded isometric canvas renderer; transformed nodes and external model extensions show an explicit unsupported message. GLB responses are capped at 64 MiB. The page polls the revision head every two seconds and refreshes the selected view after a new revision appears. The history selector is capped at the latest 100 revisions. MCP clients can call `viewer` with `{"action":"start","port":0}` to choose an available loopback port and `{"action":"stop"}` when finished. The service accepts only fixed same-host GET routes, rejects request bodies and headers above 8 KiB, caps responses at 64 MiB, has no external assets, and shuts down with the stop action or the CLI session.

Run `cargo test --locked --test agent_workflow` to verify dry-run, commit, revision comparison, viewer history refresh, and MCP viewer lifecycle together.

Both move previews and revision comparisons can route disposable copies of the before and after boards under the same search limits. The report gives connection counts, added copper, physical DRC findings, unresolved endpoint groups, and retry outcomes for each side. Use the `placement` or `compare` help topic for trial options.

The CLI accepts the same JSON inspect requests through `etchline inspect PROJECT --request REQUEST.json [ARTIFACT_DIR]`. For syntax at the tool, use `inspect` with a help topic such as `ratsnest`, `placement`, or `compare`. The CLI form is `etchline inspect PROJECT --help-topic compare`.

Save the move-preview JSON above to `move.json` and run `etchline inspect board.etch --request move.json artifacts`. Replace the component ID and revision with values from your project. Review the report and candidate SVG before applying `move_component`.

## Keep hand-routed copper fixed

Call `inspect` with `{"view":"copper","net":"3V3"}` to find stable IDs and lock status. Use IDs such as `track/feed` and `via/feed`, which distinguish objects with identical names. Lock or unlock them with revisioned edits.

```json
{"revision":2,"edits":[{"op":"lock_copper","objects":["track/feed","via/feed"]}]}
```

`clear_route` removes only unlocked tracks and vias on the specified net. The reply's `cleared_routes` lists retained IDs per net, with large reports returned by path. To replace locked copper, put `unlock_copper`, `delete_copper`, and the new track or via edit in order in one batch. A move that electrically detaches a pad from locked copper rejects the batch and returns component, pad, net, and locked object IDs under `details.locked_pad_conflicts`.

Use `reroute` to repair selected nets or the full board. On crowded boards the router starts with distribution nets, then gives tighter pad access priority. A bounded recovery pass can remove nearby autorouted copper in a copy and try the unresolved net before rebuilding the affected nets. The copy replaces the current result when it reduces remaining connections, preserves complete nets, and adds no physical DRC findings. Locked tracks and vias are retained. Hand-routed copper and copper from older projects require explicit opt-in to rip-up. See the `route` help topic for syntax and limits.

An unresolved route returns a short summary and a report with each remaining connection's endpoint groups, reason, and nearby IDs. The report records which nets each retry tried and why it was accepted or rolled back. Nearby objects help locate congestion even when the search stopped at its node limit.

[Verification and eight-port sensor walkthrough](placement-controls-verification.md)

## Terminal matching for coupled pair routing

A coupled route requires two explicit terminal matches, one at the start and one at the goal. Each match names a positive pad and a negative pad. The order of the nets in the pair definition gives their polarity. Etchline resolves schematic net bindings before it checks pad membership. Each resolved net must have exactly two terminals, with one assigned to each end. Branches require a separate routing strategy.

For a pair with nets `["USB_DP", "USB_DM"]`, suppose connector pads `J1.1` and `J2.3` belong to `USB_DP` and pads `J1.2` and `J2.4` belong to `USB_DM`.

| End | Positive pad | Negative pad |
| --- | --- | --- |
| Start | `J1.1` | `J1.2` |
| Goal | `J2.3` | `J2.4` |

Exchanging the two pads in the goal match is a polarity error, even if a mirrored footprint makes that assignment look shorter. If four pads lie at the corners of a square with the positive pads on one side and the negative pads on the other, several candidate pairings are possible. The caller still supplies both matches. Pad proximity, connector reference and pin numbering do not establish a match.

The maximum breakout defaults to **0.5 mm**. It limits the uncoupled centerline length of each leg between its selected pad contact and the coupled corridor at each end. The limit is independent of the trace-to-trace gap. A caller can set a different breakout limit for a pair.

Save the matches under `terminals.start` and `terminals.goal` in a `differential_pair` edit. Each object takes `positive` and `negative` pad IDs. Add `max_breakout_mm` to override the default.

Run `etchline route PROJECT REVISION pair USB --coupled` or send `{"revision":3,"route":"route pair USB --coupled"}` to MCP `apply`. Add `--dry-run` on CLI or `"dry_run":true` in the request to preview both legs. Both legs follow a shared copper layer and change layers together through compatible via spans. A failed search or final rule check rejects the revision. The existing sequential `route pair ID` command remains available for all pair definitions.

The rules report lists `planar_track_length_um` and `estimated_via_barrel_depth_um` separately for each pair net. Through vias use the saved board thickness. Partial vias use their fraction of the ordered copper stack and assume equally spaced layers. The estimate describes the physical barrels and does not change the planar length or skew checks.

## Tune the shorter leg of a pair

Send `{"view":"pair_tuning","pair_tuning":{"pair":"USB","max_added_mm":0.8,"search_nodes":200}}` to MCP `inspect` or save it as a JSON request for `etchline inspect PROJECT --request REQUEST.json`. The preview searches straight, unlocked copper on the shorter net. It reports the baseline skew, added copper length, and residual skew for each alternative. If the request reaches its probe limit, `exhausted` is true and the report contains the alternatives it could verify.

Apply an alternative by passing its `edit` object in an `apply` batch at the preview revision. The edit repeats the clearance and skew checks against the current board and refuses a stale path. Use `--dry-run` to preview the batch's rule and length changes.

## Repair a blocked track corner

Run this example from an empty directory. Save the following edits as `corner.json`. Edit and selection coordinates are in millimeters.

```json
[
  {"op":"outline","min":[0,0],"max":[20,16]},
  {"op":"place","id":"A","part":"POWER-2","library_revision":1,"at":[2,13],"rotation":0,"side":"top"},
  {"op":"connect","net":"N","pads":["A.POS"]},
  {"op":"track","id":"first","net":"N","side":"top","from":[3,4],"to":[7,4],"width":0.25},
  {"op":"track","id":"second","net":"N","side":"top","from":[7,10],"to":[7,4],"width":0.25},
  {"op":"keepout","id":"block","min":[5,5.5],"max":[6,6.5]}
]
```

```sh
etchline apply corner.etch 0 corner.json
printf '%s\n' '{"view":"route_pick","track_point":{"track":"first","at":[7,4]}}' > pick.json
etchline inspect corner.etch --request pick.json
cp corner.etch before.etch
```

The pick returns `split_at_um: [7000, 4000]` at revision 1. Try dragging the selected joint to `[7,8]` and preview the edit.

```sh
printf '%s\n' '[{"op":"drag_track_corner","tracks":["first","second"],"at":[7,8]}]' > blocked.json
etchline apply corner.etch 1 blocked.json --dry-run
cmp corner.etch before.etch
```

The preview exits with `invalid_edit`. The new first segment passes through the `block` keepout. The response names `track/first` and `block` under `details.drc.added`, and `cmp` confirms that the project still matches revision 1.

```sh
printf '%s\n' '[{"op":"drag_track_corner","tracks":["first","second"],"at":[3,6]}]' > repair.json
etchline apply corner.etch 1 repair.json --dry-run
cmp corner.etch before.etch
etchline apply corner.etch 1 repair.json
printf '%s\n' '{"view":"route_pick","track_point":{"track":"first","at":[3,6]}}' > pick.json
etchline inspect corner.etch --request pick.json
```

The second preview reports an empty `drc.added` array and a centerline length change from 10,000 µm to 7,657 µm on net `N`. Applying the edit saves revision 2. The last pick confirms the new joint at `[3000,6000]` µm.

| Track | Revision 1 endpoints (µm) | Revision 2 endpoints (µm) |
| --- | --- | --- |
| `first` | `[3000,4000]` → `[7000,4000]` | `[3000,4000]` → `[3000,6000]` |
| `second` | `[7000,10000]` → `[7000,4000]` | `[7000,10000]` → `[3000,6000]` |

## Place a connector against a board edge

The first outline segment in this rectangular example runs from `[0,0]` to `[16,0]`. The connector's local top edge faces outside the board. With its center 0.8 mm from the edge and a 1 mm half-height courtyard, the connector overhang is 0.2 mm. The selected pads are 3.2 mm apart.

Save the following edits to `connector.json` and apply them to an empty project.

```json
[
  {"op":"outline","min":[0,0],"max":[16,12]},
  {"op":"footprint","id":"port","revision":1,"description":"Edge connector example","source":"Etchline example","courtyard":{"min":[-1,-1],"max":[1,1]},"pads":{"1":{"at":[0,0],"diameter":0.6}}},
  {"op":"place","id":"J1","part":"port","library_revision":1,"at":[7,0.8],"rotation":0,"side":"top"},
  {"op":"place","id":"J2","part":"port","library_revision":1,"at":[7,4],"rotation":0,"side":"top"},
  {"op":"set_connector_placement","component":"J1","segment":0,"facing":"top","maximum_setback_mm":0.2,"maximum_overhang_mm":0.3},
  {"op":"set_placement_pad_distance","id":"short-feed","pads":["J1.1","J2.1"],"maximum_mm":3.5}
]
```

```sh
etchline apply connector.etch 0 connector.json
etchline inspect connector.etch --placement
```

Open the placement JSON and check `edge_distances` for the closest profile segment and courtyard point. The `constraint_conflicts` entry records the measured and allowed values when a move exceeds a limit. Try the following request with `etchline inspect connector.etch --request move.json`.

```json
{"view":"placement","revision":1,"movement":{"id":"J2","at":[7,4.5],"rotation":0,"side":"top"}}
```

The selected pad distance becomes 3.7 mm. The preview reports a 200 µm excess against `short-feed`, and the saved board stays at revision 1.


## Review a measured move and save its sign-off evidence

Use the placement preview to check the candidate courtyard against the board
edge. Review the measured gap and minimum in the report before applying the
correction. Inspect the saved revision with the same measured request and
`layout_review_evidence` enabled to retain its source revision, inputs, and
results together. This local example uses a synthetic board and a 1 mm
clearance requirement.

```sh etchline-verify
python3 - "$ETCHLINE_FIXTURES/../tests/fixtures/layout_edit/documented_review.json" <<'PY'
import json
from pathlib import Path
import subprocess
import sys
from zipfile import ZipFile

fixture = json.loads(Path(sys.argv[1]).read_text())
expected = fixture["expected"]

def run(*arguments):
    return json.loads(subprocess.check_output(["etchline", *arguments], text=True))

def dump(path, value):
    Path(path).write_text(json.dumps(value))

def inspect(revision, movement, evidence=False):
    dump("request.json", {
        "view": "placement", "revision": revision, "movement": movement,
        "placement_limits": fixture["limits"], "layout_review_evidence": evidence,
    })
    reply = run("inspect", "board.etch", "--request", "request.json", "review")
    checked = json.loads(Path(reply["report"]).read_text())
    return reply, checked["placement_limits"]["edge_clearance"]

dump("initial.json", fixture["initial"])
assert run("apply", "board.etch", "0", "initial.json")["revision"] == 1
before = Path("board.etch").read_bytes()
_, failed = inspect(1, fixture["rejected"])
assert not failed["passed"] and failed["gap_um"] == expected["failed_gap_um"]
_, corrected = inspect(1, fixture["correction"])
assert corrected["passed"] and corrected["gap_um"] == expected["corrected_gap_um"]
assert Path("board.etch").read_bytes() == before
dump("correction.json", [{"op": "move_component", **fixture["correction"]}])
applied = run("apply", "board.etch", "1", "correction.json")["revision"]
assert applied == expected["applied_revision"]
reply, outcome = inspect(applied, fixture["correction"], evidence=True)
assert outcome["passed"]
with ZipFile(reply["layout_evidence"]) as review:
    assert json.loads(review.read("manifest.json"))["source"]["revision"] == applied
    assert json.loads(review.read("review.json"))["placement_limits"]["edge_clearance"] == outcome
PY
```
