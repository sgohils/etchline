"""Replay the same saved PCB revisions through baseline and render release binaries."""

import argparse
import json
import statistics
import subprocess
import time
from pathlib import Path


BOARDS = {
    "usb-uart": ("usb-uart.json", True),
    "led": ("led.json", True),
    "double-sided": ("imports/visual-sides.json", False),
    "profile": ("broader-render.json", False),
    "dense": ("dense-render.json", False),
    "hub-replacement": ("hub-render.json", False),
}


def call(binary, *args):
    return json.loads(subprocess.check_output([str(binary), *map(str, args)]))


def compare(before, after, root, fixtures, trials, hub):
    projects = root / "projects"
    projects.mkdir(parents=True)
    data = {}
    boards = dict(BOARDS)
    if hub:
        boards["hub"] = (None, False)
    for board, (fixture, routed) in boards.items():
        project = projects / f"{board}.etch"
        if fixture:
            call(before, "apply", project, 0, fixtures / fixture)
            if routed:
                call(before, "route", project, 1)
        else:
            project.write_bytes(hub.read_bytes())
        revision = call(before, "tx", project, "status")["revision"]
        snapshot = project.read_bytes()
        results = data[board] = {}
        runs = [
            ("before", before, "export", ["--glb"]),
            ("after", after, "render", ["--preset", "standard"]),
        ]
        for name, _, _, _ in runs:
            (root / name / board).mkdir(parents=True)
            results[name] = {"milliseconds": []}
        for trial in range(trials):
            for name, binary, verb, extra in runs[::1 if trial % 2 == 0 else -1]:
                start = time.perf_counter()
                glb = call(binary, verb, project, revision, root / name / board, *extra)
                result = results[name]
                result["milliseconds"].append((time.perf_counter() - start) * 1000)
                contents = Path(glb["glb"]).read_bytes()
                if "bytes" in result:
                    assert result["bytes"] == contents, f"{name}/{board} GLB changed between runs"
                result["bytes"] = contents
                if name == "after":
                    result["mesh"] = glb["mesh"]
                    result["coverage"] = glb["model_coverage"]
        for result in results.values():
            result["size"] = len(result.pop("bytes"))
            result["median_ms"] = round(statistics.median(result["milliseconds"]), 3)
        if routed:
            bundles = [
                Path(call(binary, "export", project, revision, root / name / board, "--fab")["zip"])
                for name, binary, _, _ in runs
            ]
            assert bundles[0].read_bytes() == bundles[1].read_bytes(), f"{board} fabrication ZIP changed"
        assert project.read_bytes() == snapshot, f"{board} source project changed"
        print(f"{board}: {results['before']['median_ms']} → {results['after']['median_ms']} ms", flush=True)
    (root / "timings.json").write_text(json.dumps(data, indent=2), encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--trials", type=int, default=9)
    parser.add_argument("--hub", type=Path, help="optional editable four-port sensor hub project")
    args = parser.parse_args()
    if args.trials < 1 or args.output.exists():
        parser.error("use a fresh output directory and at least one trial")
    compare(args.before.resolve(), args.after.resolve(), args.output.resolve(),
            Path(__file__).resolve().parents[1] / "fixtures", args.trials, args.hub)
