# Synthetic assembly release review drill

This drill uses local files only. It models an assembly variant whose first
approval is superseded after its output manifest changes, then records an
accepted re-review. It does not alter the manufacturing package members.

## 1. Review the first package

Build and review a fabrication bundle with the selected assembly variant. Keep
the generated `manifest.json` beside the package and note its output member
digests. The approval applies only to that manifest.

Create `signoff-request.json`:

```json
{
  "view": "signoff",
  "signoff_checks": [
    {"name": "Bare board outputs", "status": "accepted", "evidence_path": "reports/r1-fabrication.json"},
    {"name": "Assembly variant prototype", "status": "accepted", "evidence_path": "manifest.json"},
    {"name": "Stencil foil condition", "status": "pending", "evidence_path": "reports/stencil-notes.md"}
  ]
}
```

Run the checklist from the project directory:

```sh
etchline inspect board.etch --request signoff-request.json artifacts
```

The returned JSON reports two accepted checks and one outstanding check. The
generated `artifacts/signoff-checklist.md` includes each status and evidence
path.

## 2. Supersede an approval after a package change

If a later package has a different manifest digest, do not carry the previous
approval forward. Update the assembly check to `superseded`, point it at the
new manifest, and rerun the same command:

```json
{"name":"Assembly variant prototype","status":"superseded","evidence_path":"manifest-r2.json"}
```

The checklist now reports the changed approval as superseded. Shared copper
and drill members can still be compared across variants; a variant-only BOM or
placement change does not by itself imply shared artwork changed.

## 3. Accept the re-review

After checking the new manifest and affected outputs, update the same assembly
check to `accepted` and rerun the command. Keep the superseded decision in the
review history, and associate the new acceptance with the new manifest digest.
The new checklist should show the assembly check as accepted while preserving
any unresolved manual stencil inspection as outstanding.

The review state and manifest binding are exercised by these focused tests:

```sh
cargo test --offline --test export two_variant_review_replay_invalidates_old_approval_and_keeps_shared_artifacts
cargo test --offline --test mcp signoff_gate_inspection_matches_cli_and_mcp_clients
```
