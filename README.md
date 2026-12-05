# Etchline

Etchline is a planned Rust PCB design tool for AI agents. The first milestone is a digital fabrication bundle for a two-layer USB-to-UART adapter.

This repository contains development scaffolding. Implementation starts when requested.

## Development

Install [Rust via rustup](https://rust-lang.org/tools/install/) and open a terminal in this repository. Rustup selects the version pinned in `rust-toolchain.toml` and installs the formatting and linting components. Windows developers using the default MSVC toolchain also need the Visual Studio C++ build tools.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Keep work in focused commits using `type(scope): summary`. See [AGENTS.md](AGENTS.md) for examples.
