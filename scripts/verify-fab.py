"""Compare an exported fabrication ZIP with its native Etchline revision."""
import csv
import json
import sys
from collections import Counter, defaultdict
from importlib.metadata import version
from pathlib import Path
from zipfile import ZipFile

from gerbonara.excellon import ExcellonFile
from gerbonara.graphic_objects import Flash, Line
from gerbonara.rs274x import GerberFile
from gerbonara.utils import MM
from shapely.geometry import LineString, Point


def stroke(a, b, width):
    return (*sorted((a, b)), width)


def micrometers(value, unit):
    exact = MM.convert_from(unit, value) * 1000
    result = round(exact)
    assert abs(exact - result) < 1e-6, (value, result)
    return result


def parsed_geometry(obj):
    def at(x, y):
        return tuple(micrometers(coord, obj.unit) for coord in (x, y))

    width = micrometers(obj.aperture.diameter, obj.aperture.unit)
    if isinstance(obj, Flash):
        a = at(obj.x, obj.y)
        return stroke(a, a, width)
    assert isinstance(obj, Line), type(obj)
    return stroke(at(obj.x1, obj.y1), at(obj.x2, obj.y2), width)


def verify_connectivity(copper, drills, pads, nets):
    nodes = [(side, shape) for side, shapes in copper.items() for shape in shapes]
    indexes = {node: i for i, node in enumerate(nodes)}
    parents = list(range(len(nodes)))

    def root(i):
        while parents[i] != i:
            i = parents[i]
        return i

    def join(a, b):
        parents[root(a)] = root(b)

    centers = [Point(a) if a == b else LineString((a, b)) for _, (a, b, _) in nodes]
    flashes = defaultdict(list)
    for i, (side, (a, b, width)) in enumerate(nodes):
        if a == b:
            flashes[side, a].append((i, width))
        for j, (other_side, (_, _, other_width)) in enumerate(nodes[:i]):
            if side == other_side and centers[i].distance(centers[j]) <= (width + other_width) / 2 + 1e-7:
                join(i, j)
    for at, _, drill in drills:
        annuli = [
            [i for i, width in flashes[side, at] if width > drill]
            for side in ("top", "bottom")
        ]
        assert all(annuli), (at, drill, annuli)
        join(annuli[0][0], annuli[1][0])

    roots = {ref: root(indexes[node]) for ref, node in pads.items()}
    claimed = {}
    for net, refs in nets.items():
        connected = {roots[ref] for ref in refs}
        assert len(connected) == 1, (net, "open", connected)
        group = connected.pop()
        assert group not in claimed, (net, "short", claimed.get(group))
        claimed[group] = net
    unassigned = roots.keys() - {ref for refs in nets.values() for ref in refs}
    for ref in unassigned:
        group = roots[ref]
        assert group not in claimed, (ref, "short", claimed.get(group))
        claimed[group] = ref
    print(f"Connectivity: {len(nets)} nets, {len(unassigned)} isolated unassigned pads, {len(drills)} plated bridges")


def verify_assembly(board, output, manifest, frame):
    catalog = {
        "C-0805": ("smd", "0805"),
        "R-0805": ("smd", "0805"),
        "FT232RL": ("smd", "SSOP-28"),
        "LED-5MM": ("through_hole", "LED-5MM"),
        "USB-CABLE": ("bare_land", "USB-CABLE"),
        "POWER-2": ("wire_termination", "POWER-2"),
    }
    groups, placements, omitted = defaultdict(list), [], {}
    for ref, component in board["components"].items():
        part, rev = component["part"], str(component["library_revision"])
        custom = board["custom"].get(part, {}).get(rev)
        mounting, package = (
            (custom.get("assembly", "unspecified_mounting"), part) if custom is not None
            else catalog[part]
        )
        if mounting in ("smd", "through_hole"):
            groups[part, rev, package, mounting].append(ref)
        else:
            omitted[ref] = mounting
        if mounting == "smd":
            x, y = frame(component["at"])
            placements.append([
                ref, part, rev, package, f"{x / 1000:.3f}", f"{y / 1000:.3f}",
                component["side"], str(-component["rotation"] % 360),
            ])

    def read_rows(name, columns):
        with (output / name).open(newline="", encoding="utf-8") as stream:
            rows = list(csv.reader(stream))
        assert rows.pop(0) == columns.split(",")
        return rows

    bom = read_rows("bom.csv", "part,library_revision,package,mounting,quantity,references")
    assert sorted(bom) == sorted(
        [*key, str(len(refs)), " ".join(sorted(refs))] for key, refs in groups.items()
    ), bom
    placement = read_rows("placement.csv", "reference,part,library_revision,package,x_mm,y_mm,side,rotation_ccw_deg")
    assert sorted(placement) == sorted(placements), placement
    assert manifest["assembly"]["omitted_components"] == omitted
    print(f"Assembly: {len(bom)} BOM groups, {len(placement)} placements, exclusions {omitted}")


