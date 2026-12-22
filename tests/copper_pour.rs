#[path = "support/mcp.rs"]
mod mcp;

use etchline::engine::Engine;
use etchline::geometry::{self, Copper};
use etchline::model::{Board, Point, Rect, Side};
use etchline::project::{Project, with_project};
use gerber_parser::gerber_types::{
    Aperture, Command, Coordinates, DCode, ExtendedCode, ExtendedPosition, FileAttribute,
    FileFunction, FunctionCode, GCode, Operation, Unit,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{BufReader, Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::time::Instant;

const BIN: &str = env!("CARGO_BIN_EXE_etchline");
type Paths = Vec<Vec<Point>>;

struct Run {
    dir: PathBuf,
    keep: bool,
}

impl Run {
    fn new(name: &str) -> Self {
        let output = std::env::var_os("ETCHLINE_COPPER_DEMO_DIR");
        let dir = match &output {
            Some(path) => std::path::absolute(path).unwrap().join(name),
            None => {
                std::env::temp_dir().join(format!("etchline-copper-{}-{name}", std::process::id()))
            }
        };
        assert!(!dir.exists(), "use a fresh verification directory");
        fs::create_dir_all(&dir).unwrap();
        Self {
            dir,
            keep: output.is_some(),
        }
    }
}

#[test]
fn refilled_board_keeps_deterministic_ids_for_connected_and_removed_islands() {
    let run = Run::new("stable-islands");
    let project_path = run.dir.join("board.etch");
    let mut edits: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/copper-pour.json")).unwrap();
    edits.push(
        json!({"op":"copper_pour","id":"ground","net":"GND","layer":"bottom",
        "min":[0,0],"max":[24,16],"connection":"thermal","thermal_gap":0.3,"spoke_width":0.25}),
    );
    Engine::new(&project_path, None)
        .call(
            "apply",
            json!({"revision":0,"edits":edits,"route":"route POWER through 8,11"}),
        )
        .unwrap();
    with_project(&project_path, false, |project| {
        let board = project.board(1)?;
        let first = etchline::pour::fill(board).unwrap();
        let second = etchline::pour::fill(board).unwrap();
        let region_ids: Vec<_> = first
            .regions
            .iter()
            .map(|region| region.id.clone())
            .collect();
        let island_ids: Vec<_> = first
            .removed_islands
            .iter()
            .map(|island| island.id.clone())
            .collect();
        assert!(!region_ids.is_empty());
        assert!(!island_ids.is_empty());
        assert!(region_ids.iter().all(|id| !id.is_empty()));
        assert!(island_ids.iter().all(|id| !id.is_empty()));
        assert_eq!(
            region_ids,
            second
                .regions
                .iter()
                .map(|region| region.id.clone())
                .collect::<Vec<_>>()
        );
        assert_eq!(
            island_ids,
            second
                .removed_islands
                .iter()
                .map(|island| island.id.clone())
                .collect::<Vec<_>>()
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn island_contacts_list_touching_terminals_and_omit_nearby_unconnected_pads() {
    let run = Run::new("island-contacts");
    let project_path = run.dir.join("board.etch");
    let mut edits: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/copper-pour.json")).unwrap();
    edits.push(thermal_edit(Side::Bottom, [24.0, 16.0]));
    Engine::new(&project_path, None)
        .call(
            "apply",
            json!({"revision":0,"edits":edits,"route":"route POWER through 8,11"}),
        )
        .unwrap();
    with_project(&project_path, false, |project| {
        let fill = etchline::pour::fill(project.board(1)?).unwrap();
        let connected: BTreeSet<_> = fill
            .regions
            .iter()
            .flat_map(|region| region.contact_ids.iter().map(String::as_str))
            .collect();
        assert!(connected.contains("G1.1"), "{connected:?}");
        assert!(connected.contains("G2.1"), "{connected:?}");
        assert!(!connected.contains("P1.1"), "{connected:?}");
        Ok(())
    })
    .unwrap();
}

#[test]
fn plane_continuity_groups_selected_terminals_and_reports_isolated_returns() {
    let run = Run::new("plane-continuity");
    let project_path = run.dir.join("board.etch");
    let mut edits: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/copper-pour.json")).unwrap();
    edits.push(
        json!({"op":"copper_pour","id":"ground","net":"GND","layer":"bottom",
        "min":[0,0],"max":[24,16],"connection":"thermal","thermal_gap":0.3,"spoke_width":0.25}),
    );
    Engine::new(&project_path, None)
        .call(
            "apply",
            json!({"revision":0,"edits":edits,"route":"route POWER through 8,11"}),
        )
        .unwrap();
    let engine = Engine::new(&project_path, None);
    let connected = engine
        .call(
            "inspect",
            json!({"revision":1,"view":"plane_continuity","plane_continuity":{
                "pour":"ground","layer":"bottom","net":"GND","terminals":["G1.1","G2.1"]}}),
        )
        .unwrap();
    assert_eq!(connected["continuous"], true, "{connected}");
    assert_eq!(connected["separated_groups"].as_object().unwrap().len(), 1);
    let split = engine
        .call(
            "inspect",
            json!({"revision":1,"view":"plane_continuity","plane_continuity":{
                "pour":"ground","layer":"bottom","net":"GND","terminals":["G1.1","via/floating"]}}),
        )
        .unwrap();
    assert_eq!(split["continuous"], false, "{split}");
    assert_eq!(split["unattached_terminals"][0], "via/floating");
    assert_eq!(split["isolated_islands"][0]["id"], "pour/ground/island/1");
    let query_path = run.dir.join("plane-query.json");
    fs::write(
        &query_path,
        json!({"revision":1,"plane_continuity":{
            "pour":"ground","layer":"bottom","net":"GND","terminals":["G1.1","G2.1"]
        }})
        .to_string(),
    )
    .unwrap();
    let cli = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("inspect")
        .arg(&project_path)
        .arg("--plane-continuity")
        .arg(&query_path)
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli_report: Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert_eq!(cli_report["continuous"], connected["continuous"]);
    assert_eq!(
        cli_report["terminal_islands"],
        connected["terminal_islands"]
    );
}

impl Drop for Run {
    fn drop(&mut self) {
        if !self.keep && !std::thread::panicking() {
            fs::remove_dir_all(&self.dir).unwrap();
        }
    }
}

fn bytes(reply: &Value, key: &str) -> Vec<u8> {
    fs::read(reply[key].as_str().unwrap()).unwrap()
}

fn report(reply: &Value) -> Value {
    serde_json::from_slice(&bytes(reply, "report")).unwrap()
}

fn cli(binary: impl AsRef<Path>, command: &str, project: &Path, args: &[&str]) -> Value {
    let output = Process::new(binary.as_ref())
        .arg(command)
        .arg(project)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn zip(reply: &Value) -> BTreeMap<String, Vec<u8>> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes(reply, "zip"))).unwrap();
    (0..zip.len())
        .map(|index| {
            let mut file = zip.by_index(index).unwrap();
            let mut content = Vec::new();
            file.read_to_end(&mut content).unwrap();
            (file.name().to_owned(), content)
        })
        .collect()
}

fn um(mm: f64) -> i32 {
    let scaled = mm * 1000.0;
    assert!((scaled - scaled.round()).abs() < 1e-6);
    scaled.round() as i32
}

struct Gerber {
    regions: Paths,
    strokes: Vec<(Point, Point, i32)>,
}

fn read_gerber(data: &[u8], outline: Rect, side: Side) -> Gerber {
    let parsed = gerber_parser::parse(BufReader::new(data)).unwrap();
    assert!(parsed.errors().is_empty(), "{:?}", parsed.errors());
    assert_eq!(parsed.units, Some(Unit::Millimeters));
    let format = parsed.format_specification.as_ref().unwrap();
    assert_eq!((format.integer, format.decimal), (4, 6));
    let coord = |point: &Coordinates| {
        [
            outline.min[0] + um(f64::from(point.x.unwrap())),
            outline.max[1] - um(f64::from(point.y.unwrap())),
        ]
    };
    let mut output = Gerber {
        regions: Vec::new(),
        strokes: Vec::new(),
    };
    let mut path = None;
    let mut current = None;
    let mut width = None;
    let mut found_layer = false;
    for command in parsed.commands() {
        match command {
            Command::ExtendedCode(ExtendedCode::FileAttribute(FileAttribute::FileFunction(
                FileFunction::Copper { layer, pos, .. },
            ))) => {
                let expected = match side {
                    Side::Top => (1, ExtendedPosition::Top),
                    Side::Bottom => (2, ExtendedPosition::Bottom),
                };
                assert_eq!((*layer, *pos), expected);
                found_layer = true;
            }
            Command::FunctionCode(FunctionCode::GCode(GCode::RegionMode(true))) => {
                assert!(path.replace(Vec::new()).is_none());
            }
            Command::FunctionCode(FunctionCode::GCode(GCode::RegionMode(false))) => {
                let mut closed = path.take().unwrap();
                assert_eq!(closed.pop(), closed.first().copied());
                assert!(closed.len() >= 3);
                output.regions.push(closed);
            }
            Command::FunctionCode(FunctionCode::DCode(DCode::SelectAperture(code))) => {
                let Aperture::Circle(circle) = &parsed.apertures[code] else {
                    panic!("expected a circular aperture");
                };
                width = Some(um(circle.diameter));
            }
            Command::FunctionCode(FunctionCode::DCode(DCode::Operation(operation))) => {
                match operation {
                    Operation::Move(Some(point)) => {
                        let point = coord(point);
                        if let Some(path) = &mut path {
                            assert!(path.is_empty());
                            path.push(point);
                        }
                        current = Some(point);
                    }
                    Operation::Interpolate(Some(point), None) => {
                        let end = coord(point);
                        if let Some(path) = &mut path {
                            path.push(end);
                        } else {
                            output.strokes.push((current.unwrap(), end, width.unwrap()));
                        }
                        current = Some(end);
                    }
                    Operation::Flash(Some(point)) => {
                        assert!(path.is_none());
                        let point = coord(point);
                        output.strokes.push((point, point, width.unwrap()));
                    }
                    other => panic!("unexpected copper operation {other:?}"),
                }
            }
            Command::ExtendedCode(
                ExtendedCode::LoadMirroring(_) | ExtendedCode::LoadRotation(_),
            ) => {
                panic!("copper must use the unmirrored fabrication frame");
            }
            _ => {}
        }
    }
    assert!(found_layer && path.is_none());
    output
}

fn svg_paths(svg: &[u8], outline: Rect, side: Side) -> Vec<Paths> {
    let doc = roxmltree::Document::parse(std::str::from_utf8(svg).unwrap()).unwrap();
    let face = if side == Side::Top { "top" } else { "bottom" };
    assert_eq!(doc.root_element().attribute("data-view"), Some(face));
    doc.descendants()
        .filter(|node| node.attribute("data-item") == Some("pour"))
        .map(|node| {
            assert_eq!(node.attribute("fill-rule"), Some("evenodd"));
            let layer = format!("copper-{face}");
            assert_eq!(node.parent().unwrap().attribute("id"), Some(layer.as_str()));
            let mut fields = node.attribute("d").unwrap().split_whitespace();
            let mut contours = Vec::<Vec<Point>>::new();
            while let Some(command) = fields.next() {
                if command == "Z" {
                    continue;
                }
                if command == "M" {
                    contours.push(Vec::new());
                } else {
                    assert_eq!(command, "L");
                }
                let x = um(fields.next().unwrap().parse::<f64>().unwrap());
                let y = um(fields.next().unwrap().parse::<f64>().unwrap());
                let x = if side == Side::Bottom {
                    outline.max[0] - x
                } else {
                    outline.min[0] + x
                };
                contours.last_mut().unwrap().push([x, outline.min[1] + y]);
            }
            contours
        })
        .collect()
}

fn segments(path: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    path.iter()
        .copied()
        .zip(path.iter().copied().cycle().skip(1))
}

fn area2(path: &[Point]) -> i64 {
    segments(path)
        .map(|([ax, ay], [bx, by])| i64::from(ax) * i64::from(by) - i64::from(bx) * i64::from(ay))
        .sum::<i64>()
        .abs()
}

fn intervals(paths: &[Vec<Point>], y: f64) -> Vec<[f64; 2]> {
    let mut xs: Vec<_> = paths
        .iter()
        .flat_map(|path| segments(path))
        .filter_map(|(a, b)| {
            let [ax, ay] = a.map(f64::from);
            let [bx, by] = b.map(f64::from);
            ((ay > y) != (by > y)).then(|| ax + (y - ay) * (bx - ax) / (by - ay))
        })
        .collect();
    xs.sort_unstable_by(f64::total_cmp);
    xs.as_chunks::<2>()
        .0
        .iter()
        .copied()
        .filter(|[lo, hi]| hi - lo > 1e-7)
        .collect()
}

fn gerber_intervals(regions: &Paths, y: f64) -> Vec<[f64; 2]> {
    let mut intervals: Vec<_> = regions
        .iter()
        .flat_map(|path| intervals(std::slice::from_ref(path), y))
        .collect();
    intervals.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
    let mut union: Vec<[f64; 2]> = Vec::new();
    for [lo, hi] in intervals {
        if let Some(last) = union.last_mut().filter(|last| lo <= last[1] + 1e-7) {
            last[1] = last[1].max(hi);
        } else {
            union.push([lo, hi]);
        }
    }
    union
}

fn region_contains(intervals: &[[f64; 2]], x: f64) -> bool {
    intervals.iter().any(|[lo, hi]| *lo <= x && x <= *hi)
}

fn gerber_at(regions: &Paths, x: f64, y: f64) -> bool {
    region_contains(&gerber_intervals(regions, y), x)
}

fn matches_filled_geometry(native: &[Paths], gerber: &Paths, exhaustive: bool) {
    let native: Paths = native.iter().flatten().cloned().collect();
    let native_area = native
        .iter()
        .map(|path| {
            segments(path)
                .map(|([ax, ay], [bx, by])| {
                    i64::from(ax) * i64::from(by) - i64::from(bx) * i64::from(ay)
                })
                .sum::<i64>()
        })
        .sum::<i64>();
    assert_eq!(
        gerber.iter().map(|path| area2(path)).sum::<i64>(),
        native_area
    );
    let ys: BTreeSet<_> = native
        .iter()
        .chain(gerber)
        .flatten()
        .map(|p| p[1])
        .collect();
    let rows: Vec<_> = ys
        .iter()
        .zip(ys.iter().skip(1))
        .map(|(&lo, &hi)| f64::from(lo + hi) / 2.0)
        .collect();
    let stride = if exhaustive {
        1
    } else {
        (rows.len() / 160).max(1)
    };
    for y in rows.into_iter().step_by(stride) {
        let expected = intervals(&native, y);
        let parsed = gerber_intervals(gerber, y);
        assert_eq!(parsed.len(), expected.len(), "copper intervals at y={y}");
        for (parsed, expected) in parsed
            .into_iter()
            .flatten()
            .zip(expected.into_iter().flatten())
        {
            assert!(
                (parsed - expected).abs() < 1e-6,
                "y={y}: {parsed} {expected}"
            );
        }
    }
}

fn compare_clearances(board: &Board, side: Side, gerber: &Gerber) {
    let config = board
        .pour
        .iter()
        .chain(board.pours.values())
        .find(|pour| pour.layer.face() == Some(side))
        .unwrap();
    let items = geometry::items(board);
    let mut explicit = Vec::new();
    let boundaries: Vec<_> = gerber
        .regions
        .iter()
        .flat_map(|path| segments(path))
        .map(|(a, b)| Copper {
            land: None,
            a,
            b,
            layers: etchline::geometry::LayerSet::on_face(side),
            radius: 0.0,
        })
        .collect();
    let check = |label: &str, copper: Copper, clearance: f64| {
        let minimum = boundaries
            .iter()
            .filter(|edge| copper.near(edge, clearance))
            .map(|edge| copper.gap(edge))
            .fold(f64::INFINITY, f64::min);
        assert!(
            minimum >= clearance - 1e-7,
            "{label} clearance {minimum} < {clearance}"
        );
        for [x, y] in [copper.a, copper.b] {
            assert!(
                !gerber_at(&gerber.regions, f64::from(x), f64::from(y) + 0.125),
                "filled copper covers {label}"
            );
        }
    };
    for item in items
        .iter()
        .filter(|item| item.copper.layers.includes_face(side))
    {
        let copper = item.copper.clone();
        explicit.push((copper.a, copper.b, (2.0 * copper.radius) as i32));
        if item.net != Some(config.net.as_str()) {
            check(
                &item.id,
                copper.clone(),
                board.copper_clearance(Some(&config.net), item.net),
            );
        }
        if let Some(drill) = item.drill {
            check(
                &item.id,
                Copper {
                    land: None,
                    b: copper.a,
                    radius: f64::from(drill) / 2.0,
                    ..copper
                },
                0.0,
            );
        }
    }
    for (id, hole) in &board.holes {
        check(id, geometry::hole_extent(hole), etchline::model::CLEARANCE);
    }
    let mut parsed_strokes = gerber.strokes.clone();
    parsed_strokes.sort_unstable();
    explicit.sort_unstable();
    assert_eq!(parsed_strokes, explicit);
}

fn preview_and_fab(
    mcp: &mut mcp::Session,
    revision: u64,
    side: Side,
    exhaustive: bool,
) -> (Vec<u8>, Gerber, Vec<u8>, Board) {
    let (selection, _) = mcp.tool("inspect", json!({"revision":revision,"view":"pour"}));
    let (fab, _) = mcp.tool("export", json!({"revision":revision,"format":"fab"}));
    let (preview, _) = mcp.tool("export", json!({"revision":revision,"side":side}));
    let (svg, _) = mcp.tool(
        "export",
        json!({"revision":revision,"side":side,"format":"svg"}),
    );
    let project: Project = serde_json::from_slice(&bytes(&preview, "native")).unwrap();
    let board = project.board(revision).unwrap();
    let expected: Vec<Paths> = serde_json::from_value(Value::Array(
        report(&selection)["fill"]["regions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|region| region["contours_um"].clone())
            .collect(),
    ))
    .unwrap();
    let resolved = etchline::pour::fill(board).unwrap();
    assert!(resolved.failure.is_none());
    assert_eq!(
        resolved
            .regions
            .into_iter()
            .map(|region| region.contours_um)
            .collect::<Vec<_>>(),
        expected
    );
    let files = zip(&fab);
    let outline = board.outline.unwrap();
    let top = read_gerber(&files["copper-top.gbr"], outline, Side::Top);
    let bottom = read_gerber(&files["copper-bottom.gbr"], outline, Side::Bottom);
    let (parsed, other) = if side == Side::Top {
        (top, bottom)
    } else {
        (bottom, top)
    };
    assert!(other.regions.is_empty());
    assert_eq!(svg_paths(&bytes(&svg, "svg"), outline, side), expected);
    matches_filled_geometry(&expected, &parsed.regions, exhaustive);
    compare_clearances(board, side, &parsed);
    println!(
        "revision {revision} has {} fill island(s), {} Gerber region(s)",
        expected.len(),
        parsed.regions.len()
    );
    (
        bytes(&fab, "zip"),
        parsed,
        bytes(&preview, "png"),
        board.clone(),
    )
}

fn thermal_edit(side: Side, max: [f64; 2]) -> Value {
    json!({"op":"copper_pour","net":"GND","layer":side,"min":[0,0],"max":max,
        "connection":"thermal","thermal_gap":0.3,"spoke_width":0.25})
}

#[test]
fn named_polygon_pour_clips_exports_and_rejects_invalid_edits_atomically() {
    let run = Run::new("polygon");
    let project = run.dir.join("mcp.etch");
    let artifacts = run.dir.join("mcp-artifacts");
    let mut session = mcp::Session::spawn(BIN, &project, &artifacts, None);
    let mut edits: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/copper-pour.json")).unwrap();
    edits.push(
        json!({"op":"copper_pour","id":"ground-plane","net":"GND","layer":"top",
        "polygon":[[1,1],[14,1],[14,6],[7,6],[7,14],[1,14]],
        "cutouts":[[[2,8],[4,8],[4,10],[2,10]]],"connection":"solid","clearance":0.6}),
    );
    let (applied, _) = session.tool("apply", json!({"revision":0,"edits":edits}));
    assert_eq!(applied["revision"], 1, "{applied}");
    let (help, _) = session.tool("inspect", json!({"topic":"edit:copper_pour"}));
    assert_eq!(
        help["help"]["schema"]["properties"]["cutouts"]["type"],
        "array"
    );
    let archive: Value = serde_json::from_slice(&fs::read(&project).unwrap()).unwrap();
    assert_eq!(archive["format"], 5);
    assert_eq!(
        archive["revisions"][1]["board"]["pours"]["ground-plane"]["layer"],
        "top"
    );
    let old_format = run.dir.join("pour-cutout-format4.etch");
    let mut old_archive = archive.clone();
    old_archive["format"] = json!(4);
    fs::write(&old_format, serde_json::to_vec(&old_archive).unwrap()).unwrap();
    let unsupported = Process::new(BIN)
        .args([
            "inspect",
            old_format.to_str().unwrap(),
            "1",
            run.dir.join("old-format-report").to_str().unwrap(),
            "--pour",
        ])
        .output()
        .unwrap();
    assert!(!unsupported.status.success());
    assert!(
        String::from_utf8_lossy(&unsupported.stderr)
            .contains("polygonal copper pour cutouts require Etchline project format 5")
    );
    assert_eq!(applied["pour"]["failure"], Value::Null, "{applied}");

    let (mcp_archive, gerber, png, board) = preview_and_fab(&mut session, 1, Side::Top, true);
    let polygon_pour = &board.pours["ground-plane"];
    assert_eq!(polygon_pour.id.as_deref(), Some("ground-plane"));
    assert!(polygon_pour.polygon.is_some());
    assert_eq!(polygon_pour.cutouts.len(), 1);
    assert!(gerber_at(&gerber.regions, 5000.0, 5000.5));
    assert!(!gerber_at(&gerber.regions, 3000.0, 9000.5));
    assert_eq!(pixel(&png, &board, Side::Top, [5000, 5000]), [225, 161, 83]);
    assert_eq!(pixel(&png, &board, Side::Top, [3000, 9000]), [26, 52, 51]);
    assert!(!gerber_at(&gerber.regions, 10000.0, 10000.5));

    let svg = session
        .tool("export", json!({"revision":1,"format":"svg"}))
        .0;
    let svg = fs::read_to_string(svg["svg"].as_str().unwrap()).unwrap();
    assert!(svg.contains("data-item=\"pour\""));
    assert!(svg.contains("fill-rule=\"evenodd\""));
    let (kicad_export, _) = session.request(
        "tools/call",
        json!({"name":"export","arguments":{"revision":1,"format":"kicad_pcb"}}),
    );
    assert_ne!(kicad_export["isError"], true, "{kicad_export}");

    let before = fs::read(&project).unwrap();
    let (rejected, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":1,"edits":[
            {"op":"copper_pour","id":"bad","net":"GND","layer":"top",
                "polygon":[[1,1],[10,10],[1,10],[10,1]],"connection":"solid"}
        ]}}),
    );
    assert_eq!(rejected["isError"], true, "{rejected}");
    assert_eq!(fs::read(&project).unwrap(), before);
    for cutout in [
        json!([[[20, 20], [22, 20], [22, 22], [20, 22]]]),
        json!([[[1, 8], [3, 8], [3, 10], [1, 10]]]),
        json!([
            [[2, 8], [4, 8], [4, 10], [2, 10]],
            [[3, 9], [5, 9], [5, 11], [3, 11]]
        ]),
        json!([
            [[2, 8], [6, 8], [6, 12], [2, 12]],
            [[3, 9], [5, 9], [5, 11], [3, 11]]
        ]),
    ] {
        let (rejected, _) = session.request(
            "tools/call",
            json!({"name":"apply","arguments":{"revision":1,"edits":[
                {"op":"copper_pour","id":"ground-plane","net":"GND","layer":"top",
                    "polygon":[[1,1],[14,1],[14,6],[7,6],[7,14],[1,14]],
                    "cutouts":cutout,"connection":"solid"}
            ]}}),
        );
        assert_eq!(rejected["isError"], true, "{rejected}");
        assert_eq!(fs::read(&project).unwrap(), before);
    }
    let (rejected, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":1,"edits":[
            {"op":"copper_pour","id":"ground-plane","net":"GND","layer":"top",
                "polygon":[[1,1],[14,1],[14,6],[7,6],[7,14],[1,14]],
                "connection":"solid","clearance":0}
        ]}}),
    );
    assert_eq!(rejected["isError"], true, "{rejected}");
    assert_eq!(fs::read(&project).unwrap(), before);
    session.close();

    let cli_project = run.dir.join("cli.etch");
    let cli_edits = run.dir.join("polygon-edits.json");
    fs::write(&cli_edits, serde_json::to_vec(&edits).unwrap()).unwrap();
    let cli_apply = cli(
        BIN,
        "apply",
        &cli_project,
        &["0", cli_edits.to_str().unwrap()],
    );
    assert_eq!(cli_apply["revision"], 1, "{cli_apply}");
    let cli_before = fs::read(&cli_project).unwrap();
    let bad_edits = run.dir.join("bad-polygon-edits.json");
    fs::write(
        &bad_edits,
        br#"[{"op":"copper_pour","id":"bad","net":"GND","layer":"top","polygon":[[1,1],[10,10],[1,10],[10,1]],"connection":"solid"}]"#,
    )
    .unwrap();
    let rejected = Process::new(BIN)
        .args([
            "apply",
            cli_project.to_str().unwrap(),
            "1",
            bad_edits.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert_eq!(fs::read(&cli_project).unwrap(), cli_before);
    let bad_cutouts = run.dir.join("bad-cutout-edits.json");
    fs::write(
        &bad_cutouts,
        br#"[{"op":"copper_pour","id":"ground-plane","net":"GND","layer":"top","polygon":[[1,1],[14,1],[14,6],[7,6],[7,14],[1,14]],"cutouts":[[[1,8],[3,8],[3,10],[1,10]]],"connection":"solid"}]"#,
    )
    .unwrap();
    let rejected = Process::new(BIN)
        .args([
            "apply",
            cli_project.to_str().unwrap(),
            "1",
            bad_cutouts.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("strictly inside"));
    assert_eq!(fs::read(&cli_project).unwrap(), cli_before);
    let cli_export = cli(
        BIN,
        "export",
        &cli_project,
        &[
            "1",
            run.dir.join("cli-artifacts").to_str().unwrap(),
            "--fab",
        ],
    );
    let mut archive = zip::ZipArchive::new(Cursor::new(mcp_archive)).unwrap();
    let mut mcp_copper = Vec::new();
    archive
        .by_name("copper-top.gbr")
        .unwrap()
        .read_to_end(&mut mcp_copper)
        .unwrap();
    assert_eq!(zip(&cli_export)["copper-top.gbr"], mcp_copper);

    let legacy_project = run.dir.join("legacy-named-pour.etch");
    let legacy_edits = run.dir.join("legacy-named-pour-edits.json");
    fs::write(&legacy_edits, serde_json::to_vec(&edits).unwrap()).unwrap();
    cli(
        BIN,
        "apply",
        &legacy_project,
        &["0", legacy_edits.to_str().unwrap()],
    );
    let mut saved: Value = serde_json::from_slice(&fs::read(&legacy_project).unwrap()).unwrap();
    let board = &mut saved["revisions"][1]["board"];
    board["pour"] = board["pours"]["ground-plane"].take();
    board.as_object_mut().unwrap().remove("pours");
    fs::write(&legacy_project, serde_json::to_vec(&saved).unwrap()).unwrap();
    let migrated = cli(
        BIN,
        "inspect",
        &legacy_project,
        &[
            "1",
            run.dir.join("legacy-migration-artifacts").to_str().unwrap(),
            "--pour",
        ],
    );
    let report: Value =
        serde_json::from_slice(&fs::read(migrated["report"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(report["pours_um"]["ground-plane"]["net"], "GND");
    assert_eq!(
        report["clearance_rules"]["ground-plane"]["requested_um"],
        600
    );
    assert_eq!(report["clearance_rules"]["ground-plane"]["source"], "pour");
    assert_eq!(
        report["clearance_rules"]["ground-plane"]["effective_minimum_um"],
        600
    );
}

#[test]
fn named_pours_resolve_on_separate_layers_and_delete_by_id() {
    let run = Run::new("multiple-layers");
    let project = run.dir.join("board.etch");
    let artifacts = run.dir.join("mcp-artifacts");
    let mut session = mcp::Session::spawn(BIN, &project, &artifacts, None);
    let mut edits: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/copper-pour.json")).unwrap();
    edits.extend([
        json!({"op":"copper_pour","id":"top-ground","net":"GND","layer":"top",
            "min":[1,1],"max":[14,14],"connection":"solid"}),
        json!({"op":"copper_pour","id":"bottom-ground","net":"GND","layer":"bottom",
            "min":[1,1],"max":[14,14],"connection":"solid"}),
    ]);
    let (applied, _) = session.tool("apply", json!({"revision":0,"edits":edits}));
    assert_eq!(applied["revision"], 1, "{applied}");
    assert_eq!(applied["pour"]["connected_pads"], 2);
    let (selection, _) = session.tool("inspect", json!({"revision":1,"view":"pour"}));
    let details = report(&selection);
    assert_eq!(details["pours_um"]["top-ground"]["layer"], "top");
    assert_eq!(details["pours_um"]["bottom-ground"]["layer"], "bottom");
    assert_eq!(
        details["fills"]["top-ground"]["regions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        details["fills"]["bottom-ground"]["regions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let baseline = fs::read(&project).unwrap();
    let (rejected, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":1,"edits":[
            {"op":"copper_pour","net":"GND","layer":"top",
                "min":[1,1],"max":[14,14],"connection":"solid"}
        ]}}),
    );
    assert_eq!(rejected["isError"], true, "{rejected}");
    assert_eq!(fs::read(&project).unwrap(), baseline);
    let (fabrication, _) = session.tool("export", json!({"revision":1,"format":"fab"}));
    let mcp_files = zip(&fabrication);
    let outline = Rect {
        min: [0, 0],
        max: [24_000, 16_000],
    };
    for (member, side) in [
        ("copper-top.gbr", Side::Top),
        ("copper-bottom.gbr", Side::Bottom),
    ] {
        let copper = read_gerber(&mcp_files[member], outline, side);
        assert!(!copper.regions.is_empty(), "{member}");
    }

    let cli_project = run.dir.join("cli.etch");
    let edit_path = run.dir.join("named-layer-pours.json");
    fs::write(&edit_path, serde_json::to_vec(&edits).unwrap()).unwrap();
    cli(
        BIN,
        "apply",
        &cli_project,
        &["0", edit_path.to_str().unwrap()],
    );
    let cli_fab = cli(
        BIN,
        "export",
        &cli_project,
        &[
            "1",
            run.dir.join("cli-artifacts").to_str().unwrap(),
            "--fab",
        ],
    );
    let cli_files = zip(&cli_fab);
    for member in ["copper-top.gbr", "copper-bottom.gbr"] {
        assert_eq!(cli_files[member], mcp_files[member], "{member}");
    }

    let (deleted, _) = session.tool(
        "apply",
        json!({"revision":1,"edits":[
            {"op":"delete_copper_pour","id":"bottom-ground"}
        ]}),
    );
    assert_eq!(deleted["revision"], 2, "{deleted}");
    let remaining = session
        .tool("inspect", json!({"revision":2,"view":"pour"}))
        .0;
    let remaining = report(&remaining);
    assert!(remaining["pours_um"].get("bottom-ground").is_none());
    assert!(remaining["pours_um"].get("top-ground").is_some());
    session.close();
}

#[test]
fn inner_layer_pours_fill_inspect_and_export_without_cross_layer_aliasing() {
    let run = Run::new("inner-layer-pours");
    let project = run.dir.join("board.etch");
    let artifacts = run.dir.join("artifacts");
    let mut session = mcp::Session::spawn(BIN, &project, &artifacts, None);
    let mut edits: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/copper-pour.json")).unwrap();
    edits.extend([
        json!({"op":"footprint","id":"TEST-SMD","revision":1,"description":"Top-side pad","source":"test","assembly":"bare_land","pads":{"1":{"at":[0,0],"diameter":1}}}),
        json!({"op":"place","id":"X1","part":"TEST-SMD","library_revision":1,"at":[3,12],"rotation":0,"side":"top"}),
        json!({"op":"connect","net":"GND","pads":["X1.1"]}),
        json!({"op":"set_copper_layers","inner":["plane-gnd"]}),
        json!({"op":"copper_pour","id":"outer-ground","net":"GND","layer":"top",
            "min":[1,1],"max":[14,14],"connection":"solid"}),
        json!({"op":"copper_pour","id":"inner-ground","net":"GND","layer":"plane-gnd",
            "min":[1,1],"max":[14,14],"connection":"solid"}),
    ]);
    let (applied, _) = session.tool("apply", json!({"revision":0,"edits":edits}));
    assert_eq!(applied["revision"], 1, "{applied}");
    let archive: Value = serde_json::from_slice(&fs::read(&project).unwrap()).unwrap();
    assert_eq!(archive["format"], 4);
    let old_format = run.dir.join("inner-pour-format3.etch");
    let mut old_archive = archive.clone();
    old_archive["format"] = json!(3);
    fs::write(&old_format, serde_json::to_vec(&old_archive).unwrap()).unwrap();
    let unsupported = Process::new(BIN)
        .args([
            "inspect",
            old_format.to_str().unwrap(),
            "1",
            run.dir.join("old-format-report").to_str().unwrap(),
            "--pour",
        ])
        .output()
        .unwrap();
    assert!(!unsupported.status.success());
    assert!(
        String::from_utf8_lossy(&unsupported.stderr)
            .contains("inner-layer copper pours require Etchline project format 4")
    );
    let (reply, _) = session.tool("inspect", json!({"revision":1,"view":"pour"}));
    let details = report(&reply);
    assert_eq!(details["pours_um"]["outer-ground"]["layer"], "top");
    assert_eq!(details["pours_um"]["inner-ground"]["layer"], "plane-gnd");
    assert_eq!(
        details["fills"]["outer-ground"]["regions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        details["fills"]["inner-ground"]["regions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(
        details["fills"]["outer-ground"]["connected_pads"]
            .as_array()
            .unwrap()
            .iter()
            .any(|pad| pad == "X1.1")
    );
    assert!(
        !details["fills"]["inner-ground"]["connected_pads"]
            .as_array()
            .unwrap()
            .iter()
            .any(|pad| pad == "X1.1")
    );
    let (fab, _) = session.tool("export", json!({"revision":1,"format":"fab"}));
    let files = zip(&fab);
    assert!(
        files["copper-L2.gbr"]
            .windows(13)
            .any(|window| window == b"Copper,L2,Inr")
    );
    let (svg, _) = session.tool(
        "export",
        json!({"revision":1,"format":"svg","inner_layer":"plane-gnd"}),
    );
    let svg = fs::read_to_string(svg["svg"].as_str().unwrap()).unwrap();
    assert!(svg.contains("data-item=\"pour\""));

    let (reordered, _) = session.tool(
        "apply",
        json!({"revision":1,"edits":[
            {"op":"set_copper_layers","inner":["plane-power","plane-gnd"]}
        ]}),
    );
    assert_eq!(reordered["revision"], 2, "{reordered}");
    let archive: Value = serde_json::from_slice(&fs::read(&project).unwrap()).unwrap();
    assert_eq!(
        archive["revisions"][2]["board"]["pours"]["inner-ground"]["layer"],
        "inner:1"
    );
    let (reordered_pour, _) = session.tool("inspect", json!({"revision":2,"view":"pour"}));
    let reordered_pour = report(&reordered_pour);
    assert_eq!(
        reordered_pour["pours_um"]["inner-ground"]["layer"],
        "plane-gnd"
    );
    let (reordered_fab, _) = session.tool("export", json!({"revision":2,"format":"fab"}));
    assert!(zip(&reordered_fab).contains_key("copper-L3.gbr"));

    let before = fs::read(&project).unwrap();
    let (remove_layer, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":2,"edits":[
            {"op":"set_copper_layers","inner":["plane-power"]}
        ]}}),
    );
    assert_eq!(remove_layer["isError"], true, "{remove_layer}");
    assert!(
        remove_layer["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("cannot remove an inner copper layer used by a copper pour")
    );
    assert_eq!(fs::read(&project).unwrap(), before);
    let (rejected, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":2,"edits":[
            {"op":"copper_pour","id":"bad","net":"GND","layer":"not-a-layer",
                "min":[1,1],"max":[14,14],"connection":"solid"}
        ]}}),
    );
    assert_eq!(rejected["isError"], true, "{rejected}");
    assert!(
        rejected["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("unknown copper pour layer")
    );
    assert_eq!(fs::read(&project).unwrap(), before);

    let cli_project = run.dir.join("cli-board.etch");
    let cli_edits = run.dir.join("cli-edits.json");
    fs::write(&cli_edits, serde_json::to_vec(&edits).unwrap()).unwrap();
    cli(
        BIN,
        "apply",
        &cli_project,
        &["0", cli_edits.to_str().unwrap()],
    );
    let cli_inspection = cli(
        BIN,
        "inspect",
        &cli_project,
        &["1", run.dir.join("cli-inspect").to_str().unwrap(), "--pour"],
    );
    assert_eq!(
        report(&cli_inspection)["pours_um"]["inner-ground"]["layer"],
        "plane-gnd"
    );
    let cli_svg = cli(
        BIN,
        "export",
        &cli_project,
        &[
            "1",
            run.dir.join("cli-svg").to_str().unwrap(),
            "--svg",
            "--inner-layer",
            "plane-gnd",
        ],
    );
    assert!(
        fs::read_to_string(cli_svg["svg"].as_str().unwrap())
            .unwrap()
            .contains("data-item=\"pour\"")
    );
    let cli_before = fs::read(&cli_project).unwrap();
    let cli_bad = run.dir.join("cli-bad-pour.json");
    fs::write(
        &cli_bad,
        br#"[{"op":"copper_pour","id":"bad","net":"GND","layer":"not-a-layer","min":[1,1],"max":[14,14],"connection":"solid"}]"#,
    )
    .unwrap();
    let failed = Process::new(BIN)
        .args([
            "apply",
            cli_project.to_str().unwrap(),
            "1",
            cli_bad.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("unknown copper pour layer"));
    assert_eq!(fs::read(&cli_project).unwrap(), cli_before);
}

#[test]
fn changing_one_pour_preserves_an_independent_layers_fill_output() {
    let run = Run::new("fill-layer-recompute");
    let project = run.dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &project, &run.dir.join("artifacts"), None);
    let mut edits: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/copper-pour.json")).unwrap();
    edits.extend([
        json!({"op":"set_copper_layers","inner":["plane-gnd"]}),
        json!({"op":"copper_pour","id":"top","net":"GND","layer":"top",
            "min":[1,1],"max":[14,14],"connection":"solid"}),
        json!({"op":"copper_pour","id":"inner","net":"GND","layer":"plane-gnd",
            "min":[1,1],"max":[14,14],"connection":"solid"}),
    ]);
    let (first_commit, _) = session.tool("apply", json!({"revision":0,"edits":edits}));
    assert_eq!(first_commit["revision"], 1, "{first_commit}");
    let (before, _) = session.tool("inspect", json!({"revision":1,"view":"pour"}));
    let before = report(&before);

    let (second_commit, _) = session.tool(
        "apply",
        json!({"revision":1,"edits":[
            {"op":"copper_pour","id":"top","net":"GND","layer":"top",
                "min":[2,2],"max":[12,12],"connection":"solid"}
        ]}),
    );
    assert_eq!(second_commit["revision"], 2, "{second_commit}");
    let (after, _) = session.tool("inspect", json!({"revision":2,"view":"pour"}));
    let after = report(&after);
    assert_ne!(before["fills"]["top"], after["fills"]["top"]);
    assert_eq!(before["fills"]["inner"], after["fills"]["inner"]);
    session.close();
}

