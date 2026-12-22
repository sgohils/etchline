"""Compare development and stripped package sizes with independently recorded memory data."""

import argparse
import json
from pathlib import Path


def collect(development_binary, size_record, memory_record):
    size = json.loads(Path(size_record).read_text(encoding="utf-8"))
    memory = json.loads(Path(memory_record).read_text(encoding="utf-8"))
    development_bytes = Path(development_binary).stat().st_size
    stripped_bytes = size.get("current_bytes")
    if not isinstance(stripped_bytes, int) or stripped_bytes <= 0:
        raise ValueError("stripped executable size metadata is missing")
    peak = memory.get("peak_rss_kib")
    if peak is not None and (not isinstance(peak, int) or peak <= 0):
        raise ValueError("peak RSS metadata must be a positive integer")
    return {
        "schema_version": 1,
        "units": {"binary_size": "byte", "peak_rss": "KiB"},
        "build_modes": {
            "development": {"binary_bytes": development_bytes},
            "stripped": {"binary_bytes": stripped_bytes},
        },
        "size_delta_bytes": stripped_bytes - development_bytes,
        "dense_export_memory": {
            "peak_rss_kib": peak,
            "skip_reason": memory.get("skip_reason"),
            "source": "independent dense export measurement",
        },
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("development_binary", type=Path)
    parser.add_argument("size_record", type=Path)
    parser.add_argument("memory_record", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    result = collect(args.development_binary, args.size_record, args.memory_record)
    args.output.write_text(json.dumps(result, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(json.dumps(result, sort_keys=True))


if __name__ == "__main__":
    main()
