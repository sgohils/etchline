# Milestone 6 verification

Base commit `e1246dce4730c79e18c1133021113f1038350240` matched `main`, remote `main`, and `milestone/05-schematics` at branch creation. Milestone 6 was implemented on `milestone/06-agent-efficiency`.

## USB-to-UART release comparison

Both executables used Rust 1.100.1 on Windows x86-64 GNU, Cargo's release profile, locked dependencies, and `-C strip=symbols`. Each run started from revision 0 using the same `fixtures/usb-uart.json`, project path, and artifact directory. The PCB workflow uses one catalog lookup, one edit batch, one route, one board check, and one preview export. Milestone 5 sends the single `usb-uart` query. Milestone 6 sends the three exact part numbers in one batch. The test also sends the legacy lookup to Milestone 6 and compares the full reply against Milestone 5.

Each cell gives request / reply size. Byte counts include JSON-RPC framing and the newline. Token counts encode those same strings with [tiktoken-rs 0.12.1 and `o200k_base`](https://docs.rs/tiktoken-rs/0.12.1/tiktoken_rs/). The count is exact for that encoding and wire format. A client can tokenize a different representation.

| Exchange | M5 bytes | M6 bytes | M5 tokens | M6 tokens |
| --- | ---: | ---: | ---: | ---: |
| `tools/list` | 59 / 11,315 | 59 / 2,384 | 21 / 3,113 | 21 / 571 |
| Find parts | 105 / 1,122 | 139 / 337 | 34 / 408 | 47 / 108 |
| Apply fixture | 1,620 / 90 | 1,620 / 90 | 613 / 31 | 613 / 31 |
| Route | 116 / 108 | 116 / 108 | 36 / 35 | 36 / 35 |
| Inspect board | 102 / 285 | 102 / 285 | 31 / 89 | 31 / 89 |
| Export PNG and native | 101 / 314 | 101 / 314 | 31 / 96 | 31 / 96 |
| Five PCB tool calls | 2,044 / 1,919 | 2,078 / 1,134 | 745 / 659 | 758 / 359 |
| Fabrication export, measured separately | 116 / 248 | 116 / 248 | 35 / 76 | 35 / 76 |

Discovery fell **78.93%** by bytes and stayed below 1,000 tokens. The largest Milestone 6 routine reply used 108 tokens. The optional full-detail legacy lookup still used 408 tokens.

| Release metric | M5 | M6 |
| --- | ---: | ---: |
| Stripped executable | 3,463,168 bytes | 3,597,824 bytes |
| Median route round trip | 73.52 ms | 75.46 ms |

Route time covers submitting the route request, project I/O, and reading and decoding the reply in the harness. It excludes tokenizer work. The five samples per build alternated build order. The M5 samples ranged from 66.75 to 79.08 ms and the M6 samples ranged from 73.82 to 88.00 ms.

## First-time help

Milestone 5 provides the detailed schemas during discovery. The Milestone 6 learning sample uses three additional tool calls. These exchanges were measured separately from the five PCB calls.

| Inspect topic | Request / reply bytes | Request / reply tokens |
| --- | ---: | ---: |
| `quickstart` | 110 / 486 | 33 / 141 |
| `edit:place` | 111 / 674 | 34 / 195 |
| `route` | 106 / 251 | 32 / 67 |
| Total | 327 / 1,411 | 99 / 403 |

Including discovery and the learning sample, M5 uses five tool calls with 766 request and 3,772 reply tokens. M6 uses eight tool calls with 878 request and 1,333 reply tokens. An agent that already knows the interface uses five tool calls on either release. Those totals exclude session initialization and the initialized notification.

## Workflow and compatibility

- The Rust MCP client discovered all six tools, checked that individual help schemas matched full discovery, recovered from malformed and invalid edit batches, and finished USB-to-UART fabrication. It verified that a rejected batch leaves the project untouched, stale errors include the current revision, and the CLI returns the same edit diagnostic as MCP.
- The release executables replayed PCB-only USB-to-UART at revision 2, the board-generated and schematic-authored designs at revision 3, and the imported SVG/DXF/KiCad/netlist design at revision 6. The fabrication ZIP was byte-identical between builds for each equivalent source revision. The schematic and imported designs passed their existing geometry, connectivity, and artifact checks.
- Large import previews and route diagnostics now return counts and an artifact path. The imported-asset replay reads the KiCad preview from that path and verifies the same preview geometry and pin mapping. The legacy single-query reply and small import preview remain inline.

| Client | Registration or discovery | Tool execution on this host |
| --- | --- | --- |
| Codex CLI 0.174.0 | App-server discovered all six compact tools | App-server called `inspect` for `edit:place` and called `export` for the revision 2 bare STL. The test checked the schema and the written 112,884-byte artifact. |
| Claude Code 2.1.337 | Project server displayed `Connected` with the scratch project's Etchline entry approved | Headless attempt stopped with `no_credential` before calling `inspect`. |
| Gemini CLI 0.72.0 | Trusted scratch project displayed `Connected` | Headless attempt stopped at authentication before calling `inspect`. |
| GitHub Copilot CLI 1.0.121 | Workspace configuration displayed `Enabled` | Headless attempt reported missing authentication before calling `inspect`. |
| Cursor and VS Code Copilot | Cursor and the VS Code Copilot extension were unavailable | No call verified. |

## Reproduce in PowerShell

Run from the repository root. The benchmark directory must be new. The saved numbers use `.dev/m6-benchmark`. Absolute artifact path lengths affect wire sizes.

```powershell
New-Item -ItemType Directory -Force .dev | Out-Null
git worktree add --detach .dev/m6-baseline e1246dce4730c79e18c1133021113f1038350240
cargo rustc --locked --release --manifest-path .dev/m6-baseline/Cargo.toml --target-dir target/m6-baseline --bin etchline -- -C strip=symbols
cargo rustc --locked --release --target-dir target/m6-release --bin etchline -- -C strip=symbols
$env:ETCHLINE_M5_BIN = (Resolve-Path target/m6-baseline/release/etchline.exe).Path
$env:ETCHLINE_M6_BIN = (Resolve-Path target/m6-release/release/etchline.exe).Path
$env:ETCHLINE_BENCH_DIR = '.dev/m6-benchmark'
cargo test --locked --test mcp_size compare_reference_workflow_overhead -- --ignored --nocapture
cargo test --locked --test schematic --test milestone3 compare_ -- --ignored --nocapture
cargo test --locked --test mcp -- --nocapture
```

For the Codex stdio call, set `ETCHLINE_CODEX` to the absolute native `codex.exe` path. Use the project retained by the benchmark.

```powershell
$env:ETCHLINE_UNPACKED_BIN = $env:ETCHLINE_M6_BIN
$env:ETCHLINE_PROTOTYPE_PROJECT = (Resolve-Path .dev/m6-benchmark/usb-uart.etch).Path
$env:ETCHLINE_CODEX_DEMO_DIR = Join-Path (Get-Location) .dev/m6-clients/codex
cargo test --locked --test codex_client -- --ignored --nocapture
```

For the other clients, register the same executable and retained project using the corresponding instructions. With a signed-in client, request `inspect` with `{"revision":2,"view":"board"}` and check that the returned `drc-r2.json` exists. Registration and a connected status are separate from this execution check. [Client setup](release-clients.md)

```powershell
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```
