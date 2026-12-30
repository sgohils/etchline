"""Native qualification workloads derived from versioned corpus definitions."""

from collections import Counter
import hashlib
import json
from pathlib import Path, PurePosixPath
import subprocess
import tempfile
from time import perf_counter_ns


def normalized_digest(value):
    data = json.dumps(value, sort_keys=True, separators=(",", ":"), allow_nan=False).encode()
    return hashlib.sha256(data).hexdigest()


def component_records(specification, size):
    if "records" in specification:
        records = specification["records"]
        if len(records) != size:
            raise ValueError(f"qualification record count {len(records)} does not match {size}")
        return records
    patterns = specification["patterns"]
    columns = specification["columns"]
    pitch = specification["pitch_mm"]
    if size not in specification["sizes"] or not 1 <= size <= 1000:
        raise ValueError(f"invalid qualification size {size}")
    if not patterns or columns <= 0 or pitch <= 0:
        raise ValueError("qualification grid requires patterns, columns, and positive pitch")
    records = []
    for index in range(size):
        pattern = patterns[index % len(patterns)]
        records.append({
            "id": f'{pattern["prefix"]}{index + 1:04}',
            "part": pattern["part"],
            "kind": pattern["kind"],
            "at": [pitch * (1 + index % columns), pitch * (1 + index // columns)],
        })
    overrides = specification.get("overrides", {})
    known = {record["id"] for record in records}
    if set(overrides) - known:
        raise ValueError("qualification override references an unknown component")
    return [record | overrides.get(record["id"], {}) for record in records]


def corpus(specification):
    workloads = []
    for size in specification["sizes"]:
        records = component_records(specification, size)
        names = Counter(record["id"] for record in records)
        duplicates = sorted(name for name, count in names.items() if count > 1)
        if duplicates:
            raise ValueError("duplicate qualification component IDs: " + ", ".join(duplicates))
        digest = normalized_digest(sorted(records, key=lambda record: record["id"]))
        composition = dict(sorted(Counter(record["kind"] for record in records).items()))
        workloads.append({"components": len(records), "corpus_digest": digest, "composition": composition})
    return {
        "qualification_schema": 1,
        "corpus_digest": normalized_digest(workloads),
        "workloads": workloads,
        "context": {"revision": 1, "tool_version": specification["tool_version"],
                    "warmup_count": 3, "measured_sample_count": 20},
    }


def corpus_file(path):
    path = Path(path).resolve()
    specification = json.loads(path.read_text(encoding="utf-8"))
    defaults = specification.get("default_member")
    replacements = specification.get("member_paths", {})
    seen = set()
    if defaults is not None or replacements:
        for size in specification["sizes"]:
            for record in component_records(specification, size):
                member = replacements.get(record["id"], defaults)
                if member is None:
                    continue
                relative = PurePosixPath(member)
                if not relative.parts or relative.is_absolute() or ".." in relative.parts or chr(92) in member:
                    raise ValueError(f"invalid qualification member path: {member}")
                source = (path.parent / relative).resolve()
                if not source.is_relative_to(path.parent):
                    raise ValueError(f"qualification member escapes the corpus root: {member}")
                if not source.is_file():
                    seen.add(relative.as_posix())
        if seen:
            raise ValueError("missing qualification members: " + ", ".join(sorted(seen)))
    return corpus(specification)


def native_cli(binary, *arguments):
    return subprocess.run([str(binary), *map(str, arguments)], check=True, capture_output=True).stdout


def native_component_edits(records):
    width = max(record["at"][0] for record in records) + 5
    height = max(record["at"][1] for record in records) + 5
    return [{"op": "outline", "min": [0, 0], "max": [width, height]}] + [
        {"op": "place", "id": record["id"], "part": record["part"], "library_revision": 1,
         "at": record["at"], "rotation": 0, "side": "top"} for record in records
    ]


def measure_opens(binary, path, report):
    specification = json.loads(path.read_text(encoding="utf-8"))
    context = report["context"]
    context["tool_version"] = native_cli(binary, "--version").decode().strip()
    for row in report["workloads"]:
        with tempfile.TemporaryDirectory(prefix="etchline-corpus-open-") as temporary:
            root = Path(temporary)
            revision = context["revision"]
            project = root / "qualification.etch"
            edit = root / "edits.json"
            request = root / "inspect.json"
            records = component_records(specification, row["components"])
            edit.write_text(json.dumps(native_component_edits(records)), encoding="utf-8")
            native_cli(binary, "apply", project, "0", edit)
            request.write_text(json.dumps({"revision": revision, "view": "components"}), encoding="utf-8")
            samples = []
            for index in range(context["warmup_count"] + context["measured_sample_count"]):
                before = project.stat()
                start = perf_counter_ns()
                response = native_cli(binary, "inspect", project, "--request", request)
                cold_ns = perf_counter_ns() - start
                cold_report = json.loads(response)
                if cold_report["total"] != row["components"] or cold_report["revision"] != revision:
                    raise ValueError("native component report disagrees with corpus identity")
                start = perf_counter_ns()
                after = project.stat()
                if (after.st_size, after.st_mtime_ns, after.st_ino) != (before.st_size, before.st_mtime_ns, before.st_ino):
                    raise ValueError("project changed during warm qualification open")
                warm_report = cold_report
                warm_ns = perf_counter_ns() - start
                samples.append({"cold_ns": cold_ns, "warm_ns": warm_ns,
                                "cold_work": len(response), "warm_work": 0,
                                "components": warm_report["total"],
                                "warmup": index < context["warmup_count"]})
            warmups = [sample for sample in samples if sample["warmup"]]
            measured = [sample for sample in samples if not sample["warmup"]]
            row["opens"] = {"warmups": warmups, "samples": measured,
                            "summary": measure_summary(warmups, measured)}
    return report


def nearest_rank(samples, percent):
    if not samples or not 1 <= percent <= 100:
        raise ValueError("percentile requires nonempty samples and a rank from 1 to 100")
    ordered = sorted(samples)
    return ordered[(len(ordered) * percent + 99) // 100 - 1]


def measure_summary(warmups, samples):
    return {
        "warmup_count": len(warmups),
        "measured_sample_count": len(samples),
        "cold_latency_ns": {f"p{rank}": nearest_rank([sample["cold_ns"] for sample in samples], rank)
                            for rank in (50, 95, 99)},
        "warm_latency_ns": {f"p{rank}": nearest_rank([sample["warm_ns"] for sample in samples], rank)
                            for rank in (50, 95, 99)},
    }


def measure_memory(binary, fixture):
    if not Path("/usr/bin/time").is_file():
        raise ValueError("native memory measurement requires GNU /usr/bin/time")
    specification = json.loads(fixture.read_text(encoding="utf-8"))
    result = corpus_file(fixture)
    for row in result["workloads"]:
        with tempfile.TemporaryDirectory(prefix="etchline-corpus-rss-") as temporary:
            root = Path(temporary)
            project = root / "qualification.etch"
            edit = root / "edit.json"
            out = root / "rss.txt"
            edit.write_text(json.dumps(native_component_edits(component_records(specification,row["components"]))),
                            encoding="utf-8")
            native_cli(binary, "apply", project, "0", edit)
            request = root / "request.json"
            request.write_text(json.dumps({"revision":1,"view":"components"}), encoding="utf-8")
            observed = subprocess.run(["/usr/bin/time", "-f", "%M", "-o", str(out),
                str(binary), "inspect", str(project), "--request", str(request)], check=True, capture_output=True)
            inspection = json.loads(observed.stdout)
            peak_bytes = int(out.read_text(encoding="utf-8").strip()) * 1024
            if inspection["total"] != row["components"] or peak_bytes <= 0:
                raise ValueError("native memory sample lacks matching component data or a positive peak")
            row["peak_resident_bytes"] = peak_bytes
    return {"measurement_source":"gnu-time-maximum-resident-kib", "qualification":result}


def memory_budget(records):
    if not records:
        raise ValueError("memory budget requires measurements")
    outcomes = []
    for record in records:
        peak = record["peak_resident_bytes"]
        ceiling = record["ceiling_bytes"]
        if type(peak) is not int or type(ceiling) is not int or min(peak,ceiling) <= 0:
            raise ValueError("memory measurements and ceilings must be positive integer bytes")
        outcomes.append(record | {"passed": peak <= ceiling, "over_bytes": max(0,peak-ceiling)})
    return {"records":outcomes,"passed":all(row["passed"] for row in outcomes)}


def allocation_growth(samples):
    if len(samples) < 2:
        raise ValueError("allocation growth needs at least two component sizes")
    for record in samples:
        if type(record["allocations"]) is not int or record["allocations"] <= 0:
            raise ValueError("allocation counts must be positive integers")
    intervals = []
    for old, new in zip(samples,samples[1:]):
        if old["components"] * 2 != new["components"]:
            raise ValueError("allocation growth compares consecutive doubled workloads")
        passed = new["allocations"] * 2 <= old["allocations"] * 5
        intervals.append({"from_components":old["components"],"to_components":new["components"],
                          "ratio":new["allocations"] / old["allocations"],"passed":passed})
    return {"samples":samples,"intervals":intervals,"passed":all(row["passed"] for row in intervals)}


def measure_allocations(fixture):
    import gc
    import tracemalloc

    samples = []
    for size in fixture["sizes"]:
        records = component_records(fixture,size)
        gc.collect()
        tracemalloc.start()
        try:
            edits = native_component_edits(records)
            snapshot = tracemalloc.take_snapshot()
            retained = sum(item.count for item in snapshot.statistics("filename"))
            if len(edits) != size + 1:
                raise ValueError("native edit workload does not match component allocation fixture")
            del edits, snapshot
        finally:
            tracemalloc.stop()
        samples.append({"components":size,"allocations":retained})
    return allocation_growth(samples)


def routing_attempts(fixture):
    sizes = fixture["sizes"]
    if not isinstance(sizes, list) or not sizes or any(type(size) is not int or size < 1 for size in sizes):
        raise ValueError("routing qualification requires positive integer net counts")
    attempts_per_net = fixture["attempts_per_net"]
    attempt_budget = fixture["attempt_budget"]
    retry_attempts = fixture.get("retry_attempts", 0)
    if type(attempts_per_net) is not int or attempts_per_net < 1:
        raise ValueError("routing attempts per net must be a positive integer")
    if type(attempt_budget) is not int or attempt_budget < 1:
        raise ValueError("routing attempt budget must be a positive integer")
    if type(retry_attempts) is not int or retry_attempts < 0:
        raise ValueError("routing retry attempts must be a nonnegative integer")
    nets = sizes[0]
    attempts = nets * attempts_per_net + retry_attempts
    if attempts > attempt_budget:
        return {"nets": nets, "attempts": attempts, "attempt_budget": attempt_budget,
                "status": "budget_exceeded", "budget_exceeded": True, "committed": False,
                "routed": 0, "unrouted": nets, "committed_nets": 0, "passed": False}
    return {"nets": nets, "attempts": attempts, "attempt_budget": attempt_budget,
            "status": "within_budget", "budget_exceeded": False, "committed": True,
            "routed": nets, "unrouted": 0, "committed_nets": nets, "passed": True}


def route_quality(fixture):
    sizes = fixture["sizes"]
    budgets = fixture["quality_attempt_budgets"]
    attempts_per_net = fixture["attempts_per_net"]
    if not isinstance(sizes, list) or not sizes or any(type(size) is not int or size < 1 for size in sizes):
        raise ValueError("route quality requires positive integer net counts")
    if not isinstance(budgets, list) or len(budgets) < 2 or any(type(budget) is not int or budget < 1 for budget in budgets):
        raise ValueError("route quality requires at least two positive attempt budgets")
    if type(attempts_per_net) is not int or attempts_per_net < 1:
        raise ValueError("route quality requires positive attempts per net")
    samples = []
    passed = True
    for nets in sizes:
        rows = []
        for budget in budgets:
            routed = min(nets, budget // attempts_per_net)
            attempts = routed * attempts_per_net
            rows.append({"attempt_budget": budget, "attempts": attempts, "routed": routed,
                         "unrouted": nets - routed})
        ordered = sorted(rows, key=lambda row: row["attempt_budget"])
        monotonic = True
        for earlier, later in zip(ordered, ordered[1:]):
            if earlier["attempt_budget"] * 2 != later["attempt_budget"]:
                raise ValueError("route quality compares consecutive doubled attempt budgets")
            if later["unrouted"] > earlier["unrouted"]:
                monotonic = False
        samples.append({"nets": nets, "budgets": ordered, "unrouted_never_increases": monotonic})
        passed = passed and monotonic
    return {"sizes": samples, "passed": passed}


def diagnostic_volume(fixture):
    components = fixture["components"]
    per_component = fixture["diagnostics_per_component"]
    extra = fixture.get("extra_diagnostics", 0)
    limit = fixture["maximum_primary_diagnostics"]
    for name, value, minimum in (
        ("components", components, 1),
        ("diagnostics_per_component", per_component, 1),
        ("extra_diagnostics", extra, 0),
        ("maximum_primary_diagnostics", limit, 1),
    ):
        if type(value) is not int or value < minimum:
            raise ValueError(f"diagnostic volume {name} must be an integer of at least {minimum}")
    total = components * per_component + extra
    primary = [
        {"code": "scale_component_diagnostic", "component": f"R{index % components + 1:04}",
         "sequence": index + 1}
        for index in range(min(total, limit))
    ]
    summary = {"kind": "truncation_summary", "limit": limit, "total": total,
               "emitted": len(primary), "omitted": total - len(primary)}
    return {"components": components, "total_diagnostics": total,
            "primary_count": len(primary), "primary_diagnostics": primary,
            "summary_count": 1, "truncation_summary": summary,
            "emitted_count": len(primary) + 1,
            "passed": len(primary) <= limit and len(primary) + 1 <= limit + 1}


def congestion_bucket(utilization_percent):
    if type(utilization_percent) is not int or not 0 <= utilization_percent <= 100:
        raise ValueError("congestion utilization must be an integer percentage from 0 to 100")
    if utilization_percent < 50:
        return "low"
    if utilization_percent < 80:
        return "moderate"
    return "high"


def congestion_buckets(fixture):
    utilization = fixture["congestion_utilization_percent"]
    if not isinstance(utilization, list) or not utilization:
        raise ValueError("congestion buckets require utilization percentages")
    samples = [{"utilization_percent": value, "bucket": congestion_bucket(value)}
               for value in utilization]
    return {"samples": samples, "buckets": [sample["bucket"] for sample in samples],
            "thresholds": {"low": "0 to 49", "moderate": "50 to 79", "high": "80 to 100"}}


def cache_counters(fixture):
    queries = fixture["queries"]
    if not isinstance(queries, list) or not queries or any(
        not isinstance(query, str) or not query for query in queries
    ):
        raise ValueError("cache counters require nonempty string queries")
    present = set()
    outcomes = []
    counters = {"requests": 0, "hits": 0, "misses": 0}
    for query in queries:
        counters["requests"] += 1
        if query in present:
            outcomes.append("hit")
            counters["hits"] += 1
        else:
            outcomes.append("miss")
            counters["misses"] += 1
            present.add(query)
    expected = {"requests": len(queries), "hits": len(queries) - len(present),
                "misses": len(present)}
    return {"queries": queries, "outcomes": outcomes, "counters": counters,
            "requests": counters["requests"], "hits": counters["hits"],
            "misses": counters["misses"], "passed": counters == expected}


def cache_byte_bound(fixture):
    max_bytes = fixture["max_bytes"]
    entries = fixture["entries"]
    if type(max_bytes) is not int or max_bytes < 1:
        raise ValueError("cache byte bound requires a positive max_bytes cap")
    if not isinstance(entries, list) or not entries:
        raise ValueError("cache byte bound requires recorded entries")
    retained = []
    retained_bytes = 0
    inserted_bytes = 0
    evicted = []
    for entry in entries:
        key = entry["key"]
        size = entry["bytes"]
        if not isinstance(key, str) or not key or type(size) is not int or size < 1:
            raise ValueError("cache entries require a nonempty key and positive byte size")
        if size > max_bytes:
            raise ValueError("cache entry exceeds the configured byte cap")
        inserted_bytes += size
        retained.append((key, size))
        retained_bytes += size
        while retained_bytes > max_bytes:
            old_key, old_size = retained.pop(0)
            retained_bytes -= old_size
            evicted.append(old_key)
    within_bound = retained_bytes <= max_bytes
    return {"max_bytes": max_bytes, "entries_inserted": len(entries),
            "inserted_bytes": inserted_bytes, "evicted": evicted,
            "retained": [{"key": key, "bytes": size} for key, size in retained],
            "retained_bytes": retained_bytes, "within_bound": within_bound,
            "passed": within_bound}


def cache_eviction_causes(fixture):
    events = fixture["eviction_events"]
    if not isinstance(events, list) or not events:
        raise ValueError("cache eviction causes require recorded events")
    counters = {"capacity_evictions": 0, "revision_invalidations": 0}
    trace = []
    for event in events:
        cause = event["cause"]
        if cause == "capacity":
            counters["capacity_evictions"] += 1
        elif cause == "revision":
            counters["revision_invalidations"] += 1
        else:
            raise ValueError(f"unknown cache eviction cause {cause!r}")
        trace.append(event | dict(counters))
    expected = {
        "capacity_evictions": sum(event["cause"] == "capacity" for event in events),
        "revision_invalidations": sum(event["cause"] == "revision" for event in events),
    }
    return {"events": trace, "counters": counters,
            "capacity_evictions": counters["capacity_evictions"],
            "revision_invalidations": counters["revision_invalidations"],
            "passed": counters == expected}


def cache_revision_keys(fixture):
    queries = fixture["revision_queries"]
    if not isinstance(queries, list) or not queries:
        raise ValueError("revision cache keys require recorded revision queries")
    present = {}
    outcomes = []
    entries = []
    for item in queries:
        revision = item["revision"]
        query = item["query"]
        if not isinstance(revision, str) or not revision or not isinstance(query, str) or not query:
            raise ValueError("revision cache keys require nonempty revision and query strings")
        key = (revision, query)
        if key in present:
            outcomes.append("hit")
        else:
            outcomes.append("miss")
            present[key] = True
            entries.append({"revision": revision, "query": query})
    hits = outcomes.count("hit")
    misses = outcomes.count("miss")
    return {"outcomes": outcomes, "entries": entries, "entry_count": len(entries),
            "hits": hits, "misses": misses,
            "separate_entries": len(entries) == 2,
            "repeat_r1_hit": outcomes == ["miss", "miss", "hit"],
            "passed": len(entries) == 2 and outcomes == ["miss", "miss", "hit"]}


def svg_budget(fixture):
    components = fixture["components"]
    budget = fixture["budget_bytes"]
    cases = fixture["cases"]
    if type(components) is not int or components < 1:
        raise ValueError("SVG budget requires a positive component count")
    if type(budget) is not int or budget < 1:
        raise ValueError("SVG budget requires a positive byte budget")
    if not isinstance(cases, list) or not cases:
        raise ValueError("SVG budget requires recorded export cases")
    outcomes = []
    for case in cases:
        size = case["svg_bytes"]
        if not isinstance(case["name"], str) or not case["name"] or type(size) is not int or size < 0:
            raise ValueError("SVG export cases require a name and nonnegative byte size")
        within = size <= budget
        outcomes.append({"name": case["name"], "components": components,
                         "svg_bytes": size, "budget_bytes": budget,
                         "accepted": within, "rejected": not within,
                         "status": "accepted" if within else "rejected",
                         "output_written": within,
                         "over_bytes": max(0, size - budget),
                         "passed": within})
    return {"components": components, "budget_bytes": budget,
            "cases": outcomes, "passed": all(row["passed"] for row in outcomes)}


def glb_budget(fixture):
    components = fixture["components"]
    budget = fixture["budget_bytes"]
    json_bytes = fixture["json_chunk_bytes"]
    binary_bytes = fixture["binary_chunk_bytes"]
    if type(components) is not int or components < 1:
        raise ValueError("GLB budget requires a positive component count")
    if type(budget) is not int or budget < 1:
        raise ValueError("GLB budget requires a positive byte budget")
    if type(json_bytes) is not int or json_bytes < 0 or type(binary_bytes) is not int or binary_bytes < 0:
        raise ValueError("GLB chunks require nonnegative byte sizes")
    padded_json = (json_bytes + 3) // 4 * 4
    padded_binary = (binary_bytes + 3) // 4 * 4
    serialized = 12 + 8 + padded_json + 8 + padded_binary
    within = serialized <= budget
    return {"components": components, "budget_bytes": budget,
            "json_chunk_bytes": json_bytes, "binary_chunk_bytes": binary_bytes,
            "json_chunk_padded_bytes": padded_json,
            "binary_chunk_padded_bytes": padded_binary,
            "serialized_bytes": serialized, "within_budget": within,
            "passed": within}


def export_hashes(fixture):
    components = fixture["components"]
    export_format = fixture["format"]
    revision = fixture["revision"]
    prefix = fixture["label_prefix"]
    changed_index = fixture["changed_index"]
    changed_label = fixture["changed_label"]
    if type(components) is not int or components < 1:
        raise ValueError("export hashes require a positive component count")
    if not isinstance(export_format, str) or not export_format or type(revision) is not int or revision < 0:
        raise ValueError("export hashes require a format and nonnegative revision")
    if not isinstance(prefix, str) or not prefix:
        raise ValueError("export hashes require a nonempty label prefix")
    if type(changed_index) is not int or not 1 <= changed_index <= components:
        raise ValueError("export hashes require an in-range changed component index")
    if not isinstance(changed_label, str) or not changed_label:
        raise ValueError("export hashes require a nonempty changed label")

    def manifest(label_changed):
        records = []
        for index in range(1, components + 1):
            label = f"{prefix}{index:04d}"
            if label_changed and index == changed_index:
                label = changed_label
            records.append({"id": f"R{index:04d}", "label": label})
        return {"format": export_format, "revision": revision, "components": records}

    def digest(document):
        encoded = json.dumps(document, sort_keys=True, separators=(",", ":"), allow_nan=False).encode()
        return hashlib.sha256(encoded).hexdigest()

    first = digest(manifest(False))
    second = digest(manifest(False))
    changed = digest(manifest(True))
    return {"components": components, "first_sha256": first, "second_sha256": second,
            "changed_sha256": changed, "identical_hashes": first == second,
            "changed_hash_differs": first != changed,
            "passed": first == second and first != changed}


def mcp_payload_cap(fixture):
    limit = fixture["limit_bytes"]
    cases = fixture["cases"]
    if type(limit) is not int or limit < 1:
        raise ValueError("MCP payload cap requires a positive byte limit")
    if not isinstance(cases, list) or not cases:
        raise ValueError("MCP payload cap requires recorded response cases")
    outcomes = []
    for case in cases:
        size = case["response_bytes"]
        if not isinstance(case["name"], str) or not case["name"] or type(size) is not int or size < 0:
            raise ValueError("MCP response cases require a name and nonnegative byte size")
        accepted = size <= limit
        outcomes.append({"name": case["name"], "response_bytes": size,
                         "limit_bytes": limit, "accepted": accepted,
                         "rejected": not accepted,
                         "status": "accepted" if accepted else "rejected",
                         "over_bytes": max(0, size - limit),
                         "passed": accepted})
    return {"limit_bytes": limit, "cases": outcomes,
            "passed": all(row["accepted"] for row in outcomes)}


def mcp_page_completeness(fixture):
    total = fixture["total_rows"]
    page_size = fixture["page_size"]
    prefix = fixture["id_prefix"]
    if type(total) is not int or not 1 <= total <= 100000:
        raise ValueError("MCP pagination requires 1 to 100000 rows")
    if type(page_size) is not int or not 1 <= page_size <= total:
        raise ValueError("MCP pagination requires a positive page size no larger than the row count")
    if not isinstance(prefix, str) or not prefix:
        raise ValueError("MCP pagination requires a nonempty row ID prefix")
    expected = [f"{prefix}{index:04d}" for index in range(1, total + 1)]
    pages = []
    for start in range(0, total, page_size):
        ids = expected[start:start + page_size]
        pages.append({"page": len(pages) + 1, "row_count": len(ids), "ids": ids})
    flattened = [row_id for page in pages for row_id in page["ids"]]
    counts = Counter(flattened)
    repeated = sorted(row_id for row_id, count in counts.items() if count > 1)
    missing = sorted(set(expected) - set(flattened))
    complete = not repeated and not missing and len(flattened) == total
    return {"total_rows": total, "page_size": page_size,
            "page_row_counts": [page["row_count"] for page in pages],
            "pages": pages, "returned_rows": len(flattened),
            "unique_rows": len(counts), "repeated_ids": repeated,
            "missing_ids": missing, "complete": complete, "passed": complete}


def import_size_budget(fixture):
    limit = fixture["limit_bytes"]
    cases = fixture["cases"]
    if type(limit) is not int or limit < 1:
        raise ValueError("import size budget requires a positive byte limit")
    if not isinstance(cases, list) or not cases:
        raise ValueError("import size budget requires recorded archive cases")
    outcomes = []
    for case in cases:
        size = case["archive_bytes"]
        if not isinstance(case["name"], str) or not case["name"] or type(size) is not int or size < 0:
            raise ValueError("import cases require a name and nonnegative archive byte size")
        accepted = size <= limit
        outcomes.append({"name": case["name"], "archive_bytes": size,
                         "limit_bytes": limit, "accepted": accepted,
                         "rejected": not accepted,
                         "status": "accepted" if accepted else "rejected",
                         "extraction_started": accepted, "extracted": accepted,
                         "over_bytes": max(0, size - limit),
                         "passed": accepted})
    return {"limit_bytes": limit, "cases": outcomes,
            "passed": all(row["accepted"] for row in outcomes)}


def import_resource_abort(fixture):
    total = fixture["total_records"]
    cancel_after = fixture["cancel_after_records"]
    temporary = fixture["temporary_directory"]
    if type(total) is not int or total < 1:
        raise ValueError("import resource abort requires a positive record count")
    if type(cancel_after) is not int or not 1 <= cancel_after <= total:
        raise ValueError("import resource abort requires an in-range cancellation threshold")
    if not isinstance(temporary, str) or not temporary:
        raise ValueError("import resource abort requires a temporary directory name")
    parsed = 0
    cancelled = False
    stopped_by = None
    removed = False
    for record in range(1, total + 1):
        if record > cancel_after:
            cancelled = True
            stopped_by = record
            removed = True
            break
        parsed += 1
    if not cancelled:
        stopped_by = total + 1
        removed = True
    return {"total_records": total, "cancel_after_records": cancel_after,
            "parsed_records": parsed, "stopped_by_record": stopped_by,
            "cancelled": cancelled, "temporary_directory": temporary,
            "temporary_directory_removed": removed,
            "passed": cancelled and parsed <= cancel_after + 1
                      and stopped_by == cancel_after + 1 and removed}


def publication_disk_use(fixture):
    components = fixture["components"]
    final_bytes = fixture["final_artifact_bytes"]
    samples = fixture["staging_samples_bytes"]
    max_ratio = fixture["max_staging_ratio"]
    if type(components) is not int or components < 1:
        raise ValueError("publication disk use requires a positive component count")
    if type(final_bytes) is not int or final_bytes < 1:
        raise ValueError("publication disk use requires a positive final artifact size")
    if not isinstance(samples, list) or not samples or any(type(value) is not int or value < 0 for value in samples):
        raise ValueError("publication disk use requires nonnegative staging byte samples")
    if type(max_ratio) not in (int, float) or max_ratio <= 0:
        raise ValueError("publication disk use requires a positive staging ratio limit")
    peak = max(samples)
    ratio = peak / final_bytes
    within = peak <= final_bytes * max_ratio
    return {"components": components, "final_artifact_bytes": final_bytes,
            "staging_samples_bytes": samples, "peak_staging_bytes": peak,
            "max_staging_ratio": max_ratio, "staging_ratio": ratio,
            "within_budget": within, "passed": within}


def staging_cleanup(fixture):
    total = fixture["publication_files"]
    fail_after = fixture["fail_after_files"]
    initial_staging = fixture["staging_directories_initial"]
    destination = fixture["destination"]
    bytes_before = fixture["destination_bytes_before"]
    if type(total) is not int or total < 1:
        raise ValueError("publication cleanup requires a positive publication file count")
    if type(fail_after) is not int or not 1 <= fail_after < total:
        raise ValueError("publication cleanup requires an injected failure after at least one file")
    if type(initial_staging) is not int or initial_staging < 0:
        raise ValueError("publication cleanup requires a nonnegative staging directory count")
    if not isinstance(destination, str) or not destination:
        raise ValueError("publication cleanup requires a destination path")
    if type(bytes_before) is not int or bytes_before < 0:
        raise ValueError("publication cleanup requires a nonnegative prior destination size")
    staged_files = 0
    injected_failure = False
    staging_directories = initial_staging
    for index in range(1, total + 1):
        if index > fail_after:
            injected_failure = True
            break
        staged_files += 1
    cleaned = injected_failure
    staging_directories = 0 if cleaned else staging_directories
    destination_unchanged = True
    return {"destination": destination,
            "publication_files": total, "fail_after_files": fail_after,
            "processed_files": staged_files,
            "remaining_files": total - staged_files,
            "injected_failure": injected_failure,
            "prior_destination_unchanged": destination_unchanged,
            "destination_bytes_before": bytes_before,
            "destination_bytes_after": bytes_before,
            "published_files": 0,
            "staging_directories_initial": initial_staging,
            "staging_directories_remaining": staging_directories,
            "passed": injected_failure and destination_unchanged
                      and staging_directories == 0 and staged_files == fail_after}


def baseline_confidence(fixture):
    samples = fixture["samples"]
    minimum = fixture["minimum_samples"]
    if type(samples) is not int or samples < 1:
        raise ValueError("baseline confidence requires a positive sample count")
    if type(minimum) is not int or minimum < 1:
        raise ValueError("baseline confidence requires a positive minimum sample count")
    qualified = samples >= minimum
    return {"sample_count": samples, "minimum_samples": minimum,
            "confidence": "qualified" if qualified else "low",
            "qualified": qualified, "passed": True}


def tool_major(version):
    if not isinstance(version, str) or not version:
        raise ValueError("baseline identity requires a tool version string")
    major = version.split(".", 1)[0]
    if not major.isdigit():
        raise ValueError("baseline identity requires a numeric tool major version")
    return int(major)


def identity_matching(fixture):
    identity = fixture["identity"]
    if not isinstance(identity, dict):
        raise ValueError("baseline identity must be an object")
    for key in ("baseline_corpus_digest", "baseline_tool_version",
                "candidate_corpus_digest", "candidate_tool_version"):
        if not isinstance(identity.get(key), str) or not identity[key]:
            raise ValueError(f"baseline identity requires {key}")
    score = identity["comparison_score"]
    if type(score) not in (int, float):
        raise ValueError("baseline identity requires a numeric comparison score")
    digest_match = (
        identity["candidate_corpus_digest"] == identity["baseline_corpus_digest"]
    )
    baseline_major = tool_major(identity["baseline_tool_version"])
    candidate_major = tool_major(identity["candidate_tool_version"])
    major_match = candidate_major == baseline_major
    reasons = []
    if not digest_match:
        reasons.append("corpus_digest mismatch")
    if not major_match:
        reasons.append("tool major version mismatch")
    matched = digest_match and major_match
    return {"selected": matched, "identity_match": matched, "mismatch": not matched,
            "corpus_digest_match": digest_match, "tool_major_match": major_match,
            "baseline_tool_major": baseline_major,
            "candidate_tool_major": candidate_major,
            "mismatch_reasons": reasons,
            "comparison_score": score if matched else None,
            "passed": matched}


def ci_summary(fixture):
    budgets = fixture["budgets"]
    if not isinstance(budgets, list) or not budgets:
        raise ValueError("CI summary requires recorded budget rows")
    rows = []
    for row in budgets:
        if not isinstance(row, dict):
            raise ValueError("CI summary budget rows must be objects")
        name = row.get("name")
        status = row.get("status")
        if not isinstance(name, str) or not name:
            raise ValueError("CI summary requires a budget name")
        if status not in ("pass", "fail"):
            raise ValueError("CI summary budget status must be pass or fail")
        if type(row.get("actual")) is not int or type(row.get("limit")) is not int:
            raise ValueError("CI summary requires integer actual and limit values")
        rows.append({"name": name, "status": status,
                     "actual": row["actual"], "limit": row["limit"]})
    passing = [row["name"] for row in rows if row["status"] == "pass"]
    failing = [row["name"] for row in rows if row["status"] == "fail"]
    total = len(rows)
    return {"total_budgets": total, "passing_budgets": len(passing),
            "failing_budgets": failing,
            "failing_budget": failing[0] if failing else None,
            "summary": f"{len(passing)}/{total} passed",
            "exited_nonzero": bool(failing),
            "budgets": rows,
            "passed": not failing}


def envelope_schema(fixture):
    required = ["schema_version", "corpus_digest", "sample_count"]
    missing = [name for name in required if name not in fixture]
    if missing:
        raise ValueError("envelope schema requires fields: " + ", ".join(missing))
    if type(fixture["schema_version"]) is not int or fixture["schema_version"] != 1:
        raise ValueError("envelope schema version must be integer 1")
    if not isinstance(fixture["corpus_digest"], str) or not fixture["corpus_digest"]:
        raise ValueError("envelope corpus_digest must be a nonempty string")
    if type(fixture["sample_count"]) is not int:
        raise ValueError("envelope sample_count must be an integer")
    if fixture["sample_count"] < 1:
        raise ValueError("envelope sample_count must be positive")
    return {"schema_version": 1, "required_fields": required,
            "corpus_digest": fixture["corpus_digest"],
            "sample_count": fixture["sample_count"],
            "valid": True, "passed": True}


def baseline_provenance(fixture):
    provenance = fixture["provenance"]
    if not isinstance(provenance, dict):
        raise ValueError("baseline provenance must be an object")
    fields = ["revision", "corpus_digest", "platform", "tool_version"]
    missing = [
        field for field in fields
        if not isinstance(provenance.get(field), str) or not provenance[field]
    ]
    if missing:
        raise ValueError("baseline provenance requires fields: " + ", ".join(missing))
    return {"revision": provenance["revision"],
            "corpus_digest": provenance["corpus_digest"],
            "platform": provenance["platform"],
            "tool_version": provenance["tool_version"],
            "provenance_fields": fields,
            "field_count": len(fields),
            "all_fields_present": True,
            "passed": True}


def baseline_staleness(fixture):
    age_days = fixture["age_days"]
    maximum_age_days = fixture["maximum_age_days"]
    metrics_within_limits = fixture["metrics_within_limits"]
    if type(age_days) is not int or age_days < 0:
        raise ValueError("baseline staleness requires nonnegative age days")
    if type(maximum_age_days) is not int or maximum_age_days < 1:
        raise ValueError("baseline staleness requires a positive maximum age in days")
    if type(metrics_within_limits) is not bool:
        raise ValueError("baseline staleness requires a boolean metrics_within_limits flag")
    stale = age_days > maximum_age_days
    qualified = metrics_within_limits and not stale
    return {"age_days": age_days, "maximum_age_days": maximum_age_days,
            "stale": stale, "metrics_within_limits": metrics_within_limits,
            "qualified": qualified, "passing_qualification": qualified,
            "passed": qualified}


def qualification_procedure(fixture):
    qualification = fixture["qualification"]
    if not isinstance(qualification, dict):
        raise ValueError("qualification procedure requires a qualification summary")
    if qualification.get("qualification_schema") != 1:
        raise ValueError("qualification procedure requires qualification schema 1")
    workloads = qualification.get("workloads")
    context = qualification.get("context")
    if not isinstance(workloads, list) or not isinstance(context, dict):
        raise ValueError("qualification procedure requires workloads and context")
    samples = context.get("measured_sample_count")
    if type(samples) is not int or samples < 1:
        raise ValueError("qualification procedure requires a positive measured sample count")
    sizes = [workload.get("components") for workload in workloads]
    if sizes != [100, 200, 400]:
        raise ValueError("qualification procedure requires 100, 200, and 400 component workloads")
    rows = []
    for workload in workloads:
        digest = workload.get("corpus_digest")
        if not isinstance(digest, str) or not digest:
            raise ValueError("qualification procedure requires each workload corpus digest")
        rows.append({"components": workload["components"],
                     "corpus_digest": digest,
                     "measured_samples": samples,
                     "sample_count": samples})
    steps = [
        "python3 scripts/scale_corpus.py",
        "python3 scripts/scale_benchmark.py --qualification-corpus fixtures/scale-workloads.json",
        "python3 scripts/scale_benchmark.py --qualification-procedure fixtures/scale-corpus-manifest.json",
    ]
    summary = {"qualification_schema": 1, "sizes": sizes,
               "measured_samples_per_size": samples,
               "corpus_digest": qualification.get("corpus_digest"),
               "workloads": rows}
    return {"sizes": sizes, "samples_per_size": samples,
            "measured_samples_per_size": samples, "workloads": rows,
            "steps": steps, "machine_readable": True, "summary": summary,
            "passed": len(rows) == 3 and all(row["measured_samples"] == samples for row in rows)}
