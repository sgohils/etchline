#!/usr/bin/env python3
"""Run repeatable interactive and report workloads and emit a versioned result."""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile

if __name__ == '__main__':
    from scale_qualification import allocation_growth, baseline_confidence, baseline_provenance, baseline_staleness, cache_byte_bound, identity_matching, cache_eviction_causes, ci_summary, cache_revision_keys, envelope_schema, export_hashes, glb_budget, import_resource_abort, import_size_budget, publication_disk_use, qualification_procedure, mcp_page_completeness, mcp_payload_cap, svg_budget, cache_counters, congestion_buckets, corpus_file, diagnostic_volume, measure_allocations, memory_budget, measure_memory, measure_opens, nearest_rank, route_quality, routing_attempts, staging_cleanup
else:
    from scripts.scale_qualification import allocation_growth, baseline_confidence, baseline_provenance, baseline_staleness, cache_byte_bound, identity_matching, cache_eviction_causes, ci_summary, cache_revision_keys, envelope_schema, export_hashes, glb_budget, import_resource_abort, import_size_budget, publication_disk_use, qualification_procedure, mcp_page_completeness, mcp_payload_cap, svg_budget, cache_counters, congestion_buckets, corpus_file, diagnostic_volume, measure_allocations, memory_budget, measure_memory, measure_opens, nearest_rank, route_quality, routing_attempts, staging_cleanup


ROOT = Path(__file__).resolve().parents[1]
SCHEMA_VERSION = 1
DEFAULT_FIXTURE = "fixtures/dense-render.json"
DEFAULT_ENVELOPE = "fixtures/scale-performance-envelope.json"


def run(binary, fixture_path):
    fixture = fixture_path.read_bytes()
    with tempfile.TemporaryDirectory(prefix="etchline-scale-benchmark-") as temporary:
        root = Path(temporary)
        project = root / "board.etch"
        artifacts = root / "artifacts"

        def cli(*arguments):
            result = subprocess.run(
                [str(binary), *map(str, arguments)],
                check=True,
                capture_output=True,
                text=True,
            )
            return result.stdout

        cli("apply", project, "0", fixture_path)
        viewer = subprocess.run(
            [str(binary), "view", str(project), "0", str(artifacts)],
            check=True,
            capture_output=True,
            text=True,
            input="\n",
        ).stdout
        if not json.loads(viewer.splitlines()[0]).startswith("http://127.0.0.1:"):
            raise RuntimeError(f"interactive viewer did not report its loopback URL: {viewer!r}")
        report_request = root / "inspect.json"
        report_request.write_text(
            json.dumps({"revision": 1, "view": "components"}), encoding="utf-8"
        )
        report = json.loads(cli("inspect", project, "--request", report_request, str(artifacts)))
        svg = json.loads(cli("export", project, "1", str(artifacts), "--svg"))
        return {
            "viewer": {"revision": 1, "running": True},
            "report": {
                "revision": report["revision"],
                "total": report["total"],
                "response_bytes": len(json.dumps(report, separators=(",", ":")).encode()),
            },
            "svg": {"bytes": Path(svg["svg"]).stat().st_size},
        }


