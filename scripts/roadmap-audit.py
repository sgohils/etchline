#!/usr/bin/env python3
"""Audit roadmap receipt TSV files and export portable, rechecked indexes."""
import argparse
import csv
import hashlib
from datetime import UTC, datetime
import json
from pathlib import Path, PurePosixPath
import os
import stat
import tempfile
from contextlib import contextmanager
import re
import shutil
import sys
import subprocess

REQUIRED_COLUMNS = {"item", "revision", "status", "checks", "subject"}


def git(repo, *args):
    return subprocess.check_output(["git", "-C", str(repo), *args], text=True, stderr=subprocess.PIPE).strip()


def read_roadmap(path):
    subjects = {}
    for line in Path(path).read_text(encoding="utf-8").splitlines():
        match = re.fullmatch(r"\| (\d+) \| `([^`]+)` \| (.+) \|", line)
        if not match:
            continue
        item, subject, acceptance = match.groups()
        number = int(item)
        if number in subjects:
            raise ValueError(f"duplicate roadmap item {number}")
        if not acceptance.strip():
            raise ValueError(f"missing acceptance check for item {number}")
        subjects[number] = subject
    return subjects


def read_ledger(path):
    with Path(path).open(encoding="utf-8", newline="") as stream:
        reader = csv.DictReader(stream, delimiter="\t")
        if not REQUIRED_COLUMNS.issubset(reader.fieldnames or []):
            raise ValueError("receipt TSV is missing required columns")
        column_names = reader.fieldnames
        if len(set(column_names)) != len(column_names):
            duplicates = sorted({name for name in column_names if column_names.count(name) > 1})
            raise ValueError(f"duplicate receipt TSV columns: {', '.join(duplicates)}")
        rows = list(reader)
    seen = set()
    for row in rows:
        item = (row["item"] or "").strip()
        if not item.isascii() or not item.isdecimal():
            raise ValueError(f"invalid receipt ID {item!r}")
        item = str(int(item))
        if item in seen:
            raise ValueError(f"duplicate receipt ID {item!r}")
        seen.add(item)
        if not (row["status"] or "").strip() or not (row["checks"] or "").strip():
            raise ValueError(f"missing result for item {item}")
        row["checks"] = row["checks"].replace("\r\n", "\n").replace("\r", "\n")
        if row["status"] != "verified":
            raise ValueError(f"item {item} has unverified result status {row['status']!r}")
        if not (row["revision"] or "").strip():
            raise ValueError(f"missing revision for item {item}")
    return rows


def preceding_phase_base(path, first_item):
    rows = read_ledger(path)
    if not rows:
        raise ValueError("preceding phase ledger has no results")
    final = rows[-1]
    if int(final["item"]) != first_item - 1 or final["status"] != "verified":
        raise ValueError(f"preceding ledger must end with verified item {first_item - 1}")
    return final["revision"]


def audit(repo, roadmap, ledger, base, tip=None):
    subjects = read_roadmap(roadmap)
    rows = read_ledger(ledger)
    if not rows:
        raise ValueError("receipt TSV has no results")
    previous = git(repo, "rev-parse", "--verify", base + "^{commit}")
    if tip is not None:
        tip = git(repo, "rev-parse", "--verify", tip + "^{commit}")
    revision_items = {}
    expected = iter(sorted(subjects))
    for row in rows:
        item = int(row["item"])
        if item not in subjects:
            raise ValueError(f"receipt item {item} is out of range for the selected roadmap")
        required = next(expected, None)
        if required is not None and item > required:
            raise ValueError(f"missing roadmap receipt for item {required} before {item}")
        if item != required or row["subject"] != subjects[item]:
            raise ValueError(f"receipt does not match roadmap item {item}")
        try:
            revision = git(repo, "rev-parse", "--verify", row["revision"] + "^{commit}")
        except subprocess.CalledProcessError as exc:
            raise ValueError(f"unknown revision for item {item}: {row['revision']}") from exc
        if revision in revision_items:
            raise ValueError(f"items {revision_items[revision]} and {item} share commit {revision}")
        revision_items[revision] = item
        result = subprocess.run(["git", "-C", str(repo), "merge-base", "--is-ancestor", previous, revision], capture_output=True)
        if previous == revision or result.returncode != 0:
            raise ValueError(f"revision for item {item} is not after the previous receipt")
        if tip is not None:
            within_tip = subprocess.run(
                ["git", "-C", str(repo), "merge-base", "--is-ancestor", revision, tip],
                capture_output=True,
            )
            if within_tip.returncode != 0:
                raise ValueError(f"item {item} commit {revision} is outside selected tip {tip}")
        actual = git(repo, "show", "-s", "--format=%s", revision)
        if actual != row["subject"]:
            raise ValueError(
                f"Git subject mismatch for item {item}: expected {row['subject']!r}, found {actual!r}"
            )
        previous = revision
    return rows


