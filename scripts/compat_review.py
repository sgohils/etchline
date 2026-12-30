#!/usr/bin/env python3
"""Inspect consumer compatibility and migration evidence from local JSON inputs."""

import argparse
import hashlib
import json


def version(value):
    pieces = value.split(".")
    if len(pieces) != 2 or not all(piece.isascii() and piece.isdecimal() for piece in pieces):
        raise ValueError(f"expected major.minor version: {value!r}")
    return tuple(map(int,pieces))


def protocol_negotiation(document, source, output):
    client = document["client"]
    server = document["server"]
    common = set(client["protocols"]) & set(server["protocols"])
    if not common:
        return {"error":"protocol_mismatch"}, 1
    negotiated = max(common,key=version)
    extensions = sorted(name for name, enabled in client["extensions"].items()
                        if enabled is True and server["extensions"].get(name) is True)
    return {"protocol":negotiated,"client_version":client["version"],"server_version":server["version"],
            "extensions":extensions}, 0


def legacy_errors(document, source, output):
    stable = {1001: "invalid_input",1002: "not_found"}
    codes = document["legacy_codes"]
    if any(type(code) is not int for code in codes):
        raise ValueError("legacy error codes must be integers")
    return {"errors":[{"legacy_code":code,"stable_code":stable.get(code,"unknown_legacy_error")}
                      for code in codes]},0


def validate_protocol(operations):
    seen = set()
    duplicates = set()
    for operation in operations:
        name = operation["name"]
        if not isinstance(name,str) or not name:
            raise ValueError("protocol operation names are required")
        if name in seen:
            duplicates.add(name)
        seen.add(name)
        version(operation["request_schema"])
        version(operation["response_schema"])
    if duplicates:
        raise ValueError("duplicate protocol operations: " + ", ".join(sorted(duplicates)))


def protocol_inventory(document, source, output):
    operations = document["operations"]
    validate_protocol(operations)
    return {"operations":operations,"count":len(operations)},0


def operation_retirement(document, source, output):
    operations = document["operations"]
    validate_protocol(operations)
    request = document["retirements"]
    name = request["missing_operation"]
    if not any(row["name"] == name for row in operations):
        raise ValueError(f"missing previous operation {name!r}")
    consumer = version(request["consumer_version"])
    outcomes = [
        {"operation":name,"consumer_version":request["consumer_version"],"declared_removal":declared,
         "passed":version(declared)<=consumer}
        for declared in request["declared_removal_versions"]
    ]
    return {"outcomes":outcomes}, 0 if all(row["passed"] for row in outcomes) else 1


def portable_path(value):
    from pathlib import PurePosixPath

    invalid_characters = {chr(92), ":", "?", "*", "<", ">", chr(34), "|"}
    if not isinstance(value,str) or not value or len(value)>512 or any(
        char in invalid_characters or ord(char)<32 for char in value
    ):
        raise ValueError(f"invalid relative member path: {value!r}")
    path = PurePosixPath(value)
    if path.is_absolute() or any(not part or part in {".",".."} or part.endswith(("."," "))
                               for part in value.split("/")):
        raise ValueError(f"invalid relative member path: {value!r}")
    return path


def validated_manifest(document):
    members = document["members"]
    names = set()
    if not 1<=len(members)<=4096:
        raise ValueError("manifest needs 1 to 4096 members")
    for member in members:
        path = portable_path(member["path"])
        key = path.as_posix().casefold()
        if key in names:
            raise ValueError(f"duplicate package member: {path}")
        names.add(key)
        digest = member["sha256"]
        if not isinstance(digest,str) or len(digest)!=64 or any(char not in "0123456789abcdef" for char in digest):
            raise ValueError(f"invalid member SHA-256: {path}")
    return members


def portable_manifest(document, source, output):
    members = validated_manifest(document)
    return {"count":len(members),"members":members},0


def member_digest(root, relative):
    target = root / portable_path(relative)
    if target.is_symlink() or not target.resolve().is_relative_to(root) or not target.is_file():
        raise ValueError(f"artifact_missing: {relative}")
    with target.open("rb") as stream:
        return hashlib.file_digest(stream,"sha256").hexdigest()