fn pixel(data: &[u8], board: &Board, side: Side, [x, y]: Point) -> [u8; 3] {
    let mut reader = png::Decoder::new(Cursor::new(data)).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    let outline = board.outline.unwrap();
    let [dx, dy] = std::array::from_fn::<_, 2, _>(|i| outline.max[i] - outline.min[i]);
    let scale = (1040.0 / f64::from(dx.max(dy))).min(0.045);
    let board_width = (f64::from(dx) * scale).ceil() as usize;
    let x = if side == Side::Bottom {
        outline.max[0] - x
    } else {
        x - outline.min[0]
    };
    let x = (f64::from(x) * scale).round() as usize + (info.width as usize - board_width) / 2;
    let y = (f64::from(y - outline.min[1]) * scale).round() as usize + 24;
    pixels[(y * info.width as usize + x) * 3..][..3]
        .try_into()
        .unwrap()
}

#[test]
fn thermal_pours_accept_deterministic_45_degree_spokes() {
    let run = Run::new("diagonal-thermal-spokes");
    let project = run.dir.join("board.etch");
    let artifacts = run.dir.join("artifacts");
    let mut session = mcp::Session::spawn(BIN, &project, &artifacts, None);
    let mut edits: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/copper-pour.json")).unwrap();
    let mut pour = thermal_edit(Side::Bottom, [24.0, 16.0]);
    pour["thermal_spokes"] = json!("both");
    edits.push(pour);
    let (applied, _) = session.tool("apply", json!({"revision":0,"edits":edits}));
    assert_eq!(applied["revision"], 1, "{applied}");
    let inspect = session
        .tool("inspect", json!({"revision":1,"view":"pour"}))
        .0;
    let fill = report(&inspect)["fill"].clone();
    let counts = fill["thermal_spokes"].as_object().unwrap();
    assert!(
        counts.values().any(|count| count.as_u64().unwrap() > 4),
        "{fill}"
    );
    let first = session
        .tool("export", json!({"revision":1,"format":"fab"}))
        .0;
    let second = session
        .tool("export", json!({"revision":1,"format":"fab"}))
        .0;
    assert_eq!(bytes(&first, "zip"), bytes(&second, "zip"));
    let batch = run.dir.join("thermal-replacement.json");
    let mut replacement = thermal_edit(Side::Bottom, [24.0, 16.0]);
    replacement["thermal_spokes"] = json!("both");
    fs::write(&batch, serde_json::to_vec(&[replacement]).unwrap()).unwrap();
    let cli_apply = cli(BIN, "apply", &project, &["1", batch.to_str().unwrap()]);
    assert_eq!(cli_apply["revision"], 2, "{cli_apply}");
    let cli_fill = cli(
        BIN,
        "inspect",
        &project,
        &["2", artifacts.to_str().unwrap(), "--pour"],
    );
    let (mcp_fill, _) = session.tool("inspect", json!({"revision":2,"view":"pour"}));
    assert_eq!(report(&cli_fill), report(&mcp_fill));
    assert!(
        report(&cli_fill)["fill"]["thermal_spokes"]
            .as_object()
            .unwrap()
            .values()
            .any(|count| count.as_u64().unwrap() > 4)
    );
    let before_rejection = fs::read(&project).unwrap();
    let (rejected, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":2,"edits":[{
            "op":"copper_pour","net":"GND","layer":"bottom",
            "min":[0,0],"max":[24,16],"connection":"solid",
            "thermal_spokes":"diagonal"
        }]}}),
    );
    assert_eq!(rejected["isError"], true, "{rejected}");
    assert_eq!(fs::read(&project).unwrap(), before_rejection);
}