COMPLETED_LOG_MARKERS = (
    r"(?m)^test result: ok\. [1-9][0-9]* passed; 0 failed",
    r"(?m)^Ran [1-9][0-9]* tests? in [^\n]+\n\nOK$",
    r"(?m)^Validated [1-9][0-9]* consecutive roadmap items from [0-9]+ through [0-9]+\.$",
)


def check_receipt_logs(log_root, rows):
    for row in rows:
        item = int(row["item"])
        path = log_root / f"etchline-roadmap-{item}.log"
        if not path.is_file():
            raise ValueError(f"missing verification log for item {item}: {path}")

        report = path.read_text(encoding="utf-8")
        if not any(re.search(pattern, report) for pattern in COMPLETED_LOG_MARKERS):
            raise ValueError(f"no completed verification for item {item}: {path}")


def require_receipt_tip(repo, rows):
    recorded = git(repo, "rev-parse", "--verify", rows[-1]["revision"] + "^{commit}")
    head = git(repo, "rev-parse", "--verify", "HEAD")
    if head != recorded:
        raise ValueError(f"HEAD {head} differs from verified receipt tip {recorded}")


def audit_counts(roadmap, rows):
    planned = len(read_roadmap(roadmap))
    return {"planned": planned, "verified_count": len(rows), "pending": planned - len(rows)}


def scoped_changes(repo, paths):
    declared = list(dict.fromkeys(paths))
    for value in declared:
        path = PurePosixPath(value)
        if not path.parts or path.is_absolute() or ".." in path.parts:
            raise ValueError(f"scope path must be relative to the repository: {value!r}")
    if not declared:
        return {"paths": [], "blocking": [], "changes": []}
    output = subprocess.check_output(
        ["git", "--no-optional-locks", "--literal-pathspecs", "-C", str(repo), "status",
         "--porcelain=v1", "-z", "--no-renames", "--untracked-files=all", "--", *declared],
        stderr=subprocess.PIPE,
    )
    records = output.decode("utf-8", "surrogateescape").split("\0")
    details = []
    for entry in sorted(filter(None, records), key=lambda row: row[3:]):
        index, worktree = entry[:2]
        untracked = (index, worktree) == ("?", "?")
        details.append({"path": entry[3:], "index_dirty": not untracked and index != " ",
                        "worktree_dirty": worktree != " "})
    return {"paths": declared, "blocking": [entry["path"] for entry in details], "changes": details}


def status_report(repo, roadmap, ledger, base, checks_dir, tip=None):
    state = next_item(repo, roadmap, ledger, base, tip)
    item = state["next_item"]
    if item is None:
        return {**state, "checks": []}
    evidence = checks_dir / f"etchline-roadmap-{item}.json"
    if not evidence.is_file():
        return {**state, "checks": [{"status": "missing"}]}
    saved = json.loads(evidence.read_text(encoding="utf-8"))
    if not isinstance(saved, dict) or saved.get("item") != item or not isinstance(saved.get("checks"), list):
        raise ValueError(f"invalid check evidence for item {item}: {evidence}")
    checks = []
    for record in saved["checks"]:
        if not isinstance(record, dict) or not isinstance(record.get("name"), str):
            raise ValueError(f"invalid check record for item {item}: {evidence}")
        status = "skipped" if record.get("skipped") else ("passed" if record.get("passed") is True else "failed" if record.get("passed") is False else "missing")
        checks.append({**record, "status": status})
    return {**state, "checks": checks or [{"status": "missing"}]}


