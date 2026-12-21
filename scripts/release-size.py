"""Record the current target binary size and, when configured, the prior size."""
import json
from pathlib import Path
import sys
from zipfile import ZipFile

binary, executable, prior, output = sys.argv[1:]
archives = list(Path(prior).glob("*.zip"))
current = Path(binary).stat().st_size
record = {"current_bytes": current, "previous_bytes": None,
          "skip_reason": "No prior release tag configured"}
if len(archives) > 1:
    raise SystemExit("expected at most one prior target archive")
if archives:
    with ZipFile(archives[0]) as archive:
        previous = archive.getinfo(executable).file_size
    record.update(previous_bytes=previous, delta_bytes=current - previous,
                  prior_archive=archives[0].name, skip_reason=None)
Path(output).write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")
print(json.dumps(record))
