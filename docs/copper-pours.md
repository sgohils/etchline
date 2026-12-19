# Net classes and copper pours

Use `inspect` with `{"topic":"net_classes"}` or `{"topic":"copper_pour"}` for MCP examples. The corresponding CLI command is `inspect PROJECT --help-topic TOPIC`. The `edits` topic lists operations and `edit:OP` returns the individual schema. Edit dimensions use millimeters with micrometer precision.

## Net classes

Define a named class with `net_class` and assign it to an existing net with `assign_net_class`. A higher revision of a named class updates all its assigned nets on the resulting board revision. Assign `default` to reset a net. The inspect report for a historical board revision lists the class versions it used.

The default preserves the 0.20 mm minimum track width, 0.15 mm copper clearance, and 0.25 mm minimum drill. Its minimum via land is 0.50 mm, and the 0.125 mm annular ring applies for the actual drill size. The default router still uses a 0.60 mm land and 0.30 mm drill. A custom class supplies the router's trace width and via dimensions. Between different nets, copper uses the greater of the two clearances. Board-edge setbacks, keepouts, mechanical-hole clearance, drill spacing, and annular rings retain their board-wide rules.

Run `inspect PROJECT [REVISION] --rules` or use the MCP `rules` view to review the effective dimensions in micrometers and read violations by copper item ID. Explicit copper remains editable after a class changes. Clear and reroute the affected net or replace its manual copper, then inspect again. A route clear retains locked copper. If a lock prevents a clearance correction, inspect the copper IDs and use an explicit unlock and replacement batch. [Copper controls](placement-and-routing-controls.md#keep-hand-routed-copper-fixed) Fabrication checks use the same rules.

## Pour and review

`copper_pour` sets a pour. Choose an existing net, a copper layer, and a connection style. Layer accepts `top`, `bottom`, or an inner-layer name configured by `set_copper_layers`. Use `min`/`max` for a rectangular pour or provide an `id` and a simple `polygon` contour for an irregular pour. Polygon coordinates use millimeters with micrometer precision; contours close automatically. A named pour may include `cutouts`, a list of contours strictly inside the outer contour; cutouts may not touch or overlap each other. Use a named pour for cutouts. Named pours may share a layer. Higher integer `priority` fills first; equal priorities use ascending pour ID for a deterministic order. Lower priority pours clear around higher priority foreign nets using the effective net-class clearance. Optional `clearance` in millimeters raises the clearance floor for that pour. The effective clearance is the maximum of the pour request, board minimum, and applicable net-class minimums; the report identifies which source sets the floor. Legacy unnamed rectangle storage cannot coexist with named pours. A thermal pour takes a gap and spoke width that meet the net's clearance and trace width. Its optional `thermal_spokes` setting selects `axis_aligned` (the backwards-compatible default), `diagonal` (45-degree spokes), or `both`. A solid pour connects directly to same-layer copper. Through-hole pads and vias can connect fills across layers. To edit a pour, supply its full replacement definition. Use `delete_copper_pour` with an `id` to remove a named pour, or without one to remove the legacy pour.

When an apply batch also requests routing, Etchline routes explicit tracks and vias before filling. The router's unresolved list describes explicit routing. Inspect the resulting board to see which nets remain disconnected after the pour. The fill resolves from the selected board revision each time, including historical exports and undo.

The fill is clipped to the board edge setback and cut back from keepouts whose `pours` restriction is enabled, drilled holes, and foreign copper. Keepout clipping follows the actual polygon contour, including concave openings, with the 0.15 mm copper clearance. It tries up to four axis-aligned spokes per thermal pad and omits spokes that cannot clear obstacles at the specified width. Existing tracks can also connect pads to the pour. A filled island needs a path to a pad on its net, directly or through same-net tracks and plated copper. Two islands attached to different pads can still leave the net disconnected if they have no path to each other.

Use `inspect PROJECT [REVISION] --pour` or the MCP `pour` view for filled contours, connected pads, thermal spoke counts, and the bounds and area of discarded islands. Named-pour reports include a `fills` map keyed by pour ID and a per-pour summary; the top-level `fill` remains the combined connectivity view. The PNG, SVG, DRC, and Gerber copper layers use the same contours. Gerber uses dark regions, splitting filled areas around openings into triangles so the openings stay clear without erasing existing copper. A failed fill produces a revision-specific reason in the pour and DRC reports and a draft fabrication ZIP.

Polygon regions and their cutouts are clipped to board edges before obstacle and island processing. Gerber triangulates holes deterministically. KiCad board export writes supported pour contours and cutout rings as deterministic zone polygons; vendor-specific fill behavior remains omitted and diagnosed. Round clearances use conservative polygon bounds on the micrometer grid. Minimum web width and impedance require separate review. Pour previews use the PNG and SVG board views.

## Reproduce verification

Run the portable Rust checks from the repository root.

```powershell
cargo test --locked --test copper_pour -- --nocapture
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

For the full release verification, provide the editable eight-port project at revision 32, the existing USB-to-UART project with revisions 2 and 3, and a stripped executable from the silkscreen baseline. The Rust test copies both projects into the fresh artifact directory before applying edits.

```powershell
$env:CARGO_PROFILE_RELEASE_STRIP = 'symbols'
git worktree add --detach .dev/copper-baseline ef8dd3b0e736b897f490d59dfca593ee6def7f60
cargo build --locked --release --manifest-path .dev/copper-baseline/Cargo.toml --bin etchline
cargo build --locked --release --bin etchline
$env:ETCHLINE_SILKSCREEN_BASELINE = (Resolve-Path .dev/copper-baseline/target/release/etchline.exe).Path
$env:ETCHLINE_SENSOR_PROJECT = '..\8_port_sensor_logger\sensor-logger.etch'
$env:ETCHLINE_USB_PROJECT = '.dev/pcb-silkscreen-verified/usb-uart/usb-uart.etch'
$env:ETCHLINE_COPPER_DEMO_DIR = Join-Path (Get-Location) ('.dev/copper-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
cargo test --locked --release --test copper_pour -- --include-ignored --nocapture
Get-Item $env:ETCHLINE_SILKSCREEN_BASELINE, target/release/etchline.exe | Select-Object Name, Length
```

The retained run contains MCP requests and artifacts under `sensor/` and `fixture/`, plus baseline and current archives under `usb/`. The Gerber checks use the test-only Rust `gerber_parser` reader. They compare the parsed copper and flash coordinates, filled area and cross-sections, minimum clearances, thermal relief gaps, and layer transforms against the native revision. The small fixture also verifies PNG pixels at a spoke, a gap, a drilled bore, and an area cleared of floating copper. The sensor fill timing samples the Rust fill call on an already-loaded board and includes Gerber region decomposition.

## Recorded results

The eight-port sensor logger started from its editable placement revision 32. The run applied three classes, routed through the 3V3 waypoint at 10,20 mm, and placed a class-sized via there. Revision 35 has 633 tracks and 84 vias. The bottom thermal pour reaches all 39 ground pads, removes 24 islands, and exports 5,488 Gerber regions. Ten nets remain partially unrouted, including 3V3, so the fabrication export is a draft. Its only DRC issues are missing connections. The smaller fixture completes the constrained power route with autorouted 0.50 mm tracks and 0.90/0.45 mm vias. Its initial thermal and later solid revisions pass fabrication checks.

On the Windows x86-64 GNU release build with Rust 1.100.1, 11 fill runs on sensor revision 35 took 67.3–83.0 ms, with a median of 72.3 ms. The stripped executable grew from 3,922,944 to 4,395,008 bytes, an increase of 472,064 bytes (12.0%).

The complete fabrication ZIPs for the existing USB-to-UART revisions 2 and 3 were byte-identical across the two builds. The SHA-256 digests were `bec3ccf70a6897c9933e716c16a3159c569889fd5c546f5c8fafb779dad21245` for revision 2 and `837c2909f02cd572c97ca6d62d28567a85c5e26de1fed34ea8f0059369adbdc9` for revision 3.

The run is retained locally in `.dev/net-classes-and-copper-pours/verified-final/`. Both the native sensor project and the revision-35 exports are kept there. The sensor project's head is the undo revision.