def phase_numbers(plan):
    items = list(read_roadmap(plan))
    if not items or any(item != items[0] + offset for offset, item in enumerate(items)):
        raise ValueError("phase plan must have consecutive roadmap items in ascending order")
    return items


def completed_phase(repo, plan, ledger, base, tip=None):
    items = phase_numbers(plan)
    rows = audit(repo, plan, ledger, base, tip)
    if len(rows) != len(items):
        raise ValueError(f"phase ledger is incomplete at item {items[len(rows)]}")
    return {"first_item": items[0], "last_item": items[-1], "verified_count": len(rows),
            "base": git(repo, "rev-parse", "--verify", base + "^{commit}"),
            "tip": git(repo, "rev-parse", "--verify", rows[-1]["revision"] + "^{commit}")}


def next_phase(repo, plan, ledger, base, following_plan):
    completed = completed_phase(repo, plan, ledger, base)
    next_item_id = phase_numbers(following_plan)[0]
    if next_item_id != completed["last_item"] + 1:
        raise ValueError("next phase does not immediately follow the completed phase")
    return {"next_item": next_item_id, "base": completed["tip"], "completed": completed}


def audit_two_phases(repo, first_plan, first_ledger, first_base, second_plan, second_ledger, tip=None):
    first = completed_phase(repo, first_plan, first_ledger, first_base, tip)
    try:
        second_ids = phase_numbers(second_plan)
        if second_ids[0] != first["last_item"] + 1:
            raise ValueError("phase plans are not adjacent")
        second = completed_phase(repo, second_plan, second_ledger, first["tip"], tip)
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        return {"verified": False, "phases": [first], "final_tip": first["tip"],
                "failed_phase": 2, "error": str(error)}
    return {"verified": True, "phases": [first, second], "final_tip": second["tip"]}


def next_item(repo, roadmap, ledger, base, tip=None):
    subjects = read_roadmap(roadmap)
    if not subjects:
        raise ValueError("roadmap has no items")
    if not read_ledger(ledger):
        revision = git(repo, "rev-parse", "--verify", base + "^{commit}")
        return {"next_item": min(subjects), "verified_tip": revision, "verified_count": 0}
    rows = audit(repo, roadmap, ledger, base, tip)
    verified = {int(row["item"]) for row in rows}
    return {
        "next_item": next((item for item in sorted(subjects) if item not in verified), None),
        "verified_tip": rows[-1]["revision"],
        "verified_count": len(rows),
    }


