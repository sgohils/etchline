#!/usr/bin/env python3
"""Run compatibility qualification checks for versioned project formats."""

import argparse
import json
from pathlib import Path

if __name__ == '__main__':
    from compat_qualification import format_catalog
else:
    from scripts.compat_qualification import format_catalog


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--compat-formats", type=Path, help="check readable and writer support in the format catalog")
    args = parser.parse_args()
    if args.compat_formats:
        try:
            fixture = json.loads(args.compat_formats.read_text(encoding="utf-8"))
            result = format_catalog(fixture) | {"measurement_source":"recorded_fixture"}
        except (ValueError, OSError, KeyError, TypeError) as error:
            parser.error(str(error))
        print(json.dumps(result))
        if not result["passed"]:
            raise SystemExit(2)
        return
    parser.error("no compatibility qualification check selected")


if __name__ == "__main__":
    main()
