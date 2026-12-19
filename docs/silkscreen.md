# PCB silkscreen

Apply board markings using the same expected revision as other PCB edits. For MCP syntax, call `inspect` with `{"topic":"silkscreen"}` or `{"topic":"edit:silk_text"}`. This batch includes a connector name, a pin-1 dot, and generated component references.

```json
[
  {"op":"silk_text","id":"uart-tx","text":"TX","at":[3.6,7.55],"side":"top","rotation":0,"height":0.91,"width":0.15,"align":"right"},
  {"op":"silk_line","id":"pin-one","from":[13.6,7.9],"to":[13.6,7.9],"side":"top","width":0.38},
  {"op":"generate_silk_refs"}
]
```

- Reuse an ID with `silk_text` and supply the new fields to move or replace the text. Use `"replace":true` on an existing `silk_line` to move or replace it. A line whose endpoints coincide makes a round dot. Remove either kind of marking with `{"op":"delete_silk","id":"uart-tx"}`.
- Text uses a built-in single-stroke font with printable ASCII. Supply 1–64 characters on one line with at least one visible glyph. Dimensions are in mm. `height` measures the capital letter centerline height and can be up to 50 mm. `width` is the physical stroke diameter, with round ends.
- `at` anchors the top of the capital-letter line. `align` selects `left` (default), `center`, or `right` along the text before rotation and mirroring. Rotation accepts degrees from 0 up to 360 with millidegree precision in the native top-view coordinate frame. Bottom artwork mirrors local X before rotation. Use the bottom preview to judge reading orientation.
- `generate_silk_refs` searches near each part's lands in its mounted orientation and on its mounted side. It preserves manual labels linked with `"reference":"U1"` and same-side manual labels whose text matches the reference. Updating an automatic label with `silk_text` makes it manual. The apply reply lists unplaced references and reasons, or gives a report path for long lists. Pin-1, polarity, and connector markings are explicit edits.

Use `inspect PROJECT [REVISION] --silkscreen` or MCP `inspect` with `{"view":"silkscreen"}` to get the JSON report path. The report includes editable lines and text, resolved stroke centerlines grouped by marking ID, and clearance issues with side and native micrometer coordinates. Width violations point to a stroke start, edge violations point to an offending endpoint, and opening violations identify the opening and the start of the offending stroke.

| Check | Required geometry |
| --- | --- |
| `silk_width` | At least 0.15 mm stroke width |
| `silk_board_edge` | At least 0.25 mm between the stroke edge and board edge |
| `silk_mask_clearance` | At least 0.10 mm between the stroke edge and an exposed opening on that face |

Through-hole and mechanical drill openings apply to both faces. Routing vias follow the fabrication export's tented-via policy. A violation creates a draft fabrication ZIP with the original artwork. The manifest records the checks and any omitted legend layers. Gerber X2 coordinates use the same lower-left, top-view frame as copper, solder mask, and drills.

## Reproduce the USB-to-UART and bottom-side verification

Run from the repository root with a fresh output path. The test retains the generated projects, previews, reports, production ZIPs, and the draft ZIP in that directory.

```powershell
New-Item -ItemType Directory -Force .dev | Out-Null
$env:ETCHLINE_SILKSCREEN_DEMO_DIR = Join-Path (Get-Location) ('.dev/silkscreen-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
cargo test --locked --test silkscreen -- --nocapture
Remove-Item Env:ETCHLINE_SILKSCREEN_DEMO_DIR
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

- `usb-uart/artifacts/` contains the revision 3 top and bottom PNGs, top SVG, top Gerber and passing fabrication ZIP. The Rust test independently parses the Gerber and SVG and compares coordinates and stroke widths to the selected revision. It also compares every pre-existing fabrication member except the manifest to the unmarked revision.
- `bottom/artifacts/` contains revision 1 PNG and SVG previews for both sides, both parsed Gerbers, and the deliberately failing fabrication draft. The test checks a rotated bottom glyph in the PNG, SVG and shared Gerber frame. Deleting the narrow mark at the edge produces a passing revision 2 ZIP.
- The suite also checks deterministic outputs, repeat reference generation, manual-label preservation, a blocked reference, unsupported text, reopening, historical fabrication export and undo.

The checkpoint started at `e672aeb2b2f5a4c07d8d7b92c3d3d61e0e095aa6`.

The verified run decoded 153 USB-to-UART top strokes, plus one top and 50 bottom fixture strokes, using the test-only `gerber_parser` crate. Compact MCP discovery measured 2,442 response bytes and 547 `cl100k_base` tokens for the result object.
