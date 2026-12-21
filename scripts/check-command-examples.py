"""Replay explicitly marked, repository-owned shell examples in clean workspaces."""
from pathlib import Path
import os
import re
import subprocess
import sys
import tempfile

root = Path(__file__).resolve().parents[1]
binary = Path(sys.argv[1]).resolve(strict=True)
environment = dict(os.environ, ETCHLINE_FIXTURES=str(root / "fixtures"))
environment["PATH"] = str(binary.parent) + os.pathsep + environment["PATH"]
count = 0
for document in sorted((root / "docs").rglob("*.md")):
    for match in re.finditer(r"^`{3}sh etchline-verify\n(.*?)^`{3}$",
                             document.read_text(encoding="utf-8"), flags=re.M | re.S):
        with tempfile.TemporaryDirectory(prefix="etchline-doc-") as workspace:
            subprocess.run(["bash", "-eu", "-o", "pipefail", "-c", match[1]],
                           check=True, cwd=workspace, env=environment)
        count += 1
        print(f"Verified {document.relative_to(root)}")
if not count:
    raise SystemExit("no marked examples found")
