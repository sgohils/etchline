# Schematic design

Etchline stores net assignments once, by component reference and footprint pad. A schematic pin maps to a pad on the component's saved footprint revision. Schematic coordinates, rotation, label positions, and explicit no-connect markers are saved independently of PCB coordinates. All edits use the same expected revision, checkpoints, and undo as PCB edits.

## Create or open a schematic

Run `apply PROJECT REVISION BATCH.json` in the CLI or send the same edit array as `edits` in MCP `apply`. Each row shows the fields of an edit in addition to its `op`.

MCP `inspect` accepts topics such as `edit:add_component` and `edit:define_symbol` when you need an edit's full schema. Use `inspect PROJECT --help-topic edit:define_symbol` to read the same schema in the CLI.

| Operation | Fields and behavior |
| --- | --- |
| `add_component` | `id`, `part`, `library_revision`. Creates a component without PCB coordinates. Use the existing `footprint` edit to define a custom footprint first. |
| `place_component` | `id`, `at`, `rotation`, `side`. Places the existing component and its footprint in millimeters. The existing `place` edit can also place it when the footprint matches. |
| `connect_pins`, `disconnect_pins` | `net` and `pins` such as `["U1.1","J2.TX"]`. `connect` and `disconnect` take footprint `pads` instead. Both edit the same net. |
| `generate_schematic` | Saves deterministic positions for symbols without saved poses. Existing poses, labels, and no-connect markers are preserved. |
| `relayout_schematic` | Regenerates all symbol poses and clears saved net-label positions. Custom symbols, no-connect markers, and electrical and PCB data are preserved. |
| `add_schematic_sheet`, `rename_schematic_sheet`, `delete_schematic_sheet` | Manage named sheet IDs in the revision history. The legacy root sheet is implicit and cannot be renamed or deleted. A sheet cannot be deleted while symbols, ports, or child sheets remain assigned to it. |
| `set_schematic_sheet_parent` | Sets a named sheet's parent to `root` or another named sheet. The hierarchy must remain a rooted acyclic tree; a sheet with children cannot be deleted. |
| `assign_symbol_sheet` | Assigns a component symbol to a saved sheet ID or `root`. Existing projects and unassigned symbols remain on root. |
| `schematic_port` | Saves a named `input`, `output`, or `bidirectional` port on a sheet. `net` must name an existing board net. Same-name ports keep local net labels unless explicitly bound. |
| `delete_schematic_port` | Removes a port by `sheet` and `name`. |
| `bind_schematic_port`, `unbind_schematic_port` | Connect or disconnect a named child port from its same-named port on its immediate parent. Explicit bindings merge electrical identity while preserving each local net name. A binding must reference existing parent and child ports. Changed bindings mark affected routes stale. |
| `schematic_power_flag` | Sets `enabled` for an existing `net`. A flag asserts an external power source for ERC and does not change PCB connectivity. |
| `move_symbol` | `id` and at least one of `at` or `rotation`. Rotation is an absolute clockwise angle in 90° increments. |
| `move_label` | `pin` and an absolute `at` position. Omit `at` or use `null` to return the label to the pin. |
| `no_connect` | `pin` and `marked` (boolean). Marks an intentional open pin. Connecting it while marked produces an ERC issue. |
| `clear_route` | `net`. Removes unlocked tracks and vias on that net so it can be routed again. Locked copper is retained. [Copper controls](placement-and-routing-controls.md#keep-hand-routed-copper-fixed) |

Schematic positions use integer SVG units with positive X to the right and positive Y down. For an older project, inspect or export can preview automatic layout without writing the project file. Apply `[{"op":"generate_schematic"}]` to store the layout as a new revision.

Automatic placement groups components using their nets and puts supply-only capacitors together on small sheets. On denser sheets with multiple blocks, short signal nets associate nearby parts with their blocks or ports, and groups wrap across rows. Short, clear pin-to-pin connections are drawn as wires. Longer, branching, crossing, and manually labeled connections use named nets so there are no ambiguous wire junctions. An × identifies an intentional no-connect. The SVG fits the symbol, pin, and label extents, including saved labels outside the rest of the sheet.

Select a sheet with `inspect PROJECT REVISION --schematic --sheet power` or `export PROJECT REVISION --schematic --sheet power`. MCP accepts `sheet` with schematic/ERC inspect and schematic export. The implicit root is selected when no sheet is supplied; unassigned symbols remain there. Selected SVGs show that sheet's named ports, direction, and board net. ERC checks each child port against the same-named port on its direct parent and reports missing parent ports, net mismatches, and direction mismatches. Ports do not create connectivity; board-wide net assignments remain the connectivity source of truth.

The schematic JSON report includes named sheets, parent relationships, symbol ownership, and `layout_diagnostics` with an overlap count and up to 64 examples. Layout warnings are independent of electrical issues. Existing overrides are used as saved; move the indicated symbol or label, or apply `[{"op":"relayout_schematic"}]` to clear the overrides and arrange the entire sheet.

## Symbols and electrical checks

Etchline includes FT232RL, USB cable, UART test wire, power terminal, LED, resistor, and capacitor symbols. Other footprints get a labeled generic symbol with one pin per electrical pad. Use `define_symbol` to customize a component's symbol. For example, this edit uses a schematic pin numbered `1` on footprint pad `TX`.

```json
{
  "op": "define_symbol",
  "id": "J2",
  "name": "UART test wires",
  "pins": [
    {"number":"1","pad":"TX","label":"TX","at":[-80,0],"kind":"passive","required":true},
    {"number":"2","pad":"RX","label":"RX","at":[-80,24],"kind":"passive","required":true},
    {"number":"3","pad":"GND","label":"GND","at":[-80,48],"kind":"passive","required":true}
  ]
}
```

Pin positions are relative to the symbol. Use negative X for a left-hand tip and positive X for a right-hand tip. Pin numbers and rows on a given side must be unique within a unit. A single physical component can have pins from multiple units in one definition by using `UNIT/PIN` numbers such as `A/1` and `B/1`; the JSON report's `unit_coverage` groups each unit's logical pins and physical pads. Every electrical pad must be mapped. Duplicate data-pin assignments are rejected; the same physical power pad may appear in multiple units when every logical pin has the same power role. A net connection still contains that pad once, and the schematic report keeps each unit's pin reference.

`kind` accepts `unknown`, `passive`, `input`, `output`, `bidirectional`, `open_drain`, `tri_state`, `tri_state_disabled`, `level_shift_input`, `level_shift_output`, `power_in`, `power_out`, `pull_up`, `pull_down`, `enable_input`, and `no_connect`. It defaults to `unknown`, and `required` defaults to false. Updating a symbol definition changes how schematic pins resolve to the existing pad assignments.

| CLI option | MCP argument | Result |
| --- | --- | --- |
| `inspect PROJECT --schematic` | `view: "schematic"` | JSON report with symbol definitions, footprint links, layout, pin mappings, nets, and electrical issues. |
| `inspect PROJECT --erc` | `view: "erc"` | JSON report with electrical issues and a list of pins with unknown types. |
| `export PROJECT --schematic` | `format: "schematic"` | Self-contained SVG with symbol art, pin labels, net label stubs, and no-connect crosses. Matching net labels are joined electrically. |

ERC detects required pins without another endpoint on the net, reporting required input pins as `floating_input`; other required pin types use `dangling_required_pin`. It reports `unpowered_power_input` when a connected `power_in` pin has no connected `power_out` source or explicit power flag. Power flags assert external power for ERC only. It also reports missing or duplicate mappings, multiple assignments to the same pad, connected no-connects, and `multiple_outputs` when a net has more than one declared output. Each conflicting driver pair is also reported as `pin_direction_conflict`, with the net, endpoint IDs, and pin directions. Missing or mismatched hierarchical ports are reported separately; parent and child directions must be complementary input/output or both bidirectional. An explicit no-connect records an intentional open pin. Generic pin types contribute to limited coverage. The FT232RL rules use the documented package and pin types. [FTDI FT232R datasheet, §3](https://www.ftdichip.com/Support/Documents/DataSheets/ICs/DS_FT232R_V212.pdf#page=7)

### Review voltage domains and open-drain buses

Declare a voltage domain on same-named parent and child ports to catch an accidental rail crossing. The `schematic_ports_report_exact_incompatible_voltage_domain_paths` fixture starts with a root `3V3` output bound to a child `1V8` input and checks the `voltage_domain_mismatch` paths and values. It then changes the child declaration to `3V3` and verifies the finding clears. Run it with:

```sh
cargo test --locked --test schematic schematic_ports_report_exact_incompatible_voltage_domain_paths -- --exact
```

An open-drain bus may share a net with another open-drain driver and a `power_out` pull-up source. A push-pull output on that same net is a conflict. The `schematic_distinguishes_open_drain_and_bidirectional_driver_rules` fixture checks the accepted bus, the conflicting `FAULT` pair, and the clear result after disconnecting that pair:

```sh
cargo test --locked --test schematic schematic_distinguishes_open_drain_and_bidirectional_driver_rules -- --exact
```

The fixtures use the same `inspect --erc` report shown above; each resolution changes a revisioned edit and reruns ERC against the new revision.

Existing schematics with declared power-input pins on externally powered nets may now report `unpowered_power_input`. Add a `power_out` symbol on the source net or use `schematic_power_flag` when the source is outside the schematic.

Adding or removing pads on a routed net marks the previous copper stale. `apply` reports affected net counts and up to eight names per category. Board `inspect` gives the complete DRC report including stale nets and nets with missing board pads. Place pending components, clear affected routes, and reroute before fabrication can pass. ERC and fabrication DRC report different checks. The latter also checks board geometry and actual copper connectivity.

Review an existing routed project with the following commands. Open the returned ERC report for electrical issues and the SVG for the sheet.

```sh
etchline inspect board.etch --erc
etchline export board.etch --schematic
```

## Reproduce USB-to-UART verification

Run from the repository root in PowerShell. The source board path is optional. When omitted, the test recreates the PCB-only native project from `fixtures/usb-uart.json` using the original board commands.

```powershell
New-Item -ItemType Directory -Force .dev | Out-Null
$env:ETCHLINE_SCHEMATIC_DEMO_DIR = Join-Path .dev ("m5-usb-uart-" + [guid]::NewGuid())
# Optional. Use a board saved by Milestone 4.
# $env:ETCHLINE_LEGACY_USB_PROJECT = (Resolve-Path .dev/m4-usb-uart/usb-uart.etch).Path
cargo test --locked --test schematic -- --nocapture
```

| Workflow | Project | SVG |
| --- | --- | --- |
| Existing board to schematic | `board-to-schematic.etch` | `from-board/schematic-r3.svg` for a source board at revision 2 |
| Schematic to PCB through MCP | `schematic-to-board.etch` | `from-schematic/schematic-r1.svg` before placement and `from-schematic/schematic-r3.svg` after routing |

The run saves the MCP request transcript and full reports alongside the projects. Tests compare all 42 pin mappings and seven nets, check SVG text placement and net labels, and compare fabrication member bytes. Fabrication manifests record the selected revision, so comparisons across different revisions exclude the manifest. The test also compares the full ZIP at the existing revision before and after schematic generation.

### Release and MCP measurements

Run these commands once from the Milestone 5 branch in a fresh workspace. The two builds use Rust 1.100.1 on Windows x86-64 GNU.

```powershell
New-Item -ItemType Directory -Force .dev | Out-Null
git worktree add --detach .dev/m5-baseline 9814d46
cargo rustc --locked --release --manifest-path .dev/m5-baseline/Cargo.toml --target-dir target/m5-baseline --bin etchline -- -C strip=symbols
cargo rustc --locked --release --target-dir target/m5-release --bin etchline -- -C strip=symbols
$env:ETCHLINE_M4_BIN = (Resolve-Path target/m5-baseline/release/etchline.exe).Path
$env:ETCHLINE_M5_BIN = (Resolve-Path target/m5-release/release/etchline.exe).Path
cargo test --locked --test mcp_size measure_release_and_mcp_wire_bytes -- --ignored --nocapture
```

| Measurement in bytes | Milestone 4 | Milestone 5 | Change |
| --- | ---: | ---: | ---: |
| Stripped executable | 3,042,816 | 3,463,168 | +420,352 |
| MCP `tools/list` response | 7,808 | 11,315 | +3,507 |

The existing status, lookup, edit, route, board inspect, import preview, and export replies kept their measured sizes. New schematic replies took 91 bytes for generation, 275 for schematic inspection, 269 for ERC, and 217 for SVG export. Wire measurements include the JSON-RPC envelope and newline. Paths are absolute, so results depend on the run directory. USB and synthetic fixture fabrication ZIPs were byte-identical across the two executables for the same PCB-only revisions.

The current scope is one label-based sheet. It has basic ERC and no physical electrical sign-off. A graphical editor, hierarchical sheets, simulation, and KiCad schematic interchange are deferred. KiCad is optional.

## Project format for reusable sheets

Etchline selects the minimum format required by the project's saved revisions. Template definitions require format 22. Instance declarations require format 23, saved board references require format 24, and materialized template nets and components require format 25.

Run `etchline tx PROJECT format` to see which features require a newer format and the first revision that uses each one. A snapshot of a flat revision can keep its original format even when the full history contains reusable sheets.

## Define and instantiate reusable sheets

Save the following batch as `channel.json`. Two instances of the channel allocate separate board references and nets.

```json
[
  {"op":"define_sheet_template","id":"channel","name":"Channel"},
  {"op":"set_sheet_template_nets","id":"channel","nets":["SIGNAL"]},
  {"op":"set_sheet_template_symbols","id":"channel","symbols":[
    {"local_ref":"J1","part":"POWER-2","library_revision":1}
  ]},
  {"op":"set_sheet_template_pins","id":"channel","connections":[
    {"pin":"J1.POS","net":"SIGNAL"}
  ]},
  {"op":"instantiate_sheet_template","path":"root/A","template":"channel"},
  {"op":"instantiate_sheet_template","path":"root/B","template":"channel"},
  {"op":"project_sheet_templates"}
]
```

```sh
etchline apply board.etch 0 channel.json --dry-run
etchline apply board.etch 0 channel.json
printf '%s\n' '{"view":"sheet_templates"}' > template-report.json
etchline inspect board.etch --request template-report.json
```

MCP `apply` accepts the same array under `edits`. Send `{"view":"sheet_templates"}` to `inspect` to get definitions, expanded instance paths, pin assignments, and projected board references. The board receives the parts as unplaced components. Use their allocated references for placement and fabrication.

For nested templates, define children with `set_sheet_template_children` and connect a child port to a parent net with `set_sheet_template_bindings`. An input named `SIGNAL` on two siblings creates separate nets unless both are explicitly wired to the same parent net.

## Two channels with shared power

Save this batch as `channels.json` in an empty directory. The parent connects both instances to `VBUS`. The `SIGNAL` net in each child remains local to that instance.

```json
[
  {"op":"outline","min":[0,0],"max":[24,16]},
  {"op":"define_sheet_template","id":"channel","name":"Channel","ports":[
    {"name":"POWER","net":"VCC","direction":"input"}
  ]},
  {"op":"set_sheet_template_nets","id":"channel","nets":["SIGNAL"]},
  {"op":"set_sheet_template_symbols","id":"channel","symbols":[
    {"local_ref":"R1","part":"R-0805","library_revision":1}
  ]},
  {"op":"set_sheet_template_pins","id":"channel","connections":[
    {"pin":"R1.1","net":"SIGNAL"},{"pin":"R1.2","net":"VCC"}
  ]},
  {"op":"define_sheet_template","id":"receiver","name":"Receiver"},
  {"op":"set_sheet_template_nets","id":"receiver","nets":["VBUS"]},
  {"op":"set_sheet_template_children","id":"receiver","children":[
    {"name":"left","template":"channel"},{"name":"right","template":"channel"}
  ]},
  {"op":"set_sheet_template_bindings","id":"receiver","bindings":[
    {"child":"left","port":"POWER","parent_net":"VBUS"},
    {"child":"right","port":"POWER","parent_net":"VBUS"}
  ]},
  {"op":"instantiate_sheet_template","path":"root/RX","template":"receiver"},
  {"op":"project_sheet_templates"}
]
```

```sh
etchline apply receiver.etch 0 channels.json --dry-run
etchline apply receiver.etch 0 channels.json
printf '%s\n' '{"view":"sheet_templates"}' > hierarchy.json
etchline inspect receiver.etch --request hierarchy.json
etchline export receiver.etch 1 --schematic-hierarchy
```

Open the report returned by `inspect`. Under `net_groups`, `root/RX/left/VCC` and `root/RX/right/VCC` share the representative `root/RX/VBUS`. The two `SIGNAL` entries have different representatives. Under `references`, the two local `R1` symbols have board references `R1` and `R2`.

Extract the hierarchy ZIP and open `index.html`. Follow the two child links and use **Parent sheet** to return to the receiver. In the loopback viewer, open the same hierarchy by running `etchline view receiver.etch`. On the hierarchy links, Right enters the first child, Left returns to the parent, Up and Down move between siblings, and Home returns to the root.

## Review a two-board connector and cable

The [two-board interface fixture](../fixtures/two-board-interface.json) declares logical contacts for two USB cable terminations, maps them to physical pads, and describes a five-conductor harness. The sensor connector is mounted on the back side, so its physical order is reversed while the logical mating order stays the same. The shield is grounded at the controller and left open at the sensor.

Apply the fixture and request the selected harness report:

```sh
etchline apply interface.etch 0 fixtures/two-board-interface.json
printf '%s\n' '{"view":"sheet_templates","harness":"H1","variant":"standard"}' > harness-review.json
etchline inspect interface.etch --request harness-review.json
printf '%s\n' '{"view":"assembly","variant":"standard"}' > assembly-review.json
etchline inspect interface.etch --request assembly-review.json
etchline export interface.etch 1 --fab --variant standard
```

The harness report shows source and destination roles, keyed contact mappings, one point-to-point record per conductor, and each shield termination. The assembly report and fabrication ZIP carry the selected harness variant with its source revision; the ZIP includes `harness-wiring.json` and a manifest reference to it. This fixture does not place or route the two board layouts, so the bundle remains a draft until each physical board passes its own fabrication checks. The same report arguments are accepted by MCP `inspect`.
