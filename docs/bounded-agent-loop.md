# Bounded Etchline editing loop

Use the same revision for inspection, preview, and apply.

1. Read the current head with `tx` and `{"action":"status"}`.
2. Inspect the affected components or DRC findings. Use `view: "components"` or `view: "drc_findings"` with an explicit revision and a small `page.limit`. Send the returned `next_cursor` with the same view and revision until you have the relevant rows. Treat the token as opaque. If it expires after a schema or revision change, restart inspection without it. Use `fields` to select the keys you need or `inline_bytes` to move a large page into an artifact.
3. Send the proposed edits to `apply` with `dry_run: true`. Read the DRC, ERC, placement, and ratsnest deltas and keep the returned `fingerprint`.
4. Send the same revision and inputs to `apply` with that fingerprint and omit `dry_run`. If the head, inputs, or configured catalogs changed, inspect again and submit a fresh dry run.
5. Run `inspect` at the returned revision. Read the saved report if there are findings.

A native board starts at revision 0. Run the two recorded requests locally to verify an outline edit and its resulting board report.

```sh etchline-verify
etchline replay review.etch "${ETCHLINE_FIXTURES:-fixtures}/mcp-replay.jsonl" review-artifacts
test -s review-artifacts/drc-r1.json
```

The replay writes local artifacts and prints MCP responses with portable artifact references. Run the fingerprinted preview and apply contract with `cargo test --locked --test mcp apply_fingerprints_bind_the_exact_previewed_edits_and_catalogs -- --exact`.
