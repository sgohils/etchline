#!/usr/bin/env python3
"""Attach explicit review tolerances to features in an Etchline mechanical report."""

import argparse
import json
from pathlib import Path


def read_json(path: Path) -> dict:
    value = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(value, dict):
        raise ValueError(f"{path}: expected a JSON object")
    return value


def build_report(mechanical: dict, review: dict) -> dict:
    if review.get("format") != 1:
        raise ValueError("tolerance sidecar format must be 1")
    revision = review.get("project_revision")
    if not isinstance(revision, int) or revision < 0:
        raise ValueError("project_revision must be a non-negative integer")
    entries = review.get("tolerances")
    if not isinstance(entries, list):
        raise ValueError("tolerances must be an array")

    components = mechanical.get("components")
    if not isinstance(components, dict):
        raise ValueError("mechanical report must contain a components object")
    mapped = []
    seen = set()
    for entry in entries:
        if not isinstance(entry, dict):
            raise ValueError("each tolerance must be an object")
        feature = entry.get("feature")
        tolerance = entry.get("position_tolerance_um")
        source = entry.get("source")
        if not isinstance(feature, str) or not isinstance(source, str) or not source.strip():
            raise ValueError("each tolerance needs a feature and non-empty source")
        if feature in seen:
            raise ValueError(f"duplicate tolerance for {feature}")
        seen.add(feature)
        if (not isinstance(tolerance, list) or len(tolerance) not in (2, 3)
                or any(type(value) is not int or value < 0 for value in tolerance)):
            raise ValueError(f"{feature}: position_tolerance_um must contain two or three non-negative integers")
        if feature == "board/stackup":
            observed = {"thickness_um": mechanical.get("board_thickness_um")}
        elif feature.startswith("component/"):
            reference = feature.removeprefix("component/")
            if reference not in components:
                raise ValueError(f"unknown mechanical component feature {feature}")
            observed = components[reference]
        else:
            raise ValueError(f"unsupported mechanical feature {feature}; use board/stackup or component/<reference>")
        mapped.append({"feature": feature, "observed": observed,
                       "position_tolerance_um": tolerance, "source": source})
    return {"format": 1, "project_revision": revision,
            "basis": "nominal review allowance; not a manufacturing or measured capability",
            "tolerances": mapped}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mechanical_report", type=Path)
    parser.add_argument("tolerance_sidecar", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    try:
        report = build_report(read_json(args.mechanical_report), read_json(args.tolerance_sidecar))
    except (OSError, json.JSONDecodeError, ValueError) as error:
        parser.error(str(error))
    args.output.write_text(json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