def preview_recovery(repo, roadmap, ledger, base, logs, evidence, tip=None):
    state = next_item(repo, roadmap, ledger, base, tip)
    item = state["next_item"]
    if item is None:
        raise ValueError("roadmap has no pending item")
    candidate = git(repo, "rev-parse", "--verify", (tip or "HEAD") + "^{commit}")
    subject = read_roadmap(roadmap)[item]
    if candidate == state["verified_tip"] or git(repo, "show", "-s", "--format=%s", candidate) != subject:
        raise ValueError(f"selected tip does not match pending roadmap item {item}")
    if subprocess.run(["git", "-C", str(repo), "merge-base", "--is-ancestor",
                       state["verified_tip"], candidate], capture_output=True).returncode:
        raise ValueError(f"candidate for item {item} does not follow the last receipt")
    candidates = git(repo, "log", "--format=%s", f"{state['verified_tip']}..{candidate}").splitlines()
    if candidates.count(subject) != 1:
        raise ValueError(f"ambiguous recovery for item {item}: multiple commits match its subject")
    saved = json.loads(evidence.read_text(encoding="utf-8"))
    if (not isinstance(saved, dict) or saved.get("item") != item
            or saved.get("revision") != candidate or saved.get("status") != "verified"):
        raise ValueError(f"verification evidence does not identify item {item} at {candidate}")
    paths = saved.get("paths")
    if not isinstance(paths, list) or any(not isinstance(path, str) for path in paths):
        raise ValueError(f"missing verification scope for item {item}")
    names = subprocess.check_output(
        ["git", "-C", str(repo), "diff-tree", "-m", "--no-commit-id", "--name-only", "-z",
         "--no-renames", "-r", candidate], text=True, stderr=subprocess.PIPE,
    )
    scope = set(names.split("\0")) - {""}
    if set(paths) != scope or len(paths) != len(scope):
        raise ValueError(f"verification scope does not match commit for item {item}")
    checks = saved.get("checks")
    if not isinstance(checks, str) or not checks.strip() or any(c in checks for c in "\t\r\n"):
        raise ValueError(f"invalid verification check summary for item {item}")
    row = {"item": str(item), "revision": candidate, "status": "verified",
           "checks": checks, "subject": subject}
    check_receipt_logs(logs, [row])
    return row


@contextmanager
def ledger_lock(ledger):
    lock_path = ledger.with_name(ledger.name + ".lock")
    with lock_path.open("a+b") as lock:
        if os.name == "nt":
            import msvcrt
            if os.fstat(lock.fileno()).st_size == 0:
                lock.write(bytes(1))
                lock.flush()
            lock.seek(0)
            msvcrt.locking(lock.fileno(), msvcrt.LK_LOCK, 1)
        else:
            import fcntl
            fcntl.flock(lock.fileno(), fcntl.LOCK_EX)
        yield


def write_receipt(ledger, row):
    prefix = ledger.read_bytes()
    columns = ("item", "revision", "status", "checks", "subject")
    receipt = ("\t".join(row[column] for column in columns) + "\n").encode("utf-8")
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(dir=ledger.parent, prefix=f".{ledger.name}.", delete=False) as output:
            temporary = Path(output.name)
            os.chmod(temporary, stat.S_IMODE(ledger.stat().st_mode))
            output.write(prefix)
            if not prefix.endswith(b"\n"):
                output.write(b"\n")
            output.write(receipt)
            output.flush()
            os.fsync(output.fileno())
        os.replace(temporary, ledger)
        temporary = None
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def recover_append(repo, roadmap, ledger, base, logs, evidence, expected_tip, tip=None):
    ledger = ledger.resolve()
    with ledger_lock(ledger):
        rows = read_ledger(ledger)
        if not rows or rows[-1]["revision"] != expected_tip:
            raise ValueError("verified receipt tip changed; inspect the ledger before retrying")
        row = preview_recovery(repo, roadmap, ledger, base, logs, evidence, tip)
        write_receipt(ledger, row)
        return row


def _relative_file(root, relative):
    candidate = PurePosixPath(relative)
    if candidate.is_absolute() or ".." in candidate.parts or not candidate.parts:
        raise ValueError(f"unsafe relative path: {relative}")
    root = Path(root).resolve()
    path = (root / Path(*candidate.parts)).resolve()
    if not path.is_relative_to(root):
        raise ValueError(f"path escapes index directory: {relative}")
    return path


