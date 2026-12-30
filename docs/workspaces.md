# Relocatable Etchline workspaces

A workspace descriptor chooses a project and its local files. Supply `--workspace DESCRIPTOR.json` in the project's argument position. The descriptor can use file paths relative to its own directory. Its `artifacts` path is relative to the directory containing the project. A command's explicit artifact directory takes precedence, and explicit `--catalog` flags select the session's catalogs when supplied.

Use `etchline inspect --workspace workspace.json --workspace-config` to see where each setting comes from. Add `--workspace-check` to check required and optional input paths, or use `--workspace-verify` to check that Etchline can open the saved project and selected catalogs.

## Snapshot and republish

This example creates a project, publishes its preview, copies the declared inputs to a detached directory, verifies the copied project, and publishes an equivalent group there.

```sh etchline-verify
mkdir source
mkdir -p source/design
cd source
cat > workspace.json <<'JSON'
{
  "version": 1,
  "project": "design/demo.etch",
  "artifacts": "../results",
  "inputs": [
    {"role": "outline", "path": "outline.json"}
  ],
  "artifact_roles": {
    "overview": "r1/board-r1.svg"
  }
}
JSON
cat > outline.json <<'JSON'
[{"op":"outline","min":[0,0],"max":[20,15]}]
JSON
etchline apply --workspace workspace.json 0 outline.json
etchline --publish-dir results/r1 --expect-member board-r1.svg export --workspace workspace.json 1 --svg
etchline tx --workspace workspace.json workspace-snapshot ../detached

cd ../detached
etchline inspect --workspace workspace.json --workspace-verify
etchline --publish-dir artifacts/r1 --expect-member board-r1.svg export --workspace workspace.json 1 --svg
etchline tx --workspace workspace.json restore-publication artifacts/r1 artifacts/restored
cmp ../source/results/r1/board-r1.svg artifacts/restored/board-r1.svg
cmp artifacts/r1/publication-manifest.json artifacts/restored/publication-manifest.json
```

The snapshot contains `workspace.json`, the project, selected descriptor catalogs, declared inputs, and `snapshot-manifest.json`. Open the generated descriptor with the same commands. The manifest records source digests for the copied inputs. An optional input can declare `"affects": ["overview"]` to connect it to an artifact role. Use `inspect --workspace workspace.json --workspace-drift SNAPSHOT_MANIFEST.json` to list changed optional inputs and the outputs linked to them.

## Trace and restore results

`--publish-dir DIRECTORY` stages an export beside its destination, verifies the published members against `publication-manifest.json`, and makes the completed directory available. Repeat `--expect-member NAME` to reserve an exact set of output names. Use `--replace-publication` to replace a previously verified group. If publishing was interrupted, the next attempt at the same destination uses the local recovery record to restore the prior group when needed.

`--workspace-artifacts` resolves declared artifact roles for the current directory layout. `--workspace-managed` lists present declarations and verified publication groups. `--workspace-cleanup` previews obsolete groups from known project revisions, retaining current, linked and checkpointed publications.

Request `"relative_reports":true` in an inspection to include a `report_ref` for reports under the project directory. Save that object and pass its JSON file to `etchline inspect --workspace workspace.json --resolve-report REFERENCE.json` after moving the project. See [CLI scripting](cli-scripting.md) and the [versioned client contract](client-contract.md) for automation examples.

A published release directory can be moved as a unit. From the new workspace, run
`etchline tx board.etch verify-publication archive/release` to check its member
names, lengths, and SHA-256 digests against the publication manifest. Verification
uses the relocated directory as the root for its members.

A partial review can be saved with
`etchline tx board.etch workflow-start 2 review`. After resolving the open
net and confirming revision 3, run
`etchline tx board.etch workflow-resume 3 review`.
The completed publication keeps the original inspection receipt and carries the
revision-3 fabrication archive and SVG. Copy the whole directory and verify it
with `etchline tx board.etch workflow-verify review`. Verification reads the
detached evidence directory and can run without the project file.

For a read-only project status and DRC review, run
`etchline tx board.etch workflow-status 2 review`.
This writes a completed two-step receipt containing the source revision and
hash, the status JSON, and the DRC JSON.
