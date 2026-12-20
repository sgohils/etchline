# KiCad interoperability

Etchline reads and writes KiCad files locally through the CLI or MCP. All format handling runs in the Rust executable.

## Import an editable board

```sh
etchline import migrated.etch 0 kicad-pcb design.kicad_pcb --preview
etchline import migrated.etch 0 kicad-pcb design.kicad_pcb
```

Import preserves the short KiCad 9 board and per-via tenting forms for uniform through vias. Effective openings become Etchline per-via overrides. Other via protection fields and unrecognized tenting forms produce import diagnostics. Etchline's KiCad 8 board writer diagnoses via tenting overrides. [KiCad 9 tenting parser](https://sources.debian.org/src/kicad/9.0.2%2Bdfsg-1/pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp#L13854)

Use an empty Etchline revision. Preview reports mapped nets and components, unsupported geometry, and omitted details. A blocked migration leaves the destination unchanged. The `kicad` format also detects a `.kicad_pcb` extension. Library footprints continue to use `kicad` and accept the existing `--options` file. [Footprint import options](asset-imports.md#kicad-footprints)

| Included | Import boundary |
| --- | --- |
| Front, inner and back copper traces; straight and circular geometry; locked traces and vias | Copper layer IDs must be contiguous from front through back. KiCad microvias, extra custom copper artwork and malformed layer spans are diagnosed. |
| Components on either side, net assignments, circular, oval, rectangular, rounded-rectangular, and trapezoidal pads, circular holes, plated and non-plated offset circular drills, and plated or non-plated oval slots | PCB footprint poses accept fractional degrees to millidegree precision. Sub-micrometer local pad positions are rounded to the nearest micrometer on board export and listed in `omissions`. Offset circular drills retain their rotated local drill center. Unsupported custom primitives, chamfers, and conductive footprint graphics block migration; pad diagnostics identify the source pad and unsupported shape or geometry fields. |
| Straight and circular outer board edges, straight or circular cutout edges, supported silkscreen strokes, and a conservative board/footprint text subset | Circular outer arcs use KiCad’s start, midpoint, and end. Board and footprint text require KiCad stroke font, square dimensions, ASCII text, top alignment, no mirroring, and quarter-turn rotation. Etchline uses its own stroke glyphs, so text appearance can differ. Unsupported styles and other nonconductive artwork are reported. |
| Supported front and back footprint courtyards | Closed straight-sided contours, including rectangles and polygons. Preview reports open contours and unsupported curves. |
| Pad mask and paste layer presence, absolute margins, and relative paste ratios | Board/footprint `solder_paste_ratio` defaults flow to each pad, with pad `solder_paste_margin_ratio` taking precedence. Etchline applies each ratio as per-edge clearance before absolute margin. An explicitly named front or back mask layer preserves a single-face through-hole opening. Through-hole paste still blocks import. Etchline uses tented routing vias. [KiCad format](https://dev-docs.kicad.org/en/file-formats/sexpr-intro/) |
| Native identifiers from valid KiCad names | Other net names receive deterministic aliases such as `KiCadNet1`, with original names in the preview. Repeated or incompatible pad identifiers receive distinct native endpoints. |

Supported circular outer and cutout edges round-trip as KiCad `gr_arc` objects. Etchline uses the ordered start, midpoint, and end fields and validates the resulting closed contour. [KiCad graphical arc format](https://dev-docs.kicad.org/en/file-formats/sexpr-intro/#_graphical_arc).

KiCad copper layers use their ordered canonical IDs (`F.Cu`, `In1.Cu` through `In30.Cu`, and `B.Cu`). Etchline maps those positions to its ordered inner layers and reads or writes an optional KiCad inner-layer user name when it is a valid Etchline identifier. Partial KiCad via spans map to Etchline restricted spans; through spans remain through vias. Microvias and spans whose endpoints are inactive or out of order are diagnosed. [KiCad layer and via records](https://dev-docs.kicad.org/en/file-formats/sexpr-pcb/#_track_via).

KiCad zones with one or more explicit polygon contours, an assigned net, a configured copper layer, and supported pad-connection settings import as named polygon pours. The first contour is the outer boundary; subsequent contours are cutouts and are topology-validated. Explicit solid connections are preserved; thermal connections require explicit gap and bridge width. Etchline recalculates the fill and islands; the preview reports that vendor-specific fill behavior is omitted. Matching keepout outlines and restriction flags merge across their listed copper layers. A group covering the whole copper stack imports as a global keepout. A partial group stores the selected native layer names. KiCad track, via, pad, copper-pour, and footprint restrictions map to Etchline track, via, pad, pour, and component restrictions. A group that restricts footprints must include an outer layer. Preview reports an unsupported group when its footprint rule covers only inner layers. Keepout holes and malformed outlines are also rejected explicitly. Keep the `.kicad_pro` settings, schematic, and external libraries with the source project. Mixed through-hole-only connections, implicit thermal dimensions, and zones with disabled pad connections receive unsupported-geometry diagnostics. See [KiCad's zone and keepout file format](https://dev-docs.kicad.org/en/file-formats/sexpr-intro/#zone).

Uniform through-hole pads store one land on the pad itself. KiCad 9.0.2 can also store grouped front, inner and back lands or custom lands on named layers. The front land stays on the main pad in both modes. Board import resolves grouped inner lands and custom layer entries against the board's configured copper names. It supports circular, oval, rectangular, rounded rectangular, trapezoidal, and supported single-primitive polygon stack lands. Configure the destination project's inner layers before importing a standalone padstack footprint. Its layer names come from the selected revision. Without configured inner layers, standalone import reports padstack fields as unsupported. The pinned parser and writer describe the two dialects. [KiCad 9.0.2 parser](https://sources.debian.org/src/kicad/9.0.2%2Bdfsg-1/pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp) · [KiCad 9.0.2 writer](https://sources.debian.org/src/kicad/9.0.2%2Bdfsg-1/pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr.cpp)

## Import schematic connectivity

```sh
kicad-cli sch export netlist --format kicadsexpr --output design.net design.kicad_sch
etchline import layout.etch 1 kicad-netlist design.net --preview
etchline import layout.etch 1 kicad-netlist design.net
```

Add the Etchline components first and match their reference designators to the netlist. When a footprint has saved KiCad pad numbers, the import resolves those numbers to the selected part revision's native pins. The preview lists unresolved references or pins and any net aliases. The netlist import carries connectivity and uses the symbols, placements, and routes in the destination project.

## Export to KiCad

```sh
etchline export layout.etch 2 artifacts --kicad-pcb
etchline export layout.etch 2 artifacts --kicad-footprints
```

The board export writes `board-r2.kicad_pcb` with the selected revision's copper, native net names, pads, holes, outline, and silkscreen strokes. Native copper arcs use KiCad's ordered start, midpoint, and end fields; locked arcs preserve their locked state. Inner-layer positions map to KiCad's `InN.Cu` layers and retain valid Etchline layer names through KiCad's optional user names. Restricted vias write their supported layer span. Etchline text is emitted as strokes. Named and legacy pours on outer or configured inner layers write as KiCad zones with deterministic UUIDs and mapped net, priority, clearance, outer contour, and cutout contours. Etchline keepouts write as matching polygon zones on their selected copper layers with deterministic UUIDs and mapped track, via, pad, copper-pour, and footprint restrictions. Global keepouts write a zone on every copper layer. KiCad recalculates zone fills and islands, so pour fills may differ from Etchline fills; non-axis-aligned Etchline thermal spoke orientation is reported as omitted. Board-level capsule slots export as Edge.Cuts lines and arcs and import as revisioned non-plated slots when the contour matches the supported capsule geometry. Other Edge.Cuts contours retain profile behavior or receive unsupported-geometry diagnostics. Etchline net classes, their track/clearance/via minimums, and net assignments are emitted as board-file net-class records. Uniform boards use the KiCad 8 header. A board with representable grouped or custom pad stacks uses the [KiCad 9.0.2 header](https://sources.debian.org/src/kicad/9.0.2%2Bdfsg-1/pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr.h). Both use the selected revision's layer order and nominal substrate thickness, which defaults to 1.6 mm; copper/dielectric thickness and material are not modeled. The reply lists omitted differential-pair constraints, custom design rules, and assembly variants. Review the board with its intended KiCad project rules before fabrication.

After opening the board in KiCad, apply the project's intended design rules before running its DRC. An Etchline DRC result describes the checks and rule values used in Etchline. The reference readback below shows how a different clearance threshold affects the result.

Fractional footprint angles are preserved on board import and export. Rotating local pad positions can produce sub-micrometer coordinates; KiCad board export rounds those positions to the nearest micrometer and names each affected component in the `omissions` report.

The footprint export writes `footprints-r2-kicad.zip` containing an `Etchline.pretty` directory. Extract that directory and add it to KiCad's footprint library table. It contains one `.kicad_mod` per used or saved footprint revision. Native pin aliases retain their saved KiCad pad numbers. External model assets stay with their existing catalogs or libraries.

MCP uses `format:"kicad_pcb"`, `format:"kicad_netlist"`, or `format:"kicad_footprints"` as applicable. The `kicad` inspect topic has request examples.

A through-hole pad with mask enabled only on one face exports with that face's layer and effective margin. When both faces are open, the KiCad pad file carries one mask margin. Export rejects conflicting margins before writing the artifact.

Uniform polygon lands export as one filled, zero-width custom primitive with a 1 µm circular anchor. Export requires the anchor to lie inside the contour so its copper does not change the polygon. Import accepts this form and checks containment before recovering the primitive geometry.

## Padstack compatibility fixtures

The import suite constructs these fixtures in temporary directories. The board cases extend [the KiCad board fixture](../fixtures/imports/kicad-board.kicad_pcb) or export a native test board. The individual checks are in [tests/imports.rs](../tests/imports.rs).

| Fixture | Expected result |
| --- | --- |
| Uniform through-hole pad | The board writer uses version `20240108` and emits a single land without a padstack block. |
| Grouped stack with four named inner layers | The `Inner` land applies to every configured inner layer, and `B.Cu` has its own land. Importing a standalone footprint against the same named stack and placing it reproduces the board pad geometry. |
| Custom stack with distinct inner diameters | The writer uses version `20241229` and emits explicit `InN.Cu` entries. Reimport recovers their diameters and native layer names. The grouped writer uses the same version. |
| Custom input with a rounded rectangle, trapezoid, or notched polygon | Import retains the radius, delta, or contour on the selected layer. The stack writer rejects a polygon on an inner or back layer, suppressed lands, and lands that require a different angle or center. |
| One-face mask with a pad margin of 0.13 mm and a footprint margin of 0.04 mm | The pad margin wins, and the opening stays on the front after export and reimport. Two open faces with different margins block export. |
| Dynamic unused-layer removal, a duplicate stack entry, or a clearance override | Preview blocks import. A duplicate entry includes its source byte offset, and a clearance override includes both the pad and footprint values. |
| Fiducial, test point, and BGA pad properties | Preview lists these metadata omissions. Castellated, mechanical, heatsink, and unknown properties block import. |

Run the Rust fixtures with `cargo test --locked --test imports`. A separate opt-in test checks the custom stack using KiCad CLI **9.0.2**. It expects two circular flashes on each copper layer. The unchanged pad is 1.60 mm everywhere, and the custom pad measures 1.60, 2.10, 2.30, and 2.50 mm from front to back.

```sh
KICAD_CLI=/path/to/kicad-cli cargo test --locked --test imports kicad_9_0_2_plots_each_exported_pad_stack_land -- --ignored
```

The stack plotting test requires a local pinned binary. The readback results below describe the earlier uniform-board verifier.

## Verification and executable size

Both unstripped Linux x86-64 executables were built with Rust 1.100.1 and `cargo build --locked --release`. The executable grew from **6,465,184 to 6,726,112 bytes**, an increase of **260,928 bytes (4.0%)**. The baseline was `5af9b28903aae5197fcf0ef7d2062b50fbcb313b`. The dependency list and lockfile are unchanged.

The Rust suite passed 107 tests with 13 opt-in tests skipped by default. We separately ran the KiCad CLI verifier using KiCad 9.0.2. It compared front and back copper pad flashes and the plated and non-plated drill data before and after an Etchline round trip. The fixture includes a rotated back-side footprint, an offset plated slot, and an internal cutout. KiCad also opened and upgraded all four generated footprint files.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --locked --test imports kicad_cli_reads -- --ignored
cargo build --locked --release
```

The reference USB-to-UART board opened in KiCad and produced copper plots and drill files. KiCad reported zero unconnected pads and 13 clearance violations under its default 0.2 mm rule. The native fabrication ZIPs for USB-to-UART and LED at revision 2 were byte-identical across the baseline and updated executables.
