# SVG and GLB exports

Use `export PROJECT [REVISION [ARTIFACT_DIR]] --svg` or `--glb`. These flags select one format per call. MCP uses `{"format":"svg","revision":6}` or `{"format":"glb","revision":6}`. Omitting the revision selects head. The replies contain the selected revision and absolute artifact paths. Both formats require a board outline.

The default export writes the inspection PNG and native project. The PNG includes a layer key below the board. Copper layers, lands, vias, drills, and board silkscreen have distinct treatments. Where space allows, the renderer adds a muted inspection reference for components without a silkscreen reference.

Add `--side top` or `--side bottom` to a PNG or SVG export. MCP accepts a `side` field. The explicit views show one face's artwork and copper, along with the lands and drills visible from that face. The bottom view reflects the board horizontally so bottom text reads from underneath. The default combined view shows both sides in the top-view frame. Use `--fab` for production files. [Silkscreen editing and checks](silkscreen.md)

## SVG top view

Export both faces to the same artifact directory. The side suffix keeps the two files distinct.

```sh
etchline export board.etch 2 artifacts --svg --side top
etchline export board.etch 2 artifacts --svg --side bottom
```

Open `board-r2-top.svg` and `board-r2-bottom.svg`.

`board-rN.svg` uses the outline bounding box in mm for its width, height, and `viewBox`. The outer profile and internal cutouts form a compound path. PNG and SVG clip the artwork to the board. Copper strokes have round caps. Amber identifies top copper and blue identifies bottom copper. Through-hole lands and vias appear in both copper groups in the combined view. The drill overlay shows circular hits and straight plated and non-plated slots. The `silk-top` and `silk-bottom` groups hold the legend geometry and marking IDs. The `references` group contains the inspection-only text.

To inspect one named inner copper layer, run `etchline export PROJECT REVISION ARTIFACT_DIR --svg --inner-layer NAME`. Omit `--svg` for PNG. MCP uses `{"format":"svg","inner_layer":"NAME"}` or `"format":"preview"` for PNG. The selected view uses the native top-view frame and includes copper and drills present on that layer. The two outer faces continue to use `--side`.

## GLB scene

`board-rN.glb` contains its geometry and materials in a single glTF 2.0 binary. `board-rN-glb.json` records the revision, frame, thickness, approximations, approximate body reference IDs, and missing body reference IDs.

- The right-handed scene uses meters. +X follows native +X, +Y points toward the top copper, and +Z follows native +Y. Scene X and Z are zero at the upper-left corner of the outline bounding box. Scene Y is zero at the board midplane. For a top view matching the SVG, view from +Y with −Z toward the top of the screen.
- The board uses the selected revision’s substrate thickness, centered at the GLB midplane. Each copper face is modeled at 35 µm. At the default 1.6 mm thickness, the top copper spans +0.800 to +0.835 mm and the bottom copper spans −0.835 to −0.800 mm. Through holes cut the board body and open their matching copper rings. Circles and capsule ends use a 32-segment full-circle resolution.
- On multilayer boards the engineering scene puts tracks and through-plated lands in named `inner/LAYER/…` mesh nodes. A viewer can hide the opaque board to inspect them. The report lists each nominal center and copper thickness. Centers are spaced evenly through the substrate and foil is limited to half the spacing on dense stacks. These depths are visualization assumptions. Engineering GLB includes blind and buried bores that end at the far edges of the nominal endpoint foils. Their inner depth is a visualization assumption. The product scene still diagnoses these bores.
- Parts with dimensions use solid envelope boxes and a small marker on the outer face near the local minimum-X/minimum-Y corner. The mark indicates the transform and has no pin semantics. Bodies use the same local-X mirror for bottom placement and the same rotation as the pads. The opposite side's bodies project away from the board midplane. Wires, cables and parts without dimensions appear in the missing-model list.
- Select `Assembled top` or `Assembled bottom` in a viewer that supports glTF cameras. The orthographic cameras fit to the assembled model's bounds and show the surface and board edge. The top view keeps native +X pointing toward screen right.
- Laminate edges and drill walls, mask-covered faces and traces, exposed lands, and package envelopes use distinct materials. The mask is a surface appearance. Plating, legend, and external 3D models are omitted. Draft drills that overlap, touch an accepted drill, or meet or cross the board edge can be omitted from the substrate and are listed in the report. Invalid annuli are listed separately under omitted copper.

See the [reference render comparison](design-visual-verification.md) for artifacts, timings, and byte-for-byte fabrication checks.

## Product scenes and copper inspection

Use the render command for an indexed GLB with package geometry, plated bores, solder, saved silkscreen, and studio camera positions. It runs offline and needs no renderer.

```sh
etchline render board.etch 2 artifacts --preset high --view isometric
etchline render board.etch 2 artifacts --view bottom --solder-mask matte_black --surface-finish hasl
etchline render board.etch 2 artifacts --view copper --board-thickness-mm 1.6 --copper-thickness-um 35
etchline render board.etch 2 artifacts --resolution 3840x2160 --transparent
```

The revision and artifact directory are optional. The result contains `board-rN-render.glb` and its companion `board-rN-render.json`. The JSON report records frame, thickness, scene settings, model coverage, selected camera, mesh storage counts, and geometry diagnostics. The reply also reports elapsed export time in milliseconds. Project files and fabrication geometry are read-only during rendering. Use `export --glb` for the engineering mesh shared with the physical solid exports.

MCP uses the same `export` tool with a `render` object. Ask `inspect` for `{"topic":"rendering"}` to get the options and an example.

