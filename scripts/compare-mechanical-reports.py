#!/usr/bin/env python3
"""Compare two saved Etchline mechanical inspection reports."""

import argparse
import json
from pathlib import Path


CONSTRAINT_FIELDS = (
    "height_regions",
    "mating_clearances",
    "enclosure_envelopes",
    "mounting_fastener_clearances",
    "cable_approaches",
)


def read_report(path: Path) -> dict:
    report = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(report, dict) or not isinstance(report.get("components"), dict):
        raise ValueError(f"{path}: expected a mechanical report with a components object")
    return report


def changes(before: dict, after: dict) -> list[dict]:
    result = []
    for field in CONSTRAINT_FIELDS:
        old = before.get(field, {})
        new = after.get(field, {})
        if old != new:
            result.append({"category": "mechanical_constraint", "field": field,
                           "before": old, "after": new})
    old_components = before["components"]
    new_components = after["components"]
    for reference in sorted(old_components.keys() | new_components.keys()):
        old = old_components.get(reference)
        new = new_components.get(reference)
        if old != new:
            result.append({"category": "component_geometry", "reference": reference,
                           "before": old, "after": new})
    return result


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--before-revision", type=int, required=True)
    parser.add_argument("--after-revision", type=int, required=True)
    args = parser.parse_args()
    try:
        first, second = read_report(args.before), read_report(args.after)
    except (OSError, json.JSONDecodeError, ValueError) as error:
        parser.error(str(error))
    report = {"format": 1, "before_revision": args.before_revision,
              "after_revision": args.after_revision,
              "changes": changes(first, second)}
    args.output.write_text(json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
