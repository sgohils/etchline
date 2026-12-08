# Etchline

Etchline is an offline-first PCB design tool written in Rust. A person can use its command-line interface, and an agent can use the same operations through a local MCP server. Start with a circuit schematic or an existing board, route the PCB, check it against design rules, and export files for review or fabrication. Projects are stored locally as editable `.etch` files.

![Studio render of the USB-to-UART PCB showing the FT232RL leads, three capacitors, and printed legend](docs/images/usb-uart-studio.webp)

*Studio render of the 38 × 27 mm USB-to-UART reference design with the saved Rev A legend. The FT232RL and capacitors use procedural models. The USB and UART wire terminations appear as plated solder lands.*

## What Etchline does

- **Design a circuit before placing its parts.** Add library or custom components, name the nets, and mark pins that should stay open. Schematic symbols and PCB footprints share one set of net assignments. Moving a schematic symbol leaves its PCB placement intact.
- **Review an existing board as a schematic.** Follow short connections directly and longer nets by name. Automatic layout groups related components, while saved symbol and label positions carry across exports. Inspect pin-to-pad mappings, layout overlaps, and electrical checks.
- **Lay out and route a two-layer PCB.** Place parts on either side, set keepouts, and add tracks and vias manually or run the autorouter. When a connectivity edit makes copper stale, the board checks identify the affected nets before fabrication can pass.
- **Control copper by net.** Assign trace, clearance, and via rules to power and signal nets. Add a solid or thermal copper pour on either face and inspect its filled geometry before fabrication. [Net classes and copper pours](docs/copper-pours.md)
- **Review placement and protect hand routing.** Inspect unfinished connections or overlay them on the board preview. Preview component moves, compare revisions, and lock tracks and vias before rerouting selected nets. [Placement and routing controls](docs/placement-and-routing-controls.md)
- **Reuse designs and export their results.** Import supported KiCad boards, footprints, and netlists, or bring in DXF and SVG outlines. Export editable KiCad boards and footprint libraries, schematics, 3D scenes, and fabrication ZIPs. [KiCad interoperability](docs/kicad-interop.md) · [Asset imports](docs/asset-imports.md)
- **Share custom parts offline.** Publish a symbol, footprint, mapping, and optional model to a local catalog. Move exact part revisions between projects with library packs. [Offline parts library](docs/offline-parts-library.md)

Each successful edit batch creates a revision. The caller supplies the revision it expects to update, so parallel edits based on an older snapshot are rejected. Checkpoint a design before trying a routing change, undo an edit, or export a specific revision for review.

## Gallery

The studio gallery and performance report compare six repeatable layouts. The USB-to-UART and LED comparisons also verify byte-identical fabrication ZIPs. The original four-port hub images come from an earlier gallery capture. [Studio rendering verification](docs/rendering-verification.md)

### Four-port I²C sensor hub