def verify_package(document, source, output):
    members = validated_manifest(document)
    actual = []
    for member in members:
        observed = member_digest(source.parent,member["path"])
        actual.append(member | {"observed_sha256":observed,"matches":observed==member["sha256"]})
    return {"members":actual,"count":len(actual)},0 if all(row["matches"] for row in actual) else 1


def checked_archive_paths(names):
    paths = []
    errors = []
    seen = set()
    for name in names:
        try:
            path = portable_path(name)
            key = path.as_posix().casefold()
            if key in seen:
                raise ValueError(f"duplicate archive member: {name}")
            seen.add(key)
            paths.append(path.as_posix())
        except ValueError as error:
            errors.append({"name":name,"diagnostic":str(error)})
    return {"members":paths if not errors else [],"rejected":errors}


def check_archive_names(document, source, output):
    result = checked_archive_paths(document["member_names"])
    return result,1 if result["rejected"] else 0


def archive_inventory(document, source, output):
    from zipfile import ZipFile, is_zipfile

    path = source.parent / portable_path(document["archive"])
    if not path.resolve().is_relative_to(source.parent) or not is_zipfile(path):
        raise ValueError("expected an ordinary local ZIP file")
    with ZipFile(path) as archive:
        result = checked_archive_paths(member.filename for member in archive.infolist())
    return result,1 if result["rejected"] else 0


def publish_json(destination, data):
    import os
    from pathlib import Path
    import tempfile

    root = destination.parent
    with tempfile.NamedTemporaryFile(dir=root,prefix=".compat-",delete=False) as stream:
        pending = Path(stream.name)
        try:
            stream.write((json.dumps(data,ensure_ascii=False,sort_keys=True,indent=2)+"\n").encode())
            stream.flush()
            os.fsync(stream.fileno())
            stream.close()
            os.replace(pending,destination)
        finally:
            pending.unlink(missing_ok=True)


def write_index(document, source, output):
    if output is None:
        raise ValueError("index publication requires --output")
    rows = document["records"]
    if document["version"]!=1:
        raise ValueError("expected index format 1")
    ids = {row["id"] for row in rows}
    if len(ids) != len(rows) or any(not row["revision"] for row in rows):
        raise ValueError("index records need unique IDs and revision links")
    if output.resolve()==source:
        raise ValueError("index publication requires a different destination")
    data = {"version":2,"records":rows}
    publish_json(output,data)
    return {"published":len(rows),"version":2},0


def legacy_label(document, source, output):
    warnings = []
    if "display_name" in document:
        label = document["display_name"]
        if "name" in document and document["name"] != label:
            return {"error":"alias_conflict","fields":{"name":document["name"],"display_name":label}},1
        warnings.append({"code":"deprecated_field","field":"display_name","replacement":"label"})
    else:
        label = document.get("label",document.get("name"))
    if not isinstance(label,str) or not label:
        raise ValueError("label must be a nonempty string")
    return {"label":label,"warnings":warnings},0


def decisions(document, source, output):
    from datetime import datetime

    rows = document["decisions"]
    seen = set()
    for row in rows:
        actor, timestamp, choice, path = (row[field] for field in ("actor","timestamp","choice","path"))
        if not actor.strip() or not path.startswith("/") or path in seen:
            raise ValueError(f"invalid or repeated migration decision path {path!r}")
        seen.add(path)
        instant = datetime.fromisoformat(timestamp.replace("Z","+00:00"))
        if instant.tzinfo is None or choice not in {"preserve","transform","approve_loss"}:
            raise ValueError(f"invalid decision time or choice at {path}")
    return {"decision_count":len(rows),"decisions":rows},0


