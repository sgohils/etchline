# Placement and routing verification

The full-board release benchmark and later sensor replay are in [Dense-board routing verification](dense-board-routing-verification.md).

The Rust MCP walkthrough used the editable eight-port sensor logger at revision 32. It copied the source to a new directory and compared the original bytes at the end of the run.

```powershell
New-Item -ItemType Directory -Force .dev/placement-and-routing-controls | Out-Null
$env:ETCHLINE_SENSOR_PROJECT = 'C:/Users/gohil/Projects/8_port_sensor_logger/sensor-logger.etch'
$env:ETCHLINE_SENSOR_DEMO = ".dev/placement-and-routing-controls/sensor-$([guid]::NewGuid())"
cargo test --locked --test placement_controls sensor_logger_mcp_walkthrough -- --ignored --nocapture
```

The walkthrough inspects the ratsnest, previews moving R20 from `[75.04,67]` to `[75.04,67.5]` mm, applies the move, compares revisions, adds and locks a hand-routed 3V3 segment, then reroutes `AIN0` and `PWR_LED_A`. The selected reroute returned no unresolved nets. The locked track survived with identical geometry.

| Sensor metric | Revision 32 | Revision 33 after move | Revision 35 after routing |
| --- | ---: | ---: | ---: |
| Remaining links | 158 | 158 | 155 |
| Nets with remaining links | 43 | 43 | 41 |
| Estimated remaining length | 2,061.060 mm | 2,061.060 mm | 2,053.240 mm |
| Estimated placement length | 2,061.060 mm | 2,061.060 mm | 2,061.060 mm |
| Courtyard violations reported | 0 | 0 | 0 |
| Components missing courtyards | 55 | 55 | 55 |

The move increased the estimated length of `ADC0` from 9.829 to 10.329 mm and decreased `AIN0` from 3.025 to 2.525 mm. The preview reported no pad or hole edge violations for the move. The sensor project has no saved courtyards, so its courtyard findings have no coverage.

The demo retains `summary.json` with exact artifact paths, `mcp.jsonl` with the requests, and `compare-request.json` for CLI replay. Look in its `artifacts` directory for `board-r32-ratsnest.svg`, the `move-r32-*.svg` preview, and `board-r35-ratsnest.svg` and `board-r35-ratsnest.png`.

## Portable Rust checks

```powershell
cargo test --locked --test placement_controls
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Formatting and Clippy passed. The default Rust suite passed 79 tests, with 12 environment-dependent tests ignored. The sensor walkthrough also passed when run explicitly with the editable source.

The compact fixture covers courtyard dimensions on both faces, a deliberate same-side overlap, a ground pour, and a hand-routed power path through a via. Moving U from `[6,9]` to `[10,9]` mm adds one courtyard overlap and shortens the signal estimate from 18 to 14 mm. The two links still require routing. A separate trial with the power route locked finishes the signal net with one added via. Tests check the retained copper after clears and reroutes, byte-for-byte stability after a rejected move, undo, and locks in historical revisions.

To retain the USB-to-UART fabrication replay, use a fresh output directory.

```powershell
New-Item -ItemType Directory -Force .dev/placement-and-routing-controls | Out-Null
$env:ETCHLINE_CONTROLS_USB_DEMO = ".dev/placement-and-routing-controls/usb-$([guid]::NewGuid())"
cargo test --locked --test placement_controls usb_uart_fabrication_is_byte_identical_after_inspection -- --nocapture
```

The passing revision-2 ZIP was byte-identical before and after inspection, trial comparison, and overlay export. It also matched the verified net-class and copper-pour checkpoint. SHA-256 `bec3ccf70a6897c9933e716c16a3159c569889fd5c546f5c8fafb779dad21245`.

The compact fixture exercises explicit rectangles. The newer import path also preserves supported straight-sided KiCad courtyard contours. [Supported courtyard geometry](placement-and-routing-controls.md#review-or-move-a-component) The ratsnest estimate ignores obstacles and layer-change costs. Trial routing is bounded and may leave unresolved connections. The sensor walkthrough routes two selected signal nets.
