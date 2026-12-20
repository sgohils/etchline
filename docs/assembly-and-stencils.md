# Assembly variants and stencils

Library part metadata and footprint revisions may carry optional manufacturer, manufacturer part number, supplier SKU, and package height. Library part packs store height as positive integer `package_height_um`; footprint edits and component overrides accept positive `package_height_mm`, rounded to micrometers. An `assembly_metadata` edit sets a placed component's override. Each provided component field overrides the library/footprint value, while omitted fields inherit it. Use an empty metadata object to clear all component overrides, or list field names in `clear` to suppress selected inherited values. A field cannot be set and cleared in the same edit. `inspect --assembly` reports effective metadata and the explicitly cleared fields.

When any populated assembly item has metadata, fabrication `bom.csv` and `placement.csv` include the four metadata columns. BOM rows group by effective metadata as well as part and mounting, so different overrides remain distinct. Projects without metadata retain the existing CSV columns and bytes. Fabrication bundles include the same deterministic tables.

To define two variants at the current revision, submit these edits in one `apply` batch. A variant edit replaces that variant’s full map. An empty map populates all eligible components. References must exist at the selected revision.

```json
[
  {"op":"assembly_variant","name":"full","populate":{}},
  {"op":"assembly_variant","name":"partial","populate":{"C2":false}}
]
```

Set a footprint pad's defaults in its `apertures` object. Each placed pad inherits those settings. A `pad_apertures` edit replaces the pad’s saved override. Omitted fields inherit the footprint default. To reset the whole override, pass `"settings":{}`.

Use `mask_expansion_top` and `mask_expansion_bottom` for margins in millimeters on the named board faces. An explicit face margin takes precedence over the same edit’s `mask_expansion`. An explicit `mask_expansion` applies to both faces and replaces inherited margins on either face. Paste margins use the same precedence with `paste_expansion_top` and `paste_expansion_bottom`. The stencil uses the margin for the face carrying the SMD pad.

```json
{"op":"pad_apertures","pad":"U1.1","settings":{"mask_expansion":0.05,"paste_expansion":-0.025,"paste_margin_ratio":-0.1}}
```

