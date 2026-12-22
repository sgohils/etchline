"""Create and verify an offline, self-contained local release acceptance index."""

import argparse
import hashlib
import json
from pathlib import Path
import shutil

from release_evidence import resolve


def build(manifests, destination):
    destination = Path(destination)
    if destination.exists():
        raise ValueError("release index destination already exists")
    destination.mkdir(parents=True)
    candidates = []
    for manifest_path in manifests:
        result = resolve(manifest_path)
        candidate_dir = destination / "evidence" / result["candidate"]
        candidate_dir.mkdir(parents=True)
        linked = []
        for record in result["evidence"]:
            source = Path(record["path"])
            filename = f"{record['role']}-{source.name}"
            target = candidate_dir / filename
            shutil.copyfile(source, target)
            linked.append({"role": record["role"], "kind": record["kind"],
                           "path": target.relative_to(destination).as_posix(),
                           "sha256": record["sha256"], "bytes": record["bytes"]})
        fixtures = []
        for record in result["fixtures"]:
            source = Path(record["path"])
            target = candidate_dir / "fixtures" / f"{record['name']}-{source.name}"
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, target)
            fixtures.append({**record, "path": target.relative_to(destination).as_posix()})
        candidates.append({"candidate": result["candidate"], "targets": result["targets"],
                           "checks": result["checks"], "fixtures": fixtures,
                           "evidence": linked})
    index = {"schema_version": 1, "candidates": candidates}
    (destination / "index.json").write_text(json.dumps(index, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    verify(destination / "index.json")
    return index


def verify(index_path):
    index_path = Path(index_path).resolve()
    index = json.loads(index_path.read_text(encoding="utf-8"))
    if index.get("schema_version") != 1 or not isinstance(index.get("candidates"), list):
        raise ValueError("unsupported or invalid offline index")
    root = index_path.parent
    count = 0
    for candidate in index["candidates"]:
        if not candidate.get("candidate") or not isinstance(candidate.get("targets"), list):
            raise ValueError("offline index candidate metadata is incomplete")
        for record in candidate.get("evidence", []):
            path = (root / record["path"]).resolve()
            if not path.is_relative_to(root) or not path.is_file():
                raise ValueError(f"offline index evidence is missing: {record.get('role')}")
            payload = path.read_bytes()
            if len(payload) != record["bytes"] or hashlib.sha256(payload).hexdigest() != record["sha256"]:
                raise ValueError(f"offline index evidence checksum mismatch: {record.get('role')}")
            count += 1
        for record in candidate.get("fixtures", []):
            path = (root / record["path"]).resolve()
            if not path.is_relative_to(root) or not path.is_file():
                raise ValueError(f"offline index fixture is missing: {record.get('name')}")
            if hashlib.sha256(path.read_bytes()).hexdigest() != record["sha256"]:
                raise ValueError(f"offline index fixture checksum mismatch: {record.get('name')}")
            count += 1
    return {"verified": True, "candidates": len(index["candidates"]), "evidence": count}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("manifests", type=Path, nargs="+")
    args = parser.parse_args()
    build(args.manifests, args.output)
    print(json.dumps(verify(args.output / "index.json"), sort_keys=True))


if __name__ == "__main__":
    main()