#[test]
fn pour_priority_resolves_same_layer_overlap_with_net_clearance_and_stable_ties() {
    let run = Run::new("priority");
    let project = run.dir.join("board.etch");
    let artifacts = run.dir.join("artifacts");
    let mut session = mcp::Session::spawn(BIN, &project, &artifacts, None);
    let mut edits: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/copper-pour.json")).unwrap();
    edits.extend([
        json!({"op":"copper_pour","id":"a-ground","net":"GND","layer":"bottom",
            "min":[1,1],"max":[10,15],"connection":"solid","clearance":0.7}),
        json!({"op":"copper_pour","id":"b-power","net":"POWER","layer":"bottom",
            "min":[8,10],"max":[16,14],"connection":"solid","clearance":0.1}),
    ]);
    let (applied, _) = session.tool("apply", json!({"revision":0,"edits":edits}));
    assert_eq!(applied["revision"], 1, "{applied}");
    let report_for = |session: &mut mcp::Session, revision| {
        let reply = session
            .tool("inspect", json!({"revision":revision,"view":"pour"}))
            .0;
        report(&reply)
    };
    let priority_a = report_for(&mut session, 1);
    assert_eq!(priority_a["clearance_rules"]["a-ground"]["source"], "pour");
    assert_eq!(priority_a["clearance_rules"]["b-power"]["source"], "rules");
    assert_eq!(
        priority_a["clearance_rules"]["b-power"]["effective_minimum_um"],
        350
    );
    let paths = |report: &Value, id: &str| -> Paths {
        report["fills"][id]["regions"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|region| region["contours_um"].as_array().unwrap())
            .map(|path| serde_json::from_value(path.clone()).unwrap())
            .collect()
    };
    let ground = paths(&priority_a, "a-ground");
    let power = paths(&priority_a, "b-power");
    assert!(gerber_at(&ground, 9_000.0, 12_000.5));
    assert!(!gerber_at(&power, 9_000.0, 12_000.5));
    assert!(!gerber_at(&power, 10_200.0, 12_000.5));
    assert!(!gerber_at(&power, 10_600.0, 12_000.5));
    assert!(gerber_at(&power, 10_800.0, 12_000.5));
    assert!(gerber_at(&power, 11_000.0, 12_000.5));

    let before = session
        .tool("export", json!({"revision":1,"format":"fab"}))
        .0;
    let repeated = session
        .tool("export", json!({"revision":1,"format":"fab"}))
        .0;
    assert_eq!(bytes(&before, "zip"), bytes(&repeated, "zip"));

    let (swapped, _) = session.tool(
        "apply",
        json!({"revision":1,"edits":[
            {"op":"copper_pour","id":"b-power","net":"POWER","layer":"bottom",
                "min":[8,10],"max":[16,14],"connection":"solid","priority":5}
        ]}),
    );
    assert_eq!(swapped["revision"], 2, "{swapped}");
    let priority_b = report_for(&mut session, 2);
    let ground = paths(&priority_b, "a-ground");
    let power = paths(&priority_b, "b-power");
    assert!(!gerber_at(&ground, 9_000.0, 12_000.5));
    assert!(gerber_at(&power, 9_000.0, 12_000.5));
    assert_eq!(priority_b["pours_um"]["b-power"]["priority"], 5);
    let ownership = report(
        &session
            .tool(
                "inspect",
                json!({
                    "revision":2,"view":"pour","ownership":{"at":[9,12],"layer":"bottom"}
                }),
            )
            .0,
    )["ownership"]
        .clone();
    assert_eq!(ownership["at_um"], json!([9000, 12000]));
    assert_eq!(ownership["owners"][0]["pour"], "b-power");
    assert_eq!(ownership["candidates"][0]["status"], "filled");
    assert_eq!(ownership["candidates"][0]["pour"], "b-power");
    assert_eq!(ownership["candidates"][1]["pour"], "a-ground");
    assert_eq!(ownership["candidates"][1]["status"], "higher_priority_fill");
    let before = fs::read(&project).unwrap();
    let swapped = report(
        &session
            .tool(
                "inspect",
                json!({
                    "revision":2,"view":"pour","priority_swap":["b-power","a-ground"]
                }),
            )
            .0,
    )["priority_swap"]
        .clone();
    assert!(
        swapped["pours"]["a-ground"]["area_change_um2"]
            .as_f64()
            .unwrap()
            > 0.0
    );
    assert!(
        swapped["pours"]["b-power"]["area_change_um2"]
            .as_f64()
            .unwrap()
            < 0.0
    );
    assert!(swapped["pours"]["a-ground"]["after_connected_pads"].is_array());
    assert!(swapped["pours"]["b-power"]["lost_pads"].is_array());
    assert_eq!(fs::read(&project).unwrap(), before);

    let rejected = session.request("tools/call", json!({
        "name":"apply","arguments":{"revision":2,"edits":[
            {"op":"set_pour_priorities","priorities":[{"id":"a-ground","priority":6},{"id":"a-ground","priority":7}]}
        ]}
    })).0;
    assert_eq!(rejected["isError"], true);
    assert_eq!(fs::read(&project).unwrap(), before);

    let committed = session.tool("apply", json!({"revision":2,"edits":[
        {"op":"set_pour_priorities","priorities":[{"id":"a-ground","priority":5},{"id":"b-power","priority":0}]}
    ]})).0;
    assert_eq!(committed["revision"], 3);
    let rechecked = report_for(&mut session, 3);
    assert_eq!(rechecked["pours_um"]["a-ground"]["priority"], 5);
    assert!(gerber_at(&paths(&rechecked, "a-ground"), 9000.0, 12000.5));
    session.close();
}

