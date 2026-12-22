"""Run the packaged native CLI smoke and inventory optional external release readers."""

import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys


EXTERNAL_READERS = {
    "kicad-cli": ("kicad-cli", ["version"], "native KiCad fixture replay is not configured on this runner"),
    "blender": ("blender", ["--version"], "native Blender fixture replay is not configured on this runner"),
    "freecad": ("FreeCADCmd", ["--version"], "native STEP fixture replay is not configured on this runner"),
}


def collect(binary):
    binary = Path(binary).resolve()
    native = []
    for label, arguments in (("version", ["--version"]), ("help", ["--help"])):
        result = subprocess.run([str(binary), *arguments], capture_output=True, text=True)
        passed = result.returncode == 0 and bool(result.stdout.strip())
        native.append({"check": label, "status": "passed" if passed else "failed",
                       "exit_code": result.returncode,
                       "stdout_sha256": hashlib.sha256(result.stdout.encode()).hexdigest()})
    external = []
    unsatisfied = []
    for name, (program, arguments, reason) in EXTERNAL_READERS.items():
        executable = shutil.which(program)
        if executable is None:
            external.append({"reader": name, "status": "not_run", "reason": f"{program} unavailable"})
            unsatisfied.append({"reader": name, "prerequisite": program, "reason": f"{program} unavailable"})
            continue
        result = subprocess.run([executable, *arguments], capture_output=True, text=True)
        version = (result.stdout or result.stderr).splitlines()[:1]
        external.append({"reader": name, "status": "not_run", "executable": executable,
                         "version_output": version[0] if version else "", "reason": reason})
        unsatisfied.append({"reader": name, "prerequisite": reason})
    return {"schema_version": 1, "native_client": native, "external_readers": external,
            "unsatisfied_prerequisites": unsatisfied}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    report = collect(args.binary)
    args.output.write_text(json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(json.dumps(report, sort_keys=True))
    if any(check["status"] != "passed" for check in report["native_client"]):
        sys.exit(1)


if __name__ == "__main__":
    main()
