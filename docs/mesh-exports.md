# Mesh exports

Use one format flag with `export PROJECT [REVISION [ARTIFACT_DIR]]`. The default revision is head. Omit `--board-only` to include copper, placed component envelopes, and orientation marks.

```sh
etchline export usb-uart.etch 2 artifacts --stl
etchline export usb-uart.etch 2 artifacts --obj
etchline export usb-uart.etch 2 artifacts --3mf --board-only
```

The same MCP `export` tool accepts `{"format":"stl","revision":2}`, `{"format":"obj","revision":2}`, and `{"format":"3mf","revision":2,"board_only":true}`. Replies include revision and absolute file paths. When applicable, they include the approximate component IDs, the IDs with missing body geometry, and omitted drills or copper. Board-only output selects the drilled substrate. It omits component and copper diagnostics along with those objects. Artifacts use `board-rN` names for assembled exports and `board-rN-bare` for board-only exports.

| Format | Artifacts | Geometry and materials |
| --- | --- | --- |
| STL | `board-rN.stl` | Binary triangle facets with normals. Interpret coordinates as millimeters. |
| OBJ | `board-rN-obj/board.obj` and `board-rN-obj/board.mtl` | Millimeter coordinates, named objects, indexed vertices, and one diffuse material per object. Keep the two files together. |
| 3MF | `board-rN.3mf` | Explicit millimeter units, named meshes, and core base materials with sRGB display colors. |

OBJ publishes its directory only after staging both files. Repeating the same export to the same location reuses an identical bundle. Use a different artifact directory if the destination already contains a different OBJ bundle. STL and 3MF publish each file after the complete payload is ready.

## Coordinate frame and geometry

All three formats use a right-handed desktop mesh frame. +X points to the right in the native top view, +Y points toward the far edge, and +Z points out of the top face. The lower-left corner of the substrate underside is `[0,0,0]`. The substrate spans 0 to the selected revision’s board thickness in Z. Convert GLB coordinates in meters to STL, OBJ, or 3MF object coordinates by mapping `[x,y,z]` to `[1000x, depth_mm - 1000z, 1000y + thickness_mm / 2]`. On assembled 3MF exports the build items share a vertical translation that raises the lowest object to the build plane. Object coordinates and placement relative to the board are preserved.

Regression tests compare board-only STL, OBJ, and 3MF geometry with a substrate-only GLB for an offset outline, revisioned 2.4 mm thickness, and a drilled hole. The opt-in Open CASCADE STEP readback checks the matching dimensions, hole center, and substrate volume.

Projects without an explicit thickness use a 1.6 mm substrate. Copper is modeled at 35 µm per face. The substrate can have a concave polygonal profile, tessellated native outer arcs, polygonal cutouts, circular holes, and straight plated and non-plated slots. Circular bores and slot caps use 32 segments per full circle. Assembled exports use the same rectangular and rounded-rectangular pad contours as Gerber and SVG. The writers reject a degenerate, open, or inconsistently wound substrate. Etchline reports draft drills that overlap or meet another accepted opening or the board edge. Assembled exports contain separate, potentially touching or overlapping solids. For workflows that require one watertight printable part, export the substrate with `--board-only`. Component model coverage matches the [engineering GLB export](visual-exports.md#glb-scene). Use that GLB export for the individual inner copper solids. Use the [product scene](visual-exports.md#product-scenes-and-copper-inspection) for cosmetic geometry and render materials.

## Board stackup

Save a batch such as `[{"op":"set_board_thickness","thickness_mm":2.4}]` and apply it with `etchline apply PROJECT REVISION BATCH.json`. MCP accepts the same edit array with the expected `revision`. Thickness must be between 0.1 and 10 mm at micrometer precision. Use `inspect PROJECT --stackup` or MCP `inspect` with `{"view":"stackup"}` to read the selected revision's thickness and copper layers. The edit changes substrate thickness. Existing copper layer definitions continue to apply.

A board starts with two copper layers, `top` and `bottom`. Use `{"op":"set_copper_layers","inner":["plane-gnd","plane-power"]}` in the same apply interface to configure four copper layers. Names must be valid, unique identifiers, with `top` and `bottom` reserved. The inner list is ordered from top to bottom. Use an empty list to restore the two-layer configuration. Use `inner_track` with a configured `layer` name, plus the same `id`, `net`, `from`, `to` and `width` fields as a straight track. The copper inspection view and DRC identify inner-layer tracks. Through vias and plated pads connect copper on all layers, and copper inspection lists the layers connected by each via on multilayer boards. Visual previews default to the outer copper faces. Select an inner layer with `--inner-layer NAME` for PNG or SVG, or MCP `inner_layer` with the corresponding export format. Automatic routing searches the configured copper layers and adds through vias by default. Remove tracks and vias that reference an inner layer before removing it. Fabrication bundles include all configured copper layers and a manifest in physical order. KiCad board export writes ordered inner copper layers and supported restricted via spans, along with the board thickness and net classes; copper and dielectric thickness/material values are omitted because Etchline does not model them. Projects with multilayer history use format 2. Histories with native circular copper tracks use format 3. Histories with named inner-layer copper pours use format 4. Histories with polygonal copper-pour cutouts use format 5 so older Etchline versions reject unsupported geometry. New projects with only two-layer straight-track revisions retain format 1.

A via defaults to a through hole. To make a blind or buried via, include e.g. `"span":{"from":"top","to":"plane-gnd"}` in the `via` edit. Both layer names must exist in the selected revision and run in physical top-to-bottom order. The via connects each layer in that inclusive span. Two-dimensional previews show its lands and drill on the selected layers. Fabrication groups drill programs by span. Engineering GLB shows nominal blind and buried bore depths. Other 3D exports diagnose these spans.

## Experimental formats

Add `--experimental` explicitly. Both writers run offline in Rust and both formats stay outside regular MCP discovery.

- `etchline export PROJECT REVISION ARTIFACT_DIR --experimental --step [--board-only]` writes an AP214 substrate with planar faces and analytic circular bores in millimeters. Straight polygon profiles, polygon cutouts, and straight slots use planar boundary faces; slot caps use 64 segments per semicircle. Native board-edge arcs are deterministically tessellated to the profile tolerance (10 µm); the export report identifies the arc count and tolerance under `tessellated_board_arcs`. Assembled exports include separate rectangular component body envelopes when Etchline has a body profile and height; the report lists these approximations as `step_component_envelopes` and lists exact mesh models omitted from STEP as `omitted_step_component_models`. STEP does not preserve external mesh detail. Open CASCADE readback tests cover the legacy rectangular substrate, a polygon profile with a cutout and drill, a straight slot, and component envelopes when run with `ETCHLINE_OCCT_PYTHON`.
- `etchline export PROJECT REVISION ARTIFACT_DIR --experimental --blend [--board-only]` writes a Blender 3.3.21 scene with native meshes, material slots, and metric units. It accepts the substrate and pad geometry described above and uses the mesh frame with meters per Blender unit. The workspace is minimal. Rendering, viewport layout, and other Blender versions are outside the verified subset.

See [Milestone 4 verification](mesh-release-verification.md) for the reference-board workflow, independent readers, and results.
