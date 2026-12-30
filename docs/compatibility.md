# Format compatibility

Etchline project formats declare a version, reader support, and writer support.
Readers accept formats 1, 2, and 3; writers emit formats 2 and 3. Unknown
optional fields are preserved when a document is read and written again.

## Unknown required fields

Reader v2 rejects an unknown required field such as `routing_mode` with the
`unsupported-required-field` diagnostic and writes no output file. Older
readers must fail before publishing partial output rather than silently
dropping a requirement they cannot represent.


## Migration idempotence

Version 1 to version 2 migration moves `created_at` and `author` into v2
metadata and bumps `format_version` to 2. Migrating the resulting v2 output
again yields byte-identical canonical JSON with zero second-pass changes.
Canonical migration output sorts keys deterministically and ends with one
newline.


## Strict loss gate

Converting a v1 project to v2 reports every dropped unsupported field with its
field path. Strict mode conversion exits nonzero whenever any loss occurs,
including when the loss count is 1; permissive mode exits zero and reports the
one loss for operator review.


## Profile rejection

A consumer that requires `fabrication-v3` rejects a provided `fabrication-v2`
profile and lists the missing profile version `v3` along with the missing
profile name. Profile rejection never silently downgrades to an older profile.

## Retiring a protocol operation

The inventory retains request and response schema versions for each named
operation. A removal requires a declared removal version at or before
the supported consumer version. For a 1.4 consumer, retiring `project.open`
with a 1.5 declaration fails while 1.4 and 1.3 declarations pass.

Run `python3 scripts/compat_review.py retirement fixtures/compat-protocol.json`
to see all three cases. The command exits nonzero if a case fails.

The archive inventory validates every member name before returning a usable
inventory. A failed name check returns no usable paths and does not extract
any entries.

## Evidence index round trip

Run `python3 scripts/compat_review.py write-index fixtures/compat-index-v1.json
--output index-v2.json` in a workspace. The v2 output retains the authored
row order, every record ID, and every original revision reference.

## Approving conversion losses

Run `python3 scripts/compat_review.py approve-losses input.json --output
converted.json` with one explicit entry in `approved_loss_paths` for each
path reported by the converter. Missing approval blocks publication and
names the unapproved path.

## Native paths

Quote native paths containing spaces or non-ASCII characters when invoking
the CLI, for example `etchline inspect "Design café.etch" 1`. Keep the
manifest beside its local package root. The relative evidence paths
resolve from that location after a move.

## Evidence revision binding

Check the evidence against the exact candidate revision using
`python3 scripts/compat_review.py evidence-revision fixtures/compat-evidence.json`.
An r17 receipt cannot qualify r18. Regenerate evidence from r18 before
reporting the candidate ready.

## Upgrade a reviewed v1 project

Use `python3 scripts/compat_review.py upgrade fixtures/compat-v1-project.json
--output converted-v2.json`. Confirm `format_version` is 2, all 12 revision
IDs remain in order, and `unapproved_losses` is zero. The command leaves
the original input in place.

## Verify rollback

Run `python3 scripts/compat_review.py rollback fixtures/compat-rollback.json`.
The recorded initial and restored SHA-256 values must match and
`residual_changes` must be zero. The check takes and restores a checkpoint
in a disposable workspace.
