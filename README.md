# Etchline

Etchline is an offline-first Rust PCB tool for AI agents. It supports editable schematics, explicit PCB placement and wiring, two-layer autorouting, design-rule checks, asset imports, visual exports, native project exports, and fabrication bundles through a CLI and local MCP.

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
| 1 | `find` | Look up the FT232RL, USB cable lands, and capacitor |
| 2 | `apply` | Create revision 1 from `fixtures/usb-uart.json`, including the custom UART test footprint |
| 3 | `apply` | Run `route` and create revision 2 with an empty unresolved list |
| 4 | `inspect` | Report zero DRC issues and return the full report path |
| 5 | `export` | Return `board-r2.png` and `board-r2.etch` in the artifact directory |

To connect an MCP client directly, build with `cargo build --locked --bin etchline` and launch the resulting executable with arguments `mcp PROJECT [ARTIFACT_DIR]`. Use a writable project path whose parent exists. A missing project has revision 0. The default artifact directory is `PROJECT.artifacts`. The server uses newline-delimited JSON-RPC over stdio. [MCP stdio transport](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports#stdio)

See [Asset imports](docs/asset-imports.md) for preview and apply syntax and the supported file subsets. [Milestone 3 verification](docs/import-verification.md) rebuilds USB-to-UART from imported assets and records the visual and fabrication checks.

### Schematics

Add and wire components before PCB placement, or generate an editable sheet from an existing board. Use `inspect PROJECT --schematic` to query symbols and connections and `inspect PROJECT --erc` for electrical checks. Use `export PROJECT --schematic` for the schematic SVG. The `--svg` option exports the PCB top view. [Schematic commands and USB-to-UART verification](docs/schematics.md)

### LED board through the CLI

```powershell
New-Item -ItemType Directory -Force .dev | Out-Null
$led = Join-Path .dev ("led-" + [guid]::NewGuid() + ".etch")
cargo run --locked -- find $led led
cargo run --locked -- apply $led 0 fixtures/led.json
cargo run --locked -- route $led 1
cargo run --locked -- inspect $led 2
cargo run --locked -- export $led 2
```

### Visual exports

Append `--svg` for a dimensioned top view or `--glb` for a binary 3D scene and its geometry report. See [Visual exports](docs/visual-exports.md) for the coordinate and thickness conventions.

### Mesh exports

Use `--stl`, `--obj`, or `--3mf` with the selected revision. Add `--board-only` for the drilled substrate. MCP accepts the matching `format` and optional `board_only` fields. See [Mesh exports](docs/mesh-exports.md) for the coordinate frame, materials, and experimental STEP and BLEND commands.

GitHub Actions builds and smoke-tests archives for Windows x86-64, macOS ARM64 and x86-64, and Linux x86-64. See the [archive quick start](docs/release-quick-start.md), [MCP client setup](docs/release-clients.md), and [Milestone 4 verification](docs/mesh-release-verification.md).

### Fabrication exports

Append `--fab` to `export PROJECT [REVISION [ARTIFACT_DIR]]`, or call the MCP `export` tool with `{"format":"fab","revision":2}`. Omit the revision to export head. The result includes the absolute ZIP path, revision, check status, and issue count. Failed checks add an issue summary by code and produce a `board-rN-fab-draft.zip`. The default export writes the PNG and native project.

- Gerber X2 includes top and bottom copper, pad and mechanical-hole mask openings, explicit `silk_line` strokes, and the rectangular profile. The profile centerline defines the board dimensions. Mask openings use nominal pad or hole diameter with zero expansion. Routing vias are tented on both sides.
- Plated pad drills and via drills go in `plated.drl`. Standalone `hole` edits define non-plated mechanical holes and go in `non-plated.drl`. Tools are sorted by diameter. A plating group with over 99 diameters continues in numbered files, with a fresh tool table in each file.
- Gerber, drill, and placement coordinates are in millimeters from the lower-left outline corner, X right and Y up as viewed from the top. Bottom layers use the same frame. Gerber uses metric 4.6 coordinates and drill uses absolute, explicit decimals with three fractional digits. An outline-free draft uses native zero as the origin.
- The BOM groups by part ID, library revision, package, and mounting type. It includes hand-mounted through-hole components. The placement CSV includes SMD components at their native footprint anchor, with separate side and rotation columns. Rotation is counterclockwise in the top-view coordinate frame after the native bottom-side local-X mirror. If native rotation is 90°, placement rotation is 270° on either side.
- Custom footprints can set `assembly` to `smd`, `through_hole`, `bare_land`, or `wire_termination`. Their footprint ID is the package identifier. Bare lands, wire terminations, and custom footprints with unspecified mounting appear in the manifest's assembly exclusions. Their pad and drill geometry is still exported.
- `manifest.json` records the source revision, origin, files and omissions, unsupported geometry, and full rule-check issues. Exporting the same revision produces the same ZIP bytes. The exporter stages the archive beside its destination and publishes it after writing all members.

The exporter runs offline. KiCad is optional. See the retained run results and commands in [Fabrication verification](docs/fabrication-verification.md).

## Commands and project behavior

- Use millimeters with up to three decimal places. The project stores integer micrometers. The origin is the top-left in the preview. Placement takes a stable component ID, part ID, library revision, position, clockwise rotation in 90? steps, and board side. Bottom placement mirrors local X before rotation.
- Apply ordered JSON edits with `apply PROJECT REVISION BATCH.json`. The two fixture files show the outline, custom footprint, placement, and net assignment formats. `import PROJECT REVISION FOOTPRINT.json` accepts one native `footprint` edit object. Placed pads retain their geometry and source when a new library revision is added.
- Run `route PROJECT REVISION`, append a net ID such as `SDA`, or append `SDA through 18,9` to require a waypoint on a new connection. Explicit `track` and `via` edits use the same board model. A routing run keeps existing copper fixed and saves any connections it completed. Unresolved entries carry a net ID and a reason such as `pad_access_blocked`, `waypoint_blocked`, `search_limit`, or `no_path`.
- `tx PROJECT status` reads the current revision. Use `tx PROJECT checkpoint REVISION NAME`, `tx PROJECT restore REVISION NAME`, and `tx PROJECT undo REVISION` to checkpoint, restore, and undo. A restore or undo creates a new revision. A failed batch leaves the project unchanged. Concurrent edits with the same expected revision can succeed only once.
- `inspect` and `export` accept an optional revision, defaulting to head. The PNG draws top copper in amber, bottom traces in blue, and plated holes in dark fill. The exported native project opens directly with the selected revision as its head.

The router tries direct orthogonal and 45? segments before running bounded A* on a 0.25 mm grid. The fixture rules use a 0.20 mm minimum trace width, 0.15 mm copper and drill clearance, a 0.25 mm board-edge setback, a 0.25 mm minimum drill, and a 0.125 mm minimum annular ring. A routed via uses a 0.60 mm land and a 0.30 mm drill. Keepouts apply on both layers. Routing is bounded per connection and uses rectangular outlines and keepouts, capsule-shaped copper lands, and through vias.

The USB fixture is a digital reference layout with soldered USB cable lands and a custom three-wire UART termination. The FT232RL library entry records the pin mapping, application diagram, and SSOP mechanical source. The fixture uses simplified rounded lands based on the package dimensions. The LED entry records its lead polarity, pitch, and recommended drilling source. Physical fabrication and testing, electrical sign-off, IPC-2581, and ODB++ remain deferred. [FTDI FT232R datasheet](https://www.ftdichip.com/Support/Documents/DataSheets/ICs/DS_FT232R_V212.pdf#page=7), [Kingbright WP7113ID datasheet](https://www.kingbrightusa.com/images/catalog/spec/wp7113id.pdf)

## Development

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Keep commits focused. See [AGENTS.md](AGENTS.md) for the commit convention.
