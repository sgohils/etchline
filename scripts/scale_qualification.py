"""Native qualification workloads derived from versioned corpus definitions."""

from collections import Counter
import hashlib
import json
from pathlib import Path


def normalized_digest(value):
    data = json.dumps(value, sort_keys=True, separators=(",", ":"), allow_nan=False).encode()
    return hashlib.sha256(data).hexdigest()


def component_records(specification, size):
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
        digest = normalized_digest(sorted(records, key=lambda record: record["id"]))
        composition = dict(sorted(Counter(record["kind"] for record in records).items()))
        workloads.append({"components": len(records), "corpus_digest": digest, "composition": composition})
    return {"qualification_schema": 1, "workloads": workloads}


def corpus_file(path):
    return corpus(json.loads(Path(path).read_text(encoding="utf-8")))
