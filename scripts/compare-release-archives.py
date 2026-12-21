"""Compare fabrication member contents before comparing the ZIP container."""
from hashlib import sha256
from pathlib import Path
import sys
from zipfile import ZipFile


def members(path):
    with ZipFile(path) as archive:
        return {name: sha256(archive.read(name)).hexdigest() for name in archive.namelist()}


def main():
    paths = [Path(path) for path in sys.argv[1:]]
    if len(paths) != 4:
        raise SystemExit(f"expected four target demonstrations, found {len(paths)}")
    baseline = paths[0]
    reference = members(baseline)
    differs = False
    for candidate in paths[1:]:
        actual = members(candidate)
        changes = sorted(name for name in reference.keys() | actual.keys()
                         if reference.get(name) != actual.get(name))
        if changes:
            print(f"{candidate} differs from {baseline}: {', '.join(changes)}")
            differs = True
        elif candidate.read_bytes() != baseline.read_bytes():
            print(f"{candidate} differs from {baseline} only in ZIP container data")
            differs = True
    if differs:
        raise SystemExit(1)
    print("Identical fabrication ZIPs from all four targets")


if __name__ == "__main__":
    main()
