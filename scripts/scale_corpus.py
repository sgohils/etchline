"""Emit deterministic identities and structural counters for scale fixtures."""

from collections import Counter
import hashlib
import json
from pathlib import Path
import argparse

if __name__ == '__main__':
    from scale_qualification import corpus_file
else:
    from scripts.scale_qualification import corpus_file


ROOT = Path(__file__).resolve().parents[1]
DEFAULT_FIXTURES = (
    "fixtures/broader-render.json",
    "fixtures/congested-routing.json",
    "fixtures/copper-pour.json",
    "fixtures/dense-history-baseline.json",
    "fixtures/dense-render.json",
    "fixtures/hub-render.json",
)


def inspect_fixture(relative_path):
    path = ROOT / relative_path
    payload = path.read_bytes()
    document = json.loads(payload)
    operation_counts = Counter()
    stable_counters = {}
    record_count = 0
    if isinstance(document, list):
        record_count = len(document)
        operation_counts.update(
            row["op"] for row in document if isinstance(row, dict) and isinstance(row.get("op"), str)
        )
    elif isinstance(document, dict):
        record_count = len(document)
        for section, values in sorted(document.items()):
            if isinstance(values, dict):
                for name, value in sorted(values.items()):
                    if isinstance(value, (int, float)) and not isinstance(value, bool):
                        stable_counters[f"{section}.{name}"] = value
    else:
        raise ValueError(f"unsupported corpus fixture root: {relative_path}")
    return {
        "path": relative_path,
        "sha256": hashlib.sha256(payload).hexdigest(),
        "bytes": len(payload),
        "records": record_count,
        "operation_counts": dict(sorted(operation_counts.items())),
        "stable_counters": stable_counters,
    }


def build_manifest(paths=DEFAULT_FIXTURES):
    manifest = {"format": 1, "fixtures": [inspect_fixture(path) for path in paths]}
    if tuple(paths) == DEFAULT_FIXTURES:
        manifest["qualification"] = corpus_file(ROOT / "fixtures/scale-workloads.json")
    return manifest


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", type=Path, help="write JSON to this repository-relative file")
    args = parser.parse_args()
    output = json.dumps(build_manifest(), indent=2, sort_keys=True) + "\n"
    if args.write:
        destination = (ROOT / args.write).resolve()
        if not destination.is_relative_to(ROOT):
            raise SystemExit("manifest output must stay inside the repository")
        destination.write_text(output, encoding="utf-8")
    else:
        print(output, end="")


if __name__ == "__main__":
    main()
