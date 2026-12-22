# Asset imports

Run from the Etchline repository root. Build with `cargo build --locked --bin etchline`. The executable reads local asset files directly and needs no KiCad installation. CLI paths resolve from the CLI working directory. MCP paths resolve from the server working directory.

## Preview and apply

`import PROJECT REVISION FORMAT FILE [--preview]` supports `kicad` footprints, `kicad-pcb` boards, `kicad-netlist` connectivity, Etchline `netlist` JSON, `svg`, and `dxf`. For KiCad footprints, insert `--options OPTIONS.json` before the optional `--preview`. Native imports still use `import PROJECT REVISION FOOTPRINT.json [--preview]`.

The MCP `import` tool accepts `{"revision":0,"format":"svg","path":"fixtures/imports/usb-uart-outline.svg","preview":true}`. For KiCad, supply the options as an inline `options` object. Native MCP requests use `{"revision":0,"footprint":{...}}`.

Preview reads the specified revision, including revision 0 on a blank project. It returns `ready` and a `preview` object with detected `units`, imported `objects`, `missing_mappings`, `unsupported_geometry`, and validation `errors`. When the full reply exceeds 640 bytes of compact JSON, the reply carries counts and an absolute `report` path. The report file contains the full reply with the `preview` object. Netlists have no units. When present, `omissions` identifies details such as renamed nets, remapped pads, or ignored artwork.

Apply checks the expected head revision under the project lock and commits one revision only when every edit validates. It returns the revision and any omissions. A large omissions list returns `omission_count` and a report path. An `import_blocked` error carries the report path and current revision. Ask MCP `inspect` for topic `import` or a format such as `import:kicad` to see its request schema.

## KiCad footprints

Etchline reads front-side library `.kicad_mod` files with a `footprint` or legacy `module` root. The local origin is KiCad's footprint anchor and coordinates are in millimeters. File Y increases downward. KiCad pad angles are counterclockwise in the top view. Placement transforms the imported pad, hole and stroke positions with Etchline's normal side and rotation rules.