#[test]
fn mcp_fill_matches_copper_regions_previews_and_historical_cli_exports() {
    let run = Run::new("fixture");
    let project = run.dir.join("board.etch");
    let artifacts = run.dir.join("artifacts");
    let transcript = File::create(run.dir.join("mcp-requests.jsonl")).unwrap();
    let mut mcp = mcp::Session::spawn(BIN, &project, &artifacts, Some(transcript));
    let (help, _) = mcp.tool("inspect", json!({"topic":"net_classes"}));
    assert_eq!(help["help"]["review"]["view"], "rules");
    let mut edits: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/copper-pour.json")).unwrap();
    edits.push(thermal_edit(Side::Bottom, [24.0, 16.0]));
    let (initial, _) = mcp.tool(
        "apply",
        json!({"revision":0,"edits":edits,"route":"route POWER through 8,11"}),
    );
    assert_eq!(initial["unresolved"], json!([]));
    assert_eq!(
        initial["pour"],
        json!({"connected_pads":2,"failure":null,"regions":1,"removed_islands":1})
    );
    let (rules, _) = mcp.tool("inspect", json!({"view":"rules"}));
    let rules = report(&rules);
    assert_eq!(rules["nets"]["POWER"]["minimums_um"]["trace_width"], 500);
    assert_eq!(rules["nets"]["FAST"]["minimums_um"]["clearance"], 400);
    assert_eq!(rules["nets"]["CONTROL"]["class"], "control");
    assert_eq!(rules["nets"]["GND"]["class"], "default");
    assert_eq!(rules["issues"], json!([]));
    let (drc, _) = mcp.tool("inspect", json!({}));
    assert_eq!(drc["issue_count"], 0, "{}", report(&drc));
    let (thermal_zip, gerber, png, board) = preview_and_fab(&mut mcp, 1, Side::Bottom, true);
    let legacy_board = serde_json::to_value(&board).unwrap();
    assert_eq!(
        legacy_board["pour"],
        json!({"net":"GND","layer":"bottom","bounds":{"min":[0,0],"max":[24000,16000]},
            "connection":"thermal","thermal_gap":300,"spoke_width":250})
    );
    assert!(!legacy_board.as_object().unwrap().contains_key("pours"));
    let restored: Board = serde_json::from_value(legacy_board).unwrap();
    let restored_fill = etchline::pour::fill(&restored).unwrap();
    assert_eq!(
        (
            restored_fill.regions.len(),
            restored_fill.removed_islands.len(),
            restored_fill.connected_pads.len(),
            restored_fill.failure
        ),
        (1, 1, 2, None)
    );
    let routed: Vec<_> = board
        .tracks
        .values()
        .filter(|track| track.net == "POWER")
        .collect();
    assert!(routed.iter().all(|track| track.width == 500));
    assert!(
        routed
            .iter()
            .any(|track| geometry::point_distance([8000, 11000], track.a, track.b) == 0.0)
    );
    assert!(
        board
            .vias
            .values()
            .any(|via| via.net == "POWER" && via.diameter == 900 && via.drill == 450)
    );
    for (x, y, present) in [
        (3980.0, 4000.5, true),
        (11980.0, 4000.5, true),
        (3650.0, 4650.5, false),
        (3000.0, 4000.5, false),
        (100.0, 4000.5, false),
        (7000.0, 6440.5, false),
        (7000.0, 6650.5, true),
        (7000.0, 9100.5, false),
        (7000.0, 9240.5, true),
        (17000.0, 5000.5, false),
        (22000.0, 10000.5, false),
    ] {
        assert_eq!(gerber_at(&gerber.regions, x, y), present, "{x},{y}");
    }
    assert_eq!(
        pixel(&png, &board, Side::Bottom, [3980, 4000]),
        [107, 175, 224]
    );
    assert_eq!(
        pixel(&png, &board, Side::Bottom, [3650, 4650]),
        [26, 52, 51]
    );
    assert_eq!(
        pixel(&png, &board, Side::Bottom, [3000, 4000]),
        [10, 15, 21]
    );
    assert_eq!(
        pixel(&png, &board, Side::Bottom, [22000, 10000]),
        [26, 52, 51]
    );

    let mut ring = Vec::new();
    for (index, (from, to)) in [
        ([9.7, 2.7], [12.3, 2.7]),
        ([12.3, 2.7], [12.3, 5.3]),
        ([12.3, 5.3], [9.7, 5.3]),
        ([9.7, 5.3], [9.7, 2.7]),
    ]
    .into_iter()
    .enumerate()
    {
        ring.push(
            json!({"op":"track","id":format!("block-{index}"),"net":"CONTROL","side":"bottom",
            "from":from,"to":to,"width":0.2}),
        );
    }
    let (blocked, _) = mcp.tool("apply", json!({"revision":1,"edits":ring}));
    assert_eq!(blocked["pour"]["connected_pads"], 1);
    assert!(blocked["pour"]["removed_islands"].as_u64().unwrap() >= 1);
    let (details, _) = mcp.tool("inspect", json!({"view":"pour","revision":2}));
    let details = report(&details);
    assert_eq!(details["fill"]["thermal_spokes"]["G2.1"], 0);
    assert_eq!(details["fill"]["connected_pads"], json!(["G1.1"]));
    let (drc, _) = mcp.tool("inspect", json!({"revision":2}));
    assert!(
        report(&drc)["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "unconnected" && issue["net"] == "GND")
    );
    let (_, blocked_gerber, _, _) = preview_and_fab(&mut mcp, 2, Side::Bottom, true);
    assert!(!gerber_at(&blocked_gerber.regions, 11980.0, 4000.5));

    let (solid, _) = mcp.tool("apply", json!({"revision":2,"edits":[
        {"op":"copper_pour","net":"GND","layer":"top","min":[0,0],"max":[16,16],"connection":"solid"}
    ]}));
    assert_eq!(solid["pour"]["connected_pads"], 2);
    let (_, solid_gerber, solid_png, solid_board) = preview_and_fab(&mut mcp, 3, Side::Top, true);
    assert!(gerber_at(&solid_gerber.regions, 3650.0, 4650.5));
    assert!(!gerber_at(&solid_gerber.regions, 16500.0, 4650.5));
    assert_eq!(
        pixel(&solid_png, &solid_board, Side::Top, [3650, 4650]),
        [225, 161, 83]
    );

    let (raised, _) = mcp.tool("apply", json!({"revision":3,"edits":[
        {"op":"net_class","name":"power","revision":2,"trace_width":0.6,"clearance":0.45,"via_land":1.0,"via_drill":0.5}
    ]}));
    assert_eq!(raised["revision"], 4);
    let (rules, _) = mcp.tool("inspect", json!({"view":"rules"}));
    let rules = report(&rules);
    let violations = rules["issues"].as_array().unwrap();
    for (code, kind) in [("trace_width", "track/"), ("via_size", "via/")] {
        assert!(
            violations.iter().any(|issue| issue["code"] == code
                && issue["net"] == "POWER"
                && issue["items"][0].as_str().unwrap().starts_with(kind)),
            "{rules}"
        );
    }
    let now = cli(
        BIN,
        "inspect",
        &project,
        &["4", artifacts.to_str().unwrap(), "--rules"],
    );
    assert_eq!(report(&now), rules);

    let (failed, _) = mcp.tool("apply", json!({"revision":4,"edits":[
        {"op":"copper_pour","net":"GND","layer":"top","min":[30,0],"max":[34,16],"connection":"solid"}
    ]}));
    assert!(
        failed["pour"]["failure"]
            .as_str()
            .unwrap()
            .contains("edge setback")
    );
    let (draft, _) = mcp.tool("export", json!({"revision":5,"format":"fab"}));
    assert_eq!(draft["check_status"], "fail");
    let files = zip(&draft);
    let manifest: Value = serde_json::from_slice(&files["manifest.json"]).unwrap();
    assert_eq!(manifest["source_revision"], 5);
    assert_eq!(
        manifest["copper_pour"]["failure"],
        failed["pour"]["failure"]
    );
    assert!(
        manifest["checks"]["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "pour_fill_failed"
                && issue["reason"] == failed["pour"]["failure"])
    );
    assert!(
        read_gerber(&files["copper-top.gbr"], board.outline.unwrap(), Side::Top)
            .regions
            .is_empty()
    );

    let (undone, _) = mcp.tool("tx", json!({"action":"undo","revision":5}));
    assert_eq!(undone["revision"], 6);
    let (head, _) = mcp.tool("inspect", json!({"view":"pour"}));
    assert_eq!(head["pour"]["failure"], Value::Null);
    let historical = cli(
        BIN,
        "export",
        &project,
        &["1", artifacts.to_str().unwrap(), "--fab"],
    );
    assert_eq!(bytes(&historical, "zip"), thermal_zip);
    let historical_cli = cli(
        BIN,
        "inspect",
        &project,
        &["1", artifacts.to_str().unwrap(), "--pour"],
    );
    let (historical_mcp, _) = mcp.tool("inspect", json!({"revision":1,"view":"pour"}));
    assert_eq!(report(&historical_cli), report(&historical_mcp));
    mcp.close();
}

#[test]
fn manual_copper_uses_the_stricter_clearance_and_preserves_board_minima() {
    use etchline::{model::edit, parts};
    let mut board = Board::default();
    for change in
        serde_json::from_str::<Vec<_>>(include_str!("../fixtures/copper-pour.json")).unwrap()
    {
        edit(&mut board, change, parts::get).unwrap();
    }
    let apply = |board: &mut Board, change: Value| {
        edit(board, serde_json::from_value(change).unwrap(), parts::get)
    };
    apply(
        &mut board,
        json!({"op":"track","id":"near","net":"CONTROL","side":"bottom",
        "from":[6,6.48],"to":[9,6.48],"width":0.2}),
    )
    .unwrap();
    apply(
        &mut board,
        json!({"op":"via","id":"small","net":"POWER","at":[14,9],
        "diameter":0.6,"drill":0.3}),
    )
    .unwrap();
    apply(
        &mut board,
        json!({"op":"via","id":"legacy-minimum","net":"GND","at":[1,9],
        "diameter":0.5,"drill":0.25}),
    )
    .unwrap();
    let issues = geometry::check(&board);
    assert!(
        issues
            .iter()
            .any(|issue| issue.code == "clearance" && issue.items == ["track/near", "track/fast"])
    );
    assert!(
        issues
            .iter()
            .any(|issue| issue.code == "via_size" && issue.items == ["via/small"])
    );
    assert!(
        !issues
            .iter()
            .any(|issue| issue.items.iter().any(|item| item == "via/legacy-minimum"))
    );
    let before = board.clone();
    assert!(
        apply(
            &mut board,
            json!({"op":"net_class","name":"power","revision":1,
        "trace_width":0.5,"clearance":0.35,"via_land":0.9,"via_drill":0.45})
        )
        .is_err()
    );
    assert!(
        apply(
            &mut board,
            json!({"op":"net_class","name":"power","revision":2,
        "trace_width":0.5,"clearance":0.35,"via_land":0.65,"via_drill":0.45})
        )
        .is_err()
    );
    assert_eq!(board, before);
    apply(
        &mut board,
        json!({"op":"assign_net_class","net":"POWER","class":"control"}),
    )
    .unwrap();
    assert_eq!(board.net_rules("POWER").trace_width, 200);
    assert_eq!(board.net_assignments.len(), 3);
    apply(
        &mut board,
        json!({"op":"assign_net_class","net":"POWER","class":"default"}),
    )
    .unwrap();
    assert_eq!(board.routing_via("POWER"), [600, 300]);
    assert_eq!(board.net_assignments.len(), 2);
}

#[test]
fn rectangular_keepout_preserves_clearance_and_hatch_in_historical_exports() {
    let run = Run::new("rectangle-keepout");
    let project = run.dir.join("board.etch");
    let artifacts = run.dir.join("artifacts");
    let mut session = mcp::Session::spawn(BIN, &project, &artifacts, None);
    let (applied, _) = session.tool(
        "apply",
        json!({"revision":0,"edits":[
            {"op":"outline","min":[0,0],"max":[10,10]},
            {"op":"footprint","id":"LAND","revision":1,"description":"Test land","source":"Etchline fixture",
                "pads":{"1":{"at":[0,0],"diameter":1}}},
            {"op":"place","id":"A","part":"LAND","library_revision":1,"at":[2,2],"rotation":0,"side":"top"},
            {"op":"place","id":"B","part":"LAND","library_revision":1,"at":[8,8],"rotation":0,"side":"top"},
            {"op":"connect","net":"GND","pads":["A.1","B.1"]},
            {"op":"track","id":"crossing","net":"GND","side":"bottom","from":[2,5],"to":[8,5],"width":0.2},
            {"op":"copper_pour","net":"GND","layer":"top","min":[0,0],"max":[10,10],"connection":"solid"}
        ]}),
    );
    assert_eq!(applied["revision"], 1);
    let edits = run.dir.join("keepout.json");
    fs::write(
        &edits,
        br#"[{"op":"keepout","id":"clear","min":[4,4],"max":[6,6]}]"#,
    )
    .unwrap();
    assert_eq!(
        cli(BIN, "apply", &project, &["1", edits.to_str().unwrap()])["revision"],
        2
    );

    let (_, before, _, _) = preview_and_fab(&mut session, 1, Side::Top, false);
    let (_, after, png, board) = preview_and_fab(&mut session, 2, Side::Top, false);
    assert!(gerber_at(&before.regions, 4400., 4500.));
    assert!(!gerber_at(&after.regions, 4400., 4500.));
    assert!(!gerber_at(&after.regions, 3900., 4500.));
    assert!(gerber_at(&after.regions, 3800., 4500.));
    assert_eq!(
        pixel(&png, &board, Side::Top, [4400, 4500]),
        [149, 100, 101]
    );
    let (inspection, _) = session.tool("inspect", json!({"revision":2}));
    assert!(
        report(&inspection)["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| {
                issue["code"] == "keepout" && issue["items"] == json!(["track/crossing", "clear"])
            })
    );
    session.close();
}

