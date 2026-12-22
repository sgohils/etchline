# Milestone 2 fabrication verification

Run the commands from the repository root in PowerShell. The Rust exporter runs offline after the locked dependencies are available. Python and Node are used only by the independent verification scripts.

## Rebuild and export

```powershell
New-Item -ItemType Directory -Force .dev | Out-Null
$usb = Join-Path .dev ("fab-usb-uart-" + [guid]::NewGuid())
$env:ETCHLINE_FAB_DEMO_DIR = $usb
cargo test --locked --test mcp fabrication_reference_workflow -- --nocapture
$env:ETCHLINE_FAB_DEMO_DIR = $null
$usbZip = Join-Path $usb artifacts/board-r2-fab.zip
$cliZip = Join-Path $usb cli/board-r2-fab.zip
Get-FileHash $usbZip, $cliZip

$edge = Join-Path .dev ("fab-edge-" + [guid]::NewGuid())
New-Item -ItemType Directory -Force $edge | Out-Null
$edgeProject = Join-Path $edge edge.etch
$edgeArtifacts = Join-Path $edge artifacts
cargo run --locked -- apply $edgeProject 0 fixtures/fab-edge-cases.json
cargo run --locked -- export $edgeProject 1 $edgeArtifacts --fab
$edgeZip = Join-Path $edgeArtifacts board-r1-fab.zip
```

The MCP test creates revision 1 from `fixtures/usb-uart.json`, routes revision 2, runs `inspect`, then calls `export` once with `{"format":"fab","revision":2}`. It also exports revision 2 through the CLI into a separate artifact directory and asserts byte equality. It prints the exact tool arguments and replies.

The retained USB-to-UART run from December 5, 2026 is at `.dev/fab-usb-uart-final`. Its MCP artifact is `artifacts/board-r2-fab.zip`, and the CLI artifact is `cli/board-r2-fab.zip`. Both have SHA-256 `bec3ccf70a6897c9933e716c16a3159c569889fd5c546f5c8fafb779dad21245`. The synthetic run is at `.dev/fab-edge-final`. The native projects, full DRC report, extracted files, and archives are run artifacts.

## Open and compare the fabrication data

The export reply identifies the selected revision, `check_status`, and issue count. For `check_status: "fail"`, open `manifest.json` inside `board-rN-fab-draft.zip` and use its `checks.issues` entries to find the affected geometry or nets. Apply the corrections and export the new revision.

When a non-default DFM preset or explicit DFM rule override is selected, the manifest also contains a `dfm` report with the preset, effective rules, and findings for the source revision. These findings are informational and do not change the fabrication `checks.status` or draft status. The default Etchline preset with no overrides omits this block so legacy bundle contents remain unchanged.

```powershell
py -m venv .dev/fab-verify
.dev/fab-verify/Scripts/python -m pip install gerbonara==1.6.3 shapely==2.1.2
npm install --prefix .dev/fab-parser gerber-parser@4.2.7

$usbRead = Join-Path $usb unpacked
$edgeRead = Join-Path $edge unpacked
.dev/fab-verify/Scripts/python scripts/verify-fab.py (Join-Path $usb usb-uart.etch) $usbZip $usbRead
node scripts/verify-fab-parser.cjs $usbRead .dev/fab-parser
.dev/fab-verify/Scripts/python scripts/verify-fab.py $edgeProject $edgeZip $edgeRead
node scripts/verify-fab-parser.cjs $edgeRead .dev/fab-parser
```

Both readers opened every emitted Gerber and drill file. The comparison matched every flash, stroke endpoint, aperture width, hole center, and drill diameter against the native board at the manifest's source revision. The outline, copper, mask, legend, and drill comparisons all use the same coordinate frame. Gerbonara also verified the Gerber file function and polarity attributes, metric 4.6 precision, and drill plating. The tracespace parser reports that it ignores the X2 attributes and assumes a zero-suppression mode for Excellon. The drill coordinates carry literal decimal points, and both readers decoded every hit at the same position with its expected tool diameter. [Gerbonara 1.6.3](https://pypi.org/project/gerbonara/1.6.3/), [tracespace gerber-parser 4.2.7](https://www.npmjs.com/package/gerber-parser/v/4.2.7)

| Check | USB-to-UART revision 2 | Synthetic revision 1 |
| --- | --- | --- |
| Profile centerline | 38 × 27 mm | 25 × 18 mm with an offset native origin |
| Copper | 23 flashes and 67 strokes on top, 17 flashes and 18 strokes on bottom | 5 flashes and 1 stroke on top, 7 flashes on bottom |
| Mask | 14 flashes and 28 strokes on top, 8 flashes on bottom | 7 flashes and 1 stroke on top, 9 flashes on bottom |
| Legend | Both sides recorded as unavailable | One explicit stroke per side |
| Drill | 17 plated hits from 8 pad drills and 9 vias, 2 tool diameters | 3 plated hits and 2 non-plated hits, 2 tool diameters in each file |
| Assembly | Two BOM groups for C1/C2/C3 and U1, four SMD placements. J1 and J2 are excluded. | Three BOM groups including hand-mounted D1, three SMD placements. TP1 and W1 are excluded. |