def approve_losses(document, source, output):
    from compat_qualification import convert_v1_document

    converted, losses = convert_v1_document(document["document"])
    paths = {loss["path"] for loss in losses}
    approvals = document["approved_loss_paths"]
    if len(set(approvals)) != len(approvals) or set(approvals)-paths:
        raise ValueError("invalid or duplicate loss approvals")
    missing = sorted(paths-set(approvals))
    result = {"required_count":len(paths),"approved_count":len(approvals),"unapproved_paths":missing}
    if missing:
        return result | {"accepted":False},1
    if output is not None:
        if output.resolve()==source:
            raise ValueError("migration publication requires a different destination")
        publish_json(output,converted)
    return result | {"accepted":True},0


def profile_inventory(document, source, output):
    rows = []
    for name, features in document["profiles"].items():
        if not isinstance(features,list) or len(set(features))!=len(features) or any(not item for item in features):
            raise ValueError(f"profile {name!r} requires unique feature names")
        rows.append({"profile_id":name,"features":features,"feature_count":len(features)})
    return {"profiles":sorted(rows,key=lambda row:row["profile_id"])},0


def profile_resolution(document, source, output):
    candidates = sorted(set(document["versions"]),key=version,reverse=True)
    choices = {
        name:next((entry for entry in candidates if version(entry)[0] in majors),None)
        for name,majors in document["consumers"].items()
    }
    return {"selected":choices},0 if all(choices.values()) else 1


def apply_record_steps(records, steps):
    result = {row["id"]:dict(row) for row in records}
    if len(result) != len(records):
        raise ValueError("duplicate migration record ID")
    completed = []
    for step in steps:
        if step["id"] in completed:
            raise ValueError("duplicate migration step ID")
        result[step["record_id"]]["value"] = step["value"]
        completed.append(step["id"])
    return list(result.values()),completed


def rollback(document, source, output):
    from pathlib import Path
    from tempfile import TemporaryDirectory
    from shutil import copyfile

    initial = document["original_json"].encode()
    original_records = json.loads(initial)
    changed, completed = apply_record_steps(original_records,document["steps"])
    if changed == original_records:
        raise ValueError("rollback fixture requires changed records")
    with TemporaryDirectory(prefix="etchline-compat-rollback-") as work:
        current = Path(work)/"project.json"
        checkpoint = Path(work)/"checkpoint.json"
        current.write_bytes(initial)
        copyfile(current,checkpoint)
        publish_json(current,changed)
        converted = current.read_bytes()
        checkpoint.replace(current)
        restored = current.read_bytes()
    restored_records = json.loads(restored)
    original_by_id = {row["id"]:row for row in original_records}
    restored_by_id = {row["id"]:row for row in restored_records}
    residual = sum(original_by_id.get(name)!=restored_by_id.get(name)
                   for name in original_by_id.keys() | restored_by_id.keys())
    return {"byte_identical":initial==restored,"residual_changes":residual,
            "initial_sha256":hashlib.sha256(initial).hexdigest(),
            "changed_sha256":hashlib.sha256(converted).hexdigest(),
            "restored_sha256":hashlib.sha256(restored).hexdigest(),
            "original_records":original_records,"restored_records":json.loads(restored),
            "completed_steps":completed},0 if initial==restored and residual==0 else 1


def resume_migration(document, source, output):
    if output is None or output.resolve()==source:
        raise ValueError("migration requires a distinct checkpoint output")
    initial = document["records"]
    steps = document["steps"]
    source_digest = hashlib.sha256(source.read_bytes()).hexdigest()
    if output.exists():
        checkpoint = json.loads(output.read_text(encoding="utf-8"))
        completed = checkpoint["completed_steps"]
        if checkpoint["input_sha256"]!=source_digest or len(completed)>len(steps):
            raise ValueError("migration checkpoint source identity changed")
        records, origin = apply_record_steps(initial,steps[:len(completed)])
        if origin!=completed or records!=checkpoint["records"]:
            raise ValueError("migration checkpoint does not match completed prefix")
        tail_records, tail_steps = apply_record_steps(records,steps[len(completed):])
        state = {"completed_steps":completed+tail_steps,"records":tail_records,"input_sha256":source_digest}
        if tail_steps:
            publish_json(output,state)
        return state | {"resumed_from":completed,"applied_steps":tail_steps,"status":"complete"},0
    count = document["stop_after"]
    if type(count) is not int or not 0<=count<len(steps):
        raise ValueError("invalid migration interruption point")
    records, completed = apply_record_steps(initial,steps[:count])
    state = {"completed_steps":completed,"records":records,"input_sha256":source_digest}
    publish_json(output,state)
    return state | {"status":"interrupted","applied_steps":completed},1


