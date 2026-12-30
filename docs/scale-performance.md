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