The reference board routed 57 tracks with zero design-rule issues. The connectivity check used Shapely 2.1.2 to join touching parsed copper capsule geometries on each side and bridge matching annuli through parsed plated drill hits. All seven reference nets formed distinct connected groups, and all 16 unassigned pads stayed isolated. The CSV checks matched part IDs, library revisions, packages, reference groups, position, side, and rotation against the selected native revision. The synthetic placement rows include bottom rotations of 270° and 90°.

The Gerber coordinates follow the current six-digit fractional precision for metric files. The drill program uses the decimal Excellon subset described by XNC. [Ucamco Gerber and XNC specifications](https://www.ucamco.com/en/guest/downloads/gerber-format)

## Multilayer fabrication bundles

The fabrication manifest lists multilayer copper files from the top face to the bottom face. Outer-layer files retain their usual names, and each inner-layer file is named by physical copper ordinal, such as `copper-L2.gbr`. X2 roles identify the top, inner, and bottom layers. Through drills span from copper layer 1 to the last configured layer. Mask, paste and legend artwork remain on the outer faces. [Ucamco FileFunction specification](https://www.ucamco.com/files/downloads/file_en/456/gerber-layer-format-specification-revision-2024-05_en.pdf#page=131).

## Rust regressions and binary size

## Local artwork preflight report

For a package manifest that inventories each emitted Gerber member, request the optional local report:

```powershell
cargo run --locked -- export $edgeProject 1 $edgeArtifacts --fab --verification-report
```

The same `verification_report: true` option is available on the MCP `export` tool with `format: "fab"`. Without the option, the manifest remains unchanged. With it, `artwork_verification.layers` gives per-file counts of draw, flash, region, and arc commands and labels the result `inventory_only`; these counts do not claim independent geometry parity.

Use an independent reader to compare physical copper and drill results. For a negative check, copy the archive and change one Gerber member and one drill member, then run `fab-inspect` against the copy. The member comparison identifies each changed or missing archive path; the alignment check uses the declared design origin and known drill witness coordinates. Preserve the original archive and project when malformed input is rejected. Check that mirrored and rotated fixture results retain the same physical layer bounds and that plated and mechanical tools stay separated even when their diameters match.

The local Rust report inventories emitted commands and optional package comparisons. It does not replace an independent Gerber or Excellon reader and does not certify vendor process capability.

```powershell
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

The Rust suite exercises older and current revision geometry, draft status and issue summaries, repeated byte-identical exports, a simulated mid-write error, a blocked final rename and retry, PNG decoding, native reopening, and concise MCP replies.

Measured with Rust 1.100.1 on Windows x86-64 using `cargo rustc --locked --release --bin etchline -- -C strip=symbols`.

| Build | Stripped executable |
| --- | ---: |
| Milestone 1 at `f6934f5` | 2,077,696 bytes |
| Milestone 2 | 2,379,264 bytes |
| Change | +301,568 bytes (+14.5%) |

```powershell
git worktree add --detach .dev/fab-baseline f6934f5
cargo rustc --locked --release --manifest-path .dev/fab-baseline/Cargo.toml --bin etchline -- -C strip=symbols
cargo rustc --locked --release --bin etchline -- -C strip=symbols
Get-Item .dev/fab-baseline/target/release/etchline.exe, target/release/etchline.exe | Select-Object FullName, Length
```

### Blind and buried via drill programs

Fabrication separates partial-depth plated vias by their inclusive copper-layer span. For example, `plated-L1-L2.drl` carries `Plated,1,2,Blind` in its file-function comment. The `partial_drills` manifest entries identify the file, layer ordinals, and via kind. Through-plated and non-plated programs retain their existing names and payload structure. The exports describe hole geometry and spans. A fabricator must evaluate the applicable drill and lamination processes. [Ucamco file-function specification](https://www.ucamco.com/files/downloads/file_en/456/gerber-layer-format-specification-revision-2024-05_en.pdf#page=131)

## Pre-order inspection

Generate the bundle from the exact revision you plan to order. Enable member digests when exchanging archives between machines.

```sh
etchline export board.etch 7 artifacts --fab --member-digests --issue-ledger
etchline fab-inspect artifacts/board-r7-fab.zip
```

- Check that the source revision and board digest identify the intended board. Review the layer names and drill tools. Confirm that each Gerber file function matches its intended face and that the profile closes.
- Compare the archive inventory to the manifest. A digest mismatch identifies the changed member. Regenerate the archive from the project revision if the plotted files changed.
- For a draft bundle, open `draft-issues.json` when present and find the failing code and object IDs. Inspect those objects on the same revision before applying the correction. The fabrication archive carries draft status even if its Gerber and drill files parse.
- Compare the plotted coordinates, routed slots, drill programs, and stencil population with the source project using `etchline inspect board.etch --request review.json`. Set the request to `{"view":"fabrication_bundle","revision":7,"bundle":"artifacts/board-r7-fab.zip"}`. The project comparison reports displaced plotted coordinates by filename and identifies the restricted drill spans with different hit counts.
- Review the assembly variant, solder paste layers and placement origin when exporting an assembly order. Through-hole components appear in the BOM and the insertion list. Machine placement CSV covers SMD components.

Use `etchline fab-compare previous.zip next.zip` to compare manufacturing roles across releases. Copper geometry and tool-count differences help distinguish changed manufacturing instructions from archive packaging. Run the release export after correcting blocking findings.

```sh
etchline export board.etch 7 artifacts --fab --member-digests --release
```
