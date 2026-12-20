# Dense-board routing verification

The full eight-port sensor logger replay requires the original editable project at revision 32. Set `ETCHLINE_SENSOR_PROJECT` to your local copy. For portable checks of route retries, fresh placement trials, and locked copper, run `cargo test --locked --test router --test placement_controls`. The Rust harness saves a copy for every run, checks the source SHA-256 before and after, and retains the MCP requests and reports. The full-board baseline is the broader-geometry checkpoint at `071293d`.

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
Remove-Item Env:ETCHLINE_CONTROLS_USB_DEMO
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

The identical-placement comparison allows up to 12 searched pad pairs per connection and 12,000 visited nodes per search. The equal-budget run disables rip-up. The separate recovery run allows six trials, up to 24,000 visited nodes per trial, and a maximum of three obstructing nets per trial. Connected groups count how many of the 158 original ratsnest links were closed. Physical DRC excludes the `unconnected` findings, which are also counted in total DRC. Runtime covers the route command and revision save.

The placement replay adds courtyards to 36 passives. It uses the nominal KiCad 2012-metric courtyard dimensions and checks every native land has at least 0.15 mm of margin inside the selected rectangle. Package variants with no verified matching outline are listed as missing. The nominal courtyard limits are ±1.68 × ±0.95 mm for resistors and ±1.70 × ±0.98 mm for capacitors. [KiCad resistor footprint](https://raw.githubusercontent.com/KiCad/kicad-footprints/master/Resistor_SMD.pretty/R_0805_2012Metric.kicad_mod) · [KiCad capacitor footprint](https://raw.githubusercontent.com/KiCad/kicad-footprints/master/Capacitor_SMD.pretty/C_0805_2012Metric.kicad_mod)

The walkthrough's `track/manual-3v3` is recreated on the placement copy and locked before any moves. The replay checks its exact geometry and lock in the final board. Moves of R20–R23 by +0.5 mm in Y remove the four verified resistor-to-capacitor courtyard overlaps. Additional candidates near the ADC, mux and probe header use the same before-and-after budget. The replay checks CLI and MCP results, compares repeated project bytes, and compares fabrication ZIP bytes between the two entry points.

## Portable congested routing replay

The checked-in [congested board fixture](../fixtures/congested-routing.json) needs only Cargo and a fresh checkout. The replay checks that LEFT and RIGHT connect, CROSS retains its one open link, the manual track and lock remain intact, and the board gains no physical DRC findings.

```sh
cargo test --locked --test dense_board portable_congested_replay
cargo test --locked --lib router::tests::benchmark_route_density -- --ignored --nocapture
```

The benchmark adds a fixed set of keepouts and allows 12,000 expanded states per search with retries disabled. CI checks connectivity, protected copper, repeatability, and a 6,000-state envelope for this fixture. There is no elapsed-time threshold.

| Extra keepouts | Expanded states | Open links | Route elapsed (ms) |
| ---: | ---: | ---: | ---: |
| 0 | 5,125 | 1 | 752.0 |
| 2 | 5,125 | 1 | 734.2 |
| 4 | 4,785 | 1 | 690.5 |

These measurements used the development test profile on Linux x86_64, `rustc 1.100.1 (20ddd0171 2026-11-25)`, and commit `0717b59`. Expanded states measure search work. Elapsed time also includes geometry and connectivity checks and varies with machine load.

Add `--search-stats` to include `search_stats.expanded_states` in the route reply. Each `by_net` entry shows initial and retry expansions, rejected probes by reason, and chosen terminal accesses and costs when a path was accepted. Larger replies move the per-net data to the linked route report. A frontier with `stop_reason` set to `search_limit` gives the nearest expanded point observed before the budget ran out. A `no_path` frontier comes from a drained search.

Add `--trace-bytes N` to a route command to export the first expanded states up to the JSON byte limit and an SVG density overlay for those retained points. The reply counts retained and omitted events. For example, run the blocked net with an 80-node limit and a 256-byte trace.

```sh
etchline apply portable.etch 0 fixtures/congested-routing.json
etchline route portable.etch 1 CROSS --search-nodes 80 --no-retry --trace-bytes 256
```

## Identical placement

| Release run from revision 32 | Connected groups | Remaining links | Unresolved nets | Vias | New physical DRC | Runtime |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Broader geometry baseline | 149 | 9 | 9 | 83 | 0 | 58.599 s |
| Dense router, equal search budget | 151 | 7 | 5 | 94 | 0 | 13.271 s |
| Dense router with bounded recovery | 152 | 6 | 4 | 100 | 0 | 18.380 s |

The equal-budget run completed four nets that remained open in the baseline, SCL_UP, SDA2, SDA5, and SDA6. The recovery pass accepted the SDA7 trial after rebuilding SCL7, GND, and ADC1. Four other retry trials each reached their 24,000-node cap and were rolled back.

Coverage is still missing for D1, D2, J1–J11, TP1, and U1–U5. The source footprint files for those references did not supply a courtyard, and this replay did not establish a matching reference outline.

The source SHA-256 before and after the replay was `b4cdeacf3f0efa36955d27fdfd75394f442d260767926874e46b71ee8937c922`. Formatting and Clippy passed. The default test suite passed 104 tests with 13 ignored. The explicit USB-to-UART fabrication replay preserved the reference ZIP SHA-256 `bec3ccf70a6897c9933e716c16a3159c569889fd5c546f5c8fafb779dad21245`.

## Best verified placement

Revision 36 closes 152 of the original 158 links in 8.597 s with 100 vias. It has zero physical DRC findings and four `unconnected` findings. The move comparison from revision 34 to 35 shows four courtyard overlaps removed and six remaining links in both routing trials. The routing gain came from the router. Placement resolved the courtyard issues. The locked 3V3 track retained its exact coordinates, width, and side.

The default order and the RUN-first order both left six links. The default order left four open nets compared with six for RUN-first, so revision 36 was retained. Routing the control nets first left ten links. Routing the test-header nets first left seven links.

| Unresolved net | Remaining endpoint groups | Blocker established |
| --- | --- | --- |
| RUN | TP1.5 ? U1.30 | Search limit |
| SDA_UP | R17.2 ? TP1.3, U1.26, U2.23. R17.2 ? U3.9. | Search limit |
| SPI_MISO | TP1.9 ? U1.21, U4.2 | Search limit |
| SPI_SCK | TP1.7 ? U1.24. U1.24 ? U4.6. | Search limit |

The retained replay is under `.dev/dense-board-routing/verification-03`. Open `summary.json` for the exact route, placement, and comparison report paths. The final route report includes nearby object IDs and the disposition of each retry. The revision 36 artifacts are in `final/artifacts`.

- Native project `board-r36.etch`. Reopened with the Rust CLI and confirmed six remaining links across the same four nets.
- Copper preview `board-r36.png`.
- Ratsnest `board-r36-ratsnest.svg`.
- Fabrication draft `board-r36-fab-draft.zip`. The CLI and MCP ZIPs were byte-identical. The SHA-256 is `e12c3d82a55039d3045616016b09ce67a0b939888b2e5de1b058a46ff1a8ac5d`.