def verify(project_path, archive_path, output):
    project = json.loads(project_path.read_text(encoding="utf-8"))
    with ZipFile(archive_path) as archive:
        assert archive.testzip() is None
        manifest = json.loads(archive.read("manifest.json"))
        assert sorted(archive.namelist()) == sorted(manifest["files"])
        assert not set(manifest["files"]) & manifest["omitted_files"].keys()
        assert manifest["status"] == "ready"
        assert manifest["checks"] == {"status": "pass", "issue_count": 0, "issues": []}
        assert manifest["units"] == "mm"
        archive.extractall(output)

    revision = manifest["source_revision"]
    board = project["revisions"][revision]["board"]
    left, top = board["outline"]["min"]
    right, bottom = board["outline"]["max"]
    assert manifest["coordinates"]["origin_native_mm"] == [left / 1000, bottom / 1000]

    def frame(p):
        return p[0] - left, bottom - p[1]

    sides = ("top", "bottom")
    pads, expected, attrs = {}, {}, {}
    for side, suffix, layer in zip(sides, ("Top", "Bot"), (1, 2), strict=True):
        for kind, function, polarity in (
            ("copper", ["Copper", f"L{layer}", suffix], "Positive"),
            ("mask", ["Soldermask", suffix], "Negative"),
            ("silk", ["Legend", suffix], "Positive"),
        ):
            name = f"{kind}-{side}.gbr"
            expected[name] = []
            attrs[name] = (function, polarity)

    plated, non_plated = set(), set()
    for ref, component in board["components"].items():
        for pin, pad in component["pads"].items():
            a, b = frame(pad["a"]), frame(pad["b"])
            shape = stroke(a, b, pad["diameter"])
            side = pad["side"]
            if pad["drill"] is not None:
                assert a == b
                plated.add(stroke(a, a, pad["drill"]))
            for layer in sides if pad["drill"] is not None else (side,):
                expected[f"copper-{layer}.gbr"].append(shape)
                expected[f"mask-{layer}.gbr"].append(shape)
            pads[f"{ref}.{pin}"] = (side, shape)

    for via in board["vias"].values():
        at = frame(via["at"])
        plated.add(stroke(at, at, via["drill"]))
        for side in sides:
            expected[f"copper-{side}.gbr"].append(stroke(at, at, via["diameter"]))

    for hole in board.get("holes", {}).values():
        at = frame(hole["at"])
        shape = stroke(at, at, hole["diameter"])
        non_plated.add(shape)
        for side in sides:
            expected[f"mask-{side}.gbr"].append(shape)

    for track in board["tracks"].values():
        expected[f"copper-{track['side']}.gbr"].append(
            stroke(frame(track["a"]), frame(track["b"]), track["width"])
        )
    for line in board.get("silk", {}).values():
        expected[f"silk-{line['side']}.gbr"].append(
            stroke(frame(line["a"]), frame(line["b"]), line["width"])
        )

    corners = [(left, bottom), (left, top), (right, top), (right, bottom), (left, bottom)]
    expected["outline.gbr"] = [stroke(frame(a), frame(b), 100) for a, b in zip(corners, corners[1:])]
    attrs["outline.gbr"] = (["Profile", "NP"], "Positive")
    copper = {}
    print(f"Gerbonara {version('gerbonara')}, Shapely {version('shapely')}, revision {revision}: {(right-left)/1000:g} x {(bottom-top)/1000:g} mm")
    for name, shapes in list(expected.items()):
        if name.startswith("silk-") and not shapes:
            assert manifest["omitted_files"][name] == "no_silkscreen_geometry"
            del expected[name]
            continue
        parsed = GerberFile.open(output / name)
        function, polarity = attrs[name]
        assert list(parsed.file_attrs[".FileFunction"]) == function
        assert list(parsed.file_attrs[".FilePolarity"]) == [polarity]
        assert parsed.import_settings.unit == MM and parsed.import_settings.number_format == (4, 6)
        assert all(obj.polarity_dark for obj in parsed.objects)
        actual = [parsed_geometry(obj) for obj in parsed.objects]
        assert Counter(actual) == Counter(shapes), (name, Counter(actual) - Counter(shapes), Counter(shapes) - Counter(actual))
        if name.startswith("copper-"):
            copper[name.removeprefix("copper-").removesuffix(".gbr")] = actual
        flashes = sum(isinstance(obj, Flash) for obj in parsed.objects)
        print(f"  {name}: {flashes} flashes, {len(actual) - flashes} strokes")

    plated_hits = []
    for group, shapes, is_plated in (
        ("plated", plated, True), ("non-plated", non_plated, False)
    ):
        name = f"{group}.drl"
        if not shapes:
            assert name in manifest["omitted_files"]
            continue
        actual = []
        programs = [
            path for path in manifest["files"]
            if path == name or (path.startswith(f"{group}-") and path.endswith(".drl"))
        ]
        for program in programs:
            parsed = ExcellonFile.open(output / program)
            assert parsed.import_settings.unit == MM
            assert all(isinstance(obj, Flash) and obj.plated is is_plated for obj in parsed.objects)
            hits = [parsed_geometry(obj) for obj in parsed.objects]
            expected[program] = hits
            actual.extend(hits)
            print(f"  {program}: {len(hits)} hits, {len({shape[2] for shape in hits})} tools")
        assert Counter(actual) == Counter(shapes), (name, actual, shapes)
        if is_plated:
            plated_hits = actual

    verify_connectivity(copper, plated_hits, pads, board["nets"])
    verify_assembly(board, output, manifest, frame)
    (output / "expected-geometry.json").write_text(json.dumps(expected), encoding="utf-8")


if __name__ == "__main__":
    if len(sys.argv) != 4:
        raise SystemExit("usage: verify-fab.py PROJECT BUNDLE.zip OUTPUT_DIR")
    verify(*map(Path, sys.argv[1:]))