#[test]
fn point_contact_between_islands_does_not_connect_ground_pads() {
    use etchline::{model::edit, parts};
    let mut board = Board::default();
    let edits = json!([
        {"op":"outline","min":[0,0],"max":[10,10]},
        {"op":"keepout","id":"top-left","min":[0,0],"max":[4.85,4.85]},
        {"op":"keepout","id":"bottom-right","min":[5.15,5.15],"max":[10,10]},
        {"op":"footprint","id":"LAND","revision":1,"description":"Test land","source":"Etchline fixture",
            "pads":{"1":{"at":[0,0],"diameter":1}}},
        {"op":"place","id":"A","part":"LAND","library_revision":1,"at":[2,8],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"LAND","library_revision":1,"at":[8,2],"rotation":0,"side":"top"},
        {"op":"connect","net":"GND","pads":["A.1","B.1"]},
        {"op":"copper_pour","net":"GND","layer":"top","min":[0,0],"max":[10,10],"connection":"solid"}
    ]);
    for change in serde_json::from_value::<Vec<_>>(edits).unwrap() {
        edit(&mut board, change, parts::get).unwrap();
    }
    let fill = etchline::pour::fill(&board).unwrap();
    assert!(fill.failure.is_none());
    assert_eq!(fill.regions.len(), 2);
    assert_eq!(
        fill.connected_pads,
        BTreeSet::from(["A.1".into(), "B.1".into()])
    );
    assert!(
        geometry::check(&board)
            .iter()
            .any(|issue| issue.code == "unconnected" && issue.net.as_deref() == Some("GND"))
    );
}

