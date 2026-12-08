# Design renderer verification

See the [studio rendering verification](rendering-verification.md) for the later indexed product renderer, current render comparisons, and performance measurements.

The `checkpoint/design-visuals` branch starts at `3d8b6a718c22d27db385150c37d25a382c9b541f`. The comparison uses the USB-to-UART and LED fixtures at revision 2 and the editable four-port I²C hub at revision 20. The hub input is copied from `.dev/i2c-hub/sensor-hub.etch`. A fresh clone contains the hub gallery images and can run the two checked-in fixtures without that local project.

## Results

The before and after fabrication ZIPs matched byte-for-byte on all three boards. The Rust harness also checked that each primary artifact produced the same bytes on three successive runs and that the source project files were unchanged. The after reports recorded zero schematic overlaps on USB-to-UART, LED, and the saved hub sheet. An explicit relayout of the hub on a separate copy also recorded zero overlaps.

The schematic tests exercise long net names, saved rotations and label positions, collision reporting, and relayout. The independent GLB reader verifies that the top and bottom orthographic camera frusta include the assembly, that the geometry retains both sides, and that the exported solid meshes agree with the GLB geometry. The PCB geometry tests check the dimensioned viewBox, layer colors, drill coordinates, and silkscreen.

Both binaries used Rust 1.100.1 on Windows x86-64 GNU with the locked release profile and `-C strip=symbols`. The executable grew from **3,600,896 to 3,748,352 bytes** (+147,456 bytes, 4.09%). Timings are the median of three alternating CLI calls in milliseconds. They include process startup, project loading, rendering, and writing the requested artifacts. GLB time measures scene export. These are local wall-clock measurements and include I/O and host variation.

| Board | Schematic SVG | PCB preview and native file | PCB SVG | GLB |
| --- | ---: | ---: | ---: | ---: |
| USB-to-UART | 132.25 → 186.50 | 157.56 → 188.64 | 109.38 → 111.61 | 180.36 → 263.77 |
| LED | 45.64 → 46.06 | 60.48 → 71.21 | 51.92 → 65.49 | 52.98 → 54.29 |
| Four-port I²C hub | 3039.61 → 2943.56 | 3303.88 → 3177.51 | 3266.77 → 3263.28 | 3002.84 → 3413.57 |

The Blender capture log records one frame per top assembly. Import, studio setup, and rendering took 9.31 → 8.61 seconds for USB-to-UART, 10.85 → 9.36 seconds for LED, and 18.18 → 11.89 seconds for the hub. The final captures reuse those images after verifying that the GLBs match the rendered inputs byte-for-byte.

## Saved artifacts

The run directory is `.dev/design-visuals-final`. The comparison index is `comparisons/index.html`. Each side-by-side view has a normal screenshot at 1,640 × 700 and a thumbnail screenshot at 672 × 272. The assembled source frames are 1,024 × 768 and use the same studio lighting. The baseline GLB has no camera, so its image uses a gallery-style angle with comparable framing. The after stills use the camera transform and width from Etchline's GLB.

| Board | Before source files | After source files | Comparison filename prefix |
| --- | --- | --- | --- |
| USB-to-UART | `before/usb-uart/` | `after/usb-uart/` | `comparisons/usb-uart-` |
| LED | `before/led/` | `after/led/` | `comparisons/led-` |
| Four-port I²C hub | `before/hub/` | `after/hub/` | `comparisons/hub-` |

The saved hub sheet and the explicit relayout can be compared under `comparisons/hub-schematic-relayout-*.png`. The relayout source is `after/hub-relayout/schematic-r21.svg`. The LED underside is at `after/led/assembled-bottom.png`.

At thumbnail size the hub's groups and board orientation are visible; zoom into the full SVG to read individual pin names. The PCB reference overlay leaves out IDs where copper or silkscreen fills the available space. The three-dimensional packages are envelopes. USB and UART terminations, the LED board's power terminal, and the hub's headers and test lands have no saved body model, so they appear as drilled lands and are listed in the GLB report.

## Reproduce in PowerShell

Run from the repository root on `checkpoint/design-visuals`. Use a fresh comparison directory. When the editable hub is available, set the optional environment variable shown below.

```powershell
New-Item -ItemType Directory -Force .dev | Out-Null
git worktree add --detach .dev/design-visuals-base 3d8b6a718c22d27db385150c37d25a382c9b541f
cargo rustc --locked --release --manifest-path .dev/design-visuals-base/Cargo.toml --target-dir target/design-visuals-base --bin etchline -- -C strip=symbols
cargo rustc --locked --release --target-dir target/design-visuals --bin etchline -- -C strip=symbols
$env:ETCHLINE_VISUALS_BEFORE = (Resolve-Path target/design-visuals-base/release/etchline.exe).Path
$env:ETCHLINE_VISUALS_AFTER = (Resolve-Path target/design-visuals/release/etchline.exe).Path
$env:ETCHLINE_VISUALS_DIR = Join-Path (Get-Location) .dev/design-visuals-final
if (Test-Path .dev/i2c-hub/sensor-hub.etch) {
    $env:ETCHLINE_VISUALS_HUB = (Resolve-Path .dev/i2c-hub/sensor-hub.etch).Path
}
cargo test --locked --test design_visuals compare_reference_board_renders -- --ignored --nocapture
```

The external image tools only capture the comparison artifacts. Set `$visualBlender`, `$visualPython`, and `$visualChromium` to their executable paths. The recorded run used Blender 3.3.21, Python 3.13, and Chrome.

```powershell
& $visualBlender -b -t 6 --python-exit-code 1 --python tests/support/render_visual_scenes.py -- $env:ETCHLINE_VISUALS_DIR
& $visualPython tests/support/capture_visual_pairs.py $env:ETCHLINE_VISUALS_DIR $visualChromium
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```
