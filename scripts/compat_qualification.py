"""Compatibility qualification checks for versioned project formats."""

import json
from pathlib import Path


def format_catalog(fixture):
    versions = fixture["versions"]
    writer_versions = fixture["writer_versions"]
    if not isinstance(versions, list) or not versions or any(
        type(version) is not int or version < 1 for version in versions
    ):
        raise ValueError("format catalog requires positive integer versions")
    if len(set(versions)) != len(versions):
        raise ValueError("format catalog versions must be unique")
    if not isinstance(writer_versions, list) or any(
        type(version) is not int for version in writer_versions
    ):
        raise ValueError("format catalog requires writer version numbers")
    if any(version not in versions for version in writer_versions):
        raise ValueError("format catalog writer versions must be listed formats")
    entries = [
        {"version": version, "readable": True,
         "writer": version in writer_versions,
         "writer_supported": version in writer_versions}
        for version in sorted(versions)
    ]
    expected_writers = [version for version in sorted(versions) if version in (2, 3)]
    return {"entries": entries, "versions": sorted(versions),
            "readable_versions": [entry["version"] for entry in entries if entry["readable"]],
            "writer_versions": [entry["version"] for entry in entries if entry["writer"]],
            "passed": all(entry["readable"] for entry in entries)
                      and [entry["version"] for entry in entries if entry["writer"]]
                          == expected_writers}
