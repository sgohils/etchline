# Scale performance investigation

The checked-in corpus and benchmark runner provide repeatable workload evidence for local review. They report fixture hashes, input sizes, component row counts, compact inspection response bytes, and SVG bytes. Wall-clock time is intentionally omitted from the pass/fail envelope because it varies across machines.

## Reproduce the corpus identity

From the repository root, run:

```sh
python3 scripts/scale_corpus.py
```

The output should match `fixtures/scale-corpus-manifest.json`. The manifest records the fixture SHA-256, byte length, record count, operation counts, and stable counters for each included input.

## Reproduce the interactive and report workloads

Build the local executable, then run:

```sh
cargo build --locked --offline
python3 scripts/scale_benchmark.py --binary target/debug/etchline
```

The runner creates a fresh project twice from `fixtures/dense-render.json`, starts and stops the local viewer, requests a component report, and exports an SVG. It emits schema version 1 JSON and verifies that both runs have the same fixture identity and workload counters. The checked-in `fixtures/scale-performance-envelope.json` sets maxima for report response bytes, rows, and SVG bytes. A higher counter is reported as a regression with its numeric delta.

## Reading the results

The row and byte counters describe work and output size for this fixture. They do not estimate peak resident memory or promise throughput on another machine. The viewer result confirms startup and shutdown, but does not automate browser rendering. Native platform packaging, external-reader behavior, and machine-specific memory measurements require their own configured environments and evidence.

## Qualification context

`python3 scripts/scale_benchmark.py --qualification-corpus fixtures/scale-workloads.json`
prints the normalized corpus digest for the declared native workloads at 100,
200, and 400 components. The report includes the intended project revision,
tool version, three warmups, and twenty measured samples per size. These are
the sampling requirements for qualification.

## Latency percentiles

Run the native workload with `--measure-opens --binary PATH`. The reporter
excludes the three warmup records and uses nearest rank for measured
samples. Sort the observations and select the one-based position
`ceil(percent × count / 100)`. A cold open measures a new native inspection
process and its serialized response bytes. A warm open reuses that report
while the saved project identity is unchanged and serializes zero bytes.

`--latency-samples fixtures/scale-latencies.json` exercises the same percentile
calculation with recorded milliseconds. Samples from 1 through 100 yield
p50 at 50 ms, p95 at 95 ms, and p99 at 99 ms.

## Allocation growth

Run `--allocation-growth fixtures/scale-allocations.json` to measure the
allocations retained while constructing the native edit requests at 100,
200, and 400 components. The measurement uses Python tracemalloc and reports
both doubling intervals. Each passes when the later allocation count is at
most 2.5 times the earlier one.

## History replay

Inspect a selected native revision with the `scale_history_replay` view and
declare `maximum_revision_records` and `maximum_object_records`. The report
visits snapshots in the selected ancestry and returns the canonical
`state_sha256` of the final board. Component, pad, track, via, and net records
contribute to the object count. Identical saved histories replay to the same
canonical identity.

## Congestion buckets

Routing utilization percentage maps to three buckets: `low` covers 0% through
49%, `moderate` covers 50% through 79%, and `high` covers 80% through 100%.
The 50% and 80% boundaries belong to the higher bucket, and utilization outside
0% to 100% is rejected.

## Revision cache keys

Cache entries are keyed by both the board revision and the query text. Equal
query text evaluated on revisions `r1` and `r2` therefore occupies two
separate entries, while repeating the same query on `r1` is a cache hit. The
qualification report lists each miss and hit in request order.

## MCP payload cap

MCP responses are limited to the configured 65,536-byte payload ceiling. A
response of 65,536 bytes is accepted, while a 65,537-byte response is rejected
with the configured 65,536-byte limit and one byte over budget.

## Publication disk use

Publishing 400 components stages temporary output beside the project. Peak
staging usage stays at or below 3x the final artifact size; the qualification
report records the final artifact bytes, peak staging bytes, and their ratio.

## CI summary

The CI summary reports the number of budgets that passed and names every
failing budget. A summary with 3 passing budgets and 1 failing budget reports
`3/4 passed`, names the failing budget, and exits nonzero.

## Qualification procedure

Run the corpus normalization step and then confirm the recorded qualification
summary:

```sh
python3 scripts/scale_corpus.py
python3 scripts/scale_benchmark.py --qualification-corpus fixtures/scale-workloads.json
python3 scripts/scale_benchmark.py --qualification-procedure fixtures/scale-corpus-manifest.json
```

The documented procedure covers 100, 200, and 400 components, produces 20
measured samples per size, and emits a machine-readable qualification summary
with each workload's corpus digest.
