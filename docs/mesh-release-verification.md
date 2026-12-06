# Milestone 4 verification

The milestone branch starts at verified Milestone 3 commit `6a6a628`. The Windows verification host used Rust 1.100.1 and target `x86_64-pc-windows-gnu`. The CI release jobs built their own native targets.

## USB-to-UART revision 2

Run from the repository root in PowerShell and use a fresh run directory. The integration test starts a local MCP server, applies `fixtures/usb-uart.json`, routes, and inspects revision 2. It exports assembled and board-only STL, OBJ, and 3MF over MCP and compares the assembled payloads byte for byte with the corresponding CLI output.

```powershell
New-Item -ItemType Directory -Force .dev | Out-Null
$run = Join-Path .dev ("mesh-usb-uart-" + [guid]::NewGuid())
$env:ETCHLINE_MESH_DEMO_DIR = $run
cargo test --locked --test solid usb_uart_meshes_over_mcp_match_glb_and_cli -- --nocapture
```

The board passed DRC with zero issues, 57 tracks, and nine vias. The reference measures 38 × 27 × 1.6 mm. The assembly has 134 named objects in the scene formats. `C1`, `C2`, `C3`, and `U1` use schematic envelopes. `J1` and `J2` have missing bodies. The substrate contains 17 through-holes, with eight at 0.9 mm diameter and nine at 0.3 mm diameter. Each bore center and wall radius was checked against the source revision. The existing [offset side-placement fixture](../fixtures/imports/visual-sides.json) provides top and bottom body orientation and a non-plated hole.

| Output | Independent check and result |
| --- | --- |
| STL | Etchline's Rust test decoder read the binary facets and cross-checked their stored normals with their winding. All 3,384 substrate edges had one facet in each direction. The substrate had 1,096 vertices, 2,256 nondegenerate triangles, positive signed volume, and Euler characteristic −32. Historical revision 1 and board-only versus assembled outputs passed. |
| OBJ / MTL | tobj 4.0.5 loaded named indexed objects and their diffuse MTL bindings. All assembled and board-only triangles matched the transformed GLB reference. |
| 3MF | roxmltree 0.21.1 and zip 4.6.1 read the OPC relationships, unit declaration, mesh resources, colors, and build placement. Lib3MF 2.5.0 loaded both outputs in strict mode with zero warnings and independently found the substrate manifold and outward-oriented. |
| GLB | gltf 1.4.1 read the Milestone 3 scene. The format comparisons applied the documented frame change and reproduced every facet to within 0.00001 mm. The U1 envelope spans `[14.35,8.9,1.635]` to `[19.65,19.1,3.635]` mm in the mesh frame. |

The retained run is in `.dev/m4-usb-uart`. It contains `usb-uart.etch`, `requests.jsonl`, the MCP artifacts below, and assembled CLI equivalents in `cli`.

| Mode | Files under `artifacts` |
| --- | --- |
| Assembled | `board-r2.stl`, `board-r2-obj/board.obj`, `board-r2-obj/board.mtl`, `board-r2.3mf` |
| Board-only | `board-r2-bare.stl`, `board-r2-bare-obj/board.obj`, `board-r2-bare-obj/board.mtl`, `board-r2-bare.3mf` |
| Source checks | `drc-r2.json`, `board-r2.glb`, `board-r2-glb.json` |

For strict Lib3MF verification on Windows:

```powershell
py -m pip install --target .dev/lib3mf-reader lib3mf==2.5.0
$env:ETCHLINE_LIB3MF_PYTHON = (Get-Command py).Source
$env:PYTHONPATH = (Resolve-Path .dev/lib3mf-reader).Path
cargo test --locked --test three_mf_interop -- --ignored --nocapture
```

## Experimental readers

The Rust integration tests invoke the readers and assert their reported geometry. The packages below are verification dependencies. Etchline creates all three prototype artifacts itself.

```powershell
py -m pip install --target .dev/cad-reader cadquery-ocp==8.0.1.1.0
$env:ETCHLINE_OCCT_PYTHON = (Get-Command py).Source
$env:PYTHONPATH = (Resolve-Path .dev/cad-reader).Path
$env:ETCHLINE_BLENDER = (Resolve-Path .dev/blender-3.3.21-windows-x64/blender.exe).Path
$env:ETCHLINE_PROTOTYPE_PROJECT = Join-Path $run usb-uart.etch
cargo test --locked --test step --test blend -- --ignored --nocapture
```

