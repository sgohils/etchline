# Etchline

**Schematic and two-layer PCB design for engineers and AI agents.**

Etchline is a local-first EDA tool written in Rust. Design a circuit, route a board, check the result, and export the files for review or fabrication. Engineers use the CLI, and agents use a local Model Context Protocol (MCP) server. Both work on the same revisioned `.etch` project.

[Quickstart](#quickstart) · [Connect an MCP client](#connect-an-mcp-client) · [Board gallery](#board-gallery) · [Routing results](#routing-and-placement) · [Documentation](#documentation)

![Studio render of the Etchline USB-to-UART reference board showing the FT232RL, three capacitors, and labeled solder lands](docs/images/usb-uart-studio.webp)

*38 × 27 mm USB-to-UART reference design with saved Rev A silkscreen. Etchline generated the board geometry and procedural packages. Blender rendered the still. [Studio rendering verification](docs/rendering-verification.md)*

## Why Etchline

PCB design has a tight feedback loop. A placement edit can break a pad’s connection, a reroute can disturb hand-routed copper, and a board that looks finished can still have open nets. Etchline exposes that feedback as structured reports so a script or agent can inspect the same result an engineer reviews in a schematic, copper view, or 3D scene.

Every edit batch targets an expected project revision. A valid batch commits as one revision, and rejected edits leave the project unchanged. Checkpoint before an experiment, preview a component move on a disposable copy, or export the revision you reviewed. Part revisions and electrical connectivity stay attached to the project.

## Quickstart

Install Rust with [rustup](https://rust-lang.org/tools/install/), then clone and build. The checkout pins the Rust toolchain. On Windows with MSVC, install the Visual Studio C++ build tools as well. The first build may download dependencies. The built executable runs offline.

```sh
git clone https://github.com/sgohils/etchline.git
cd etchline
cargo build --locked --bin etchline
```

In the same shell, point `etchline` at the binary you just built.

**Bash or Zsh**

```sh
etchline() { ./target/debug/etchline "$@"; }
```

**PowerShell**

```powershell
Set-Alias -Name etchline -Value (Resolve-Path ./target/debug/etchline.exe).Path
```

Run the examples from the repository root. Rerun `cargo build --locked --bin etchline` after changing or updating the source.

### Route your first board

Run this from the repository root in a POSIX shell or PowerShell. Use a fresh project path each time you replay the example. The [USB-to-UART fixture](fixtures/usb-uart.json) places six components and connects seven nets.

```sh
mkdir etchline-demo
etchline apply etchline-demo/usb-uart.etch 0 fixtures/usb-uart.json
etchline route etchline-demo/usb-uart.etch 1
etchline inspect etchline-demo/usb-uart.etch 2 etchline-demo/artifacts
etchline export etchline-demo/usb-uart.etch 2 etchline-demo/artifacts
etchline export etchline-demo/usb-uart.etch 2 etchline-demo/artifacts --fab
```

`apply` creates revision 1. `route` creates revision 2 and should report `"unresolved":[]`. Look for `"ok":true` in the board check and `"check_status":"pass"` in the fabrication reply. The fabrication test compares the CLI and MCP ZIPs byte for byte. [Integration test](tests/mcp.rs)

If you already ran the example, pick a new `.etch` filename and artifact directory before starting again at revision 0. To continue editing the existing board, run `etchline tx etchline-demo/usb-uart.etch status` and use the current revision.

| Open in `etchline-demo/artifacts/` | What to review |
| --- | --- |
| `board-r2.png` | Top and bottom copper, pads, and vias |
| `drc-r2.json` | Full design-rule check report |
| `board-r2.etch` | Editable snapshot of revision 2 |
| `board-r2-fab.zip` | Fabrication files and `manifest.json` with the export checks |

| Schematic | Routed copper |
| --- | --- |
| ![USB-to-UART schematic with FT232RL pin labels, named nets, and intentional no-connect markers](docs/images/usb-uart-schematic.png) | ![USB-to-UART layout with amber top copper and blue bottom copper](docs/images/usb-uart-copper.png) |

Export the schematic and studio scene from the same revision.

```sh
etchline export etchline-demo/usb-uart.etch 2 etchline-demo/artifacts --schematic
etchline render etchline-demo/usb-uart.etch 2 etchline-demo/artifacts --preset high --view isometric
```

Open `schematic-r2.svg` in a browser and `board-r2-render.glb` in a glTF viewer. [Schematic workflow](docs/schematics.md) · [Visual export options](docs/visual-exports.md)

On your own board, open the `report` path returned by `route` when present. To locate open connections on the board, use `etchline inspect PROJECT --ratsnest` and `etchline export PROJECT --svg --ratsnest`. Replace `PROJECT` with your `.etch` path. [Routing diagnostics](docs/placement-and-routing-controls.md)

### Start your own project

Save this edit batch as `etchline-demo/outline.json`. It defines a 40 × 25 mm outline.

```json
[
  {"op":"outline","min":[0,0],"max":[40,25]}
]
```

```sh
etchline apply etchline-demo/my-board.etch 0 etchline-demo/outline.json
etchline find etchline-demo/my-board.etch C-0805
etchline inspect etchline-demo/my-board.etch --help-topic edit:place
```

Use the part ID and library revision from `find` in your next edit batch. Use `tx PROJECT status` to look up the expected revision before editing an existing project. To start from KiCad, preview the board import into a fresh project and read the migration report before applying it. [KiCad import commands](docs/kicad-interop.md#import-an-editable-board)

A rejected edit leaves the project unchanged. For `invalid_edit`, use the zero-based `edit_index` to locate the failed operation in the JSON array. For `stale_revision`, read the current revision and review intervening changes before resubmitting.

## Connect an MCP client

Register the built executable with a client that supports local stdio servers. To inspect the board you just routed, use the absolute paths to `target/debug/etchline` and the project and artifact directory under `etchline-demo/`.

```json
{
  "command": "/path/to/etchline/target/debug/etchline",
  "args": [
    "mcp",
    "/path/to/etchline/etchline-demo/usb-uart.etch",
    "/path/to/etchline/etchline-demo/artifacts"
  ]
}
```

On Windows, use `etchline.exe` and forward slashes or escaped backslashes in JSON. Once connected, call `inspect` with `{"revision":2,"view":"board"}` and open the returned report path. To begin a new design, point the server at a fresh `.etch` path in an existing writable directory. That project starts at revision 0. [Setup for Codex, Claude Code, Cursor, Copilot, and Gemini](docs/release-clients.md)

To verify that the client can also write an artifact, call `export` with `{"revision":2,"format":"svg"}` and open the SVG at the returned path. The CLI and server can use the same `.etch` file. Each writer must supply the revision it read.

| Tool | Role in the design loop |
| --- | --- |
| `find` | Search for parts in batches and resolve stable part IDs and library revisions. |
| `apply` | Submit revision-checked schematic or PCB edits, or run the router. |
| `import` | Preview a local asset and review mapping or geometry issues before applying it. |
| `inspect` | Read board checks, electrical checks, placement reports, and tool help. |
| `tx` | Read the current revision, checkpoint, restore, or undo. |
| `export` | Write previews, models, native snapshots, and fabrication files. |
| `library` | Publish part revisions and exchange library packs when a local catalog is configured. |

Start with `inspect` and `{"topic":"quickstart"}`. Tool discovery is compact by default. Request an individual schema with a topic such as `edit:place`, or append `--full-schema` to the server arguments. Large diagnostics stay in local reports, with summaries and report paths in tool replies. When `apply` returns `stale_revision`, read the current project state before retrying.

The reference test starts the stdio server and prints the arguments and replies for five tool calls. It finds the parts, applies the fixture, routes the board, inspects it, and exports a preview.

```sh
cargo test --locked --test mcp five_call_reference_workflow -- --nocapture
```

[Tool discovery, error handling, and wire-size measurements](docs/agent-efficiency.md)

## Board gallery

### MechCore X1 FPGA robotics motherboard

![MechCore X1 with a mountain goat and rocket flanking the FPGA, two DDR4 banks, six camera connectors and eight motor-control ports](docs/images/mechcore-x1-hero.png)

This 170 × 170 mm robotics layout pairs a Zynq UltraScale+ SoC with eight DDR4 packages, six camera inputs and eight channels for external motor controllers. Etchline imported the outline, footprints, outer copper, through vias and silkscreen from a two-layer projection of the 12-layer KiCad board. Blender added package details and rendered the still.

[MechCore X1 source and routing detail](https://github.com/sgohils/mechcore-x1) (private repository)

### Two-layer LED board

The LED and power pads are on the top face, with the series resistor on the bottom. From the quickstart shell, build and route this three-part fixture into its own artifact directory. [LED fixture](fixtures/led.json)

```sh
etchline apply etchline-demo/led.etch 0 fixtures/led.json
etchline route etchline-demo/led.etch 1
etchline export etchline-demo/led.etch 2 etchline-demo/led-artifacts
```

| Circuit | Routed board |
| --- | --- |
| ![LED schematic with power terminals, an LED, and a series resistor](docs/images/led-schematic.svg) | ![LED board preview showing the two copper layers](docs/images/led-copper.png) |

### Four-port I²C sensor hub

This earlier design capture shows a TCA9548A multiplexer, four sensor ports, and four mounting holes. The checked-in files below are review images. The editable hub was a separate project. [Capture and verification](docs/design-visual-verification.md)

| Assembly view | Routed copper |
| --- | --- |
| ![Four-port sensor hub render with multiplexer, passives, and corner mounting holes](docs/images/i2c-hub-assembled.png) | ![Four-port sensor hub copper with the host connection at the top and four sensor ports along the bottom](docs/images/i2c-hub-copper.png) |

[![Four-port sensor hub schematic with host and sensor connections, pull-up pairs, and test pads](docs/images/i2c-hub-schematic.svg)](docs/images/i2c-hub-schematic.svg)

Open the schematic at full size to inspect port labels and pull-up footprints.

### USB-to-UART drilled substrate

![USB-to-UART board-only mesh showing the cable termination holes and routing via bores](docs/images/usb-uart-substrate.png)

To review board geometry in a mechanical viewer, run `etchline export etchline-demo/usb-uart.etch 2 etchline-demo/artifacts --stl --board-only`. Open `board-r2-bare.stl`. [Mesh formats and coordinate conventions](docs/mesh-exports.md)

## Routing and placement

Route an entire board or selected nets using net classes and rectangular or polygonal keepouts. Inspect the ratsnest to locate disconnected pad groups, or overlay it on a board preview. Move previews and revision comparisons can trial-route copies with the same search budget. The router reports unresolved endpoints, reasons, nearby objects, and the outcome of recovery trials. Bounded rip-up can retry congested routes while preserving locked copper. Manual and legacy copper are protected by default. [Placement and routing controls](docs/placement-and-routing-controls.md)

The recorded eight-port sensor logger replay started with **158 open ratsnest links**. On identical placement the previous router closed 149, the current router closed 151 at the same search budget, and bounded recovery closed 152. The retained placement removed four courtyard overlaps and preserved a locked 3V3 track. It had zero physical DRC findings and six remaining links across four nets, so its fabrication bundle was a draft. The replay requires the editable sensor logger project. Portable placement and routing tests use checked-in fixtures. [Dense-board replay and limits](docs/dense-board-routing-verification.md) · [Portable placement verification](docs/placement-controls-verification.md)

## What you can build today

| Workflow | Available in Etchline |
| --- | --- |
| Schematic capture | Add symbols before placing footprints, connect pins, mark intentional no-connects, and run electrical rule checks (ERC). Sheet ownership and typed ports are revisioned; board nets remain the electrical source of truth. [Schematics](docs/schematics.md) |
| PCB layout | Configure ordered copper layers, place parts on both faces, route manually or automatically, assign per-net trace/clearance/via rules, and add solid or thermal polygon pours. Use polygonal profiles, cutouts, plated slots, and saved silkscreen. Differential-pair checks report spacing and length/skew; pair routing is sequential and does not guarantee constant gap through bends. [Copper and rules](docs/copper-pours.md) · [Board geometry](docs/broader-board-geometry.md) · [Placement and routing](docs/placement-and-routing-controls.md) · [Silkscreen](docs/silkscreen.md) |
| KiCad interchange | Preview and import supported boards, footprints, and S-expression netlists. Outer-layer zones, multilayer tracks, restricted via spans, and supported pad geometry are mapped with diagnostics. Export editable boards and footprint libraries with documented limits. [KiCad format coverage](docs/kicad-interop.md) |
| Design review | Export schematic SVG, side-specific copper views, indexed studio GLB, or mechanical meshes. Use Blender optionally for stills and editable studio scenes. [Visual exports](docs/visual-exports.md) · [Mesh exports](docs/mesh-exports.md) |
| Fabrication and assembly | Export Gerber X2, Excellon drills, a BOM, SMD placement CSV, and a manifest in a deterministic ZIP. Failed board checks produce a draft ZIP. Named assembly variants and paste stencil layers are supported. [Fabrication verification](docs/fabrication-verification.md) · [Assembly and stencils](docs/assembly-and-stencils.md) |
| Engineer workflows | Preview apply batches without mutation, compare revisions, and inspect schematic, copper, and supported 3D views in the local-only viewer. [Roadmap](docs/roadmap.md) |
| Part reuse | Publish a symbol, footprint, pin mapping, and optional Etchline mesh model to a local catalog. Share exact part revisions in library packs. KiCad STEP/WRL model references are reported as omitted. [Offline parts library](docs/offline-parts-library.md) · [Asset import limits](docs/asset-imports.md) |

Etchline is early-stage. The reference builds verify digital artifacts and the checks Etchline implements. Hardware fabrication and bench validation remain separate steps.

## Documentation

| Start here | Explore further |
| --- | --- |
| Build or run Etchline | [Archive quickstart](docs/release-quick-start.md) · [Packaged build verification](docs/mesh-release-verification.md) · [CLI scripting](docs/cli-scripting.md) |
| Bring in an existing design | [Supported asset imports](docs/asset-imports.md) · [USB-to-UART import replay](docs/import-verification.md) |
| Reproduce visual outputs | [Studio gallery and benchmarks](docs/rendering-verification.md) · [Design visual verification](docs/design-visual-verification.md) · [LED fixture](fixtures/led.json) |

To try the current `main`, use the source quickstart. The archive workflow builds and smoke-tests Windows x86-64, macOS ARM64 and x86-64, and Linux x86-64 packages. Its run artifacts expire after 30 days. [Build archive workflow](https://github.com/sgohils/etchline/actions/workflows/release.yml)

## Development

`src/main.rs` and `src/mcp.rs` expose the shared [Rust engine](src/engine.rs). The [project store](src/project.rs) handles revisions. Schematic, routing, rule checking, and export code live in [`src/`](src), and [integration tests](tests) exercise both interfaces against checked-in [fixtures](fixtures).

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

See [AGENTS.md](AGENTS.md) for the commit convention. [Rust checks](https://github.com/sgohils/etchline/actions/workflows/checks.yml)

## AI disclosure

AI tools assist with Etchline's development. AI-generated changes are reviewed by the project maintainer and validated with the checks above. Etchline also lets AI agents operate on local projects through MCP; review agent changes and verify design and fabrication outputs before relying on them.

## License

Licensing terms have yet to be published.
