#!/usr/bin/env python3
"""Compare source and converted board bounds from Etchline JSON reports."""

import argparse
import json
import sys


def board_bounds(document):
    objects = document.get("preview", document).get("objects", [])
    for item in objects:
        if item.get("kind") == "board" and "bounds_um" in item:
            return item["bounds_um"]
    raise ValueError("report does not contain board bounds_um")


def compare(source, converted):
    before, after = board_bounds(source), board_bounds(converted)
    if len(before.get("min", [])) != 2 or len(before.get("max", [])) != 2:
        raise ValueError("source board bounds must contain two-dimensional min and max")
    if len(after.get("min", [])) != 2 or len(after.get("max", [])) != 2:
        raise ValueError("converted board bounds must contain two-dimensional min and max")
    differences = []
    for index, axis in enumerate(("x", "y")):
        for edge in ("min", "max"):
            delta = after[edge][index] - before[edge][index]
            if delta:
                differences.append({"source_object": "board:outline", "axis": axis,
                                    "edge": edge, "source_um": before[edge][index],
                                    "converted_um": after[edge][index], "delta_um": delta})
    return {"matches": not differences, "differences": differences}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source_report")
    parser.add_argument("converted_report")
    args = parser.parse_args()
    try:
        with open(args.source_report, encoding="utf-8") as source_file:
            source = json.load(source_file)
        with open(args.converted_report, encoding="utf-8") as converted_file:
            converted = json.load(converted_file)
        result = compare(source, converted)
    except (OSError, json.JSONDecodeError, ValueError) as error:
        print(json.dumps({"error": str(error)}), file=sys.stderr)
        return 2
    print(json.dumps(result, sort_keys=True))
    return 0 if result["matches"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
