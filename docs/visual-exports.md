# SVG and GLB exports

Use `export PROJECT [REVISION [ARTIFACT_DIR]] --svg` or `--glb`. These flags select one format per call. MCP uses `{"format":"svg","revision":6}` or `{"format":"glb","revision":6}`. Omitting the revision selects head. The replies contain the selected revision and absolute artifact paths. Both formats require a board outline.

The default export still writes the PNG and native project. `--fab` still produces the existing fabrication bundle.

## SVG top view

`board-rN.svg` uses physical width and height in mm and a matching `viewBox`. The origin is the selected outline's upper-left corner, with native positive X and Y pointing right and down. Copper strokes have round caps. Amber identifies top copper and blue identifies bottom copper. Through-hole lands and vias appear in both copper groups. The drill overlay includes plated and non-plated hits.

## GLB scene

`board-rN.glb` contains its geometry and materials in a single glTF 2.0 binary. `board-rN-glb.json` records the revision, frame, thickness, approximations, approximate body reference IDs, and missing body reference IDs.

- The right-handed scene uses meters. +X follows native +X, +Y points toward the top copper, and +Z follows native +Y. Scene X and Z are zero at the native outline's upper-left. Scene Y is zero at the board midplane. For a top view matching the SVG, view from +Y with −Z toward the top of the screen.
- The board is nominally 1.6 mm thick. Each copper face is 35 µm thick. The top copper spans +0.800 to +0.835 mm and bottom copper spans −0.835 to −0.800 mm. Through holes cut the board body and open their matching copper rings. Circles and capsule ends use a 32-segment full-circle resolution.
- Parts with dimensions use solid envelope boxes and a small marker on the outer face near the local minimum-X/minimum-Y corner. The mark indicates the transform and has no pin semantics. Bodies use the same local-X mirror for bottom placement and the same rotation as the pads. The opposite side's bodies project away from the board midplane. Wires, cables and parts without dimensions appear in the missing-model list.
- Body, bore and copper geometry are schematic. Plating, solder mask, legend, and external 3D models are omitted. Draft drills that overlap, touch an accepted drill, or meet or cross the board edge can be omitted from the substrate and are listed in the report. Invalid annuli are listed separately under omitted copper.
