# Polygonal boards and plated slots

The verification fixture imports a concave outline with two cutouts and a connector with two plated slots. The connector sits on the bottom face at a 90° component rotation. Its copper uses a rotated rectangle and a rotated rounded rectangle. The router connects both pins to a resistor on the far side of the larger cutout.

## Replay the fixture

Run the Rust test from the repository root. The test launches MCP over stdio, imports the SVG and the KiCad footprint, places and routes the board, and inspects and exports the selected revision. It repeats the workflow through the CLI with the equivalent DXF outline.

```powershell
New-Item -ItemType Directory -Force .dev/priority5 | Out-Null
$env:ETCHLINE_BROADER_DEMO_DIR = Join-Path .dev/priority5 ("replay-" + [guid]::NewGuid())
cargo test --locked --test broader_geometry broader_geometry_workflow -- --nocapture
Remove-Item Env:ETCHLINE_BROADER_DEMO_DIR
```

Input files are the [SVG profile](../fixtures/imports/broader-board.svg), [DXF profile](../fixtures/imports/broader-board.dxf), [KiCad connector](../fixtures/imports/broader-connector.kicad_mod), and [placement and nets](../fixtures/imports/broader-board-placement.json).

The output contains the MCP request and response transcript `mcp.jsonl` and separate `mcp` and `cli` artifact directories. In the MCP outputs, `board-r4.etch` is the routed native snapshot, `board-r4-fab.zip` holds the production files, and `board-r4.png`, `board-r4.svg`, `board-r4.glb`, and `board-r4-bare.stl` show the same revision. Revision 5 adds a bottom copper pour and has its own SVG and fabrication ZIP. The test also writes bare OBJ, 3MF, and experimental BLEND meshes.

## Format limits

| Format | Supported geometry |
| --- | --- |
| Native apply, SVG import, DXF import | One simple outer contour with straight segments, or native circular arc segments on the outer contour through a `board_profile` edit. Cutouts are separated straight or supported circular-segment contours. Native input repeats each first vertex to close its contour. SVG joins supported straight and circular outer edges, and DXF joins supported straight and circular outer edges. Unsupported or lossy geometry receives a diagnostic. |
| Native outer arcs | `outer_segments` retains ordered line and circular arc (`start`, `mid`, `end`) geometry in micrometers alongside a readable tessellated `outer` polygon. Routing, DRC, pours, PNG previews, GLB, STL, OBJ, 3MF, and experimental BLEND use the same deterministic tessellation. SVG preserves the outline with native arc commands. Use `cutout_segments` for curved interior loops. |
| KiCad footprint and native offline parts | Circular, oval, rectangular, and rounded-rectangular copper. Plated slots have straight centerlines, round ends, and may be offset relative to the copper. Custom and per-layer copper, non-plated slots, and offset circular drills are outside this subset. |
| Gerber X2 and Excellon | Linear and supported circular profile centerlines, rectangular and rounded-rectangular copper and apertures, and straight slots as `G85` cycles in their respective plated or non-plated drill programs. The fabrication origin is the lower-left corner of the outline bounding box. All layers and drill files share the top-view frame. Native arcs use circular interpolation when their centers fit the 4.6 fixed coordinate format exactly. Unsupported center offsets produce an export error. |
| PNG, SVG previews | Outlines and cutout openings, shaped lands, round drills, and slots. The bottom view mirrors the display. |
| GLB, STL, OBJ, 3MF, experimental BLEND | Concave polygonal substrate with through-cut polygonal openings, round bores, and straight slots. Circular bores and slot caps are tessellated. The model omits drill plating. |
| Experimental STEP | Bare substrate with polygon profiles, cutouts, circular bores, and straight plated or non-plated slots. The exporter returns an explicit error for assembly or native board-edge arcs. |
| KiCad board export | Straight `Edge.Cuts` lines, exact circular outer arcs, and supported board-level non-plated capsule slots. Supported circular cutouts use the same KiCad arc representation. |

### Non-plated board slots

Use a `board_slot` edit with an ID and `slot` containing its center, width, end-to-end length and optional clockwise rotation. For example, `{"op":"board_slot","id":"key","slot":{"center":[8,6],"width":0.8,"length":4}}` adds a 4 mm long slot with a 0.8 mm tool width. CLI batches and MCP apply use the same object. The opening participates in clearance checks, routing and pours. Non-plated slots export in the non-plated drill program, as supported Edge.Cuts capsule contours in KiCad, and as openings in supported meshes. KiCad Edge.Cuts carries no plating metadata, so imported Edge.Cuts slots are assumed non-plated. Experimental STEP emits analytic capsule bores for straight slots.

### Native outer arcs

