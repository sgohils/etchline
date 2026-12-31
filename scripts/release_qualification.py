"""Evaluate release qualification against revision-bound local evidence."""

import hashlib
import importlib.util
import json
from pathlib import Path
import re
import subprocess

def _present(value):
    return isinstance(value, str) and bool(value.strip())


def gate_inventory(candidate, gates, receipts):
    if not _present(candidate):
        raise ValueError("candidate revision is required")
    definitions = {}
    for gate in gates:
        name = gate.get("name")
        if not _present(name) or name in definitions:
            raise ValueError(f"duplicate or invalid release gate: {name}")
        if type(gate.get("required")) is not bool:
            raise ValueError(f"gate {name} requires a boolean required field")
        definitions[name] = gate

    paired = {}
    for receipt in receipts:
        key = receipt.get("gate"), receipt.get("host_id")
        if key[0] not in definitions or not _present(key[1]):
            raise ValueError(f"receipt must identify a declared gate and host: {key}")
        if key in paired:
            raise ValueError(f"duplicate gate receipt: {key[0]} on {key[1]}")
        paired[key] = receipt

    outcomes = [
        {field: receipt.get(field) for field in (
            "gate", "host_id", "artifact_kind", "tested_revision", "status", "reason"
        )}
        for _, receipt in sorted(paired.items())
    ]
    rows = []
    for name, gate in definitions.items():
        host = gate.get("host_id")
        receipt = paired.get((name, host), {})
        kind = receipt.get("artifact_kind")
        verified_pair = _present(host) and _present(kind) and kind != "none"
        if gate.get("artifact_kind") is not None:
            verified_pair = verified_pair and kind == gate["artifact_kind"]
        rows.append({"gate": name, "required": gate["required"], "host_id": host,
                     "artifact_kind": kind, "paired": verified_pair})
    try:
        order = gate_order(definitions.values())
    except DependencyCycle as error:
        return {"candidate": candidate, "gates": rows, "outcomes": outcomes, "order": [], "ready": False,
                "error": str(error), "dependency_cycle": error.members}
    return {"candidate": candidate, "gates": rows, "outcomes": outcomes, "order": order,
            "ready": all(row["paired"] for row in rows if row["required"])}

class DependencyCycle(ValueError):
    def __init__(self, members):
        self.members = sorted(members)
        super().__init__("dependency_cycle: " + ",".join(self.members))


def gate_order(gates):
    dependencies = {}
    for gate in gates:
        name = gate["name"]
        required = gate.get("depends_on", [])
        if not isinstance(required, list) or any(not _present(dep) for dep in required):
            raise ValueError(f"invalid dependencies for {name}")
        dependencies[name] = sorted(set(required))
    for name, required in dependencies.items():
        for dependency in required:
            if dependency not in dependencies:
                raise ValueError(f"undeclared dependency {dependency} for {name}")

    completed = set()
    ordered = []
    for name in dependencies:
        if name in completed:
            continue
        stack = [(name, iter(dependencies[name]))]
        visiting = {name: 0}
        while stack:
            node, required = stack[-1]
            dependency = next(required, None)
            if dependency is None:
                stack.pop()
                del visiting[node]
                completed.add(node)
                ordered.append(node)
            elif dependency in visiting:
                raise DependencyCycle([node for node, _ in stack[visiting[dependency]:]])
            elif dependency not in completed:
                visiting[dependency] = len(stack)
                stack.append((dependency, iter(dependencies[dependency])))
    return ordered

def _gate_outcome(gate, receipt, row, candidate):
    status = receipt.get("status", "unavailable")
    if status not in {"passed", "failed", "pending", "skipped", "unavailable"}:
        raise ValueError(f"invalid receipt status for {row['gate']}: {status}")
    reason = receipt.get("reason")
    tested = receipt.get("tested_revision")
    if receipt and tested != candidate:
        return "failed", f"revision_mismatch: receipt={tested} candidate={candidate}"
    if status == "skipped":
        return status, reason or "skip_not_pass"
    if status == "passed":
        for field in gate.get("required_receipt_fields", []):
            if not _present(receipt.get(field)):
                return "blocked", "missing_receipt_field: " + field
        if not row["paired"]:
            return "blocked", "missing_host_artifact_pair"
    return status, reason


def evaluate_gates(candidate, gates, receipts):
    gates = list(gates)
    receipts = list(receipts)
    result = gate_inventory(candidate, gates, receipts)
    rows = {row["gate"]: row for row in result["gates"]}
    if result.get("dependency_cycle"):
        for row in rows.values():
            row["status"] = "not-evaluated"
        return result
    definitions = {gate["name"]: gate for gate in gates}
    by_key = {(receipt["gate"], receipt["host_id"]): receipt for receipt in receipts}
    for name in result["order"]:
        row, gate = rows[name], definitions[name]
        receipt = by_key.get((name, row["host_id"]), {})
        status, reason = _gate_outcome(gate, receipt, row, candidate)
        care = sorted(dep for dep in gate.get("depends_on", []) if rows[dep]["status"] != "passed")
        if status == "passed" and care:
            status, reason = "blocked", "dependency_not_passed: " + ",".join(care)
        row.update(status=status, reason=reason)
    result["ready"] = all(row["status"] == "passed" for row in rows.values() if row["required"])
    result["counts"] = {
        status: sum(row["status"] == status for row in rows.values())
        for status in ("passed", "failed", "pending", "skipped", "unavailable", "blocked")
    }
    result["blockers"] = [row for row in rows.values() if row["required"] and row["status"] != "passed"]
    return result