def gate_summary(document, source, output):
    checks = document["checks"]
    ids = {row["id"] for row in checks}
    if not checks or len(ids)!=len(checks) or any(type(row["passed"]) is not bool for row in checks):
        raise ValueError("compatibility gate needs unique checks with boolean results")
    failed = [row["id"] for row in checks if not row["passed"]]
    return {"passed":len(checks)-len(failed),"failed":len(failed),
            "failed_check_ids":failed,"total":len(checks)},1 if failed else 0


def evidence_revision(document, source, output):
    actual = document["evidence_revision"]
    expected = document["candidate_revision"]
    if not isinstance(actual,str) or not actual or not isinstance(expected,str) or not expected:
        raise ValueError("evidence and candidate revisions are required")
    report = {"evidence_revision":actual,"candidate_revision":expected,"matches":actual==expected}
    if actual!=expected:
        return report | {"error":"revision_mismatch"},1
    return report,0


def verify_evidence(document, source, output):
    binding, status = evidence_revision(document,source,output)
    if status:
        return binding,status
    report, status = verify_package(document,source,output)
    return binding | report,status


def read_legacy(document, source, output):
    if document["version"]!=1:
        raise ValueError("legacy reader requires document version 1")
    supported = {"placement","footprint","pad","net","track","via","outline","annotation"}
    records = []
    diagnostics = []
    for row in document["records"]:
        if row["kind"] in supported:
            records.append(row)
        else:
            diagnostics.append({"record_id":row["id"],"kind":row["kind"],"code":"unsupported_construct"})
    return {"records":records,"diagnostics":diagnostics,
            "record_count":len(records),"diagnostic_count":len(diagnostics)},0


def upgrade_document(document, source, output):
    from compat_qualification import broken_history, convert_v1_document, migrate_document

    if output is None or output.resolve()==source:
        raise ValueError("upgrade requires a distinct --output destination")
    history = broken_history(document)
    if not history["valid"]:
        return history | {"error":"broken_ancestry"},1
    migrated, changes = migrate_document(document)
    if document["format_version"]==1:
        _, losses = convert_v1_document(document)
        if losses:
            return {"error":"unapproved_losses","losses":losses},1
    publish_json(output,migrated)
    return {"format_version":migrated["format_version"],"revision_ids":history["record_ids"],
            "transformation_count":len(changes),"unapproved_losses":0},0


OPERATIONS = {
    "upgrade": upgrade_document,
    "legacy-records": read_legacy,
    "verify-evidence": verify_evidence,
    "evidence-revision": evidence_revision,
    "gate": gate_summary,
    "resume": resume_migration,
    "rollback": rollback,
    "profile-resolution": profile_resolution,
    "profiles": profile_inventory,
    "approve-losses": approve_losses,
    "decisions": decisions,
    "legacy-label": legacy_label,
    "write-index": write_index,
    "archive-inventory": archive_inventory,
    "archive-names": check_archive_names,
    "verify-package": verify_package,
    "package-manifest": portable_manifest,
    "retirement": operation_retirement,
    "inventory": protocol_inventory,
    "legacy-errors": legacy_errors,
    "negotiate": protocol_negotiation,
}


def main():
    from pathlib import Path

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation",choices=OPERATIONS)
    parser.add_argument("input",type=Path)
    parser.add_argument("--output",type=Path)
    args = parser.parse_args()
    try:
        source = args.input.resolve()
        document = json.loads(source.read_text(encoding="utf-8"))
        result, status = OPERATIONS[args.operation](document,source,args.output)
    except (OSError,TypeError,KeyError,ValueError) as error:
        result, status = {"error":str(error)},1
    print(json.dumps(result,ensure_ascii=False,sort_keys=True))
    return status


if __name__ == "__main__":
    raise SystemExit(main())
