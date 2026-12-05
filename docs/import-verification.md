# Milestone 3 verification

Run from the repository root in PowerShell. All new workflow checks and both independent visual readers run in Rust.

## USB-to-UART from an empty project

```powershell
New-Item -ItemType Directory -Force .dev | Out-Null
$run = Join-Path .dev ("imports-usb-uart-" + [guid]::NewGuid())
$env:ETCHLINE_IMPORT_DEMO_DIR = $run
cargo test --locked --test milestone3 rebuild_usb_uart_from_imported_assets_over_mcp -- --nocapture
Remove-Item Env:ETCHLINE_IMPORT_DEMO_DIR
```

The test writes `requests.jsonl` for direct replay and prints every tool call, the reply and its wire size. The SVG and centimeter DXF each import a 38 × 27 mm rectangle. The test imports the UART footprint and maps pads 1–3 to TX, RX, and GND. It places six components, imports seven nets, routes, and inspects revision 6. Routing produces 57 tracks and nine vias with zero design-rule issues and no unresolved connections. The test reopens both the active project and the exported native project, compares the complete net assignments and placed pad geometry to the original fixture, and checks the board and representative geometry in both visual artifacts.

To replay the captured MCP requests against another blank project:

```powershell
cargo build --locked --bin etchline
$replay = Join-Path .dev ("imports-replay-" + [guid]::NewGuid())
New-Item -ItemType Directory $replay | Out-Null
Get-Content (Join-Path $run requests.jsonl) |
    & target/debug/etchline.exe mcp (Join-Path $replay usb-uart.etch) (Join-Path $replay artifacts)
```

The retained run is in `.dev/imports-usb-uart-final`. Its visual artifacts are `artifacts/board-r6.svg` and `artifacts/board-r6.glb`, and its scene report is `artifacts/board-r6-glb.json`. The report lists J1 and J2 as having no component body dimensions. The independent GLB reader validates triangle and normal data, board and copper scale, and representative bore, pad, and body positions. The offset [side placement fixture](../fixtures/imports/visual-sides.json) tests the mirrored bottom footprint and the orientation marks of both faces. The independent SVG reader verifies physical dimensions, `viewBox`, copper groups, and drill positions. Both readers also check exports from historical revisions.

## Fabrication regression and release comparison

```powershell
$fabRun = Join-Path .dev ("imports-fab-" + [guid]::NewGuid())
$env:ETCHLINE_FAB_DEMO_DIR = $fabRun
cargo test --locked --test mcp fabrication_reference_workflow -- --nocapture
Remove-Item Env:ETCHLINE_FAB_DEMO_DIR

git worktree add --detach .dev/m3-baseline-source a806a98
cargo rustc --locked --release --manifest-path .dev/m3-baseline-source/Cargo.toml --bin etchline -- -C strip=symbols
cargo rustc --locked --release --bin etchline -- -C strip=symbols
$env:ETCHLINE_M2_BIN = (Resolve-Path .dev/m3-baseline-source/target/release/etchline.exe).Path
$env:ETCHLINE_M3_BIN = (Resolve-Path target/release/etchline.exe).Path
cargo test --locked --test mcp_size -- --ignored --nocapture
Remove-Item Env:ETCHLINE_M2_BIN, Env:ETCHLINE_M3_BIN
```

The retained CLI and MCP fabrication bundles both have SHA-256 `bec3ccf70a6897c9933e716c16a3159c569889fd5c546f5c8fafb779dad21245`. The release comparison rebuilt the original USB-to-UART board and synthetic fabrication edge cases on both versions and compared each archive byte for byte.

Windows x86-64, Rust 1.100.1, stripped release. MCP measurements count newline-delimited JSON-RPC replies in UTF-8 including the newline. Artifact path lengths and request IDs affect wire sizes.

| Measurement | Milestone 2 | Milestone 3 |
| --- | ---: | ---: |
| Release executable | 2,379,264 B | 2,868,224 B |
| MCP tools/list | 6,366 B | 7,714 B |
| Status / find / apply / route | 109 / 1,122 / 90 / 108 B | 109 / 1,122 / 90 / 108 B |
| Inspect / PNG and native / fabrication | 298 / 340 / 261 B | 298 / 340 / 261 B |
| SVG outline import preview | — | 320 B |
| SVG / GLB export | — | 214 / 345 B |

The executable grew by 488,960 B (20.6%) and discovery by 1,348 B (21.2%). The retained USB-to-UART transcript measured the three-pad KiCad preview at 877 B and the seven-net preview at 810 B. Typical successful import apply acknowledgments were 90–91 B.

## Repository checks

```powershell
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```