def _local_module(filename, name):
    spec = importlib.util.spec_from_file_location(name, Path(__file__).with_name(filename))
    if spec is None or spec.loader is None:
        raise ValueError(f"cannot load {filename}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def native_linux_package(tested_revision, manifest_path=None):
    host = "linux-x86_64"
    target = "x86_64-unknown-linux-gnu"
    kind = "linux-gnu-zip"
    record = {"host_id": host, "target": target, "artifact_kind": kind,
              "tested_revision": tested_revision, "status": "unavailable"}
    if manifest_path is None:
        return {**record, "reason": "no_native_linux_record"}

    manifest_path = Path(manifest_path)
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    identity = manifest.get("native_identity", {})
    if manifest.get("synthetic") is True or any(identity.get(field) != value for field, value in (
        ("host_id", host), ("tested_revision", tested_revision), ("artifact_kind", kind),
    )):
        return {**record, "reason": "native_identity_mismatch"}

    evidence = _local_module("release_evidence.py", "release_evidence").resolve(manifest_path)
    native = next((row for row in evidence["targets"] if row["target"] == target
                   and row["status"] == "available"), None)
    if native is None:
        return {**record, "reason": "no_native_linux_record"}
    by_role = {artifact["role"]: artifact for artifact in evidence["evidence"]}
    archive, log = (by_role[native[field]] for field in ("artifact_role", "log_role"))
    if not archive["path"].endswith(".zip") or not archive["bytes"] or not log["bytes"]:
        return {**record, "reason": "native_package_evidence_incomplete"}
    return {**record, "status": "available", "archive_sha256": archive["sha256"],
            "log_sha256": log["sha256"]}


def validate_host_metadata(document, root=None):
    """Compare reported host metadata with caller-provided target requirements."""
    host = document["host"]
    required = document["required_host"]
    accepted = all(host.get(key) == value for key, value in required.items())
    mismatch = host.get("target") != required.get("target")
    return {"accepted": accepted, "mismatch_code": "host_target_mismatch" if mismatch else None}, 0 if accepted else 1


def fixture_provenance(document, root=None):
    """Build and validate a fixture provenance receipt against supplied provenance."""
    receipt = {"manifest_sha256": document["manifest_sha256"], "source_revision": document["source_revision"]}
    observed = document.get("observed_source_sha256", document["manifest_sha256"])
    valid = observed == receipt["manifest_sha256"]
    return {"receipt": receipt, "valid": valid, "error": None if valid else "fixture_provenance_mismatch"}, 0 if valid else 1


def _evidence_file(root, relative):
    root = Path(root).resolve()
    relative = Path(relative)
    if relative.is_absolute() or not relative.parts or ".." in relative.parts:
        raise ValueError(f"unsafe evidence path: {relative}")
    path = (root / relative).resolve()
    if not path.is_relative_to(root):
        raise ValueError(f"evidence path escapes bundle: {relative}")
    return path


def _file_sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()



def verify_fixture_source(document, root):
    """Compare a fixture file with its manifest digest; never mutate the fixture."""
    path = _evidence_file(root, document["fixture"])
    expected = document["expected_sha256"]
    observed = _file_sha256(path)
    drift = observed != expected
    return {"expected_sha256": expected, "observed_sha256": observed,
            "status": "fixture_drift" if drift else "ok", "run_evidence_attached": not drift and bool(document.get("run_evidence"))}, 1 if drift else 0

def staged_rehearsal(document):
    """Summarize ordered stages and validate the publication claim."""
    stages = document["stages"]
    names = [stage["name"] for stage in stages]
    status = next((stage["status"] for stage in stages if stage["name"] == document["package_stage"]), "missing")
    claimed = document["candidate_published"]
    published = claimed is True and status in {"pass", "passed", "complete"}
    valid = names == document["expected_stage_order"] and type(claimed) is bool and claimed == published
    return {"stage_order": names, "package_status": status, "candidate_published": published}, int(not valid)


def stage_release_artifacts(destination, write_archive, write_index):
    """Stage both files next to a fresh destination and install only a complete set."""
    from tempfile import TemporaryDirectory

    destination = Path(destination)
    if destination.exists():
        raise FileExistsError(destination)
    with TemporaryDirectory(prefix=".release-stage-", dir=destination.parent) as directory:
        stage = Path(directory) / "release"
        stage.mkdir()
        write_archive(stage / "candidate.zip")
        index = stage / "index.json"
        try:
            write_index(index)
        except OSError as error:
            raise OSError("stage_write_failed: release/index.json") from error
        if not (stage / "candidate.zip").is_file() or not index.is_file():
            raise OSError("staging did not produce both required files")
        stage.rename(destination)


def validate_artifact_names(document, root=None):
    """Validate artifact names against caller-supplied extension allowlists."""
    entries = []
    for item in document["entries"]:
        suffixes = document["allowed_extensions"].get(item["kind"], [])
        accepted = any(item["name"].lower().endswith(suffix.lower()) for suffix in suffixes)
        entries.append({"name": item["name"], "accepted": accepted,
                        "error": None if accepted else "artifact_kind_extension_mismatch"})
    return {"entries": entries}, 0 if all(item["accepted"] for item in entries) else 1


def verify_relocated_manifest(document, root):
    """Resolve relative archive members beside a relocated manifest and verify hashes."""
    root = Path(root)
    manifest_dir = _evidence_file(root, document["manifest_directory"])
    artifact = _evidence_file(manifest_dir, document["member"])
    if artifact.is_file():
        digest = _file_sha256(artifact)
        valid = digest == document["artifact_sha256"]
    else:
        digest, valid = None, False
    return {"relative_member_valid": valid, "artifact_sha256": digest,
            "manifest_only_move_error": None if artifact.exists() else "artifact_missing: " + document["artifact_kind"]}, 0 if valid else 1


def qualify_readers(document, root=None):
    """Require one qualified reader receipt per required artifact kind."""
    counts = {kind: sum(r.get("kind") == kind and bool(r.get("reader")) for r in document["readers"])
              for kind in document["required"]}
    missing = [kind for kind, count in counts.items() if count != 1]
    return {"reader_counts": counts, "unqualified": missing,
            "errors": ["reader_unqualified: " + kind for kind in missing]}, 0 if not missing else 1


def evidence_completeness(document, root=None):
    """Report missing required evidence kinds."""
    missing = sorted(set(document["required"]) - set(document["provided"]))
    return {"missing": missing, "ready": not missing}, 0 if not missing else 1


def summarize_outcomes(document, root=None):
    """Summarize outcomes, retaining host and artifact identity for each gate."""
    outcomes = sorted(document["outcomes"], key=lambda x: (x["gate_id"], x["host_id"]))
    counts = {status: 0 for status in ("pass", "fail", "skip", "blocked")}
    for item in outcomes:
        status = "skip" if item["status"] == "skipped" else item["status"]
        status = {"passed": "pass", "failed": "fail", "pending": "blocked",
                  "unavailable": "blocked", "not-evaluated": "blocked"}.get(status, status)
        if status not in counts:
            raise ValueError(f"invalid summary status: {status}")
        counts[status] += 1
    complete = all("host_id" in x and "artifact_kind" in x for x in outcomes)
    return {"counts": counts, "outcomes": outcomes}, 0 if complete else 1


def canonical_summary(document, root=None):
    """Canonicalize outcome ordering and calculate stable summary digest."""
    def canonical(items):
        entries = sorted(items, key=lambda x: (x["gate_id"], x["host_id"]))
        return json.dumps(entries, sort_keys=True, separators=(",", ":")).encode()
    encoded = [canonical(order) for order in document["orders"]]
    digest = hashlib.sha256(encoded[0]).hexdigest()
    equal = all(value == encoded[0] for value in encoded[1:])
    return {"canonical_equal": equal, "sha256_equal": equal,
            "sha256": digest, "entries": json.loads(encoded[0])}, 0 if equal else 1


def dependency_closure(document):
    """Return the transitive closure of declared release prerequisites."""
    graph = document["dependencies"]
    pending = list(document["requested"])
    seen = set()
    undeclared = set()
    while pending:
        node = pending.pop()
        if node in seen:
            continue
        seen.add(node)
        if node not in graph:
            undeclared.add(node)
        else:
            pending.extend(graph[node])
    return {"closure": sorted(seen), "undeclared_prerequisites": sorted(undeclared)}, int(bool(undeclared))


def validate_ancestry(document, root=None):
    """Reject inherited gate receipts whose parent differs from candidate ancestry."""
    stale = document["receipt_parent"] != document["candidate_parent"]
    error = ("stale_ancestry: expected_parent=%s actual_parent=%s" %
             (document["candidate_parent"], document["receipt_parent"])) if stale else None
    return {"error": error, "inherited_gates_counted": [] if stale else list(document.get("inherited_gates", []))}, 1 if stale else 0


def verify_evidence_index(document, root):
    """Verify detached bundle files using indexed relative paths and recorded hashes."""
    root = Path(root)
    measured = []
    for item in document["artifacts"]:
        path = _evidence_file(root, item["path"])
        measured.append({"kind": item["kind"], "host_id": item["host_id"],
                         "sha256": _file_sha256(path)})
    valid = bool(measured) and all(record["sha256"] == item["sha256"] for record, item in zip(measured, document["artifacts"]))
    return {"source_checkout_required": False, "artifacts": measured, "hashes_recomputed": valid}, 0 if valid else 1


def verify_index_identity(document, root):
    """Verify index bytes against the receipt digest without changing the bundle."""
    payload = _evidence_file(root, document["index_path"]).read_bytes()
    expected = document["receipt_sha256"]
    observed = hashlib.sha256(payload).hexdigest()
    mismatch = observed != expected
    return {"error": "index_hash_mismatch" if mismatch else None,
            "expected_sha256": expected, "observed_sha256": observed,
            "bundle_accepted": not mismatch}, 1 if mismatch else 0


def workflow_evidence_gate(document, root=None):
    """Gate workflow evidence on matching revision and required artifact kinds."""
    revision = document["revision"]
    kinds = {a["kind"] for a in document["artifacts"] if a.get("revision") == revision}
    missing = sorted(set(document["required"]) - kinds)
    workflow_ok = document.get("workflow_receipt", {}).get("revision") == revision
    blockers = ([] if workflow_ok else ["workflow_receipt_revision_mismatch"])
    blockers.extend("required_artifact_missing: " + kind for kind in missing)
    return {"revision": revision, "workflow_receipt_valid": workflow_ok, "missing": missing,
            "ready": not blockers, "blockers": blockers}, 0 if not blockers else 1

from collections import defaultdict
from typing import Any


def _result(passed, **fields):
    return {"passed": passed, **fields}, int(not passed)


def budget_completion(document: dict[str, Any], root: str | Path | None = None):
    rows = document.get("rows", [])
    required = [row for row in rows if row.get("required") is True]
    passed = sum(row.get("status") == "complete" for row in required)
    skipped = [row for row in rows if row.get("status") == "skipped"]
    explicit_skip_count = document.get("explicit_skip_count", len(skipped))
    ratio = passed / len(required) if required else 0.0
    ok = bool(required) and passed == len(required) and all(row.get("status") in {"complete", "skipped", "pending", "failed"} for row in rows)
    ok = ok and len(skipped) == explicit_skip_count
    return _result(ok, required_total=len(required), completion_numerator=passed,
                   skip_count=len(skipped), required_pass_ratio=ratio,
                   skips_inflate_ratio=False)


def explicit_skip(document: dict[str, Any], root: str | Path | None = None):
    receipt = document.get("skip", {})
    missing = [key for key in ("gate", "reason", "host", "artifact_kind", "timestamp") if not receipt.get(key)]
    ok = bool(receipt) and receipt.get("status") == "skipped" and receipt.get("artifact_kind") == "none" and not missing
    return _result(ok, receipt=receipt, visible_status=receipt.get("status"),
                   timestamp_present=bool(receipt.get("timestamp")), missing_fields=missing)


def skip_gate_prevention(document: dict[str, Any], root: str | Path | None = None):
    blockers = []
    for gate in document.get("gates", []):
        if gate.get("required") and gate.get("status") != "passed":
            code = "skip_not_pass" if gate.get("status") == "skipped" else "required_gate_not_passed"
            blockers.append({"gate": gate.get("gate"), "code": code})
    ready = not blockers and document.get("release_ready") is True
    return _result(ready, release_ready=ready, blockers=blockers)

def candidate_tree_digest(root, tracked_paths):
    entries = []
    for name in sorted(set(tracked_paths)):
        path = _evidence_file(root, name)
        entries.append({"path": name, "sha256": _file_sha256(path)})
    if not entries:
        raise ValueError("candidate has no tracked inputs")
    return hashlib.sha256(json.dumps(entries, sort_keys=True, separators=(",", ":")).encode()).hexdigest()


def candidate_tree_check(document, root):
    captured = document["captured_tree_hash"]
    current = candidate_tree_digest(root, document["tracked_paths"])
    drift = current != captured
    return _result(not drift, candidate=document["candidate"],
                   captured_tree_hash=captured, current_tree_hash=current,
                   tree_drift=[captured, current] if drift else [],
                   package_gate_valid=not drift)


def verify_audit_chunks(document: dict[str, Any], root: str | Path | None = None):
    chunks = document.get("chunks", [])
    errors = []
    observed_bounds = []
    max_rows = 0
    previous_end = None
    for index, chunk in enumerate(chunks):
        rows = chunk.get("rows", [])
        start, end = chunk.get("start"), chunk.get("end")
        observed_bounds.append([start, end])
        max_rows = max(max_rows, len(rows))
        ids = [row.get("id") for row in rows]
        payload = json.dumps(rows, sort_keys=True, separators=(",", ":")).encode()
        if not isinstance(start, int) or not isinstance(end, int) or end < start:
            errors.append({"chunk": index, "code": "invalid_bounds"})
            continue
        if len(rows) > min(100, document.get("max_rows_per_chunk", 100)):
            errors.append({"chunk": index, "code": "chunk_too_large"})
        if len(rows) != end - start + 1 or ids != list(range(start, end + 1)):
            errors.append({"chunk": index, "code": "row_bounds_mismatch"})
        if previous_end is not None and start != previous_end + 1:
            errors.append({"chunk": index, "code": "noncontiguous_bounds"})
        if hashlib.sha256(payload).hexdigest() != chunk.get("sha256"):
            errors.append({"chunk": index, "code": "digest_mismatch"})
        previous_end = end
    return _result(bool(chunks) and not errors, chunk_count=len(chunks), bounds=observed_bounds,
                   max_rows=max_rows, digests_verified=not any(e["code"] == "digest_mismatch" for e in errors),
                   errors=errors)


def audit_duplicate_receipts(document: dict[str, Any], root: str | Path | None = None):
    groups: dict[tuple[Any, Any], list[dict[str, Any]]] = defaultdict(list)
    for receipt in document.get("receipts", []):
        groups[(receipt.get("gate"), receipt.get("host_id"))].append(receipt)
    duplicates = [{"gate": gate, "host_id": host,
                   "receipt_ids": [r.get("receipt_id") for r in records]}
                  for (gate, host), records in groups.items() if len(records) > 1]
    missing = [r.get("receipt_id") for r in document.get("receipts", []) if r.get("status") in {"missing", None}]
    return _result(not duplicates and not missing, duplicates=duplicates,
                   missing_receipts=missing, missing_collapsed=False)

REQUIRED_RECEIPT_FIELDS = ("run_id", "tested_revision", "host_id", "artifact_kind",
                           "status", "artifact_sha256", "started_at", "finished_at")


def audit_receipt_fields(document: dict[str, Any], root: str | Path | None = None):
    receipt = document.get("receipt", {})
    missing = [key for key in REQUIRED_RECEIPT_FIELDS if key not in receipt or receipt[key] in (None, "")]
    blockers = [{"field": field, "code": "required_receipt_field_missing"} for field in missing]
    return _result(not missing, required_fields=list(REQUIRED_RECEIPT_FIELDS),
                   missing_fields=missing, blockers=blockers)


def actual_completion_state(document: dict[str, Any], root: str | Path | None = None):
    items = document.get("items", [])
    counts: dict[Any, int] = defaultdict(int)
    for item in items:
        counts[item.get("id")] += 1
    expected = document.get("expected_ids")
    if expected is None:
        expected = sorted(counts, key=lambda x: (str(type(x)), x))
    duplicates = sorted((item_id for item_id, count in counts.items() if count > 1), key=str)
    missing = [item_id for item_id in expected if counts.get(item_id, 0) == 0]
    pending = [item.get("id") for item in items if item.get("status") != "complete"]
    completed = sum(item.get("status") == "complete" and counts[item.get("id")] == 1 for item in items)
    claimed = document.get("claimed_complete") is True
    incomplete = not expected or bool(missing or duplicates or pending or set(counts) - set(expected))
    return _result(not incomplete,
                   actual_state="incomplete" if incomplete else "complete",
                   completed_count=completed, pending_ids=pending, missing_ids=missing,
                   duplicate_ids=duplicates, completion_claim_rejected=claimed and incomplete)


def coverage_summary(document: dict[str, Any], root: str | Path | None = None):
    required = document.get("required", [])
    supplied = {(r.get("host_id"), r.get("artifact_kind")) for r in document.get("receipts", [])
                if r.get("status") in {"passed", "complete"}}
    paired = [pair for pair in required if (pair.get("host_id"), pair.get("artifact_kind")) in supplied]
    gaps = [{"host_id": pair.get("host_id"), "artifact_kind": pair.get("artifact_kind")}
            for pair in required if (pair.get("host_id"), pair.get("artifact_kind")) not in supplied]
    return _result(not gaps, paired_count=len(paired), required_count=len(required), gaps=gaps)


def audit_completion_gate(document: dict[str, Any], root: str | Path | None = None):
    items = document.get("items", [])
    expected = document.get("expected_ids")
    if expected is None:
        expected = list(range(document.get("start_id", 1), document.get("end_id", 0) + 1))
    by_id: dict[Any, list[dict[str, Any]]] = defaultdict(list)
    for item in items:
        by_id[item.get("id")].append(item)
    missing = [item_id for item_id in expected if item_id not in by_id]
    incomplete = [item_id for item_id in expected if item_id in by_id and any(row.get("status") != "complete" for row in by_id[item_id])]
    duplicates = [item_id for item_id in expected if len(by_id.get(item_id, [])) > 1]
    count = sum(len(by_id[item_id]) == 1 and by_id[item_id][0].get("status") == "complete" for item_id in expected)
    unexpected = sorted(set(by_id) - set(expected), key=str)
    blocked = not expected or bool(missing or incomplete or duplicates or unexpected)
    return _result(not blocked, missing_ids=missing, incomplete_ids=incomplete,
                   duplicate_ids=duplicates, unexpected_ids=unexpected, completed_count=count,
                   audit_incomplete=blocked, release_blocked=blocked)


def partition_evidence(document: dict[str, Any], root: str | Path | None = None):
    native = document.get("native_evidence", [])
    synthetic = document.get("synthetic_evidence", [])
    errors = []
    for record in native:
        rid = record.get("record_id")
        for field in ("host_id", "artifact_kind", "receipt_fields"):
            if not record.get(field):
                errors.append({"record": rid, "field": field})
        if record.get("provenance") != "native":
            errors.append({"record": rid, "field": "provenance"})
        if record.get("availability") == "unavailable" and record.get("status") in {"run", "passed", "complete"}:
            errors.append({"record": rid, "field": "unavailable_status"})
    for record in synthetic:
        if record.get("provenance") != "synthetic":
            errors.append({"record": record.get("record_id"), "field": "provenance"})
    return _result(bool(native or synthetic) and not errors, native_count=len(native),
                   synthetic_count=len(synthetic), native_missing_fields=[e for e in errors if e["field"] != "provenance"],
                   unavailable_fabricated_as_run=[e["record"] for e in errors if e["field"] == "unavailable_status"],
                   errors=errors)


def disclose_unrun_hosts(document: dict[str, Any], root: str | Path | None = None):
    targets = document.get("targets", [])
    invalid = [t.get("host_id") for t in targets if t.get("status") == "not-run" and
               (not t.get("reason") or t.get("artifact_kind") != "none" or t.get("validated") is True)]
    disclosures = [{"host_id": t.get("host_id"), "status": t.get("status"),
                    "reason": t.get("reason"), "artifact_kind": t.get("artifact_kind")}
                   for t in targets if t.get("status") == "not-run"]
    return _result(not invalid, disclosures=disclosures, invalid_disclosures=invalid,
                   windows_validation_implied=False)


def verify_detached_bundle(document: dict[str, Any], root: str | Path):
    bundle = Path(root)
    errors = []
    verified = []
    for member in document.get("members", []):
        name = member.get("name")
        path = _evidence_file(bundle, name) if isinstance(name, str) and name else bundle
        if not name or not path.is_file():
            errors.append(f"artifact_missing: {name}")
            continue
        if path.stat().st_size != member.get("length"):
            errors.append(f"artifact_length_mismatch: {name}")
        elif _file_sha256(path) != member.get("sha256"):
            errors.append(f"artifact_digest_mismatch: {name}")
        else:
            verified.append(name)
    expected_pairs = {(r.get("host_id"), r.get("tested_revision")) for r in document.get("receipts", [])}
    member_pairs = {(m.get("host_id"), m.get("tested_revision")) for m in document.get("members", [])
                    if m.get("host_id") is not None or m.get("tested_revision") is not None}
    if expected_pairs != member_pairs:
        errors.append("host_revision_binding_mismatch")
    return _result(bool(document.get("members")) and not errors, verified_members=verified,
                   errors=errors, host_revision_pairs=sorted(expected_pairs, key=str))


def audit_post_receipt_phase(document: dict[str, Any], root: str | Path | None = None):
    receipt_revision = document.get("receipt_revision")
    changed = [phase.get("revision") for phase in document.get("phases", [])
               if phase.get("revision") and phase.get("revision") != receipt_revision]
    invalid = [phase.get("phase") for phase in document.get("phases", [])
               if phase.get("status") != "complete" or phase.get("revision") != receipt_revision]
    ok = bool(receipt_revision and document.get("phases")) and not changed and not invalid
    return _result(ok, post_receipt_phase_incomplete=not ok, changed_revisions=changed,
                   invalid_phases=invalid, final_receipt_accepted=ok)


def audit_closure(document: dict[str, Any], root: str | Path):
    expected = document.get("expected_item_ids", [])
    rows = document.get("items", [])
    expected_set = set(expected)
    by_id: dict[Any, list] = defaultdict(list)
    for row in rows:
        by_id[row.get("id")].append(row)
    missing = [item_id for item_id in expected if not by_id.get(item_id)]
    duplicate = [item_id for item_id in expected if len(by_id.get(item_id, [])) > 1]
    invalid = [row.get("id") for row in rows if row.get("id") not in expected_set or row.get("status") not in {"complete", "pending", "failed", "skipped"}]
    incomplete = [item_id for item_id in expected if len(by_id[item_id]) == 1 and
                  by_id[item_id][0].get("status") != "complete"]
    receipt_by_id: dict[Any, list[dict[str, Any]]] = defaultdict(list)
    for receipt in document.get("receipts", []):
        receipt_by_id[receipt.get("receipt_id")].append(receipt)
    unpaired = []
    paired = []
    for gate in document.get("gates", []):
        rid = gate.get("receipt_id")
        matches = receipt_by_id.get(rid, [])
        fields = ("gate", "host_id", "artifact_kind")
        if (not rid or len(matches) != 1 or matches[0].get("tested_revision") != document.get("receipt_revision")
            or any(not _present(gate.get(field)) or matches[0].get(field) != gate[field] for field in fields)):
            unpaired.append(gate.get("gate"))
        else:
            paired.append({**{field: gate[field] for field in fields}, "receipt_id": rid})
    phase = audit_post_receipt_phase(document, root)[0]
    bundle_doc = document.get("bundle")
    bundle = verify_detached_bundle(bundle_doc, root)[0] if isinstance(bundle_doc, dict) else {"passed": False, "errors": ["bundle_missing"]}
    errors = []
    if missing: errors.append({"code": "missing_item_ids", "ids": missing})
    if duplicate: errors.append({"code": "duplicate_item_ids", "ids": duplicate})
    if invalid: errors.append({"code": "invalid_rows", "ids": invalid})
    if incomplete: errors.append({"code": "incomplete_item_ids", "ids": incomplete})
    if unpaired: errors.extend({"code": "unpaired_gate_receipt", "gate": gate} for gate in unpaired)
    if not phase["passed"]: errors.append({"code": "phase_incomplete"})
    if not bundle["passed"]: errors.append({"code": "bundle_invalid", "details": bundle.get("errors", [])})
    complete = bool(expected and document.get("gates")) and not errors
    completed_count = sum(len(by_id[item_id]) == 1 and by_id[item_id][0].get("status") == "complete" for item_id in expected if len(by_id[item_id]) == 1)
    return _result(complete, actual_state="complete" if complete else "incomplete",
                   completed_count=completed_count, missing_ids=missing, duplicate_ids=duplicate,
                   invalid_ids=invalid, incomplete_ids=incomplete, unpaired_gates=unpaired, paired_gates=paired,
                   errors=errors, closure_complete=complete)

PACKAGE_TARGETS = {
    "linux-x86_64": ("x86_64-unknown-linux-gnu", "linux-gnu-zip"),
    "windows-x86_64": ("x86_64-pc-windows-msvc", "windows-msvc-zip"),
    "macos-arm64": ("aarch64-apple-darwin", "macos-arm64-zip"),
    "macos-x64": ("x86_64-apple-darwin", "macos-x64-zip"),
}


def _receipt_decision(receipt, rows, audit_digest, audited_revision, lineage=()):
    """Require the full roadmap before issuing a completion decision."""
    candidate = lineage[-1] if lineage else audited_revision
    tested = receipt.get("tested_revision")
    if not _present(tested) or tested != candidate:
        raise ValueError(f"qualification revision mismatch: receipt={tested} candidate={candidate}")
    ids = list(range(2001, 3001))
    audit, _ = audit_completion_gate({"expected_ids": ids, "items": rows})
    if audit["audit_incomplete"]:
        raise ValueError(f"audit_incomplete: {audit}")
    if rows[-1]["id"] != 3000 or rows[-1]["revision"] != audited_revision:
        raise ValueError("qualification requires the completed item-3000 receipt")

    skips = receipt.get("skips", [])
    checks = set()
    for row in skips:
        key = row.get("check")
        if not _present(key) or key in checks or not _present(row.get("host_id")) or not _present(row.get("reason")):
            raise ValueError("explicit skips require a unique check, host ID and reason")
        if row.get("status") != "skipped":
            raise ValueError(f"invalid skip status for {key}")
        checks.add(key)

    native = receipt.get("native_host_results", [])
    required = [{"host_id": host, "artifact_kind": kind} for host, (_, kind) in PACKAGE_TARGETS.items()]
    coverage, _ = coverage_summary({"required": required, "receipts": native})
    decision = {"schema_version": 1, "roadmap_complete": True,
            "release_ready": not coverage["gaps"] and not any(row.get("required") for row in skips),
            "tested_revision": tested, "audit_digest": audit_digest,
            "verified_items": audit["completed_count"], "native_host_results": native,
            "native_host_coverage": coverage, "skips": skips}
    if lineage:
        decision["roadmap_revision"] = audited_revision
        decision["post_roadmap_commits"] = list(lineage)
    return decision


def _verify_candidate_lineage(directory, roadmap_revision, revisions):
    """Check the parent chain of a separately qualified candidate offline."""
    if not isinstance(revisions, list):
        raise ValueError("post_roadmap_commits must be an ordered list")
    parent = roadmap_revision
    for revision in revisions:
        if not isinstance(revision, str) or not re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", revision):
            raise ValueError("invalid post-roadmap commit ID")
        raw = _evidence_file(directory, f"lineage/{revision}.commit").read_bytes()
        algorithm = "sha1" if len(revision) == 40 else "sha256"
        identity = hashlib.new(algorithm, f"commit {len(raw)}\0".encode() + raw,
                               usedforsecurity=False).hexdigest()
        if identity != revision:
            raise ValueError(f"post-roadmap commit checksum mismatch: {revision}")
        headers = raw.split(b"\n\n", 1)[0].split(b"\n")
        parents = [line.removeprefix(b"parent ") for line in headers if line.startswith(b"parent ")]
        if parents != [parent.encode()]:
            raise ValueError(f"post-roadmap commit does not follow {parent}: {revision}")
        parent = revision
    return parent


def _portable_audit_rows(index_path):
    audit = _local_module("roadmap-audit.py", "roadmap_audit")
    audit.verify_index(index_path)
    index = json.loads(index_path.read_text(encoding="utf-8"))
    if not index.get("plan") or [entry["item"] for entry in index["receipts"]] != list(range(2001, 3001)):
        raise ValueError("audit_incomplete: portable index must include the plan and all 1,000 receipts")
    return [
        {"id": entry["item"], "revision": row["revision"],
         "status": "complete" if row.get("status") == "verified" and "log" in entry else "incomplete"}
        for entry in index["receipts"]
        for row in [json.loads(_evidence_file(index_path.parent, entry["path"]).read_text(encoding="utf-8"))]
    ]


def _native_receipts(receipt, source_root, destination):
    """Recompute and copy exact native archive and check log evidence."""
    from shutil import copyfile

    result = []
    evidence = _local_module("release_evidence.py", "release_evidence")
    tested = receipt["tested_revision"]
    seen = set()
    for entry in receipt.get("native_host_results", []):
        host = entry.get("host_id")
        if host in seen or host not in PACKAGE_TARGETS:
            raise ValueError(f"duplicate or unknown native host: {host}")
        seen.add(host)
        target, kind = PACKAGE_TARGETS[host]
        manifest_path = _evidence_file(source_root, entry["manifest"])
        document = json.loads(manifest_path.read_text(encoding="utf-8"))
        identity = {"host_id": host, "tested_revision": tested, "artifact_kind": kind}
        if document.get("synthetic") is True or document.get("native_identity") != identity:
            raise ValueError(f"native identity does not match {tested} on {host}")
        report = evidence.resolve(manifest_path)
        runner = next((row for row in report["targets"] if row["target"] == target
                       and row["status"] == "available"), None)
        if runner is None:
            raise ValueError(f"native runner evidence unavailable for {host}")
        records = {row["role"]: row for row in report["evidence"]}
        archive, log = (records[runner[field]] for field in ("artifact_role", "log_role"))
        if not archive["path"].endswith(".zip") or not archive["bytes"] or not log["bytes"]:
            raise ValueError(f"native archive or check log is incomplete for {host}")
        folder = destination / "native" / host
        folder.mkdir(parents=True)
        members = []
        for name, source in (("package.zip", archive), ("checks.log", log)):
            path = folder / name
            copyfile(source["path"], path)
            if _file_sha256(path) != source["sha256"] or path.stat().st_size != source["bytes"]:
                raise ValueError(f"native evidence changed while copying: {host}/{name}")
            members.append({"path": path.relative_to(destination).as_posix(),
                            "sha256": source["sha256"], "bytes": source["bytes"]})
        result.append({**identity, "target": target, "status": "passed", "members": members})
    return sorted(result, key=lambda row: row["host_id"])


def publish_qualification(repo, ledger, previous_ledger, logs, receipt_path, destination, candidate=None):
    """Audit Git and verification logs, then install a self-contained decision."""
    from tempfile import TemporaryDirectory

    repo, receipt_path, destination = Path(repo), Path(receipt_path), Path(destination)
    receipt = json.loads(receipt_path.read_text(encoding="utf-8"))
    if receipt.get("synthetic") is True:
        raise ValueError("synthetic evidence cannot publish a native qualification decision")
    audit = _local_module("roadmap-audit.py", "roadmap_audit")
    rows = audit.read_ledger(ledger)
    if [int(row["item"]) for row in rows] != list(range(2001, 3001)):
        raise ValueError("audit_incomplete: qualification requires receipts 2001 through 3000")
    roadmap_revision = rows[-1]["revision"]
    tested = candidate if candidate is not None else roadmap_revision

    def require_candidate():
        head = audit.git(repo, "rev-parse", "HEAD")
        if head != tested:
            raise ValueError(f"HEAD {head} differs from qualification candidate {tested}")

    require_candidate()
    if receipt.get("tested_revision") != tested:
        raise ValueError("qualification evidence does not bind to the selected candidate")
    if destination.exists():
        raise FileExistsError(destination)

    base = audit.preceding_phase_base(previous_ledger, 2001)
    with TemporaryDirectory(prefix=".qualification-", dir=destination.parent) as temporary:
        stage = Path(temporary) / "qualification"
        stage.mkdir()
        plan = Path(temporary) / "roadmap-2001-3000.md"
        plan.write_bytes(subprocess.check_output([
            "git", "-C", str(repo), "show", f"{roadmap_revision}:docs/roadmap-2001-3000.md",
        ]))
        lineage = audit.git(repo, "rev-list", "--first-parent", "--reverse",
                            f"{roadmap_revision}..{tested}").splitlines()
        if lineage:
            (stage / "lineage").mkdir()
        for revision in lineage:
            raw = subprocess.check_output(["git", "-C", str(repo), "cat-file", "commit", revision])
            (stage / "lineage" / f"{revision}.commit").write_bytes(raw)
        if _verify_candidate_lineage(stage, roadmap_revision, lineage) != tested:
            raise ValueError("qualification candidate does not descend from the item-3000 commit")
        audit.export_index(repo, plan, ledger, base, stage / "audit", tip=roadmap_revision, logs=logs)
        index = stage / "audit" / "index.json"
        native = _native_receipts(receipt, receipt_path.parent, stage)
        decision = _receipt_decision({**receipt, "native_host_results": native},
                                     _portable_audit_rows(index), _file_sha256(index),
                                     roadmap_revision, lineage)
        (stage / "decision.json").write_text(json.dumps(decision, indent=2, sort_keys=True) + "\n",
                                            encoding="utf-8")
        verify_qualification(stage)
        require_candidate()
        if audit.read_ledger(ledger) != rows:
            raise ValueError("roadmap receipts changed during qualification")
        stage.rename(destination)
    return decision


def verify_qualification(directory):
    """Verify the relocated audit, decision and native member bytes."""
    directory = Path(directory)
    index = _evidence_file(directory, "audit/index.json")
    stored = json.loads(_evidence_file(directory, "decision.json").read_text(encoding="utf-8"))
    rows = _portable_audit_rows(index)
    roadmap_revision = rows[-1]["revision"]
    lineage = stored.get("post_roadmap_commits", [])
    revision = _verify_candidate_lineage(directory, roadmap_revision, lineage)
    hosts = set()
    for record in stored.get("native_host_results", []):
        host = record.get("host_id")
        target, kind = PACKAGE_TARGETS.get(host, (None, None))
        expected = {f"native/{host}/package.zip", f"native/{host}/checks.log"}
        members = record.get("members", [])
        if (host in hosts or target is None or record.get("target") != target
            or record.get("artifact_kind") != kind or record.get("tested_revision") != revision
            or record.get("status") != "passed" or len(members) != len(expected)
            or {member.get("path") for member in members} != expected):
            raise ValueError("native package record disagrees with the qualified source or host")
        hosts.add(host)
        for member in record["members"]:
            path = _evidence_file(directory, member["path"])
            if path.stat().st_size != member["bytes"] or _file_sha256(path) != member["sha256"]:
                raise ValueError(f"artifact_hash_mismatch: {member['path']}")
    computed = _receipt_decision(stored, rows, _file_sha256(index), roadmap_revision, lineage)
    if computed != stored:
        raise ValueError("qualification decision differs from audited evidence")
    return stored


def main():
    import argparse

    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    finalize = commands.add_parser("finalize", help="audit actual committed receipts and publish evidence")
    finalize.add_argument("--repo", type=Path, default=Path("."))
    finalize.add_argument("--candidate", help="explicit full HEAD commit for qualification after a roadmap fix")
    for option in ("ledger", "previous-ledger", "logs", "receipt", "output"):
        finalize.add_argument(f"--{option}", type=Path, required=True)
    verify = commands.add_parser("verify", help="verify an offline qualification directory")
    verify.add_argument("directory", type=Path)
    args = parser.parse_args()
    try:
        if args.command == "finalize":
            result = publish_qualification(args.repo, args.ledger, args.previous_ledger,
                                           args.logs, args.receipt, args.output, args.candidate)
        else:
            result = verify_qualification(args.directory)
    except (OSError, ValueError, KeyError) as error:
        parser.exit(1, f"{error}\n")
    print(json.dumps(result, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