def export_index(repo, roadmap, ledger, base, destination, tip=None, logs=None):
    rows = audit(repo, roadmap, ledger, base, tip)
    if logs is not None:
        check_receipt_logs(logs, rows)
    destination = Path(destination).resolve()
    if destination.exists():
        raise ValueError("index destination already exists")
    destination.mkdir(parents=True)
    receipt_dir = destination / "receipts"
    receipt_dir.mkdir()
    receipt_records = []
    for row in rows:
        relative = f"receipts/item-{int(row['item'])}.json"
        payload = (json.dumps(row, sort_keys=True, indent=2) + "\n").encode("utf-8")
        target = _relative_file(destination, relative)
        target.write_bytes(payload)
        record = {"item": int(row["item"]), "path": relative,
                  "sha256": hashlib.sha256(payload).hexdigest()}
        if logs is not None:
            name = f"etchline-roadmap-{record['item']}.log"
            log_bytes = (logs / name).read_bytes()
            log_relative = f"checks/item-{record['item']}/{name}"
            log_target = _relative_file(destination, log_relative)
            log_target.parent.mkdir(parents=True)
            log_target.write_bytes(log_bytes)
            record["log"] = {"path": log_relative, "sha256": hashlib.sha256(log_bytes).hexdigest()}
        receipt_records.append(record)
    plan_path = "roadmap.md"
    plan_bytes = Path(roadmap).read_bytes()
    (destination / plan_path).write_bytes(plan_bytes)
    index = {"schema_version": 1, "base": git(repo, "rev-parse", "--verify", base + "^{commit}"),
             "plan": {"path": plan_path, "sha256": hashlib.sha256(plan_bytes).hexdigest()},
             "receipt_count": len(rows), "receipts": receipt_records}
    (destination / "index.json").write_text(json.dumps(index, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    verify_index(destination / "index.json")
    return index


def verify_index(index_path):
    index_path = Path(index_path).resolve()
    index = json.loads(index_path.read_text(encoding="utf-8"))
    if not isinstance(index, dict) or type(index.get("schema_version")) is not int:
        raise ValueError("invalid roadmap index schema version")
    version = index["schema_version"]
    if version != 1:
        raise ValueError(f"unsupported roadmap index schema version {version}")
    if not isinstance(index.get("receipts"), list):
        raise ValueError("invalid roadmap index receipt list")
    if index.get("receipt_count") != len(index["receipts"]):
        raise ValueError("roadmap index receipt count mismatch")
    seen = set()
    for record in index["receipts"]:
        item = record.get("item")
        if item in seen:
            raise ValueError(f"duplicate index receipt ID {item}")
        seen.add(item)
        path = _relative_file(index_path.parent, record.get("path", ""))
        if not path.is_file():
            raise ValueError(f"receipt is missing for item {item}")
        payload = path.read_bytes()
        if hashlib.sha256(payload).hexdigest() != record.get("sha256"):
            raise ValueError(f"receipt checksum mismatch for item {item} at {record['path']}")
        receipt = json.loads(payload)
        if str(receipt.get("item")) != str(item):
            raise ValueError(f"receipt ID mismatch for item {item}")
        if "log" in record:
            log = record["log"]
            if not isinstance(log, dict) or not isinstance(log.get("path"), str):
                raise ValueError(f"invalid portable log record for item {item}")
            log_file = _relative_file(index_path.parent, log["path"])
            if not log_file.is_file():
                raise ValueError(f"verification log is missing for item {item}: {log['path']}")
            if hashlib.sha256(log_file.read_bytes()).hexdigest() != log.get("sha256"):
                raise ValueError(f"verification log checksum mismatch for item {item}: {log['path']}")
    if "plan" in index:
        plan = index["plan"]
        if not isinstance(plan, dict) or not isinstance(plan.get("path"), str):
            raise ValueError("invalid archived roadmap plan record")
        plan_file = _relative_file(index_path.parent, plan["path"])
        if not plan_file.is_file():
            raise ValueError("archived roadmap plan is missing")
        if hashlib.sha256(plan_file.read_bytes()).hexdigest() != plan.get("sha256"):
            raise ValueError("archived roadmap plan checksum mismatch")
        plan_ids = sorted(read_roadmap(plan_file))
        receipt_ids = [record["item"] for record in index["receipts"]]
        if not plan_ids or receipt_ids != plan_ids[:len(receipt_ids)]:
            raise ValueError("archived roadmap plan does not match the verified receipt prefix")
    return {"verified": True, "receipts": len(seen)}


def preview_test(item, selector, paths, integration_test=None):
    if item < 1 or not selector.strip() or selector.startswith("-") or "\0" in selector:
        raise ValueError("supply a positive item ID and a test name")
    for name in paths:
        path = PurePosixPath(name)
        if not path.parts or path.is_absolute() or ".." in path.parts:
            raise ValueError(f"scope path must be relative to the repository: {name!r}")
    target = ["--lib"] if integration_test is None else ["--test", integration_test]
    return {"item": item, "scope": list(dict.fromkeys(paths)),
            "argv": ["cargo", "test", "--locked", "--offline", *target, selector]}


def order_evidence_events(records):
    if not isinstance(records, list):
        raise ValueError("evidence events must be a JSON array")
    ordered = []
    for row in records:
        if (not isinstance(row, dict) or type(row.get("item")) is not int
                or not all(isinstance(row.get(key), str) and row[key]
                           for key in ("timestamp", "kind", "evidence"))):
            raise ValueError("an event needs timestamp, item, kind and evidence fields")
        stamp = datetime.fromisoformat(row["timestamp"])
        if stamp.utcoffset() is None:
            raise ValueError("event timestamps require a UTC offset")
        ordered.append({**row, "timestamp": stamp.astimezone(UTC).isoformat().replace("+00:00", "Z")})
    return sorted(ordered, key=lambda event: (
        datetime.fromisoformat(event["timestamp"]), event["item"], event["kind"], event["evidence"],
        json.dumps(event, sort_keys=True),
    ))


def rust_test_counts(paths):
    counts = {"passed": 0, "failed": 0, "ignored": 0}
    found = False
    pattern = re.compile(
        r"(?m)^test result: (?:ok|FAILED)\. ([0-9]+) passed; ([0-9]+) failed; ([0-9]+) ignored;"
    )
    for path in paths:
        for match in pattern.finditer(path.read_text(encoding="utf-8")):
            found = True
            for key, value in zip(counts, match.groups(), strict=True):
                counts[key] += int(value)
    if not found:
        raise ValueError("no finished Rust test result in the supplied logs")
    return counts


def summarize_checks(records):
    executed = [row for row in records if not row.get("skipped")]
    return {"skipped": len(records) - len(executed), "executed": len(executed),
            "passed": sum(row["passed"] is True for row in executed)}


def run_checks(repo, item, evidence, checks, summarize=False):
    if item < 1 or not checks:
        raise ValueError("checks require a positive item ID and at least one named command")
    for check in checks:
        if not isinstance(check, dict):
            raise ValueError("each check must be an object with a name and argv")
        if "skip_reason" in check:
            reason = check["skip_reason"]
            if not isinstance(reason, str) or not reason.strip():
                raise ValueError("a skipped check requires a reason")
        name, argv = check.get("name"), check.get("argv")
        if (not isinstance(name, str) or not name.strip() or not isinstance(argv, list)
                or not argv or not all(isinstance(arg, str) and "\0" not in arg for arg in argv)):
            raise ValueError("each check needs a name and a nonempty string argv")
    records = []
    with evidence.open("x", encoding="utf-8") as stream:
        for check in checks:
            argv = check["argv"]
            record = {"name": check["name"], "argv": argv}
            if "skip_reason" in check:
                record.update({"skipped": True, "skip_reason": check["skip_reason"], "passed": None})
            else:
                try:
                    outcome = subprocess.run(argv, cwd=repo, check=False, stdout=sys.stderr)
                    record.update({"exit_code": outcome.returncode, "passed": outcome.returncode == 0})
                except OSError as error:
                    record.update({"error": str(error), "passed": False})
            records.append(record)
        summary = summarize_checks(records)
        report = {"item": item, "checks": records,
                  "passed": summary["executed"] > 0 and summary["passed"] == summary["executed"]}
        if summarize:
            report["summary"] = summary
        json.dump(report, stream, ensure_ascii=False, indent=2)
        stream.write("\n")
    return report


def rust_host_target():
    output = subprocess.check_output(["rustc", "-vV"], text=True, stderr=subprocess.PIPE)
    for line in output.splitlines():
        if line.startswith("host: "):
            target = line.removeprefix("host: ").strip()
            if target:
                return target
    raise ValueError("rustc -vV did not report a host target")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    audit_parser = sub.add_parser("audit", help="validate TSV results against roadmap and Git")
    audit_parser.add_argument("--rust-host", action="store_true",
                              help="include the local Rust compiler host target in audit evidence")
    audit_parser.add_argument("--rust-result", type=Path, action="append",
                              help="count Rust passed, failed and ignored outcomes from this log")
    audit_parser.add_argument("--require-head", action="store_true", help="require HEAD to match the last receipt")
    audit_parser.add_argument("--logs", type=Path, help="check receipt logs in this directory")
    audit_parser.add_argument("--summary", action="store_true", help="include planned, verified and pending counts")
    recovery_parser = sub.add_parser("recover-preview", help="preview a missing receipt from local evidence")
    recovery_parser.add_argument("--evidence", type=Path, required=True)
    recovery_parser.add_argument("--logs", type=Path, required=True)
    append_parser = sub.add_parser("recover-append", help="append one verified receipt if the ledger tip still matches")
    append_parser.add_argument("--evidence", type=Path, required=True)
    append_parser.add_argument("--logs", type=Path, required=True)
    append_parser.add_argument("--expected-tip", required=True)
    phases_parser = sub.add_parser("audit-phases", help="audit two adjacent completed phases")
    phases_parser.add_argument("--repo", type=Path, default=Path("."))
    phases_parser.add_argument("--first-plan", type=Path, required=True)
    phases_parser.add_argument("--first-ledger", type=Path, required=True)
    phases_parser.add_argument("--base", required=True)
    phases_parser.add_argument("--second-plan", type=Path, required=True)
    phases_parser.add_argument("--second-ledger", type=Path, required=True)
    phases_parser.add_argument("--tip")
    phase_parser = sub.add_parser("next-phase", help="preview the first item of an adjacent plan")
    phase_parser.add_argument("--repo", type=Path, default=Path("."))
    phase_parser.add_argument("--roadmap", type=Path, required=True)
    phase_parser.add_argument("--ledger", type=Path, required=True)
    phase_parser.add_argument("--base", required=True)
    phase_parser.add_argument("--following-plan", type=Path, required=True)
    status_parser = sub.add_parser("status", help="report pending item and local verification outcomes")
    status_parser.add_argument("--checks-dir", type=Path, required=True)
    next_parser = sub.add_parser("next", help="print the first pending item without changing the ledger")
    export_parser = sub.add_parser("export", help="write a portable index and receipt copies")
    checks_parser = sub.add_parser("check", help="execute named local argv checks into a fresh receipt record")
    checks_parser.add_argument("--repo", type=Path, default=Path("."))
    checks_parser.add_argument("--item", type=int, required=True)
    checks_parser.add_argument("--evidence", type=Path, required=True)
    checks_parser.add_argument("--summary", action="store_true", help="show skipped and executed counts")
    checks_parser.add_argument("--check", action="append", required=True,
                               help="JSON object with name and argv")
    preview_parser = sub.add_parser("preview-test", help="print the item scope and Cargo argv without running it")
    preview_parser.add_argument("--item", type=int, required=True)
    preview_parser.add_argument("--selector", required=True)
    preview_parser.add_argument("--path", action="append", required=True)
    target = preview_parser.add_mutually_exclusive_group(required=True)
    target.add_argument("--lib", action="store_true")
    target.add_argument("--test")
    events_parser = sub.add_parser("events", help="normalize evidence timestamps and event order")
    events_parser.add_argument("input", type=Path)
    scope_parser = sub.add_parser("scope", help="check the caller’s declared item paths")
    scope_parser.add_argument("--repo", type=Path, default=Path("."))
    scope_parser.add_argument("--path", action="append", required=True)
    verify_parser = sub.add_parser("verify", help="recheck an exported index after relocation")
    for command_parser in (audit_parser, next_parser, status_parser, recovery_parser, append_parser, export_parser):
        command_parser.add_argument("--repo", type=Path, default=Path("."))
        command_parser.add_argument("--roadmap", type=Path, default=Path("docs/roadmap-1001-2000.md"))
        command_parser.add_argument("--ledger", type=Path, required=True)
        command_parser.add_argument("--tip", help="reject receipts outside this commit’s history")
        base_options = command_parser.add_mutually_exclusive_group(required=True)
        base_options.add_argument("--base", help="commit before first receipt")
        base_options.add_argument("--previous-ledger", type=Path, help="audited preceding phase receipt TSV")
    export_parser.add_argument("--logs", type=Path, help="include verified logs in the portable index")
    export_parser.add_argument("--output", type=Path, required=True)
    verify_parser.add_argument("index", type=Path)
    args = parser.parse_args()
    try:
        if args.command in {"audit", "next", "status", "recover-preview", "recover-append", "export"} and args.previous_ledger is not None:
            subjects = read_roadmap(args.roadmap)
            if not subjects:
                raise ValueError("roadmap has no items")
            args.base = preceding_phase_base(args.previous_ledger, min(subjects))
        if args.command == "preview-test":
            result = preview_test(args.item, args.selector, args.path, args.test)
        elif args.command == "events":
            result = order_evidence_events(json.loads(args.input.read_text(encoding="utf-8")))
        elif args.command == "check":
            result = run_checks(args.repo, args.item, args.evidence, [json.loads(raw) for raw in args.check],
                                summarize=args.summary)
        elif args.command == "scope":
            result = scoped_changes(args.repo, args.path)
        elif args.command == "audit":
            rows = audit(args.repo, args.roadmap, args.ledger, args.base, args.tip)
            result = {"verified": True, "receipts": len(rows)}
            if args.require_head:
                require_receipt_tip(args.repo, rows)
            if args.logs is not None:
                check_receipt_logs(args.logs, rows)
            if args.rust_host:
                result["rust_host"] = rust_host_target()
            if args.rust_result:
                result["rust_tests"] = rust_test_counts(args.rust_result)
            if args.summary:
                result.update(audit_counts(args.roadmap, rows))
        elif args.command == "audit-phases":
            result = audit_two_phases(args.repo, args.first_plan, args.first_ledger, args.base,
                                      args.second_plan, args.second_ledger, args.tip)
        elif args.command == "next-phase":
            result = next_phase(args.repo, args.roadmap, args.ledger, args.base, args.following_plan)
        elif args.command == "status":
            result = status_report(args.repo, args.roadmap, args.ledger, args.base,
                                   args.checks_dir, args.tip)
        elif args.command == "next":
            result = next_item(args.repo, args.roadmap, args.ledger, args.base, args.tip)
        elif args.command == "recover-preview":
            result = preview_recovery(args.repo, args.roadmap, args.ledger, args.base,
                                      args.logs, args.evidence, args.tip)
        elif args.command == "recover-append":
            result = recover_append(args.repo, args.roadmap, args.ledger, args.base,
                                    args.logs, args.evidence, args.expected_tip, args.tip)
        elif args.command == "export":
            export_index(args.repo, args.roadmap, args.ledger, args.base, args.output, args.tip, args.logs)
            result = verify_index(args.output / "index.json")
        else:
            result = verify_index(args.index)
    except (ValueError, OSError, subprocess.CalledProcessError, json.JSONDecodeError) as exc:
        parser.error(str(exc))
    if ((args.command == "check" and not result["passed"])
            or (args.command == "audit-phases" and not result["verified"])):
        print(json.dumps(result, sort_keys=True))
        parser.exit(1)
    print(json.dumps(result, sort_keys=True))


if __name__ == "__main__":
    main()
