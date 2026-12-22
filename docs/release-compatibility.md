# Release compatibility

The native release workflow packages Windows x86-64 MSVC, macOS Apple Silicon, macOS Intel, and Linux x86-64 GNU executables. Each matrix job checks its host toolchain, builds from the locked dependencies offline after fetching, and exercises the unpacked binary in a separate Unicode workspace.

The archive smoke test verifies the target, toolchain provenance, dependency inventory, archive and member checksums, CLI status, MCP edit and export, formats 1 through 8, and rollback. The cross-target job compares fabrication archive members and then ZIP bytes before writing the release index.

A prior-release size comparison and upgrade rehearsal require a published tag supplied to the workflow. Builds without a tag record the missing comparison. Linux records dense-board export peak RSS separately from the packaged smoke. The external CAD readers and renderers listed in the [check inventory](release-check-inventory.md) require their own installed tools.

For an upgrade rehearsal, provide at least two comma-separated prior tags. Each native target downloads its matching archives and replays a copied design from every supplied release boundary. The source projects remain unchanged, and the current binary must preserve the design geometry while applying a new edit.

The [import loss matrix](import-loss-matrix.md) describes supported asset boundaries. The acceptance record for a particular candidate identifies which jobs and external readers actually ran.