#[test]
#[ignore = "requires the editable eight-port sensor logger project"]
fn sensor_logger_checkpoint() {
    let run = Run::new("sensor");
    let source = std::env::var_os("ETCHLINE_SENSOR_PROJECT").expect("set ETCHLINE_SENSOR_PROJECT");
    let project = run.dir.join("sensor-logger.etch");
    fs::copy(source, &project).unwrap();
    let artifacts = run.dir.join("artifacts");
    let transcript = File::create(run.dir.join("mcp-requests.jsonl")).unwrap();
    let mut mcp = mcp::Session::spawn(BIN, &project, &artifacts, Some(transcript));
    let (original, _) = mcp.tool("tx", json!({"action":"status"}));
    assert_eq!(original["revision"], 32);
    let (power, _) = mcp.tool(
        "apply",
        json!({"revision":32,
        "route":"route 3V3 through 10,20",
        "edits":[
            {"op":"net_class","name":"power","revision":1,"trace_width":0.38,
                "clearance":0.18,"via_land":0.78,"via_drill":0.45},
            {"op":"net_class","name":"i2c","revision":1,"trace_width":0.22,
                "clearance":0.15,"via_land":0.6,"via_drill":0.3},
            {"op":"net_class","name":"rs485","revision":1,"trace_width":0.24,
                "clearance":0.2,"via_land":0.68,"via_drill":0.35},
            {"op":"assign_net_class","net":"3V3","class":"power"},
            {"op":"assign_net_class","net":"SDA_UP","class":"i2c"},
            {"op":"assign_net_class","net":"SCL_UP","class":"i2c"},
            {"op":"assign_net_class","net":"RS_A","class":"rs485"},
            {"op":"assign_net_class","net":"RS_B","class":"rs485"},
            {"op":"via","id":"power-waypoint","net":"3V3","at":[10,20],"diameter":0.78,"drill":0.45}
        ]}),
    );
    println!("sensor power route: {power}");
    let (routes, _) = mcp.tool("apply", json!({"revision":33,"route":"route"}));
    println!("sensor explicit router: {routes}");
    let (filled, _) = mcp.tool(
        "apply",
        json!({"revision":34,"edits":[thermal_edit(Side::Bottom, [95.0,75.0])]}),
    );
    assert_eq!(filled["pour"]["failure"], Value::Null, "{filled}");
    let (drc, _) = mcp.tool("inspect", json!({"revision":35}));
    println!("sensor final DRC: {drc}; fill: {}", filled["pour"]);
    let (rules, _) = mcp.tool("inspect", json!({"revision":35,"view":"rules"}));
    assert_eq!(
        report(&rules)["nets"]["3V3"]["minimums_um"]["via_land"],
        780
    );
    let (fab, _, _, board) = preview_and_fab(&mut mcp, 35, Side::Bottom, false);
    assert!(board.tracks.values().any(|track| track.net == "3V3"
        && track.width == 380
        && geometry::point_distance([10000, 20000], track.a, track.b) == 0.0));
    let via = &board.vias["power-waypoint"];
    assert_eq!(
        (via.net.as_str(), via.diameter, via.drill),
        ("3V3", 780, 450)
    );
    assert!(
        geometry::check(&board)
            .iter()
            .all(|issue| issue.code == "unconnected"),
        "sensor draft should contain only unresolved connectivity"
    );
    let cli_fab = cli(
        BIN,
        "export",
        &project,
        &["35", artifacts.to_str().unwrap(), "--fab"],
    );
    assert_eq!(bytes(&cli_fab, "zip"), fab);
    let mut times = Vec::new();
    for _ in 0..11 {
        let started = Instant::now();
        let fill = etchline::pour::fill(&board).unwrap();
        times.push(started.elapsed());
        assert!(fill.failure.is_none());
    }
    times.sort_unstable();
    println!(
        "sensor fill min {:?}, median {:?}, max {:?}",
        times[0], times[5], times[10]
    );
    let (undone, _) = mcp.tool("tx", json!({"action":"undo","revision":35}));
    assert_eq!(undone["revision"], 36);
    let (head, _) = mcp.tool("inspect", json!({"view":"pour"}));
    assert_eq!(head["pour"], Value::Null);
    let (old, _) = mcp.tool("export", json!({"revision":35,"format":"fab"}));
    assert_eq!(bytes(&old, "zip"), fab);
    mcp.close();
}

#[test]
#[ignore = "requires the existing USB-to-UART project and stripped silkscreen baseline"]
fn existing_usb_revisions_export_byte_identical_fabrication() {
    let run = Run::new("usb");
    let usb = std::env::var_os("ETCHLINE_USB_PROJECT").expect("set ETCHLINE_USB_PROJECT");
    let baseline =
        std::env::var_os("ETCHLINE_SILKSCREEN_BASELINE").expect("set ETCHLINE_SILKSCREEN_BASELINE");
    let project = run.dir.join("usb-uart.etch");
    fs::copy(usb, &project).unwrap();
    let artifacts = run.dir.join("current");
    let baseline_dir = run.dir.join("baseline");
    let mut mcp = mcp::Session::spawn(BIN, &project, &artifacts, None);
    for revision in [2, 3] {
        let old = cli(
            &baseline,
            "export",
            &project,
            &[
                &revision.to_string(),
                baseline_dir.to_str().unwrap(),
                "--fab",
            ],
        );
        let (after, _) = mcp.tool("export", json!({"revision":revision,"format":"fab"}));
        let old = bytes(&old, "zip");
        let after = bytes(&after, "zip");
        assert_eq!(old, after);
        use sha2::{Digest, Sha256};
        println!(
            "USB-to-UART r{revision}: {:x} ({} bytes)",
            Sha256::digest(&after),
            after.len()
        );
    }
    mcp.close();
}

#[test]
fn solid_pour_preserves_one_micrometer_necks_but_splits_at_tangency() {
    use etchline::model::{Board, Edit, edit};
    use etchline::{parts, pour};

    for (neck_um, regions) in [(-1, 2), (0, 2), (1, 1), (2, 1)] {
        let mut board = Board::default();
        let edits: Vec<Edit> = serde_json::from_value(json!([
            {"op":"outline","min":[0,0],"max":[20,14]},
            {"op":"footprint","id":"LAND","revision":1,"description":"Pour contact","source":"test",
             "pads":{"1":{"at":[0,0],"diameter":0.8}}},
            {"op":"place","id":"A","part":"LAND","library_revision":1,"at":[5,7],"rotation":0,"side":"top"},
            {"op":"place","id":"B","part":"LAND","library_revision":1,"at":[15,7],"rotation":0,"side":"top"},
            {"op":"connect","net":"GND","pads":["A.1","B.1"]},
            {"op":"copper_pour","id":"fill","net":"GND","layer":"top","min":[2,2],"max":[18,12],"connection":"solid"},
            {"op":"keepout","id":"slot","min":[9,1],
             "max":[11,f64::from(11_850-neck_um)/1000.0],
             "restrictions":{"tracks":false,"vias":false,"pads":false,"components":false}}
        ])).unwrap();
        for change in edits {
            edit(&mut board, change, parts::get).unwrap();
        }
        // The 150 µm keepout clearance puts the front edge at 12 mm at tangency.
        let fill = pour::fill(&board).unwrap();
        assert!(fill.failure.is_none(), "{neck_um} µm: {:?}", fill.failure);
        assert!(fill.removed_islands.is_empty(), "{neck_um} µm");
        assert!(fill.connected_pads.contains("A.1") && fill.connected_pads.contains("B.1"));
        assert_eq!(fill.regions.len(), regions, "{neck_um} µm");
    }
}

