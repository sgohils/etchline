# Dense-board routing verification

The eight-port sensor logger replay uses revision 32 of `C:\Users\gohil\Projects\8_port_sensor_logger\sensor-logger.etch`. The Rust harness saves a copy for every run, checks the source SHA-256 before and after, and retains the MCP requests and reports. The full-board baseline is the broader-geometry checkpoint at `071293d`.

Run from the repository root in PowerShell with Cargo on `PATH`.

```powershell
$root = (New-Item -ItemType Directory -Force .dev/dense-board-routing).FullName
git worktree add --detach "$root/baseline-src" 071293d
cargo build --release --locked --manifest-path "$root/baseline-src/Cargo.toml" --target-dir "$root/baseline-target"

$env:ETCHLINE_SENSOR_PROJECT = 'C:/Users/gohil/Projects/8_port_sensor_logger/sensor-logger.etch'
$env:ETCHLINE_SENSOR_BASELINE = "$root/baseline-target/release/etchline.exe"
$env:ETCHLINE_SENSOR_DEMO = "$root/verification-$([guid]::NewGuid())"
cargo test --release --locked --test dense_board sensor_logger_dense_board -- --ignored --nocapture

$env:ETCHLINE_CONTROLS_USB_DEMO = "$root/usb-fabrication-$([guid]::NewGuid())"
cargo test --locked --test placement_controls usb_uart_fabrication_is_byte_identical_after_inspection -- --nocapture
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

The identical-placement comparison allows up to 12 searched pad pairs per connection and 12,000 visited nodes per search. The equal-budget run disables rip-up. The separate recovery run allows six trials, up to 24,000 visited nodes per trial, and a maximum of three obstructing nets per trial. Connected groups count how many of the 158 original ratsnest links were closed. Physical DRC excludes the `unconnected` findings, which are also counted in total DRC. Runtime covers the route command and revision save.

The placement replay adds courtyards to 36 passives. It uses the nominal KiCad 2012-metric courtyard dimensions and checks every native land has at least 0.15 mm of margin inside the selected rectangle. Package variants with no verified matching outline are listed as missing. The nominal courtyard limits are ±1.68 × ±0.95 mm for resistors and ±1.70 × ±0.98 mm for capacitors. [KiCad resistor footprint](https://raw.githubusercontent.com/KiCad/kicad-footprints/master/Resistor_SMD.pretty/R_0805_2012Metric.kicad_mod) · [KiCad capacitor footprint](https://raw.githubusercontent.com/KiCad/kicad-footprints/master/Capacitor_SMD.pretty/C_0805_2012Metric.kicad_mod)

The walkthrough's `track/manual-3v3` is recreated on the placement copy and locked before any moves. The replay checks its exact geometry and lock in the final board. Moves of R20–R23 by +0.5 mm in Y remove the four verified resistor-to-capacitor courtyard overlaps. Additional candidates near the ADC, mux and probe header use the same before-and-after budget. The replay checks CLI and MCP results, compares repeated project bytes, and compares fabrication ZIP bytes between the two entry points.
