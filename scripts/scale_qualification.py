"""Native qualification workloads derived from versioned corpus definitions."""

from collections import Counter
import hashlib
import json
from pathlib import Path, PurePosixPath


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