- Land shapes include circles, ovals, rectangles, rounded rectangles with a corner ratio from 0 to 0.5, trapezoids with one KiCad `rect_delta` axis, and a bounded subset of custom pads. Custom pads accept exactly one filled `gr_poly` outline with zero line width and `(anchor none)`; the declared size must match its contour bounds. Anchor unions, multiple primitives, other primitive types, per-layer pad stacks, and unsupported primitive options are rejected with diagnostics. Land dimensions, corner radius or trapezoid delta, center, and angle are saved in the native footprint and in offline library packs. Polygon and trapezoid mask/paste apertures use deterministic integer offsets with bevel joins; collapsed or disconnected offsets fail validation.
- Plated oval drills use two dimensions and may carry a KiCad local copper offset. Etchline keeps the drill at the KiCad pad anchor and applies the offset to the copper. The slot width must be at least 0.25 mm and the land must provide a 0.125 mm annular ring. [KiCad pad format](https://dev-docs.kicad.org/en/file-formats/sexpr-intro/#_pad_drill_definition), [KiCad offset implementation](https://docs.kicad.org/doxygen/pcb__io__kicad__sexpr_8cpp_source.html)
- Surface lands can use either outside copper face relative to the footprint's top. Plated through pads use both faces. Circular drills can use circular or rectangular lands and stay at the land center. Circular non-plated holes require a matching opening and drill diameter.
- Front and back silk support solid lines, solid circular dots, unfilled rectangles, unfilled polygons, and supported stroke-font text. Footprint reference text follows the placed reference; value and user text retain their imported content. Text requires square font dimensions, printable ASCII, top alignment, no mirroring, and quarter-turn rotation. Unsupported styles produce explicit diagnostics. Mechanical and fabrication drawings on other layers and zones are outside this footprint import. Each external 3D model reference is listed in structured preview fallbacks with its component, source path, and an explicit omitted status; board import does not resolve or copy model assets or transforms.
- Chamfers, custom primitive combinations outside the bounded polygon subset, and per-layer pad shapes are reported as unsupported.

Use `inspect PROJECT --help-topic pad_geometry` for a native footprint example. A pad can have a `diameter` with an optional `end` for a circle or capsule, or a `shape` with `size`, `corner_radius`, `rotation`, and optional `trapezoid_delta`; custom polygonal lands use `shape.polygon` with at least three footprint-local points in millimeters. Polygon contours are normalized to a stable winding and starting point, then stored in micrometers. Polygon lands cannot combine with rounded corners or trapezoid deltas and currently reject nonzero mask or paste expansions. Use `slot` for a plated slot with footprint-local `center`, `width`, end-to-end `length`, and clockwise `rotation` in the native view. Coordinates and dimensions use millimeters to micrometer precision, and angles use degrees to millidegree precision.

A unique pad number that matches the Etchline identifier rules is also its default pin identifier. Use `pin_map` to rename it or to supply a name for an empty, repeated, or invalid number. A key such as `"#3"` refers to the third pad declaration, including mechanical pads in the count. Ordinal mapping overrides number mapping. Electrical aliases must be unique. Set an entry to `null` for a plated mechanical land that has a drill and should have no electrical pin. Non-plated pads already carry mechanical intent. The native library retains the KiCad name, original pad numbers, and source attribution.

Optional fields include `id`, `library_revision` (default 1), `source` (default KiCad name and local path), `assembly` (explicit override for fabrication), and `body` (local, axis-aligned `min`, `max`, and positive `height` in mm for the GLB envelope). The [UART options](../fixtures/imports/uart-test-options.json) map pad numbers 1–3 to TX, RX, and GND.

## KiCad board silkscreen text

Board `gr_text` imports when it uses KiCad stroke font, square font dimensions, ASCII text, top alignment, no mirror, and quarter-turn rotation. Etchline keeps the anchor, side, alignment, height, and stroke thickness, then renders with its own stroke glyphs. Supported footprint `fp_text` and `property` entries use the same limits and follow component placement and movement. Unsupported or hidden text includes structured fallback details in the preview, with a stable object identifier, outcome, and reason. Etchline renders imported text with its own stroke glyphs, so appearance can differ from KiCad.

## JSON netlists

Version 1 describes assignments to existing placed components. For example:

```json
{
  "version": 1,
  "nets": [
    {"name": "USB_DP", "pins": ["J1.DP", "U1.15"]},
    {"name": "USB_DM", "pins": ["J1.DM", "U1.16"]}
  ]
}
```

Net names and component and pin identifiers use letters, digits, underscores, and hyphens. References and pins are case-sensitive. Every net needs at least one pin. A net name and a pin can each appear only once in the file. Imports add assignments to named nets, including existing nets. Pins already assigned to a different net cause the entire import to fail. Run a separate placement batch before importing and route separately afterward.

## Board outlines

Try the checked-in outline from the repository root. Use a fresh `outline-demo.etch` path, inspect the preview reply, and apply only after it reports `ready: true`.

```sh
etchline import outline-demo.etch 0 svg fixtures/imports/usb-uart-outline.svg --preview
etchline import outline-demo.etch 0 svg fixtures/imports/usb-uart-outline.svg
```

A profile has one closed, simple outer perimeter and may have multiple internal cutouts. Cutouts must lie fully inside the outer edge and must be separated from each other. Unsupported curves, open segments, intersecting contours, and disconnected outer boundaries block preview and application. Coordinates resolve to native integer micrometers.

SVG paths can import circular `A` and `a` segments on the outer contour and cutouts when the transform preserves circles and all three native control points fit the micrometer grid. Import rejects elliptical arcs, distorted transforms, and curves that cannot be represented exactly on that grid. Curved cutouts preserve native segments under the same grid and topology checks. [W3C SVG arc implementation notes](https://www.w3.org/TR/SVG/implnote.html).

DXF imports supported `ARC` entities and group-42 bulges on closed two-dimensional polylines. Angles and bulges are interpreted in DXF’s coordinate frame before the Y axis is flipped into Etchline. Source units must be explicit. Source arc points that cannot fit the native grid cause a diagnostic. [Autodesk DXF ARC reference](https://help.autodesk.com/cloudhelp/2020/ENU/AutoCAD-DXF/files/GUID-0B14D8F1-0EBA-44BF-9108-57D8CE614BC8.htm), [DXF vertex bulge reference](https://help.autodesk.com/cloudhelp/2024/ENU/AutoCAD-DXF/files/GUID-0741E831-599E-4CBF-91E1-8ADBCFD6556D.htm).

Use `inspect PROJECT --help-topic board_profile` for native `apply` examples. Repeat the first vertex at the end of each polygon contour. The `outline` rectangle edit is still available as a shortcut. A `board_profile` edit may instead provide ordered `outer_segments` lines and circular arcs (`start`, `mid`, `end`); native arcs persist exactly and tessellate deterministically for existing consumers. Curved cutouts preserve native segments under the same grid and topology checks.

- SVG supports rectangles with square corners, lines, polygons, polylines, and paths using M/L/H/V/A/Z and their relative forms. Root width and height must be explicit absolute lengths. Supported units are mm, cm, in, px or unitless CSS pixels at 96 dpi, pt, pc, and Q. Etchline applies the root `viewBox` mapping with `preserveAspectRatio`, then group and element affine transforms in SVG order. The viewport's upper-left is native zero. Profile coordinates outside the viewport, CSS geometry, clipping, nested viewports, and references to other elements are unsupported.
- ASCII DXF supports LINE, ARC, closed LWPOLYLINE, and closed planar POLYLINE with VERTEX/SEQEND in the ENTITIES section. Set header `$INSUNITS` to 1 (in), 2 (ft), 4 (mm), 5 (cm), 6 (m), or 13 (µm). Etchline preserves the drawing's absolute coordinates while converting from Y-up to native Y-down. Wide polylines, off-plane entities, blocks and inserts, and nonstandard extrusion are unsupported.

## Import local KiCad component models

For board imports, configure named roots containing native Etchline mesh JSON files. Save these options in `model-roots.json`.

```json
{
  "model_roots": [
    {"alias":"PROJECT","path":"./models"},
    {"alias":"KICAD9_3DMODEL_DIR","path":"./shared-models"}
  ]
}
```

Etchline resolves relative root directories from the current working directory. A bare model path such as `connector.json` uses the `PROJECT` root. A path such as `${KICAD9_3DMODEL_DIR}/resistors/0805.json` uses the named root. Etchline checks canonical containment and rejects parent components and remote references. A single asset may use up to 2 MiB. The import can use up to 128 source files and 16 MiB of unique validated mesh bytes.

```sh
etchline import receiver.etch 0 kicad-pcb receiver.kicad_pcb --options model-roots.json --preview
etchline import receiver.etch 0 kicad-pcb receiver.kicad_pcb --options model-roots.json
```

For MCP, send the same options object with the model roots.

```json
{"revision":0,"format":"kicad_pcb","path":"receiver.kicad_pcb","preview":true,
 "options":{"model_roots":[{"alias":"PROJECT","path":"./models"}]}}
```

Inspect `preview.component_models` for usable, missing, unsupported, or invalid assets. A usable entry includes the mesh digest and transform. STEP and WRL entries report `unsupported`. With no configured roots, the importer reports model omissions and skips asset lookup. Preview preserves project bytes. Apply embeds usable assets and records other model entries as omissions.

The project stores mesh bytes by SHA-256 and retains local attachment transforms on each imported component. Move the project file to another machine to recover those embedded assets. KiCad's `offset` values use millimeters. Its legacy model `at` field uses inches. Etchline persists local offsets in micrometers, Euler rotations in millidegrees, and axis scales in parts per million. [KiCad model parser](https://docs.kicad.org/doxygen/pcb__io__kicad__sexpr__parser_8cpp_source.html#l00956) · [KiCad model transform](https://docs.kicad.org/doxygen/3d__math_8cpp_source.html#l00034)

## Loss-aware conversion review

Use the same preview, review, apply sequence for SVG and DXF outlines, KiCad boards, and netlists. Keep the original source file and save the complete JSON preview report next to the project change record. Review its units, board bounds or connectivity, source locations, omissions, fallbacks, and loss categories. Stop when `ready` is false or required source geometry is unsupported.

For a KiCad board, export a candidate, preview that candidate in a fresh project, and compare its outline bounds and conversion manifest with the source preview before accepting it. Treat a net alias or rule sidecar as part of the source package: keep its bytes alongside the board, and include it when replaying the conversion. Use the CLI or MCP request shown above to inspect the same full preview report; both clients call the same importer.

The importer does not recover every source feature. Unsupported copper artwork blocks a board import; unrelated drawing syntax and unrepresentable display details can be omitted with a reported location. SVG viewport width and height must use one coordinate unit. Rule regions represented in the Etchline sidecar keep their Etchline scope; KiCad board keepouts remain separate objects. Record accepted omissions in the change review, and retain the native source when a target format cannot represent its intent.
