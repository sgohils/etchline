"""Compare locked runtime dependency inventories between release generations."""

import argparse
import json
from pathlib import Path


def inventory(path):
    document = json.loads(Path(path).read_text(encoding="utf-8"))
    graph = document.get("runtime_graph")
    if not isinstance(graph, list) or any(not isinstance(item, str) for item in graph):
        raise ValueError("dependency inventory must contain a runtime_graph string array")
    parsed = {}
    for item in graph:
        name, separator, version = item.rpartition(" v")
        if not separator or not name or not version:
            raise ValueError(f"invalid dependency identity: {item}")
        parsed.setdefault(name, set()).add(version)
    return parsed


def compare(before_path, after_path):
    before, after = inventory(before_path), inventory(after_path)
    names_before, names_after = set(before), set(after)
    version_changes = []
    for name in sorted(names_before & names_after):
        if before[name] != after[name]:
            version_changes.append({"name": name, "before": sorted(before[name]), "after": sorted(after[name])})
    return {
        "schema_version": 1,
        "added": [{"name": name, "versions": sorted(after[name])} for name in sorted(names_after - names_before)],
        "removed": [{"name": name, "versions": sorted(before[name])} for name in sorted(names_before - names_after)],
        "version_changes": version_changes,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    args = parser.parse_args()
    print(json.dumps(compare(args.before, args.after), indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
