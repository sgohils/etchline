# Release candidate acceptance

Tested source revision `4bc8861a1460e7d074f8b719b1d25c7a809519fd` on `x86_64-unknown-linux-gnu`.

| Check | Result |
| --- | --- |
| Rust formatting and Clippy | Passed |
| Checks and release workflow validation | Passed using actionlint 1.7.12 |
| Full locked offline Rust suite | 709 passed, 23 ignored |
| Viewer JavaScript keyboard and measurement checks | Passed |
| KiCad pad stacks, board and footprint interchange | Passed using the official KiCad 9.0.2 reader |
| Stripped locked offline build | Passed |
| Packaged CLI, MCP export, historical formats 1–8 and rollback | Passed |
| Offline USB-to-UART design-to-fabrication replay and archive inspection | Passed |
| Prior package copied-project upgrade | Passed after rebuilding tag `v0.1.0` at `daea20f824bcc1aee9289ee0b4d373ec2d6082ef` |
| Relative documentation links, marked commands and fixture provenance | Passed |

Archive `etchline-0.4.0-x86_64-unknown-linux-gnu.zip` had SHA-256 `fffeb7038ac3f9be88f8d68edaeaf64bb85ac03368979b18ef691b42ea5d94a4`.

This run covers the local target. The Windows and macOS packages, four-target release index, cross-target ZIP comparison and environment-gated readers require the [release workflow](../.github/workflows/release.yml) or the prerequisites in the [check inventory](release-check-inventory.md).
