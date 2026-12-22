"""Validate cross-target release artifact names before a publication index is built."""

import argparse
import json
from pathlib import Path
import re


def validate(version, artifacts):
    if not isinstance(version, str) or not re.fullmatch(r"[A-Za-z0-9.+-]+", version):
        raise ValueError("release version metadata is missing or invalid")
    if not isinstance(artifacts, list) or not artifacts:
        raise ValueError("release artifact metadata is empty")
    targets, names = set(), set()
    checked = []
    for artifact in artifacts:
        target, filename, digest = artifact.get("target"), artifact.get("filename"), artifact.get("sha256")
        if not isinstance(target, str) or not target or target in targets:
            raise ValueError("release targets must be present and unique")
        expected = f"etchline-{version}-{target}.zip"
        if filename != expected or Path(filename).suffix.lower() != ".zip":
            raise ValueError(f"artifact name for {target} must be {expected}")
        if filename.casefold() in names:
            raise ValueError(f"ambiguous artifact filename: {filename}")
        if not isinstance(digest, str) or not re.fullmatch(r"[0-9a-f]{64}", digest):
            raise ValueError(f"artifact SHA-256 metadata is missing or invalid for {target}")
        targets.add(target)
        names.add(filename.casefold())
        checked.append({"target": target, "filename": filename, "sha256": digest})
    return {"schema_version": 1, "version": version, "artifacts": checked}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    args = parser.parse_args()
    document = json.loads(args.manifest.read_text(encoding="utf-8"))
    print(json.dumps(validate(document.get("version"), document.get("artifacts")), indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