def compare_envelope(actual, envelope, input_identity):
    if envelope.get("schema_version") != 1 or envelope.get("input_sha256") != input_identity:
        raise ValueError("performance envelope schema or fixture identity does not match")
    return [
        {"counter": name, "limit": limit, "actual": actual[name], "delta": actual[name] - limit}
        for name, limit in sorted(envelope["maximum"].items())
        if actual[name] > limit
    ]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--qualification-corpus", type=Path, help="describe normalized native qualification input")
    parser.add_argument("--fixture", default=DEFAULT_FIXTURE)
    parser.add_argument("--envelope", type=Path, default=ROOT / DEFAULT_ENVELOPE)
    parser.add_argument("--measure-opens", action="store_true", help="run native cold and warm open measurements")
    parser.add_argument("--latency-samples", type=Path, help="summarize recorded latency samples in milliseconds")
    parser.add_argument("--measure-memory", action="store_true", help="measure native peak resident memory for the corpus")
    parser.add_argument("--memory-budget", type=Path, help="check recorded peak resident memory against byte ceilings")
    parser.add_argument("--allocation-growth", type=Path, help="measure retained native input allocations across doubled sizes")
    parser.add_argument("--allocation-records", type=Path, help="check pre-recorded allocations for superlinear growth")
    parser.add_argument("--routing-attempts", type=Path, help="check recorded routing attempt budget and atomic rejection")
    parser.add_argument("--route-quality", type=Path, help="compare unrouted nets across doubled attempt budgets")
    parser.add_argument("--diagnostic-volume", type=Path, help="check primary diagnostic cap and truncation summary")
    parser.add_argument("--congestion-buckets", type=Path, help="classify recorded congestion utilization percentages")
    parser.add_argument("--cache-counters", type=Path, help="check recorded cache request and hit counters")
    parser.add_argument("--cache-byte-bound", type=Path, help="check recorded cache insertion against its byte cap")
    parser.add_argument("--cache-eviction-causes", type=Path, help="check capacity and revision cache eviction counters separately")
    parser.add_argument("--revision-cache-keys", type=Path, help="check revision-scoped cache keys and hits")
    parser.add_argument("--svg-budget", type=Path, help="check recorded SVG export bytes against the output budget")
    parser.add_argument("--glb-budget", type=Path, help="report exact serialized GLB bytes against the export budget")
    parser.add_argument("--export-hashes", type=Path, help="compare canonical export hashes for identical and changed input")
    parser.add_argument("--mcp-payload-cap", type=Path, help="check recorded MCP response payload bytes against the configured cap")
    parser.add_argument("--mcp-page-completeness", type=Path, help="check recorded MCP page row counts and ID coverage")
    parser.add_argument("--import-size-budget", type=Path, help="check recorded import archive sizes and extraction gate")
    parser.add_argument("--import-resource-abort", type=Path, help="check cancellation record bound and extraction cleanup")
    parser.add_argument("--publication-disk-use", type=Path, help="check peak publication staging bytes against the final artifact size")
    parser.add_argument("--staging-cleanup", type=Path, help="verify failed publication cleanup and destination preservation")
    parser.add_argument("--baseline-confidence", type=Path, help="check recorded baseline sample confidence threshold")
    parser.add_argument("--identity-matching", type=Path, help="verify baseline identity matching by digest and tool major version")
    parser.add_argument("--ci-summary", type=Path, help="summarize recorded CI budget pass and fail rows")
    parser.add_argument("--envelope-schema", type=Path, help="validate required fields and types in a recorded envelope")
    parser.add_argument("--baseline-provenance", type=Path, help="verify all four recorded baseline provenance fields")
    parser.add_argument("--baseline-staleness", type=Path, help="verify stale baselines cannot produce passing qualification")
    parser.add_argument("--qualification-procedure", type=Path, help="verify the documented machine-readable qualification summary")
    args = parser.parse_args()
    if args.qualification_procedure:
        try:
            fixture = json.loads(args.qualification_procedure.read_text(encoding="utf-8"))
            result = qualification_procedure(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.baseline_staleness:
        try:
            fixture = json.loads(args.baseline_staleness.read_text(encoding="utf-8"))
            result = baseline_staleness(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.baseline_provenance:
        try:
            fixture = json.loads(args.baseline_provenance.read_text(encoding="utf-8"))
            result = baseline_provenance(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.envelope_schema:
        try:
            fixture = json.loads(args.envelope_schema.read_text(encoding="utf-8"))
            result = envelope_schema(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.ci_summary:
        try:
            fixture = json.loads(args.ci_summary.read_text(encoding="utf-8"))
            result = ci_summary(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.identity_matching:
        try:
            fixture = json.loads(args.identity_matching.read_text(encoding="utf-8"))
            result = identity_matching(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.baseline_confidence:
        try:
            fixture = json.loads(args.baseline_confidence.read_text(encoding="utf-8"))
            result = baseline_confidence(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.staging_cleanup:
        try:
            fixture = json.loads(args.staging_cleanup.read_text(encoding="utf-8"))
            result = staging_cleanup(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.publication_disk_use:
        try:
            fixture = json.loads(args.publication_disk_use.read_text(encoding="utf-8"))
            result = publication_disk_use(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.import_resource_abort:
        try:
            fixture = json.loads(args.import_resource_abort.read_text(encoding="utf-8"))
            result = import_resource_abort(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.import_size_budget:
        try:
            fixture = json.loads(args.import_size_budget.read_text(encoding="utf-8"))
            result = import_size_budget(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.mcp_page_completeness:
        try:
            fixture = json.loads(args.mcp_page_completeness.read_text(encoding="utf-8"))
            result = mcp_page_completeness(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.mcp_payload_cap:
        try:
            fixture = json.loads(args.mcp_payload_cap.read_text(encoding="utf-8"))
            result = mcp_payload_cap(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.export_hashes:
        try:
            fixture = json.loads(args.export_hashes.read_text(encoding="utf-8"))
            result = export_hashes(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.glb_budget:
        try:
            fixture = json.loads(args.glb_budget.read_text(encoding="utf-8"))
            result = glb_budget(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.svg_budget:
        try:
            fixture = json.loads(args.svg_budget.read_text(encoding="utf-8"))
            result = svg_budget(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.revision_cache_keys:
        try:
            fixture = json.loads(args.revision_cache_keys.read_text(encoding="utf-8"))
            result = cache_revision_keys(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.cache_eviction_causes:
        try:
            fixture = json.loads(args.cache_eviction_causes.read_text(encoding="utf-8"))
            result = cache_eviction_causes(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.cache_byte_bound:
        try:
            fixture = json.loads(args.cache_byte_bound.read_text(encoding="utf-8"))
            result = cache_byte_bound(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.cache_counters:
        try:
            fixture = json.loads(args.cache_counters.read_text(encoding="utf-8"))
            result = cache_counters(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.congestion_buckets:
        try:
            fixture = json.loads(args.congestion_buckets.read_text(encoding="utf-8"))
            result = congestion_buckets(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        return
    if args.diagnostic_volume:
        try:
            fixture = json.loads(args.diagnostic_volume.read_text(encoding="utf-8"))
            result = diagnostic_volume(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.route_quality:
        try:
            fixture = json.loads(args.route_quality.read_text(encoding="utf-8"))
            result = route_quality(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.routing_attempts:
        try:
            fixture = json.loads(args.routing_attempts.read_text(encoding="utf-8"))
            result = routing_attempts(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.allocation_records:
        try:
            fixture = json.loads(args.allocation_records.read_text(encoding="utf-8"))
            result = allocation_growth(fixture["recorded_allocations"])
        except (ValueError, OSError, KeyError) as error:
            parser.error(str(error))
        print(json.dumps(result | {"measurement_source":"recorded_fixture"}))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.allocation_growth:
        try:
            fixture = json.loads(args.allocation_growth.read_text(encoding="utf-8"))
            result = measure_allocations(fixture) | {"measurement_source":"python-tracemalloc-native-edits"}
        except (ValueError, OSError, KeyError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.memory_budget:
        try:
            fixture = json.loads(args.memory_budget.read_text(encoding="utf-8"))
            result = memory_budget(fixture["boundary_records"])
        except (ValueError, OSError, KeyError) as error:
            parser.error(str(error))
        print(json.dumps(result | {"measurement_source":"recorded_fixture"}))
        if not result["passed"]:
            raise SystemExit(2)
        return
    if args.measure_memory:
        if not args.binary or not args.qualification_corpus:
            parser.error("--measure-memory requires --binary and --qualification-corpus")
        try:
            result = measure_memory(args.binary.resolve(), args.qualification_corpus)
        except (ValueError, OSError, KeyError, subprocess.CalledProcessError) as error:
            parser.error(str(error))
        print(json.dumps(result,indent=2,sort_keys=True))
        return
    if args.latency_samples:
        try:
            capture = json.loads(args.latency_samples.read_text(encoding="utf-8"))
            samples = capture["samples_ms"]
            if any(type(sample) is not int or sample < 0 for sample in samples):
                raise ValueError("latency samples must be nonnegative integer milliseconds")
            result = {"units":"ms","samples":len(samples),
                      **{f"p{rank}":nearest_rank(samples,rank) for rank in (50,95,99)}}
            if "required_samples" in capture:
                required = capture["required_samples"]
                limit = capture["p95_limit_ms"]
                if type(required) is not int or required < 1 or type(limit) is not int or limit < 0:
                    raise ValueError("invalid latency sample count or p95 limit")
                complete = len(samples) == required
                passed = complete and result["p95"] <= limit
                result.update(required_samples=required,p95_limit_ms=limit,
                    status="pass" if passed else "over_budget" if complete else "incomplete", passed=passed)
            print(json.dumps(result))
            if result.get("passed") is False:
                raise SystemExit(2)
        except (OSError, ValueError, KeyError) as error:
            parser.error(str(error))
        return
    if args.qualification_corpus:
        try:
            report = corpus_file(args.qualification_corpus)
            if args.measure_opens:
                if not args.binary:
                    parser.error("--measure-opens requires --binary")
                report = measure_opens(args.binary.resolve(), args.qualification_corpus, report)
        except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
            parser.error(str(error))
        print(json.dumps(report, indent=2, sort_keys=True))
        return
    if not args.binary:
        parser.error("--binary is required for native benchmark workloads")
    binary = args.binary.resolve()
    fixture_path = (ROOT / args.fixture).resolve()
    if not fixture_path.is_relative_to(ROOT) or not fixture_path.is_file():
        parser.error("fixture must name a file inside the repository")
    first = run(binary, fixture_path)
    second = run(binary, fixture_path)
    if first != second:
        raise SystemExit("repeat benchmark runs produced different workload counters")
    input_identity = hashlib.sha256(fixture_path.read_bytes()).hexdigest()
    envelope = json.loads(args.envelope.read_text(encoding="utf-8"))
    actual = {
        "report.response_bytes": first["report"]["response_bytes"],
        "report.total": first["report"]["total"],
        "svg.bytes": first["svg"]["bytes"],
    }
    try:
        regressions = compare_envelope(actual, envelope, input_identity)
    except ValueError as error:
        raise SystemExit(str(error)) from error
    print(json.dumps({
        "schema_version": SCHEMA_VERSION,
        "input": {
            "path": fixture_path.relative_to(ROOT).as_posix(),
            "sha256": input_identity,
            "bytes": fixture_path.stat().st_size,
        },
        "status": "regression" if regressions else "within_envelope",
        "regressions": regressions,
        "units": {"bytes": "byte", "revision": "revision", "total": "row"},
        "runs": 2,
        "workloads": first,
    }, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