```json
{
  "format": "glb",
  "revision": 2,
  "render": {
    "preset": "high",
    "view": "isometric",
    "solder_mask": "matte_black",
    "surface_finish": "enig",
    "width": 3840,
    "height": 2160,
    "transparent": true
  }
}
```

- Geometry presets `draft`, `standard`, and `high` target chord errors of 12, 4, and 1 µm when generating arcs. Full circles use 12–256 segments. The native rounded pad contour remains in micrometers. Repeated procedural package revisions share indexed mesh data, with individual named placement transforms.
- Views `isometric`, `top`, `bottom`, `front`, `rear`, and `low` frame the entire assembly. `connector` and `macro` frame recognized connector geometry and a modeled component, respectively. They can crop the board intentionally. `substrate` exports the drilled laminate. `copper` omits component bodies and mask so the chosen inspection colors show both native copper faces.
- The solder-mask palette includes `green`, `black`, `blue`, `red`, `white`, and `purple`. Prefix each with `matte_` for the higher-roughness finish. Surface finishes are `enig` and `hasl`. Laminate thickness defaults to the selected revision’s setting and copper thickness to 35 µm. Overrides apply to the render scene and can be repeated in a render script. Width, height, and transparency are passed to the companion renderer as presentation settings.
- Copper uses saved tracks, pad contours, vias, and the native pour fill. Mask openings use fabrication aperture settings, including disabled apertures and tented routing vias. Plated circular holes and slots share the nominal finished bore geometry. Legend geometry uses the saved fabrication strokes and clips them to remaining mask. Rendering substitutes finely sampled surfaces for the full stack of physical coatings and a nominal meniscus for solder. LED lenses are passive and use transmission where the reader supports it.

### Offline component resolution

A model associated with the selected catalog part revision takes precedence. If the model is unavailable, the report records the missing asset and the scene tries a dimensional package generator, the saved body envelope, or a missing-body diagnostic. Wire terminations and bare lands keep their footprint appearance. The checked-in generators are parametric geometry with recorded nominal dimensions. No manufacturer meshes ship with the executable. [Package keys and verification](rendering-verification.md)

### Blender stills and render-ready scenes

Run the optional Blender runner with a render GLB. The report next to the GLB supplies the selected camera, output dimensions, and transparency. Command-line dimensions can override the report.

```sh
blender -b --python-exit-code 1 --python tests/support/render_visual_scenes.py -- \
  artifacts/board-r2-render.glb --preset showcase --device auto --output uart.png
blender -b --python-exit-code 1 --python tests/support/render_visual_scenes.py -- \
  artifacts/board-r2-render.glb --preset studio --blend uart.blend --scene-only
```

| Preset | Resolution | Maximum Cycles samples |
| --- | ---: | ---: |
| Draft | 1280 × 960 | 24 |
| Studio | 2560 × 1920 | 96 |
| Showcase | 3840 × 2160 | 160 |

Set `--resolution WIDTHxHEIGHT`, `--samples COUNT`, `--format PNG|OPEN_EXR|JPEG`, `--background gray|white`, `--transparent`, `--hdri LOCAL_PATH`, or `--view` to customize a still. `--depth-of-field` applies to the macro camera. The runner fits the selected image aspect ratio, scales lighting from board bounds, uses AgX or Filmic color management, and enables adaptive sampling. It uses Blender’s denoiser when available and logs whether it was active. `--device auto` and `--device gpu` try supported Cycles accelerators and fall back to CPU. A `VISUAL` JSON log line records actual dimensions, sample limit, device, camera, time, and artifact paths.

The Blender-assisted scene includes the original GLB material assignments, component origins, metric units, collections, cameras, lights, and render settings. The existing offline experimental BLEND writer is available through the [mesh export commands](mesh-exports.md). The assisted workflow was independently opened in Blender 4.3.2.

## Mechanical fit review

Save these edits in `fit.json` and apply them to a new project. The 0.50 mm lid limit intersects the two 0805 footprints in XY. The height check applies to the top face, where the installed resistor envelope extends 0.585 mm above the substrate face.

```json
[
  {"op":"outline","min":[0,0],"max":[25,15]},
  {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,6],"rotation":0,"side":"top"},
  {"op":"place","id":"C1","part":"C-0805","library_revision":1,"at":[5,6],"rotation":90,"side":"bottom"},
  {"op":"set_height_region","id":"LID","side":"top","min":[2,2],"max":[8,10],"max_height_mm":0.5}
]
```

```sh
etchline apply fit.etch 0 fit.json
etchline inspect fit.etch 1 --mechanical
etchline export fit.etch 1 --mechanical-glb
```

The inspection report records the overall assembly dimensions, the substrate face elevations, and each component's geometry source. A nominal envelope comes from the footprint package dimensions. An exact model uses the vertices supplied with the saved asset and its attachment transform. Use the same board-relative frame when comparing model dimensions with enclosure measurements. The highlighted GLB node `mechanical/height_region/LID/R1` identifies the 85 µm excess reported for `R1`.

To check a plug insertion path, set a mating clearance with a component reference and two three-dimensional corners in millimeters. The clearance follows the component's rotation and board face. The review names any neighboring body in that volume.

```json
{"op":"set_mating_clearance","id":"PLUG","component":"J1","min":[2,-1,0.1],"max":[5,1,2]}
```

STEP includes closed, consistently wound model shells. Its report names open or nonmanifold attachments it omits. The mechanical inspection still uses the available model triangles when it checks intersections.