The tests launch the readers as `py -c READER FILE.step` and `blender --factory-startup -b FILE.blend -t 2 --python-exit-code 7 --python-expr READER`. The exact reader expressions and assertions are in [the STEP test](../tests/step.rs) and [the BLEND test](../tests/blend.rs). Unpack [Blender 3.3.21 for Windows x86-64](https://ftp.halifax.rwth-aachen.de/blender/release/Blender3.3/blender-3.3.21-windows-x64.zip) under `.dev` for the example above.

| Prototype | Result | Verified scope |
| --- | --- | --- |
| STEP | Open CASCADE 8.0.1.1 transferred one valid solid with bounds [0, 0, 0] to [38, 27, 1.6] mm and volume 1,632.4391 mm³. All 17 holes had the expected centers, radii, and through-depths across 34 half-cylinder faces. | Rectangular board-only AP214 B-rep. The split cylindrical faces remain visible in topology. One CAD kernel was tested. |
| BLEND | Blender 3.3.21 opened the file directly, found the named `Etchline` scene and `ViewLayer`, and accepted the board mesh without repair. It read millimeter display units with one meter per scene unit, one mesh with `Board substrate` in board-only mode, and 134 objects with material slots and the expected U1 position in assembled mode. | Native little-endian 64-bit Blender 3.3.21 format. Other Blender versions, graphical workspace layout, and rendering were outside this verification. |

The retained files are `.dev/m4-usb-uart/prototype-artifacts/board-r2-bare.step`, `board-r2-bare.blend`, and `board-r2.blend` in that same directory. Both prototypes require the explicit experimental option and remain outside normal MCP discovery.

## Regression and size measurements

```powershell
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked

$env:ETCHLINE_FAB_DEMO_DIR = Join-Path .dev ("mesh-fab-" + [guid]::NewGuid())
cargo test --locked --test mcp fabrication_reference_workflow -- --nocapture
$env:ETCHLINE_IMPORT_DEMO_DIR = Join-Path .dev ("mesh-visual-" + [guid]::NewGuid())
cargo test --locked --test milestone3 rebuild_usb_uart_from_imported_assets_over_mcp -- --nocapture

git worktree add --detach .dev/m4-baseline-source 6a6a628
cargo rustc --locked --release --manifest-path .dev/m4-baseline-source/Cargo.toml --bin etchline -- -C strip=symbols
cargo rustc --locked --release --bin etchline -- -C strip=symbols
$env:ETCHLINE_M3_BIN = (Resolve-Path .dev/m4-baseline-source/target/release/etchline.exe).Path
$env:ETCHLINE_M4_BIN = (Resolve-Path target/release/etchline.exe).Path
cargo test --locked --test mcp_size -- --ignored --nocapture
```

The byte comparison covered both fabrication fixtures, SVG, GLB, and the GLB report. The fabrication replay at `.dev/m4-fab-usb-uart/artifacts/board-r2-fab.zip` had SHA-256 `bec3ccf70a6897c9933e716c16a3159c569889fd5c546f5c8fafb779dad21245`. The imported-board replay retained SVG, GLB, PNG, and the native project in `.dev/m4-visual-replay/artifacts`. Regression tests also covered blocked destinations, malformed native outline extents, degenerate and nonfinite triangles, and cleanup after sidecar staging failure.

Sizes below are bytes. MCP measurements include JSON-RPC framing and the trailing newline. Request IDs and artifact path lengths affect wire size.

| Measurement | Milestone 3 | Milestone 4 |
| --- | ---: | ---: |
| Stripped Windows release binary | 2,868,224 | 3,042,816 |
| `tools/list` | 7,714 | 7,808 |
| Status / find / apply / route | 109 / 1,122 / 90 / 108 | 109 / 1,122 / 90 / 108 |
| Inspect / PNG and native / fabrication | 298 / 340 / 261 | 298 / 340 / 261 |
| SVG outline preview / SVG / GLB | 320 / 214 / 345 | 320 / 214 / 345 |
| STL / OBJ with MTL / 3MF | — | 322 / 471 / 322 |

The stripped build grew by 174,592 bytes and met the 15 MB target. Discovery grew by 94 bytes. Existing routine replies kept their sizes.

## Release archives

[GitHub Actions run 47588169007](https://github.com/sgohils/etchline/actions/runs/47588169007) built commit `08e8fcb`. All four native jobs verified the archive and member checksums, extracted the package, ran the CLI, initialized MCP, discovered the export tool, and exported a small drilled board to binary STL. Each download contains the versioned ZIP below and the adjacent `.zip.sha256` file. Inside the ZIP, `SHA256SUMS` covers the executable and `QUICKSTART.md`.

| Target | ZIP inside the retained Actions artifact |
| --- | --- |
| Windows x86-64 | [etchline-0.4.0-x86_64-pc-windows-msvc.zip](https://github.com/sgohils/etchline/actions/runs/47588169007/artifacts/15960979823) |
| macOS ARM64 | [etchline-0.4.0-aarch64-apple-darwin.zip](https://github.com/sgohils/etchline/actions/runs/47588169007/artifacts/15961019347) |
| macOS x86-64 | [etchline-0.4.0-x86_64-apple-darwin.zip](https://github.com/sgohils/etchline/actions/runs/47588169007/artifacts/15960989807) |
| Linux x86-64 | [etchline-0.4.0-x86_64-unknown-linux-gnu.zip](https://github.com/sgohils/etchline/actions/runs/47588169007/artifacts/15960993538) |

The local Windows GNU package is in `.dev/m4-release`. To reproduce it after building the stripped release above:

```powershell
cargo run --locked --example release -- pack x86_64-pc-windows-gnu target/release/etchline.exe .dev/m4-release
cargo run --locked --example release -- smoke .dev/m4-release/etchline-0.4.0-x86_64-pc-windows-gnu.zip
```

See [MCP client setup](release-clients.md) for client configuration and installation verification.