#[test]
fn pour_region_ids_are_stable_under_contour_rotation() {
    use etchline::model::{Edit, edit};
    use etchline::{parts, pour};

    let mut vertices = [[2, 2], [18, 2], [18, 12], [2, 12]];
    for _ in 0..vertices.len() {
        let edits: Vec<Edit> = serde_json::from_value(json!([
            {"op":"outline","min":[0,0],"max":[20,14]},
            {"op":"footprint","id":"LAND","revision":1,"description":"Pour contact","source":"test",
             "pads":{"1":{"at":[0,0],"diameter":0.8}}},
            {"op":"place","id":"A","part":"LAND","library_revision":1,"at":[5,7],"rotation":0,"side":"top"},
            {"op":"place","id":"B","part":"LAND","library_revision":1,"at":[15,7],"rotation":0,"side":"top"},
            {"op":"connect","net":"GND","pads":["A.1","B.1"]},
            {"op":"copper_pour","id":"fill","net":"GND","layer":"top","polygon":vertices,"connection":"solid"},
            {"op":"keepout","id":"slot","min":[9,1],"max":[11,13]}
        ])).unwrap();
        let mut board = Board::default();
        for change in edits {
            edit(&mut board, change, parts::get).unwrap();
        }
        let fill = pour::fill(&board).unwrap();
        assert!(fill.failure.is_none(), "{:?}", fill.failure);
        let ids: BTreeMap<_, _> = fill
            .regions
            .iter()
            .map(|region| {
                let x = region.contours_um[0]
                    .iter()
                    .map(|point| point[0])
                    .min()
                    .unwrap();
                (x, region.id.as_str())
            })
            .collect();
        assert_eq!(
            ids,
            BTreeMap::from([(2000, "pour/fill/region/1"), (11150, "pour/fill/region/2")])
        );
        vertices.rotate_left(1);
    }
}

#[test]
fn pour_report_traces_a_pad_through_a_track_and_via_to_the_plane() {
    let run = Run::new("pour-contact-path");
    let engine =
        etchline::engine::Engine::new(run.dir.join("board.etch"), Some(run.dir.join("out")));
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,14]},
        {"op":"footprint","id":"LAND","revision":1,"description":"Pour contact","source":"test",
         "pads":{"1":{"at":[0,0],"diameter":0.8}}},
        {"op":"place","id":"A","part":"LAND","library_revision":1,"at":[3,7],"rotation":0,"side":"top"},
        {"op":"connect","net":"GND","pads":["A.1"]},
        {"op":"track","id":"link","net":"GND","side":"top","from":[3,7],"to":[7,7],"width":0.25},
        {"op":"via","id":"drop","net":"GND","at":[7,7],"diameter":0.6,"drill":0.3},
        {"op":"copper_pour","id":"plane","net":"GND","layer":"bottom","min":[5,5],"max":[18,12],"connection":"solid"}
    ]})).unwrap();
    let inspected = engine.call("inspect", json!({"view":"pour"})).unwrap();
    assert_eq!(
        report(&inspected)["contact_paths"],
        json!({
            "pour/plane/region/1":["A.1","track/link","via/drop","pour/plane/region/1"]
        })
    );
}

#[test]
fn pour_discarded_area_counts_cutouts_clipping_and_islands_separately() {
    use etchline::model::{Edit, edit};
    use etchline::{parts, pour};

    let mut board = Board::default();
    let edits: Vec<Edit> = serde_json::from_value(json!([
        {"op":"outline","min":[0,0],"max":[20,14]},
        {"op":"footprint","id":"LAND","revision":1,"description":"Pour contact","source":"test",
         "pads":{"1":{"at":[0,0],"diameter":0.8}}},
        {"op":"place","id":"A","part":"LAND","library_revision":1,"at":[5,7],"rotation":0,"side":"top"},
        {"op":"connect","net":"GND","pads":["A.1"]},
        {"op":"copper_pour","id":"fill","net":"GND","layer":"top","min":[2,2],"max":[18,12],
         "cutouts":[[[3,10],[5,10],[5,11],[3,11]]],"connection":"solid"},
        {"op":"keepout","id":"slot","min":[9,1],"max":[11,13]}
    ])).unwrap();
    for change in edits {
        edit(&mut board, change, parts::get).unwrap();
    }
    let fill = pour::fill(&board).unwrap();
    assert!(fill.failure.is_none(), "{:?}", fill.failure);
    assert_eq!(fill.regions.len(), 1);
    assert_eq!(fill.removed_islands.len(), 1);
    assert_eq!(
        serde_json::to_value(&fill.discarded_area_um2).unwrap(),
        json!({
            "pour_cutouts":2_000_000.0,
            "other_clipping":23_000_000.0,
            "disconnected_islands":68_500_000.0
        })
    );
}

#[test]
fn pour_area_preview_reports_the_small_connected_region_and_its_pin() {
    let run = Run::new("pour-small-area-preview");
    let project = run.dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&project, Some(run.dir.join("out")));
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,14]},
        {"op":"footprint","id":"LAND","revision":1,"description":"Pour contact","source":"test",
         "pads":{"1":{"at":[0,0],"diameter":0.8}}},
        {"op":"place","id":"A","part":"LAND","library_revision":1,"at":[3,7],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"LAND","library_revision":1,"at":[15,7],"rotation":0,"side":"top"},
        {"op":"connect","net":"GND","pads":["A.1","B.1"]},
        {"op":"copper_pour","id":"fill","net":"GND","layer":"top","min":[2,2],"max":[18,12],"connection":"solid"},
        {"op":"keepout","id":"divider","min":[4,1],"max":[6,13]}
    ]})).unwrap();
    let before = fs::read(&project).unwrap();
    let inspected = engine
        .call(
            "inspect",
            json!({"view":"pour","minimum_region_area_um2":20_000_000}),
        )
        .unwrap();
    assert_eq!(
        report(&inspected)["undersized_regions"],
        json!([
            {"region":"pour/fill/region/1","area_um2":18_500_000.0,"pins":["A.1"]}
        ])
    );
    assert!(
        engine
            .call(
                "inspect",
                json!({"view":"pour","minimum_region_area_um2":0})
            )
            .is_err()
    );
    assert_eq!(fs::read(&project).unwrap(), before);
}

#[test]
fn dfm_area_policy_flags_connected_copper_without_changing_fill_or_reporting_islands() {
    let run = Run::new("pour-area-policy");
    let project = run.dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&project, Some(run.dir.join("out")));
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,14]},
        {"op":"footprint","id":"LAND","revision":1,"description":"Pour contact","source":"test",
         "pads":{"1":{"at":[0,0],"diameter":0.8}}},
        {"op":"place","id":"A","part":"LAND","library_revision":1,"at":[3,7],"rotation":0,"side":"top"},
        {"op":"connect","net":"GND","pads":["A.1"]},
        {"op":"copper_pour","id":"fill","net":"GND","layer":"top","min":[2,2],"max":[18,12],"connection":"solid"},
        {"op":"keepout","id":"divider","min":[4,1],"max":[6,13]}
    ]})).unwrap();
    let inspect_fill = || {
        let details = engine.call("inspect", json!({"view":"pour"})).unwrap();
        report(&details)["fill"].clone()
    };
    let before = inspect_fill();
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"dfm_rules","rules":{"minimum_connected_pour_area_um2":200_000_000}}
            ]}),
        )
        .unwrap();
    let after = inspect_fill();
    assert_eq!(after, before);
    assert_eq!(after["removed_islands"].as_array().unwrap().len(), 1);
    let details = engine.call("inspect", json!({"view":"dfm"})).unwrap();
    assert_eq!(
        details["connected_pour_region_area"],
        json!({
            "minimum_um2":200_000_000,
            "issue_count":1,
            "undersized_regions":[
                {"region":"pour/fill/region/1","area_um2":18_500_000.0,"pins":["A.1"]}
            ]
        })
    );
    let saved: Value = serde_json::from_slice(&fs::read(project).unwrap()).unwrap();
    assert_eq!(saved["format"], 14);
}

#[test]
fn neck_opening_preview_reports_split_regions_and_lost_contacts() {
    let run = Run::new("pour-neck-opening");
    let project = run.dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&project, Some(run.dir.join("out")));
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[14,10]},
        {"op":"footprint","id":"LAND","revision":1,"description":"Pour contact","source":"test",
         "pads":{"1":{"at":[0,0],"diameter":0.2}}},
        {"op":"place","id":"A","part":"LAND","library_revision":1,"at":[3,5],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"LAND","library_revision":1,"at":[7,5],"rotation":0,"side":"top"},
        {"op":"place","id":"C","part":"LAND","library_revision":1,"at":[11,5],"rotation":0,"side":"top"},
        {"op":"connect","net":"GND","pads":["A.1","B.1","C.1"]},
        {"op":"copper_pour","id":"fill","net":"GND","layer":"top","connection":"solid",
         "polygon":[[2,2],[5,2],[5,4.7],[9,4.7],[9,2],[12,2],[12,8],[9,8],[9,5.3],[5,5.3],[5,8],[2,8]]}
    ]})).unwrap();
    let before = fs::read(&project).unwrap();
    let inspected = engine
        .call("inspect", json!({"view":"pour","opening_width_um":1200}))
        .unwrap();
    let details = report(&inspected);
    assert_eq!(details["fill"]["regions"].as_array().unwrap().len(), 1);
    let regions = details["neck_opening"]["regions"].as_array().unwrap();
    assert_eq!(regions.len(), 1, "{details}");
    assert_eq!(
        regions[0]["parts"].as_array().unwrap().len(),
        2,
        "{details}"
    );
    assert_eq!(regions[0]["lost_contacts"], json!(["B.1"]));
    assert_eq!(fs::read(&project).unwrap(), before);
}

#[test]
fn saved_minimum_width_rechecks_pad_connectivity_after_opening() {
    let run = Run::new("pour-minimum-width");
    let project = run.dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&project, Some(run.dir.join("out")));
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[14,10]},
        {"op":"footprint","id":"LAND","revision":1,"description":"Pour contact","source":"test",
         "pads":{"1":{"at":[0,0],"diameter":0.2}}},
        {"op":"place","id":"A","part":"LAND","library_revision":1,"at":[3,5],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"LAND","library_revision":1,"at":[7,5],"rotation":0,"side":"top"},
        {"op":"place","id":"C","part":"LAND","library_revision":1,"at":[11,5],"rotation":0,"side":"top"},
        {"op":"connect","net":"GND","pads":["A.1","B.1","C.1"]},
        {"op":"copper_pour","id":"fill","net":"GND","layer":"top","connection":"solid",
         "polygon":[[2,2],[5,2],[5,4.7],[9,4.7],[9,2],[12,2],[12,8],[9,8],[9,5.3],[5,5.3],[5,8],[2,8]]}
    ]})).unwrap();
    let original = engine.call("inspect", json!({"view":"pour"})).unwrap();
    assert_eq!(
        report(&original)["fill"]["connected_pads"],
        json!(["A.1", "B.1", "C.1"])
    );
    engine.call("apply", json!({"revision":1,"edits":[
        {"op":"copper_pour","id":"fill","net":"GND","layer":"top","connection":"solid",
         "minimum_width":1.2,
         "polygon":[[2,2],[5,2],[5,4.7],[9,4.7],[9,2],[12,2],[12,8],[9,8],[9,5.3],[5,5.3],[5,8],[2,8]]}
    ]})).unwrap();
    let opened = report(&engine.call("inspect", json!({"view":"pour"})).unwrap());
    assert_eq!(opened["fill"]["regions"].as_array().unwrap().len(), 2);
    assert_eq!(opened["fill"]["connected_pads"], json!(["A.1", "C.1"]));
    let reopened = etchline::engine::Engine::new(project.clone(), Some(run.dir.join("out")));
    assert_eq!(
        report(&reopened.call("inspect", json!({"view":"pour"})).unwrap()),
        opened
    );
    let saved: Value = serde_json::from_slice(&fs::read(project).unwrap()).unwrap();
    assert_eq!(saved["format"], 15);
}

