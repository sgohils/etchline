"""Validate and resolve a versioned local release candidate evidence manifest."""

import argparse
import hashlib
import json
from pathlib import Path


SCHEMA_VERSION = 1


def resolve(manifest_path):
    manifest_path = Path(manifest_path).resolve()
    data = json.loads(manifest_path.read_text(encoding="utf-8"))
    if data.get("schema_version") != SCHEMA_VERSION:
        raise ValueError("unsupported release evidence schema_version")
    candidate = data.get("candidate")
    evidence = data.get("evidence")
    if not isinstance(candidate, str) or not candidate.strip() or not isinstance(evidence, list):
        raise ValueError("candidate and evidence array are required")
    resolved = []
    roles = set()
    for record in evidence:
        role, kind, relative = record.get("role"), record.get("kind"), record.get("path")
        if not isinstance(role, str) or not role or role in roles:
            raise ValueError("evidence roles must be nonempty and unique")
        if kind not in {"artifact", "log"} or not isinstance(relative, str):
            raise ValueError(f"invalid kind or path for evidence role {role}")
        path = (manifest_path.parent / relative).resolve()
        if not path.is_relative_to(manifest_path.parent):
            raise ValueError(f"evidence path escapes manifest directory: {role}")
        payload = path.read_bytes()
        digest = hashlib.sha256(payload).hexdigest()
        expected = record.get("sha256")
        if expected is not None and expected != digest:
            raise ValueError(f"SHA-256 mismatch for evidence role {role}")
        roles.add(role)
        resolved.append({"role": role, "kind": kind, "path": str(path), "sha256": digest, "bytes": len(payload)})
    if not any(item["kind"] == "artifact" for item in resolved):
        raise ValueError("at least one artifact evidence role is required")
    if not any(item["kind"] == "log" for item in resolved):
        raise ValueError("at least one log evidence role is required")
    by_role = {item["role"]: item for item in resolved}
    targets = []
    seen_targets = set()
    for target in data.get("targets", []):
        name, status = target.get("target"), target.get("status")
        if not isinstance(name, str) or not name or name in seen_targets:
            raise ValueError("target names must be nonempty and unique")
        if status == "available":
            if target.get("runner_target") != name:
                raise ValueError(f"available target {name} is missing matching native runner evidence")
            artifact = by_role.get(target.get("artifact_role"))
            log = by_role.get(target.get("log_role"))
            if not artifact or artifact["kind"] != "artifact" or not log or log["kind"] != "log":
                raise ValueError(f"available target {name} needs artifact and log evidence roles")
            outcome = {"target": name, "status": status, "runner_target": name,
                       "artifact_role": artifact["role"], "log_role": log["role"]}
            executable_role = target.get("executable_role")
            if executable_role is not None:
                executable = by_role.get(executable_role)
                if not executable or executable["kind"] != "artifact":
                    raise ValueError(f"available target {name} has no executable artifact role")
                if target.get("smoke_executable_sha256") != executable["sha256"]:
                    raise ValueError(f"smoke executable digest does not match package for target {name}")
                outcome["executable_role"] = executable_role
                outcome["smoke_executable_sha256"] = executable["sha256"]
            targets.append(outcome)
        elif status == "pending" and isinstance(target.get("reason"), str) and target["reason"].strip():
            targets.append({"target": name, "status": status, "reason": target["reason"]})
        else:
            raise ValueError(f"invalid target outcome for {name}")
        seen_targets.add(name)
    fixtures = []
    for fixture in data.get("fixtures", []):
        name, relative, command = fixture.get("name"), fixture.get("path"), fixture.get("generation_command")
        if not isinstance(name, str) or not name or not isinstance(relative, str):
            raise ValueError("fixture provenance requires a name and relative path")
        if not isinstance(command, str) or not command.strip():
            raise ValueError(f"fixture {name} needs a generation command")
        path = (manifest_path.parent / relative).resolve()
        if not path.is_relative_to(manifest_path.parent):
            raise ValueError(f"fixture path escapes manifest directory: {name}")
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        if fixture.get("sha256") != digest:
            raise ValueError(f"fixture SHA-256 mismatch for {name}")
        fixtures.append({"name": name, "path": str(path), "sha256": digest, "generation_command": command})
    checks = []
    seen_checks = set()
    for check in data.get("checks", []):
        name, status = check.get("name"), check.get("status")
        if not isinstance(name, str) or not name or name in seen_checks:
            raise ValueError("check names must be nonempty and unique")
        if status == "skipped" and isinstance(check.get("reason"), str) and check["reason"].strip():
            checks.append({"name": name, "status": status, "reason": check["reason"]})
        elif status in {"passed", "failed"}:
            log = by_role.get(check.get("log_role"))
            if not log or log["kind"] != "log":
                raise ValueError(f"attempted check {name} needs a log evidence role")
            checks.append({"name": name, "status": status, "log_role": log["role"]})
        else:
            raise ValueError(f"invalid check status for {name}")
        seen_checks.add(name)
    return {"schema_version": SCHEMA_VERSION, "candidate": candidate, "targets": targets, "evidence": resolved, "fixtures": fixtures, "checks": checks}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    args = parser.parse_args()
    print(json.dumps(resolve(args.manifest), indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