A 65 × 45 mm, two-layer board built from the schematic through MCP. One 3.3 V host port connects through a TCA9548A multiplexer to four independent sensor ports. The board includes optional downstream pull-ups, host test pads, a power LED, and four mounting holes. All 14 nets route across 22 components. Etchline reports zero ERC and PCB DRC issues and a passing fabrication export. [TCA9548A datasheet](https://www.ti.com/lit/ds/symlink/tca9548a.pdf)

| Routed PCB | 3D layout |
| --- | --- |
| ![Routed four-port I²C hub with a host header along the top, four channel headers along the bottom, and copper on both layers](docs/images/i2c-hub-copper.png) | ![3D render of the four-port I²C hub showing the multiplexer, power LED, passives, and four mounting holes](docs/images/i2c-hub-assembled.png) |

![I²C hub schematic showing the TCA9548A, host and test connections, and four sensor ports with separate pull-up pairs](docs/images/i2c-hub-schematic.svg)

*The schematic groups each sensor port with its two pull-up footprints. Populate each downstream pair according to the attached module’s pull-ups and bus loading. These are digital design checks. The board has yet to be built and tested.*

### USB-to-UART reference

This fixture routes seven nets across six components. The FT232RL connects the USB cable lands to a three-wire UART termination. The routed fixture passes Etchline’s board checks, and the schematic-first build reproduces the same fabrication file contents. [Reference fixture](fixtures/usb-uart.json) · [Verification](docs/schematics.md)

![USB-to-UART schematic showing the FT232RL, USB cable, UART termination, three capacitors, and named nets](docs/images/usb-uart-schematic.png)

*Schematic generated from the routed board. Matching green labels join a net across the sheet, and red crosses mark no-connect pins.*

| Routed PCB | Drilled substrate |
| --- | --- |
| ![Top view of the routed USB-to-UART PCB with amber top copper and blue bottom copper](docs/images/usb-uart-copper.png) | ![3D render of the bare USB-to-UART board showing the connector drills and routing via bores](docs/images/usb-uart-substrate.png) |
| The default PNG shows both copper layers, lands, and vias in one view. | A render of the board-only STL shows the board outline and through holes. |

### Two-layer LED example

The smaller LED fixture has three parts and three nets. A through-hole LED and power terminals sit on top, and the resistor sits on the bottom. [LED fixture](fixtures/led.json)

| LED schematic | Routed LED PCB |
| --- | --- |
| ![LED circuit schematic with a power connector, an LED, and a series resistor](docs/images/led-schematic.svg) | ![Routed LED PCB showing three nets across top and bottom copper](docs/images/led-copper.png) |

## Reproduce the workflow

Install Rust with [rustup](https://rust-lang.org/tools/install/) and run these commands from the repository root. Windows developers using the default MSVC toolchain also need the Visual Studio C++ build tools. Cargo may fetch locked dependencies for the first build. The built program runs offline.

### USB-to-UART over MCP

The Rust integration test starts the MCP server on a blank project, initializes the session, reads the tool schema, and sends five tool calls. It prints the exact tool arguments and replies. Run the following in PowerShell to retain the artifacts in a fresh directory.

```powershell
New-Item -ItemType Directory -Force .dev | Out-Null
$env:ETCHLINE_DEMO_DIR = Join-Path .dev ("usb-uart-" + [guid]::NewGuid())
cargo test --locked --test mcp five_call_reference_workflow -- --nocapture
Remove-Item Env:ETCHLINE_DEMO_DIR
```

| Call | Tool | Expected result |
| --- | --- | --- |
| 1 | `find` | Get the FT232RL, USB cable, and capacitor IDs and library revisions in one batch |
| 2 | `apply` | Create revision 1 from `fixtures/usb-uart.json`, including the custom UART test footprint |
| 3 | `apply` | Run `route` and create revision 2 with an empty unresolved list |
| 4 | `inspect` | Report zero DRC issues and return the full report path |
| 5 | `export` | Return `board-r2.png` and `board-r2.etch` in the artifact directory |

To connect an MCP client directly, build with `cargo build --locked --bin etchline` and launch the resulting executable with arguments `mcp PROJECT [ARTIFACT_DIR]`. Use a writable project path whose parent exists. A missing project has revision 0. The default artifact directory is `PROJECT.artifacts`. The server uses newline-delimited JSON-RPC over stdio. Append `--full-schema` for clients that need nested edit and import schemas during discovery. [MCP stdio transport](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports#stdio)

| MCP tool | What an agent can do |
| --- | --- |
| `find` | Batch compact ranked searches or use the legacy full-detail query. |
| `apply` | Submit an atomic batch of schematic, connectivity, or PCB edits, or run the router. |
| `import` | Preview a local asset to identify mapping issues before applying it. |
| `inspect` | Get tool help or review placement, unfinished nets, locks, schematics, and design rules. |
| `tx` | Read the project revision, checkpoint, restore, or undo. |
| `export` | Get paths to drawings, models, the native project, or the fabrication ZIP. |
| `library` | Publish parts and preview, import, or export library packs when a catalog is configured. |

See [Asset imports](docs/asset-imports.md) for preview and apply syntax and the supported file subsets. [Milestone 3 verification](docs/import-verification.md) rebuilds USB-to-UART from imported assets and records the visual and fabrication checks.

Ask `inspect` for `{"topic":"quickstart"}` on a fresh session or `{"topic":"edit:place"}` for a single edit schema. Use `edits` for the operation list, `import:kicad` for KiCad options, and `route` for route selectors. The CLI equivalent is `inspect PROJECT --help-topic TOPIC`. The quick start includes this first edit for a blank project.

```json
{"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[38,27]}]}
```

Send `{"queries":["FT232RL","USB-CABLE","C-0805"],"limit":1}` to `find` to get stable `part` and `library_revision` values. Each batch accepts one to eight queries. The default result limit is three per query and the maximum is five. Exact part numbers match first, followed by ID matches and then description or tag matches. Ties sort by part ID and newest revision first within an ID. Set `pins` or `source` to `true` to add those fields. In the CLI, pass the same object in a file with `find PROJECT --batch REQUEST.json`. Single `query` requests and the CLI's positional query retain their full results.

When an edit fails, `invalid_edit` includes the explanation, a zero-based `edit_index`, and the `current_revision`. Fix that edit and retry the batch. For `stale_revision`, read the current project state before retrying so the batch reflects any intervening changes. The CLI writes the same diagnostic to stderr that MCP returns in its error text. [Milestone 6 verification](docs/agent-efficiency.md)

### Schematics

Add and wire components before PCB placement, or export a fitted schematic from an existing board. Run `inspect PROJECT --schematic` to check symbols, connections, and layout overlaps. Run `inspect PROJECT --erc` for electrical checks and `export PROJECT --schematic` for the SVG.

Use `{"op":"generate_schematic"}` to save positions for symbols that have none. To rearrange a saved sheet, submit `[{"op":"relayout_schematic"}]` as an edit batch at the expected revision. This clears saved symbol and net-label positions and preserves the circuit and PCB. [Schematic commands and USB-to-UART verification](docs/schematics.md)

### LED board through the CLI

```powershell
New-Item -ItemType Directory -Force .dev | Out-Null
$led = Join-Path .dev ("led-" + [guid]::NewGuid() + ".etch")
cargo run --locked -- find $led led
cargo run --locked -- apply $led 0 fixtures/led.json
cargo run --locked -- route $led 1
cargo run --locked -- inspect $led 2
cargo run --locked -- export $led 2
cargo run --locked -- export $led 2 --schematic
cargo run --locked -- export $led 2 --svg
cargo run --locked -- export $led 2 --glb
```

### Visual exports

Use `etchline render PROJECT [REVISION [ARTIFACT_DIR]] --preset high --view isometric` for an indexed PCB scene with detailed components, saved legend, and fitted cameras. The command writes GLB and a JSON report offline. Use the optional Blender runner for still images and editable studio scenes. [Render options](docs/visual-exports.md#product-scenes-and-copper-inspection)

| Export | What you can inspect |
| --- | --- |
| Default PNG | Amber top copper, blue bottom copper, lands, vias, drills, and existing silkscreen. A layer key sits below the board, and reference labels appear where space allows. |
| `--svg` | A dimensioned PCB top view with the same layer colors and inspectable vector geometry. |
| `--glb` | Fitted `Assembled top` and `Assembled bottom` cameras in a viewer that supports glTF cameras. Materials distinguish laminate, solder mask, exposed lands, and package envelopes. |

Add `--side top` or `--side bottom` to the PNG or SVG export to review a single face. The bottom preview reads as it would with the board turned over. MCP accepts the same `side` values.

The LED example's resistor is visible in the bottom assembly view. Parts without saved body dimensions appear as lands and are listed in the GLB report. [Visual export conventions](docs/visual-exports.md)

### Board silkscreen

Use revisioned `silk_text` and `silk_line` edits for connector labels, board and revision names, and explicit orientation marks. Use `generate_silk_refs` to place component references with clearance checks while preserving manual labels. The PNG and SVG previews and Gerber legend layers share the same stroke artwork. Run `inspect PROJECT --silkscreen` to find saved markings, coordinates, and clearance issues. In MCP, use `inspect` with `{"topic":"silkscreen"}` for edit examples. [Silkscreen editing and verification](docs/silkscreen.md)

### Mesh exports

Use `--stl`, `--obj`, or `--3mf` with the selected revision. Add `--board-only` for the drilled substrate. MCP accepts the matching `format` and optional `board_only` fields. See [Mesh exports](docs/mesh-exports.md) for the coordinate frame, materials, and experimental STEP and BLEND commands.

GitHub Actions builds and smoke-tests archives for Windows x86-64, macOS ARM64 and x86-64, and Linux x86-64. See the [archive quick start](docs/release-quick-start.md), [MCP client setup](docs/release-clients.md), and [Milestone 4 verification](docs/mesh-release-verification.md).

### Fabrication exports

Append `--fab` to `export PROJECT [REVISION [ARTIFACT_DIR]]`, or call the MCP `export` tool with `{"format":"fab","revision":2}`. Omit the revision to export head. The result includes the absolute ZIP path, revision, check status, and issue count. Failed checks add an issue summary by code and produce a `board-rN-fab-draft.zip`. The default export writes the PNG and native project.

- Gerber X2 includes top and bottom copper, pad and mechanical-hole mask openings, and the outer profile and cutouts. Each side with silkscreen artwork gets a legend layer. The manifest records unused legend layers as omissions. The profile centerlines define the finished board edges. Pad mask openings default to nominal size and support per-pad adjustments. Mechanical holes use nominal openings and routing vias are tented on both sides.
- Plated circular drills, via drills, and straight slots go in `plated.drl`. Slots use the Excellon `G85` cycle with round-tool centerline endpoints. Standalone `hole` edits define non-plated mechanical holes and go in `non-plated.drl`. Tools are sorted by diameter. A plating group with over 99 diameters continues in numbered files, with a fresh tool table in each file.
- Gerber, drill, and placement coordinates are in millimeters from the lower-left corner of the outline’s bounding box, X right and Y up as viewed from the top. Bottom layers use the same frame. Gerber uses metric 4.6 coordinates and drill uses absolute, explicit decimals with three fractional digits. An outline-free draft uses native zero as the origin.
- The BOM groups by part ID, library revision, package, and mounting type. It includes hand-mounted through-hole components. The placement CSV includes SMD components at their native footprint anchor, with separate side and rotation columns. Rotation is counterclockwise in the top-view coordinate frame after the native bottom-side local-X mirror. If native rotation is 90°, placement rotation is 270° on either side.
- Custom footprints can set `assembly` to `smd`, `through_hole`, `bare_land`, or `wire_termination`. Their footprint ID is the package identifier. Bare lands, wire terminations, and custom footprints with unspecified mounting appear in the manifest's assembly exclusions. Their pad and drill geometry is still exported.
- `manifest.json` records the source revision, origin, files and omissions, unsupported geometry, and full rule-check issues. Exporting the same revision produces the same ZIP bytes. The exporter stages the archive beside its destination and publishes it after writing all members.

The exporter runs offline. KiCad is optional. See the retained run results and commands in [Fabrication verification](docs/fabrication-verification.md), and replay the nonrectangular fixture in [Polygonal boards and plated slots](docs/broader-board-geometry.md).

### Assembly variants and stencils

Define named variants with an `assembly_variant` edit. Its `populate` map defaults to true for eligible components. Export with `--fab --variant NAME --stencil` to get matching assembly tables and paste Gerbers in one ZIP. Use `--paste --side top|bottom` for a paste SVG and `--mask --side top|bottom` for a mask SVG. [Assembly and stencil commands and verification](docs/assembly-and-stencils.md)

## Commands and project behavior

- Use millimeters with up to three decimal places. The project stores integer micrometers. The origin is the top-left in the preview. Placement takes a stable component ID, part ID, library revision, position, clockwise rotation in 90° steps, and board side. Bottom placement mirrors local X before rotation.
- Apply ordered JSON edits with `apply PROJECT REVISION BATCH.json`. The two fixture files show the outline, custom footprint, placement, and net assignment formats. `import PROJECT REVISION FOOTPRINT.json` accepts one native `footprint` edit object. Placed pads retain their geometry and source when a new library revision is added.
- Run `route PROJECT REVISION`, append a net ID such as `SDA`, or append `SDA through 18,9` to require a waypoint on a new connection. Explicit `track` and `via` edits use the same board model. A routing run keeps existing copper fixed and saves any connections it completed. Unresolved entries carry a net ID and a reason such as `pad_access_blocked`, `waypoint_blocked`, `search_limit`, or `no_path`. Large lists return `unresolved_count` and a `report` path containing the full list.
- `tx PROJECT status` reads the current revision. Use `tx PROJECT checkpoint REVISION NAME`, `tx PROJECT restore REVISION NAME`, and `tx PROJECT undo REVISION` to checkpoint, restore, and undo. A restore or undo creates a new revision. A failed batch leaves the project unchanged. Concurrent edits with the same expected revision can succeed only once.
- `inspect` and `export` accept an optional revision, defaulting to head. The PNG draws top copper in amber, bottom traces in blue, and plated holes in dark fill. The exported native project opens directly with the selected revision as its head.

The router tries direct orthogonal and 45° segments before running bounded A* on a 0.25 mm grid. The fixture rules use a 0.20 mm minimum trace width, 0.15 mm copper and drill clearance, a 0.25 mm board-edge setback, a 0.25 mm minimum drill, and a 0.125 mm minimum annular ring. A routed via uses a 0.60 mm land and a 0.30 mm drill. Keepouts apply on both layers. Routing is bounded per connection and respects polygonal outlines and cutouts. It uses the actual shape of capsule, rectangular, and rounded-rectangular lands.

The USB fixture is a digital reference layout with soldered USB cable lands and a custom three-wire UART termination. The FT232RL library entry records the pin mapping, application diagram, and SSOP mechanical source. The fixture uses simplified rounded lands based on the package dimensions. The LED entry records its lead polarity, pitch, and recommended drilling source. Physical fabrication and testing, electrical sign-off, IPC-2581, and ODB++ remain deferred. [FTDI FT232R datasheet](https://www.ftdichip.com/Support/Documents/DataSheets/ICs/DS_FT232R_V212.pdf#page=7), [Kingbright WP7113ID datasheet](https://www.kingbrightusa.com/images/catalog/spec/wp7113id.pdf)

## Development

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Keep commits focused. See [AGENTS.md](AGENTS.md) for the commit convention.