#[test]
fn thermal_report_exposes_the_surviving_spoke_polygons_by_pad_and_layer() {
    let run = Run::new("thermal-spoke-geometry");
    let engine =
        etchline::engine::Engine::new(run.dir.join("board.etch"), Some(run.dir.join("out")));
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[24,16]},
        {"op":"set_copper_layers","inner":["plane"]},
        {"op":"place","id":"J1","part":"POWER-2","library_revision":1,"at":[9,8],"rotation":0,"side":"top"},
        {"op":"connect","net":"GND","pads":["J1.POS"]},
        {"op":"copper_pour","id":"ground","net":"GND","layer":"plane","min":[2,2],"max":[22,14],
         "connection":"thermal","thermal_gap":0.4,"spoke_width":0.25}
    ]})).unwrap();
    let details = report(&engine.call("inspect", json!({"view":"pour"})).unwrap());
    let geometry = details["fills"]["ground"]["thermal_spoke_geometry"]
        .as_array()
        .unwrap();
    assert_eq!(geometry.len(), 4, "{details}");
    for spoke in geometry {
        assert_eq!(spoke["pad"], "J1.POS");
        assert_eq!(spoke["layer"], "plane");
        assert!(spoke["contours_um"][0][0].as_array().unwrap().len() >= 4);
    }
}

#[test]
fn thermal_spoke_diagnostics_identify_the_clipping_foreign_track() {
    let run = Run::new("thermal-clipping");
    let engine =
        etchline::engine::Engine::new(run.dir.join("board.etch"), Some(run.dir.join("out")));
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[24,16]},
        {"op":"footprint","id":"TAB","revision":1,"description":"Thermal relief tab","source":"test",
         "pads":{"1":{"at":[0,0],"diameter":1.2}}},
        {"op":"place","id":"A","part":"TAB","library_revision":1,"at":[9,8],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"TAB","library_revision":1,"at":[16,8],"rotation":0,"side":"top"},
        {"op":"connect","net":"GND","pads":["A.1"]},
        {"op":"connect","net":"SIGNAL","pads":["B.1"]},
        {"op":"track","id":"block","net":"SIGNAL","side":"top","from":[10.3,7.2],"to":[10.3,8.8],"width":0.2},
        {"op":"copper_pour","id":"ground","net":"GND","layer":"top","min":[2,2],"max":[22,14],
         "connection":"thermal","thermal_gap":0.4,"spoke_width":0.25}
    ]})).unwrap();
    let details = report(&engine.call("inspect", json!({"view":"pour"})).unwrap());
    let fill = &details["fills"]["ground"];
    assert_eq!(
        fill["thermal_spoke_geometry"].as_array().unwrap().len(),
        3,
        "{fill}"
    );
    let clipped = fill["clipped_thermal_spokes"].as_array().unwrap();
    assert_eq!(clipped.len(), 1, "{clipped:?}");
    assert_eq!(clipped[0]["pad"], "A.1");
    assert_eq!(clipped[0]["blockers"], json!(["track/block"]));
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"dfm_rules","rules":{"minimum_thermal_spokes":4}}
            ]}),
        )
        .unwrap();
    let details = engine.call("inspect", json!({"view":"dfm"})).unwrap();
    assert_eq!(
        details["thermal_spokes"],
        json!({
            "minimum":4,"issue_count":1,
            "issues":[{"pour":"ground","pad":"A.1","actual":3}]
        })
    );
}

#[test]
fn pad_relative_spokes_follow_rotation_and_preserve_legacy_diagonals() {
    let run = Run::new("thermal-pad-angle");
    let engine =
        etchline::engine::Engine::new(run.dir.join("board.etch"), Some(run.dir.join("out")));
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[24,16]},
        {"op":"footprint","id":"TAB","revision":1,"description":"Thermal relief tab","source":"test",
         "pads":{"1":{"at":[0,0],"shape":{"size":[1.5,1]}}}},
        {"op":"place","id":"A","part":"TAB","library_revision":1,"at":[9,8],"rotation":30,"side":"top"},
        {"op":"connect","net":"GND","pads":["A.1"]},
        {"op":"copper_pour","id":"ground","net":"GND","layer":"top","min":[2,2],"max":[22,14],
         "connection":"thermal","thermal_gap":0.4,"spoke_width":0.25,"thermal_spokes":"pad_relative"}
    ]})).unwrap();
    let outlines = |reply: Value| {
        let details = report(&reply);
        let spokes = details["fills"]["ground"]["thermal_spoke_geometry"]
            .as_array()
            .unwrap();
        assert_eq!(spokes.len(), 4, "{details}");
        serde_json::from_value::<Vec<Vec<Vec<Point>>>>(json!(
            spokes
                .iter()
                .map(|spoke| &spoke["contours_um"][0])
                .collect::<Vec<_>>()
        ))
        .unwrap()
    };
    let relative = outlines(engine.call("inspect", json!({"view":"pour"})).unwrap());
    engine.call("apply", json!({"revision":1,"edits":[
        {"op":"copper_pour","id":"ground","net":"GND","layer":"top","min":[2,2],"max":[22,14],
         "connection":"thermal","thermal_gap":0.4,"spoke_width":0.25,"thermal_spokes":"diagonal"}
    ]})).unwrap();
    let diagonal = outlines(engine.call("inspect", json!({"view":"pour"})).unwrap());
    let follows = |spokes: Vec<Vec<Vec<Point>>>, angle| {
        let (sin, cos) = f64::to_radians(angle).sin_cos();
        spokes.iter().flatten().any(|contour| {
            contour
                .iter()
                .zip(contour.iter().cycle().skip(1))
                .take(contour.len())
                .any(|(a, b)| {
                    let dx = f64::from(b[0] - a[0]);
                    let dy = f64::from(b[1] - a[1]);
                    dx.hypot(dy) > 500.0 && (dx * sin - dy * cos).abs() < 2.0
                })
        })
    };
    assert!(follows(relative, 30.0));
    assert!(follows(diagonal, 45.0));
}

#[test]
fn thermal_pour_can_exempt_a_single_pad_from_thermal_relief() {
    let run = Run::new("pour-pad-policy");
    let project = run.dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&project, Some(run.dir.join("out")));
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[24,16]},
        {"op":"footprint","id":"TAB","revision":1,"description":"Thermal relief tab","source":"test",
         "pads":{"1":{"at":[0,0],"diameter":1.2}}},
        {"op":"place","id":"A","part":"TAB","library_revision":1,"at":[8,8],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"TAB","library_revision":1,"at":[16,8],"rotation":0,"side":"top"},
        {"op":"connect","net":"GND","pads":["A.1","B.1"]},
        {"op":"copper_pour","id":"ground","net":"GND","layer":"top","min":[2,2],"max":[22,14],
         "connection":"thermal","thermal_gap":0.4,"spoke_width":0.25,"pad_overrides":{"A.1":"solid"}}
    ]})).unwrap();
    let fill =
        report(&engine.call("inspect", json!({"view":"pour"})).unwrap())["fills"]["ground"].clone();
    assert_eq!(fill["connected_pads"], json!(["A.1", "B.1"]));
    let spokes = fill["thermal_spoke_geometry"].as_array().unwrap();
    assert_eq!(spokes.len(), 4, "{fill}");
    assert!(spokes.iter().all(|spoke| spoke["pad"] == "B.1"));
    let saved: Value = serde_json::from_slice(&fs::read(project).unwrap()).unwrap();
    assert_eq!(saved["format"], 18);
}

#[test]
fn via_relief_is_configured_separately_from_pad_thermals() {
    let run = Run::new("pour-via-relief");
    let engine =
        etchline::engine::Engine::new(run.dir.join("board.etch"), Some(run.dir.join("out")));
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,14]},
        {"op":"footprint","id":"TAB","revision":1,"description":"Top ground tab","source":"test",
         "pads":{"1":{"at":[0,0],"diameter":0.8}}},
        {"op":"place","id":"A","part":"TAB","library_revision":1,"at":[3,7],"rotation":0,"side":"top"},
        {"op":"connect","net":"GND","pads":["A.1"]},
        {"op":"track","id":"link","net":"GND","side":"top","from":[3,7],"to":[8,7],"width":0.25},
        {"op":"via","id":"drop","net":"GND","at":[8,7],"diameter":0.6,"drill":0.3},
        {"op":"copper_pour","id":"ground","net":"GND","layer":"bottom","min":[5,5],"max":[18,12],
         "connection":"thermal","thermal_gap":0.3,"spoke_width":0.25}
    ]})).unwrap();
    let inspect_fill = || {
        let details = report(&engine.call("inspect", json!({"view":"pour"})).unwrap());
        assert_eq!(
            details["contact_paths"]["pour/ground/region/1"],
            json!(["A.1", "track/link", "via/drop", "pour/ground/region/1"])
        );
        details["fills"]["ground"].clone()
    };
    let solid = inspect_fill();
    assert!(solid["thermal_spoke_geometry"].is_null());
    engine.call("apply", json!({"revision":1,"edits":[
        {"op":"copper_pour","id":"ground","net":"GND","layer":"bottom","min":[5,5],"max":[18,12],
         "connection":"solid","via_connection":"thermal","thermal_gap":0.3,"spoke_width":0.25}
    ]})).unwrap();
    let thermal = inspect_fill();
    let spokes = thermal["thermal_spoke_geometry"].as_array().unwrap();
    assert_eq!(spokes.len(), 4, "{thermal}");
    assert!(spokes.iter().all(|spoke| spoke["pad"] == "via/drop"));
}

#[test]
fn thermal_pour_outputs_agree_at_a_drill_relief_spokes_and_a_discarded_island() {
    let run = Run::new("pour-renderer-samples");
    let project = run.dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &project, &run.dir.join("artifacts"), None);
    let applied = session.tool("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,14]},
        {"op":"footprint","id":"TAB","revision":1,"description":"Ground tab","source":"test",
         "pads":{"1":{"at":[0,0],"diameter":1.2}}},
        {"op":"place","id":"A","part":"TAB","library_revision":1,"at":[5,7],"rotation":0,"side":"top"},
        {"op":"connect","net":"GND","pads":["A.1"]},
        {"op":"hole","id":"mount","at":[7,10],"diameter":1.2},
        {"op":"keepout","id":"divider","min":[9,1],"max":[11,13]},
        {"op":"copper_pour","id":"ground","net":"GND","layer":"top","min":[2,2],"max":[18,12],
         "connection":"thermal","thermal_gap":0.4,"spoke_width":0.25}
    ]})).0;
    assert_eq!(applied["revision"], 1);
    let fill = report(&session.tool("inspect", json!({"view":"pour"})).0);
    assert_eq!(fill["fill"]["removed_islands"].as_array().unwrap().len(), 1);
    assert_eq!(
        fill["fill"]["thermal_spoke_geometry"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    // The helper compares all vector contours from the native fill, SVG and Gerber.
    let (_, gerber, png, board) = preview_and_fab(&mut session, 1, Side::Top, true);
    for (point, copper) in [
        ([5850, 7000], true),   // Relief spoke outside the pad.
        ([5600, 7600], false),  // Gap between spokes.
        ([7700, 10000], false), // Within the mechanical drill relief.
        ([8100, 10000], true),  // Beyond the same drill relief.
        ([14000, 7000], false), // Disconnected island.
    ] {
        assert_eq!(
            gerber_at(
                &gerber.regions,
                f64::from(point[0]),
                f64::from(point[1]) + 0.5
            ),
            copper,
            "{point:?}"
        );
        let expected_color = if copper { [225, 161, 83] } else { [26, 52, 51] };
        assert_eq!(
            pixel(&png, &board, Side::Top, point),
            expected_color,
            "{point:?}"
        );
    }
    session.close();
}