Use a `board_profile` edit with `outer_segments`: an ordered closed loop of `{"type":"line","start":...,"end":...}` and `{"type":"arc","start":...,"mid":...,"end":...}` segments in millimeters. The three arc points uniquely determine the circular arc and are stored in that exact order in micrometers. Use `cutouts` for closed polygonal point lists and `cutout_segments` for closed curved loops. A single edit can contain both kinds. A linear profile edit keeps the existing serialization and artifact bytes.

The server validates segment continuity, closure, finite non-collinear circular arcs, tessellated contour topology, bounds, and saved-history consistency. Existing consumers share one deterministic tessellation of each arc targeting a 10 µm maximum chord sagitta with a hard cap of 512 chords per arc. Coordinates are rounded to native micrometers. Edge-clearance calculations add 11 µm on curved profiles to account for chord and grid error. Circles whose required chord count exceeds the cap, or whose arc geometry leaves the native coordinate range, are documented limits; writers that need exact arcs (experimental STEP) diagnose the unsupported mapping instead of silently emitting chords.

Ask `inspect PROJECT --help-topic board_profile` for an example. MCP `inspect` with `{"view":"profile"}` reports `outer_segments_um`, `arc_count`, and the tessellation tolerances for arc profiles.

The Gerber, PNG, SVG, and mesh writers share the rounded-rectangle contour at micrometer resolution. Router and DRC distance checks use the analytic shape. Ask `inspect PROJECT --help-topic board_profile` or `inspect PROJECT --help-topic pad_geometry` for examples. MCP `inspect` views `profile` and `pads` write reports with native coordinates, placed land geometry, and slot centerline endpoints.

Use an `add_rounded_cutout` edit with `center` and `width` to add a circular opening to the current profile. For a capsule, add an end-to-end `length` greater than the width and optionally a clockwise `rotation` in degrees. Both forms must fit the native micrometer grid exactly. For example, `{"op":"add_rounded_cutout","center":[14,12],"width":2,"length":6,"rotation":90}` adds a vertical capsule to the selected board revision. Existing cutouts are retained, and the batch fails if the new opening touches the outline or another cutout.

Gerber `outline.gbr` writes supported outer arcs using multi-quadrant circular interpolation. The exporter uses the Gerber 4.6 millimeter format, so exact center offsets must fit the nanometer coordinate grid and the format's field width. Polygonal cutouts continue using linear interpolation. Circular cutouts follow the same exact center rules as the exterior. [Ucamco Gerber Layer Format Specification](https://www.ucamco.com/files/downloads/file_en/456/gerber-layer-format-specification-revision-2023-08_en.pdf#page=83).

## Verification

- The independent Rust Gerber reader matches 14 profile edges and both shaped lands on both copper and mask faces. A separate Excellon reader verifies both plated slots against the native centers, widths, and endpoints in the shared fabrication frame.
- PNG samples and parsed SVG paths match the cutouts and slots. Independent GLB and STL readers check for openings on both faces. The OBJ, 3MF, and BLEND writers successfully export the same substrate.
- Routing and pours clear both cutouts and the concave edge. The check report identifies a deliberately crossed cutout and a track through a plated slot. The test checks atomic failure, undo, historical export, and byte-identical fabrication, SVG, and GLB with the CLI replay.
- The offline library test publishes the connector, imports its pack into a fresh catalog, and checks the placed lands and slots after an offline replay.

The retained run is in `.dev/priority5/review`. Revision 4 has two routed nets, ten tracks, and zero DRC issues. Revision 5 also has zero issues. Revision 6 deliberately crosses a cutout and the first slot. DRC reports `board_edge` and `slot_track_overlap` for that track.

| Plated slot | Center in fabrication mm | Tool-center endpoints in fabrication mm | Tool width |
| --- | --- | --- | --- |
| J1.1 | (6.000, 15.000) | (5.650, 14.394) to (6.350, 15.606) | 0.800 mm |
| J1.2 | (6.000, 20.000) | (5.700, 20.520) to (6.300, 19.480) | 0.900 mm |

Re-run the compatibility baseline with `cargo test --locked --test mcp fabrication_reference_workflow -- --nocapture`. The revision 2 USB-to-UART fabrication ZIP matches checkpoint `3860a33673835631889d5a668fe2a6c6754ae69e` byte for byte. Its SHA-256 is `bec3ccf70a6897c9933e716c16a3159c569889fd5c546f5c8fafb779dad21245`.

Re-exporting the saved checkpoint project at revision 2 with the new release executable produced the same archive. The stripped Windows GNU binary grew from 5,483,520 to 5,683,712 bytes, an increase of 200,192 bytes (3.65%). Both measurements used Rust 1.100.1 and `cargo rustc --locked --release --bin etchline -- -C strip=symbols`.

`cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D warnings`, and `cargo test --locked` passed. The test suite ran 97 tests and skipped 12 existing opt-in tests.