Expansions are signed distances per edge in millimeters with micrometer precision. The optional `paste_margin_ratio` adds a percentage of each pad dimension to the per-edge paste margin, then combines it with the absolute paste expansion. Values from -0.5 through 1 are accepted. Ratio precision is one part per million. Etchline preserves the aperture center and orientation. Use `paste_enabled:false` to omit an eligible aperture deliberately. Use `mask_enabled:false` to omit a pad’s mask opening. A mask edit that collapses an enabled opening fails during apply. An invalid or collapsed paste aperture fails opt-in stencil export and paste preview with the component and pad ID. [KiCad describes the ratio as a percentage of each pad dimension, summed with absolute clearance.](https://docs.kicad.org/master/pcbnew/pcbnew.html)

Run `inspect PROJECT --pads` for the effective pad settings and `inspect PROJECT --assembly` for the saved population maps. MCP accepts the views `pads` and `assembly`. Pads with offset circular drills include the offset and absolute drill center in micrometers. The `assembly` help topic also shows the edit and export arguments.

```powershell
etchline export board.etch 3 artifacts --fab --variant full --stencil
etchline export board.etch 3 artifacts --fab --variant partial --stencil
etchline export board.etch 3 artifacts --paste --side top --variant partial
etchline export board.etch 3 artifacts --paste --side bottom --variant partial
etchline export board.etch 3 artifacts --mask --side top
```

The matching MCP fabrication request is `{"format":"fab","revision":3,"variant":"partial","stencil":true}`. Use `{"format":"paste","side":"bottom","variant":"partial"}` or `{"format":"mask","side":"top"}` for SVG previews. Bottom SVGs show the board turned over. Gerber X2 paste layers use the same unmirrored top-view coordinate system as copper and drills. The mask SVGs and silkscreen clearance checks use the effective mask openings from the same geometry as the Gerbers.

Use a `net_via_tenting` edit to expose the lands of vias on a net in solder-mask SVGs and Gerbers. Both faces default to tented. A `false` value exposes the via only if its span reaches that face. For example, `{"op":"net_via_tenting","net":"GND","tenting":{"top":false,"bottom":true}}` opens the top face for GND vias with top lands. Set both values to `true` to restore the default. The pads inspection report and fabrication manifest list the saved policy and actual openings.

A `via_tenting` edit replaces the override for one via. For example, `{"op":"via_tenting","id":"stitch-1","tenting":{"top":true}}` covers the top land even if the net opens it. Omitted faces inherit net settings. An empty object clears the override. Edits may specify only faces the via reaches, and the pads report lists saved overrides alongside effective openings.

DRC reports `via_mask_web` when an exposed via opening leaves less than 0.10 mm of mask next to another opening on the same face. Overlapping openings on the same net may share an aperture. The `via_mask_edge` check applies the 0.25 mm board-edge clearance to the opening, including around cutouts. Dedicated silkscreen clearance checks also account for exposed via openings. These are Etchline's layout thresholds.

Stencil generation covers populated SMD pads on their component’s mounted side. Through-hole parts stay in the BOM for hand placement when populated. Bare lands and wire terminations stay in the board files and are excluded from assembly tables and paste. Vias and mechanical features have no automatic paste. A board with apertures on only one side has one paste Gerber. The manifest lists the source revision, selected variant, DNP references, emitted stencil layers, and pad IDs whose eligible apertures were explicitly disabled.

Polygon and trapezoid mask and paste openings use deterministic integer micrometer offsets with bevel joins. Positive offsets expand the opening; negative offsets shrink it. Concave contours keep their notches when the result remains one connected contour. If a shrinking offset collapses or splits the opening, the edit is rejected for mask settings and the requested stencil export or paste preview reports an error. Existing rectangular and rounded-rectangular openings retain their prior analytic expansion behavior.

Without `--variant`, all eligible parts are populated. Without `--stencil`, the ZIP contains the usual board and assembly files. Existing project files open directly. Stencil geometry supports circular, capsule, rectangular, rounded-rectangular, trapezoid, and polygon pads. KiCad footprint-library imports omit mask and paste overrides. Supported KiCad board imports preserve pad layer presence and absolute margins. [KiCad board import limits](kicad-interop.md#import-an-editable-board). Stencil export does not gate on stencil thickness or aperture spacing. The opt-in DFM report can compare resolved paste aperture area ratios against a user-supplied stencil thickness and threshold. Mask and paste review uses the dedicated SVGs. The board PNG and standard SVG show copper, and GLB uses a simplified mask material.

## Rust verification

Run from the repository root with the pinned Rust toolchain. The test uses a fresh output directory and retains both USB-to-UART variants, the bottom-side fixture, the previews, and the MCP request transcript.

```powershell
New-Item -ItemType Directory -Force .dev | Out-Null
$env:ETCHLINE_ASSEMBLY_DEMO_DIR = ".dev/assembly-and-stencils-$([guid]::NewGuid())"
cargo test --locked --test assembly_stencils -- --nocapture
Remove-Item Env:ETCHLINE_ASSEMBLY_DEMO_DIR
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

The revision 3 USB-to-UART exports passed fabrication checks. The full variant had four placement rows and 34 top paste apertures. Marking `C2` DNP removed its placement row and two apertures, and reduced the capacitor quantity from three to two. Copper, mask, drill, and profile members matched byte for byte. The Rust test compares the CLI and MCP archives and previews, and repeats exports of both variants.

The independent Rust `gerber_parser` reader checks X2 side and polarity attributes, metric 4.6 coordinates, aperture sizes, and flash or stroke positions. It compares the USB-to-UART paste with every expected project pad and the top SVG. In the rotated bottom-side fixture it reads a 0.800 mm capsule and a 0.400 mm circle at the expected unmirrored coordinates. The bottom preview mirrors those positions. The fixture confirms that the disabled aperture, through-hole pads, and mechanical hole are absent from paste, and that expanding the bottom mask opening triggers the intended silkscreen clearance finding. The test also covers invalid and unsupported apertures, unknown references, history, and undo.

The default USB-to-UART revision 2 archive from the preceding checkpoint and the archive re-exported from a copy of that checkpoint’s project both had SHA-256 `bec3ccf70a6897c9933e716c16a3159c569889fd5c546f5c8fafb779dad21245`.
