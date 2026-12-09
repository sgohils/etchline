# Etchline

**Schematic and two-layer PCB design for engineers and AI agents.**

Etchline is a local-first EDA tool written in Rust. Design a circuit, route a board, check the result, and export the files for review or fabrication. Engineers use the CLI, and agents use a local Model Context Protocol (MCP) server. Both work on the same revisioned `.etch` project.

[Quickstart](#quickstart) · [Connect an MCP client](#connect-an-mcp-client) · [Routing results](#routing-and-placement) · [Documentation](#documentation)

![Studio render of the Etchline USB-to-UART reference board showing the FT232RL, three capacitors, and labeled solder lands](docs/images/usb-uart-studio.webp)

*38 × 27 mm USB-to-UART reference design with saved Rev A silkscreen. Etchline generated the board geometry and procedural packages. Blender rendered the still. [Studio rendering verification](docs/rendering-verification.md)*

## Why Etchline

PCB design has a tight feedback loop. A placement edit can break a pad’s connection, a reroute can disturb hand-routed copper, and a board that looks finished can still have open nets. Etchline exposes that feedback as structured reports so a script or agent can inspect the same result an engineer reviews in a schematic, copper view, or 3D scene.

Every edit batch targets an expected project revision. A valid batch commits as one revision, and rejected edits leave the project unchanged. Checkpoint before an experiment, preview a component move on a disposable copy, or export the revision you reviewed. Part revisions and electrical connectivity stay attached to the project.

## Quickstart

Clone the repository and build with [rustup](https://rust-lang.org/tools/install/). The checkout pins the Rust toolchain. Windows developers using MSVC also need the Visual Studio C++ build tools. The initial build may download dependencies. The built executable runs offline.

```sh
git clone https://github.com/sgohils/etchline.git
cd etchline
cargo build --locked --bin etchline
```

From the repository root, use a fresh `usb-uart.etch` path. The commands work in a POSIX shell or PowerShell.

```sh
cargo run --locked -- apply usb-uart.etch 0 fixtures/usb-uart.json
cargo run --locked -- route usb-uart.etch 1
cargo run --locked -- inspect usb-uart.etch 2 artifacts
cargo run --locked -- export usb-uart.etch 2 artifacts
cargo run --locked -- export usb-uart.etch 2 artifacts --fab
```

The [USB-to-UART fixture](fixtures/usb-uart.json) places six components and connects seven nets at revision 1. Routing produces revision 2. Expect an empty `unresolved` list and a passing board check. The exports write `board-r2.png`, a native snapshot `board-r2.etch`, and `board-r2-fab.zip` under `artifacts/`. The [fabrication test](tests/mcp.rs) checks that the CLI and MCP ZIPs match byte for byte.

| Schematic | Routed copper |
| --- | --- |
| ![USB-to-UART schematic with FT232RL pin labels, named nets, and intentional no-connect markers](docs/images/usb-uart-schematic.png) | ![USB-to-UART layout with amber top copper and blue bottom copper](docs/images/usb-uart-copper.png) |

Export a schematic SVG with `export usb-uart.etch 2 artifacts --schematic`, or write a studio GLB and scene report with `render usb-uart.etch 2 artifacts --preset high --view isometric`. Use the same `cargo run --locked --` prefix. [Schematic workflow](docs/schematics.md) · [Visual export options](docs/visual-exports.md)

## Connect an MCP client

Register the built executable with a client that supports local stdio servers. Use absolute paths and a writable project location with an existing parent directory. A missing project starts at revision 0.

```json
{
  "command": "/absolute/path/to/etchline",
  "args": ["mcp", "/writable/path/board.etch", "/writable/path/artifacts"]
}
```

On Windows, point the launch command to `target/debug/etchline.exe` and escape backslashes in JSON. See the [client setup guide](docs/release-clients.md) for client-specific configuration.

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

## Routing and placement

Route an entire board or selected nets using net classes and keepouts. Inspect the ratsnest to locate disconnected pad groups, or overlay it on a board preview. Move previews and revision comparisons can trial-route copies with the same search budget. The router reports unresolved endpoints, reasons, nearby objects, and the outcome of recovery trials. Bounded rip-up can retry congested routes while preserving locked copper. Manual and legacy copper are protected by default. [Placement and routing controls](docs/placement-and-routing-controls.md)

The recorded eight-port sensor logger replay started with **158 open ratsnest links**. On identical placement the previous router closed 149, the current router closed 151 at the same search budget, and bounded recovery closed 152. The retained placement removed four courtyard overlaps and preserved a locked 3V3 track. It had zero physical DRC findings and six remaining links across four nets, so its fabrication bundle was a draft. The replay requires the editable sensor logger project. Portable placement and routing tests use checked-in fixtures. [Dense-board replay and limits](docs/dense-board-routing-verification.md) · [Portable placement verification](docs/placement-controls-verification.md)

## What you can build today

| Workflow | Available in Etchline |
| --- | --- |
| Schematic capture | Add symbols before placing footprints, connect pins, mark intentional no-connects, and run electrical rule checks (ERC). The schematic and PCB share connectivity. [Schematics](docs/schematics.md) |
| Two-layer PCB layout | Place parts on both faces, route manually or automatically, assign per-net trace/clearance/via rules, and add solid or thermal pours. Use polygonal profiles, cutouts, plated slots, and saved silkscreen. [Copper and rules](docs/copper-pours.md) · [Board geometry](docs/broader-board-geometry.md) · [Silkscreen](docs/silkscreen.md) |
| KiCad interchange | Preview and import supported two-layer boards, footprints, and S-expression netlists. Export editable boards and footprint libraries. Migration has format limits, including KiCad zone import and native copper-pour export to KiCad. [KiCad format coverage](docs/kicad-interop.md) |
| Design review | Export schematic SVG, side-specific copper views, indexed studio GLB, or mechanical meshes. Use Blender optionally for stills and editable studio scenes. [Visual exports](docs/visual-exports.md) · [Mesh exports](docs/mesh-exports.md) |
| Fabrication and assembly | Export Gerber X2, Excellon drills, a BOM, SMD placement CSV, and a manifest in a deterministic ZIP. Failed board checks produce a draft ZIP. Named assembly variants and paste stencil layers are supported. [Fabrication verification](docs/fabrication-verification.md) · [Assembly and stencils](docs/assembly-and-stencils.md) |
| Part reuse | Publish a symbol, footprint, pin mapping, and optional model to a local catalog. Share exact part revisions in library packs. [Offline parts library](docs/offline-parts-library.md) |

Etchline is early-stage. The reference builds verify digital artifacts and the checks Etchline implements. Hardware fabrication and bench validation remain separate steps.

## Documentation

| Start here | Explore further |
| --- | --- |
| Build or run Etchline | [Archive quickstart](docs/release-quick-start.md) · [Packaged build verification](docs/mesh-release-verification.md) |
| Bring in an existing design | [Supported asset imports](docs/asset-imports.md) · [USB-to-UART import replay](docs/import-verification.md) |
| Reproduce visual outputs | [Studio gallery and benchmarks](docs/rendering-verification.md) · [Design visual verification](docs/design-visual-verification.md) · [LED fixture](fixtures/led.json) |

GitHub Actions packages smoke-tested archive builds for Windows x86-64, macOS ARM64 and x86-64, and Linux x86-64. The archive workflow publishes run artifacts. Build from source to use the current `main`.

## Development

`src/main.rs` and `src/mcp.rs` expose the shared [Rust engine](src/engine.rs). The [project store](src/project.rs) handles revisions. Schematic, routing, rule checking, and export code live in [`src/`](src), and [integration tests](tests) exercise both interfaces against checked-in [fixtures](fixtures).

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

See [AGENTS.md](AGENTS.md) for the commit convention. [Rust checks](https://github.com/sgohils/etchline/actions/workflows/checks.yml)

## License

Licensing terms have yet to be published.
