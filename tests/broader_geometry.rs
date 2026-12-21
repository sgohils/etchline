#[path = "support/glb.rs"]
mod glb;
#[path = "support/mcp.rs"]
mod mcp;
#[path = "support/broader_readers.rs"]
mod readers;
#[path = "support/report.rs"]
mod report;

use etchline::engine::Engine;
use etchline::model::{Board, Pad, Point};
use etchline::project::{Project, with_project};
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_etchline");
static WORKSPACE_ID: AtomicUsize = AtomicUsize::new(0);
const SVG: &str = "fixtures/imports/broader-board.svg";
const DXF: &str = "fixtures/imports/broader-board.dxf";
const CONNECTOR: &str = "fixtures/imports/broader-connector.kicad_mod";
const PLACEMENT: &str = "fixtures/imports/broader-board-placement.json";

struct Workspace {
    path: PathBuf,
    keep: bool,
}

impl Workspace {
    fn new() -> Self {
        let selected = std::env::var_os("ETCHLINE_BROADER_DEMO_DIR");
        let id = WORKSPACE_ID.fetch_add(1, Ordering::Relaxed);
        let path = selected.as_ref().map_or_else(
            || std::env::temp_dir().join(format!("etchline-broader-{}-{id}", std::process::id())),
            PathBuf::from,
        );
        fs::create_dir(&path).expect("use a fresh verification directory");
        Self {
            path,
            keep: selected.is_some(),
        }
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if !self.keep && !std::thread::panicking() {
            fs::remove_dir_all(&self.path).unwrap();
        }
    }
}

fn artifact(result: &Value, key: &str) -> Vec<u8> {
    fs::read(result[key].as_str().unwrap()).unwrap()
}

fn cli(command: &str, project: &Path, args: &[&str]) -> Value {
    let output = Command::new(BIN)
        .arg(command)
        .arg(project)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{command}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn verify_fabrication(board: &Board, archive: &[u8]) {
    let members = readers::zip(archive);
    let contours = board.profile.as_ref().unwrap().contours();
    let expected_edges = contours
        .flat_map(|path| path.iter().zip(path.iter().cycle().skip(1)))
        .map(|(&a, &b)| [a.min(b), a.max(b)])
        .collect();
    let (edges, regions) = readers::gerber(&members["outline.gbr"], board);
    assert!(regions.is_empty());
    assert_eq!(edges, expected_edges);

    let pads = &board.components["J1"].pads;
    let expected = pads
        .values()
        .map(|pad| {
            let slot = pad.slot.unwrap();
            let (sin, cos) =
                (f64::from(slot.rotation_mdeg) * std::f64::consts::PI / 180_000.0).sin_cos();
            let half = f64::from(slot.length - slot.width) / 2.0;
            let mut points = [-1.0, 1.0].map(|sign| {
                std::array::from_fn(|i| {
                    (f64::from(slot.center[i]) + sign * half * [cos, sin][i]).round() as i32
                })
            });
            points.sort();
            (points, slot.width)
        })
        .collect();
    let slots = readers::slots(&members["plated.drl"], board, true);
    assert_eq!(slots, expected);
    assert_eq!(slots.len(), 2);
    for (ends, width) in &slots {
        let center: Point = std::array::from_fn(|i| (ends[0][i] + ends[1][i]) / 2);
        let native = pads
            .values()
            .find_map(|pad| pad.slot.filter(|slot| slot.center == center))
            .unwrap();
        assert_eq!(*width, native.width);
        let [dx, dy]: [f64; 2] = std::array::from_fn(|i| f64::from(ends[1][i] - ends[0][i]));
        assert!((dx.hypot(dy) + f64::from(*width - native.length)).abs() < 1.5);
    }
    assert!(!members.contains_key("non-plated.drl"));

    for stem in ["copper-top", "copper-bottom", "mask-top", "mask-bottom"] {
        let (_, regions) = readers::gerber(&members[&format!("{stem}.gbr")], board);
        assert_eq!(regions.len(), 2);
        for (path, pad) in regions.iter().zip(pads.values()) {
            verify_land_outline(path, pad);
        }
    }
    println!(
        "Independent Gerber and Excellon readers matched {} edges, two lands on both copper and mask faces, and two plated slots",
        edges.len()
    );
}

fn verify_land_outline(path: &[Point], pad: &Pad) {
    let shape = pad.shape.as_ref().unwrap();
    let (sine, cosine) =
        (f64::from(shape.rotation_mdeg) * std::f64::consts::PI / 180_000.0).sin_cos();
    let r = f64::from(shape.corner_radius);
    let half = shape.size.map(|s| f64::from(s) / 2.0);
    let mut extent = [0.0_f64; 2];
    for &p in path {
        let [x, y] = std::array::from_fn(|i| f64::from(p[i] - pad.a[i]));
        let local = [(cosine * x + sine * y).abs(), (cosine * y - sine * x).abs()];
        for i in 0..2 {
            extent[i] = extent[i].max(local[i]);
        }
        let [dx, dy] = std::array::from_fn(|i| local[i] - half[i] + r);
        let distance = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r;
        assert!(
            distance.abs() < 1.0,
            "boundary error {distance} micrometers"
        );
    }
    assert!(
        extent
            .iter()
            .zip(half)
            .all(|(got, want)| (got - want).abs() < 1.0)
    );
    assert!(if r == 0.0 {
        path.len() == 4
    } else {
        path.len() > 12
    });
}

#[test]
fn uniform_plated_lands_plot_on_every_layer_of_a_six_layer_board() {
    let workspace = Workspace::new();
    let project = workspace.path.join("uniform-lands.etch");
    let engine = Engine::new(&project, Some(workspace.path.join("artifacts")));
    engine
        .call(
            "import",
            json!({"revision":0,"format":"kicad","path":CONNECTOR}),
        )
        .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"outline","min":[0,0],"max":[30,24]},
                {"op":"set_copper_layers","inner":["in1","in2","in3","in4"]},
                {"op":"place","id":"J1","part":"BROADER-CONNECTOR","library_revision":1,
                 "at":[8,13],"rotation":90,"side":"bottom"}
            ]}),
        )
        .unwrap();
    let bundle = engine
        .call("export", json!({"revision":2,"format":"fab"}))
        .unwrap();
    let members = readers::zip(&artifact(&bundle, "zip"));
    with_project(&project, false, |project| {
        let board = project.board(2)?;
        let pads = &board.components["J1"].pads;
        assert_eq!(pads.len(), 2);
        assert!(pads.values().all(|pad| pad.slot.is_some()));
        for layer in ["top", "L2", "L3", "L4", "L5", "bottom"] {
            let (strokes, regions) =
                readers::gerber(&members[&format!("copper-{layer}.gbr")], board);
            assert!(strokes.is_empty(), "{layer}");
            assert_eq!(regions.len(), pads.len(), "{layer}");
            for pad in pads.values() {
                let land = regions
                    .iter()
                    .find(|region| readers::contains(region, pad.a))
                    .unwrap();
                verify_land_outline(land, pad);
            }
        }
        let drill = std::str::from_utf8(&members["plated.drl"])?;
        assert!(drill.contains("TF.FileFunction,Plated,1,6,PTH"));
        assert_eq!(drill.matches("G85").count(), pads.len());
        assert!(!members.contains_key("non-plated.drl"));
        Ok(())
    })
    .unwrap();
}

fn verify_previews(board: &Board, svg: &Value, preview: &Value, glb: &Value) {
    let svg = String::from_utf8(artifact(svg, "svg")).unwrap();
    let doc = roxmltree::Document::parse(&svg).unwrap();
    let outline = doc
        .descendants()
        .find(|n| n.attribute("id") == Some("outline"))
        .unwrap();
    assert_eq!(outline.attribute("fill-rule"), Some("evenodd"));
    assert_eq!(
        readers::svg_points(outline.attribute("d").unwrap()),
        board
            .profile
            .as_ref()
            .unwrap()
            .contours()
            .collect::<Vec<_>>()
    );

    let png = File::open(preview["png"].as_str().unwrap()).unwrap();
    let mut decoder = png::Decoder::new(BufReader::new(png)).read_info().unwrap();
    let mut pixels = vec![0; decoder.output_buffer_size().unwrap()];
    let info = decoder.next_frame(&mut pixels).unwrap();
    let scale = 1040.0 / 38_000.0;
    let x_offset = (info.width - 1040) / 2;
    let sample = |[x, y]: Point| {
        let x = (f64::from(x) * scale).round() as u32 + x_offset;
        let y = (f64::from(y) * scale).round() as u32 + 24;
        &pixels[((y * info.width + x) * 3) as usize..][..3]
    };
    let surround = &pixels[..3];
    let mesh = glb::Glb::open(Path::new(glb["glb"].as_str().unwrap()));
    mesh.bounds_mm("Board", [0.0, -0.8, 0.0], [38.0, 0.8, 27.0]);
    for p in [
        [14_000, 10_000],
        [23_000, 20_000],
        [34_000, 23_000],
        [8000, 20_000],
    ] {
        let outside = p != [8000, 20_000];
        assert_eq!(sample(p) == surround, outside);
        for height in [-0.8, 0.8] {
            let [x, z] = p.map(|v| v as f32 / 1000.0);
            assert_eq!(mesh.solid_face_at_mm("Board", [x, height, z]), !outside);
        }
    }
    for (pin, pad) in &board.components["J1"].pads {
        let id = format!("J1.{pin}");
        let slot = pad.slot.unwrap();
        let line = doc
            .descendants()
            .find(|n| {
                n.attribute("data-item") == Some(&id) && n.attribute("data-plated") == Some("true")
            })
            .unwrap();
        let values = |names: [&str; 2]| {
            readers::xy(names.map(|name| line.attribute(name).unwrap().parse().unwrap()))
        };
        let ends = [values(["x1", "y1"]), values(["x2", "y2"])];
        assert_eq!(ends, slot.ends());
        assert_eq!(values(["stroke-width", "stroke-width"])[0], slot.width);
        let mut probes = slot.ends().to_vec();
        probes.push(slot.center);
        for p in probes {
            assert_eq!(sample(p), [10, 15, 21]);
            let [x, z] = p.map(|v| v as f32 / 1000.0);
            for height in [-0.8, 0.8] {
                assert!(!mesh.solid_face_at_mm("Board", [x, height, z]));
            }
        }
        let land = doc
            .descendants()
            .find(|n| n.attribute("data-item") == Some(&id) && n.has_tag_name("path"))
            .unwrap();
        verify_land_outline(&readers::svg_points(land.attribute("d").unwrap())[0], pad);
    }
}

fn verify_pour(board: &Board, archive: &[u8], svg: &Value) {
    let members = readers::zip(archive);
    let (_, gerber) = readers::gerber(&members["copper-bottom.gbr"], board);
    let svg = String::from_utf8(artifact(svg, "svg")).unwrap();
    let doc = roxmltree::Document::parse(&svg).unwrap();
    let regions: Vec<_> = doc
        .descendants()
        .filter(|n| n.attribute("data-item") == Some("pour"))
        .map(|n| readers::svg_points(n.attribute("d").unwrap()))
        .collect();
    assert!(!regions.is_empty());
    for (point, expected) in [
        ([14_000, 10_000], false),
        ([11_900, 10_000], false),
        ([11_600, 10_000], true),
        ([23_000, 20_000], false),
        ([20_900, 20_000], false),
        ([20_600, 20_000], true),
        ([29_100, 23_000], false),
        ([28_900, 23_000], false),
        ([28_600, 23_000], true),
    ] {
        let svg_copper = regions.iter().any(|region| {
            readers::contains(&region[0], point)
                && !region[1..]
                    .iter()
                    .any(|hole| readers::contains(hole, point))
        });
        let gerber_copper = gerber.iter().any(|region| readers::contains(region, point));
        assert_eq!(
            (svg_copper, gerber_copper),
            (expected, expected),
            "{point:?}"
        );
    }
}

#[test]
fn broader_geometry_workflow() {
    let workspace = Workspace::new();
    let project = workspace.path.join("mcp.etch");
    let paths = workspace.path.join("mcp");
    let transcript = File::create(workspace.path.join("mcp.jsonl")).unwrap();
    let mut session = mcp::Session::spawn(BIN, &project, &paths, Some(transcript));
    for (revision, format, path) in [(0, "svg", SVG), (1, "kicad", CONNECTOR)] {
        let args = json!({"revision":revision,"format":format,"path":path});
        let mut preview = args.clone();
        preview["preview"] = json!(true);
        let preview = report::read(session.tool("import", preview).0);
        assert_eq!(preview["ready"], true, "{preview}");
        assert_eq!(session.tool("import", args).0["revision"], revision + 1);
    }
    let edits: Value = serde_json::from_reader(File::open(PLACEMENT).unwrap()).unwrap();
    assert_eq!(
        session.tool("apply", json!({"revision":2,"edits":edits})).0["revision"],
        3
    );
    assert_eq!(
        session
            .tool("apply", json!({"revision":3,"route":"route"}))
            .0,
        json!({"revision":4,"unresolved":[]})
    );
    let inspected = session.tool("inspect", json!({"revision":4})).0;
    assert_eq!(inspected["issue_count"], 0, "{inspected}");
    let fab = session
        .tool("export", json!({"revision":4,"format":"fab"}))
        .0;
    assert_eq!(fab["check_status"], "pass", "{fab}");
    let archive = artifact(&fab, "zip");
    let preview = session.tool("export", json!({"revision":4})).0;
    let svg = session
        .tool("export", json!({"revision":4,"format":"svg"}))
        .0;
    let glb = session
        .tool("export", json!({"revision":4,"format":"glb"}))
        .0;
    let stl = session
        .tool(
            "export",
            json!({"revision":4,"format":"stl","board_only":true}),
        )
        .0;
    let stl = artifact(&stl, "stl");
    for format in ["obj", "3mf", "blend"] {
        let mesh = session
            .tool(
                "export",
                json!({"revision":4,"format":format,"board_only":true,
            "experimental":format == "blend"}),
            )
            .0;
        assert!(!artifact(&mesh, format).is_empty());
        assert!(mesh["omitted_board_drills"].is_null(), "{mesh}");
    }
    let step = session
        .tool(
            "export",
            json!({"revision":4,"format":"step","board_only":true,"experimental":true}),
        )
        .0;
    let step_bytes = artifact(&step, "step");
    assert!(String::from_utf8_lossy(&step_bytes).contains("MANIFOLD_SOLID_BREP('Board'"));
    let model: Project = serde_json::from_slice(&artifact(&preview, "native")).unwrap();
    let board = model.board(4).unwrap();
    let profile = session
        .tool("inspect", json!({"revision":4,"view":"profile"}))
        .0;
    assert_eq!(profile["cutout_count"], 2);
    assert_eq!(report::read(profile)["profile_um"], json!(board.profile));
    let pads = report::read(
        session
            .tool("inspect", json!({"revision":4,"view":"pads"}))
            .0,
    );
    for (pin, pad) in &board.components["J1"].pads {
        let record = &pads["pads"][format!("J1.{pin}")];
        assert_eq!(record["land_um"]["shape"], json!(pad.shape));
        assert_eq!(record["slot_um"]["ends"], json!(pad.slot.unwrap().ends()));
    }
    verify_fabrication(board, &archive);
    verify_previews(board, &svg, &preview, &glb);
    for p in [
        [14_000, 10_000],
        [23_000, 20_000],
        [34_000, 23_000],
        [8000, 20_000],
    ]
    .into_iter()
    .chain(
        board.components["J1"]
            .pads
            .values()
            .map(|pad| pad.slot.unwrap().center),
    ) {
        let [x, y] = p.map(|v| v as f32 / 1000.0);
        for z in [0.0, 1.6] {
            assert_eq!(
                readers::stl_cap(&stl, [x, 27.0 - y, z]),
                p == [8000, 20_000]
            );
        }
    }

    let mirror = workspace.path.join("cli.etch");
    assert_eq!(cli("import", &mirror, &["0", "dxf", DXF])["revision"], 1);
    assert_eq!(
        cli("import", &mirror, &["1", "kicad", CONNECTOR])["revision"],
        2
    );
    assert_eq!(cli("apply", &mirror, &["2", PLACEMENT])["revision"], 3);
    assert_eq!(cli("route", &mirror, &["3"])["unresolved"], json!([]));
    assert_eq!(cli("inspect", &mirror, &["4"])["issue_count"], 0);
    let output = workspace.path.join("cli");
    for (flag, key, mcp) in [
        ("--fab", "zip", &fab),
        ("--svg", "svg", &svg),
        ("--glb", "glb", &glb),
    ] {
        let reply = cli("export", &mirror, &["4", output.to_str().unwrap(), flag]);
        assert_eq!(artifact(&reply, key), artifact(mcp, key), "{flag}");
    }

    let original = fs::read(&project).unwrap();
    let bad = workspace.path.join("bad.svg");
    fs::write(&bad, r#"<svg width="38mm" height="27mm" viewBox="0 0 38 27"><circle cx="5" cy="5" r="4"/></svg>"#).unwrap();
    let (blocked, _) = session.request(
        "tools/call",
        json!({"name":"import",
        "arguments":{"revision":4,"format":"svg","path":bad}}),
    );
    assert_eq!(blocked["isError"], true);
    assert_eq!(fs::read(&project).unwrap(), original);
    session.tool("apply", json!({"revision":4,"edits":[
        {"op":"copper_pour","net":"GND","layer":"bottom","min":[0,0],"max":[38,27],"connection":"solid"}
    ]}));
    assert_eq!(
        session.tool("inspect", json!({"revision":5})).0["issue_count"],
        0
    );
    let filled = session
        .tool("export", json!({"revision":5,"format":"fab"}))
        .0;
    assert_eq!(filled["check_status"], "pass", "{filled}");
    let filled_svg = session
        .tool("export", json!({"revision":5,"format":"svg"}))
        .0;
    verify_pour(board, &artifact(&filled, "zip"), &filled_svg);
    session.tool("apply", json!({"revision":5,"edits":[
        {"op":"track","id":"crossing","net":"GND","side":"bottom","from":[6,12],"to":[24,12],"width":0.2}
    ]}));
    let invalid = report::read(session.tool("inspect", json!({"revision":6})).0);
    assert!(
        invalid["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "board_edge"
                && issue["items"] == json!(["track/crossing"]))
    );
    assert!(
        invalid["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "slot_track_overlap"
                && issue["items"] == json!(["track/crossing", "J1.1"]))
    );
    session.tool("tx", json!({"action":"undo","revision":6}));
    assert_eq!(
        session.tool("inspect", json!({"revision":7})).0["issue_count"],
        0
    );
    let historical = session
        .tool("export", json!({"revision":4,"format":"fab"}))
        .0;
    assert_eq!(artifact(&historical, "zip"), archive);
    session.tool(
        "apply",
        json!({"revision":7,"edits":[{"op":"outline","min":[0,0],"max":[38,27]}]}),
    );
    let profile = session
        .tool("inspect", json!({"revision":8,"view":"profile"}))
        .0;
    assert_eq!(profile["cutout_count"], 0);
    assert!(report::read(profile)["profile_um"].is_null());
    let step = session
        .tool(
            "export",
            json!({"revision":8,"format":"step","board_only":true,"experimental":true}),
        )
        .0;
    assert!(
        fs::read(step["step"].as_str().unwrap())
            .unwrap()
            .starts_with(b"ISO-10303-21;")
    );
    session.close();
    println!(
        "Verified CLI parity, atomic failure, undo, historical export, and deterministic archives"
    );
}

#[test]
fn polygon_land_exports_agree_across_previews_gerber_and_mesh() {
    let workspace = Workspace::new();
    let project = workspace.path.join("polygon.etch");
    let paths = workspace.path.join("artifacts");
    let mut session = mcp::Session::spawn(BIN, &project, &paths, None);
    let applied = session
        .tool(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[20,12]},
                {"op":"footprint","id":"POLY","revision":1,"description":"Concave polygon land","source":"test",
                 "pads":{"1":{"at":[0,0],"shape":{"polygon":[[-2,-2],[2,-2],[2,-1],[-1,-1],[-1,2],[-2,2]]}}}},
                {"op":"place","id":"P1","part":"POLY","library_revision":1,"at":[4,5],"rotation":0,"side":"top"},
                {"op":"connect","net":"SIGNAL","pads":["P1.1"]}
            ]}),
        )
        .0;
    assert_eq!(applied["revision"], 1, "{applied}");

    let preview = session.tool("export", json!({"revision":1})).0;
    let svg = session
        .tool("export", json!({"revision":1,"format":"svg"}))
        .0;
    let fab = session
        .tool("export", json!({"revision":1,"format":"fab"}))
        .0;
    let glb = session
        .tool("export", json!({"revision":1,"format":"glb"}))
        .0;
    assert_eq!(fab["check_status"], "pass", "{fab}");

    let model: Project = serde_json::from_slice(&artifact(&preview, "native")).unwrap();
    let board = model.board(1).unwrap();
    let pad = &board.components["P1"].pads["1"];
    let svg = String::from_utf8(artifact(&svg, "svg")).unwrap();
    let doc = roxmltree::Document::parse(&svg).unwrap();
    let land = doc
        .descendants()
        .find(|node| node.attribute("data-item") == Some("P1.1"))
        .unwrap();
    assert_eq!(
        readers::svg_points(land.attribute("d").unwrap())[0].len(),
        6
    );

    let archive = readers::zip(&artifact(&fab, "zip"));
    let (_, regions) = readers::gerber(&archive["copper-top.gbr"], board);
    assert_eq!(regions.len(), 1);
    assert_eq!(regions[0].len(), 6);
    let path = std::path::Path::new(glb["glb"].as_str().unwrap());
    let mesh = glb::Glb::open(path);
    mesh.bounds_mm("Board", [0.0, -0.8, 0.0], [20.0, 0.8, 12.0]);
    assert!(pad.shape.as_ref().unwrap().polygon.is_some());

    let png = File::open(preview["png"].as_str().unwrap()).unwrap();
    let mut decoder = png::Decoder::new(BufReader::new(png)).read_info().unwrap();
    let mut pixels = vec![0; decoder.output_buffer_size().unwrap()];
    let info = decoder.next_frame(&mut pixels).unwrap();
    assert!(info.width > 0 && info.height > 0);
    let scale = (1040.0 / 20_000.0_f64).min(0.045);
    let board_width = (20_000.0 * scale).ceil() as usize;
    let sample = |[x, y]: Point| {
        let x = (f64::from(x) * scale).round() as usize + (info.width as usize - board_width) / 2;
        let y = (f64::from(y) * scale).round() as usize + 24;
        &pixels[(y * info.width as usize + x) * 3..][..3]
    };
    assert_eq!(sample([2500, 5500]), [247, 216, 151]);
    assert_eq!(sample([5000, 6000]), [26, 52, 51]);
    session.close();
}

#[test]
fn non_plated_board_slot_exports_as_a_capsule_and_rolls_back_invalid_edits() {
    let path = std::env::temp_dir().join(format!("etchline-board-slot-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let workspace = Workspace { path, keep: false };
    let project = workspace.path.join("slot.etch");
    let batch = workspace.path.join("slot.json");
    fs::write(
        &batch,
        br#"[
            {"op":"outline","min":[0,0],"max":[20,15]},
            {"op":"board_slot","id":"key","slot":{"center":[8,6],"width":0.8,"length":4}},
            {"op":"board_slot","id":"rotated-key","slot":{"center":[15,10],"width":0.8,"length":3,"rotation":30}}
        ]"#,
    )
    .unwrap();
    assert_eq!(
        cli("apply", &project, &["0", batch.to_str().unwrap()])["revision"],
        1
    );
    let before = fs::read(&project).unwrap();
    let mut mcp = mcp::Session::spawn(BIN, &project, &workspace.path.join("mcp"), None);
    let (failed, _) = mcp.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":1,"edits":[
            {"op":"hole","id":"round","at":[3,3],"diameter":1},
            {"op":"board_slot","id":"bad","slot":{"center":[5,5],"width":1,"length":1}}
        ]}}),
    );
    assert_eq!(failed["isError"], true, "{failed}");
    assert_eq!(fs::read(&project).unwrap(), before);

    let fab = mcp.tool("export", json!({"revision":1,"format":"fab"})).0;
    let files = readers::zip(&artifact(&fab, "zip"));
    let saved: Project = serde_json::from_slice(&before).unwrap();
    let board = saved.board(1).unwrap();
    assert!(!files.contains_key("plated.drl"));
    assert_eq!(
        readers::slots(&files["non-plated.drl"], board, false),
        [
            ([[6400, 6000], [9600, 6000]], 800),
            ([[14047, 9450], [15953, 10550]], 800)
        ]
        .into()
    );
    let kicad = mcp
        .tool("export", json!({"revision":1,"format":"kicad_pcb"}))
        .0;
    let kicad_path = Path::new(kicad["kicad_pcb"].as_str().unwrap());
    let kicad_text = fs::read_to_string(kicad_path).unwrap();
    assert_eq!(kicad_text.matches("(gr_arc ").count(), 4);
    assert_eq!(kicad_text.matches("(gr_line ").count(), 8);
    assert!(kicad_text.contains("(gr_arc (start 9.6 6.4) (mid 10 6) (end 9.6 5.6)"));
    assert!(!kicad_text.contains("Etchline:BoardHoles"));
    let repeated = mcp
        .tool("export", json!({"revision":1,"format":"kicad_pcb"}))
        .0;
    assert_eq!(
        fs::read(kicad_path).unwrap(),
        fs::read(repeated["kicad_pcb"].as_str().unwrap()).unwrap()
    );
    let imported_project = workspace.path.join("kicad-slot-round-trip.etch");
    let imported_engine = Engine::new(&imported_project, None);
    let import_asset = json!({"revision":0,"format":"kicad_pcb","path":kicad_path,"preview":true});
    let preview = imported_engine
        .call("import", import_asset.clone())
        .unwrap();
    assert_eq!(preview["ready"], true, "{preview}");
    let slot_preview = preview["preview"]["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|object| object["kind"] == "board_slot")
        .unwrap();
    assert_eq!(slot_preview["slot_um"]["width"], 800);
    assert_eq!(slot_preview["slot_um"]["length"], 4000);
    imported_engine
        .call(
            "import",
            json!({"revision":0,"format":"kicad_pcb","path":kicad_path}),
        )
        .unwrap();
    with_project(&imported_project, false, |project| {
        let board = project.board(1)?;
        let slots: Vec<_> = board.holes.values().filter_map(|hole| hole.slot).collect();
        assert_eq!(slots.len(), 2);
        assert_eq!(slots[0].center, [8000, 6000]);
        assert_eq!(slots[0].width, 800);
        assert_eq!(slots[0].length, 4000);
        assert_eq!(slots[1].center, [15000, 10000]);
        assert!((slots[1].rotation_mdeg - 30_000).abs() <= 20);
        Ok(())
    })
    .unwrap();

    let malformed_path = workspace.path.join("malformed-slot.kicad_pcb");
    let malformed = fs::read_to_string(kicad_path)
        .unwrap()
        .replace("(mid 10 6) (end 9.6 5.6)", "(mid 10 6.1) (end 9.6 5.6)");
    fs::write(&malformed_path, malformed).unwrap();
    let invalid_project = workspace.path.join("invalid-kicad-slot.etch");
    let invalid_engine = Engine::new(&invalid_project, None);
    let invalid_preview = invalid_engine
        .call(
            "import",
            json!({"revision":0,"format":"kicad_pcb","path":malformed_path,"preview":true}),
        )
        .unwrap();
    assert_eq!(invalid_preview["ready"], false, "{invalid_preview}");
    assert!(
        invalid_engine
            .call(
                "import",
                json!({"revision":0,"format":"kicad_pcb","path":malformed_path})
            )
            .is_err()
    );
    assert!(!invalid_project.exists());
    let preview = mcp.tool("export", json!({"revision":1,"format":"glb"})).0;
    let glb = glb::Glb::open(Path::new(preview["glb"].as_str().unwrap()));
    for y in [-0.8, 0.8] {
        assert!(!glb.solid_face_at_mm("Board", [9.9, y, 6.0]));
        assert!(glb.solid_face_at_mm("Board", [10.1, y, 6.0]));
    }
    let step = mcp
        .tool(
            "export",
            json!({"revision":1,"format":"step","board_only":true,"experimental":true}),
        )
        .0;
    let step_bytes = fs::read(step["step"].as_str().unwrap()).unwrap();
    let step_text = String::from_utf8_lossy(&step_bytes);
    assert!(step_text.matches("CARTESIAN_POINT").count() >= 250);
    assert!(step_text.contains("MANIFOLD_SOLID_BREP('Board'"));
    let repeat = mcp
        .tool(
            "export",
            json!({"revision":1,"format":"step","board_only":true,"experimental":true}),
        )
        .0;
    assert_eq!(
        step_bytes,
        fs::read(repeat["step"].as_str().unwrap()).unwrap()
    );
    mcp.tool(
        "apply",
        json!({"revision":1,"edits":[{"op":"keepout","id":"reserved","min":[9,5],"max":[11,7]}]}),
    );
    let detail = report::read(mcp.tool("inspect", json!({"revision":2})).0);
    assert!(detail["issues"].as_array().unwrap().iter().any(|issue| {
        issue["code"] == "keepout" && issue["items"] == json!(["hole/key", "reserved"])
    }));
    mcp.close();
}

#[test]
fn explicit_copper_thicknesses_cover_each_active_conductor_once() {
    let mut board = etchline::model::Board::default();
    let mut edit = serde_json::json!({"op":"set_copper_thicknesses","layers":[{"layer":"top","thickness_mm":0.035}]});
    let apply = |board: &mut etchline::model::Board, edit| {
        etchline::model::edit(
            board,
            serde_json::from_value(edit).unwrap(),
            etchline::parts::get,
        )
    };
    let error = apply(&mut board, edit.clone()).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("missing copper thickness for bottom")
    );
    assert_eq!(board, etchline::model::Board::default());
    edit["layers"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"layer":"bottom","thickness_mm":0.018}));
    apply(&mut board, edit).unwrap();
    let saved = serde_json::to_value(board).unwrap();
    assert_eq!(
        saved["physical_stackup"]["copper_um"],
        serde_json::json!({"bottom":18,"top":35})
    );
}

#[test]
fn physical_dielectrics_cover_adjacent_conductors_in_top_to_bottom_order() {
    let mut board = etchline::model::Board::default();
    let apply = |board: &mut etchline::model::Board, edit| {
        etchline::model::edit(
            board,
            serde_json::from_value(edit).unwrap(),
            etchline::parts::get,
        )
    };
    apply(
        &mut board,
        serde_json::json!({"op":"set_copper_thicknesses","layers":[
            {"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}
        ]}),
    )
    .unwrap();
    let mut edit = serde_json::json!({"op":"set_dielectrics","intervals":[]});
    assert!(
        apply(&mut board, edit.clone())
            .unwrap_err()
            .to_string()
            .contains("exactly 1")
    );
    edit["intervals"] = serde_json::json!([{"upper":"bottom","lower":"top","thickness_mm":1.53}]);
    assert!(
        apply(&mut board, edit.clone())
            .unwrap_err()
            .to_string()
            .contains("from top to bottom")
    );
    edit["intervals"] = serde_json::json!([{"upper":"top","lower":"bottom","thickness_mm":1.53}]);
    apply(&mut board, edit).unwrap();
    let value = serde_json::to_value(board).unwrap();
    assert_eq!(
        value["physical_stackup"]["dielectrics"][0]["thickness_um"],
        1530
    );
}

#[test]
fn stackup_reports_the_signed_difference_between_laminate_and_board_thickness() {
    let mut board = etchline::model::Board::default();
    let apply = |board: &mut etchline::model::Board, edit| {
        etchline::model::edit(
            board,
            serde_json::from_value(edit).unwrap(),
            etchline::parts::get,
        )
    };
    apply(
        &mut board,
        serde_json::json!({"op":"set_copper_thicknesses","layers":[
            {"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}
        ]}),
    )
    .unwrap();
    let interval = |mm| serde_json::json!({"op":"set_dielectrics","intervals":[{"upper":"top","lower":"bottom","thickness_mm":mm}]});
    assert!(
        apply(&mut board, interval(1.52))
            .unwrap_err()
            .to_string()
            .contains("difference -10 um")
    );
    apply(&mut board, interval(1.53)).unwrap();
    assert!(
        apply(
            &mut board,
            serde_json::json!({"op":"set_board_thickness","thickness_mm":1.61})
        )
        .unwrap_err()
        .to_string()
        .contains("difference -10 um")
    );
    assert_eq!(board.thickness_um(), 1600);
}

#[test]
fn stackup_preserves_user_defined_dielectric_labels() {
    let mut board = etchline::model::Board::default();
    let apply = |board: &mut etchline::model::Board, edit| {
        etchline::model::edit(
            board,
            serde_json::from_value(edit).unwrap(),
            etchline::parts::get,
        )
    };
    apply(
        &mut board,
        serde_json::json!({"op":"set_copper_thicknesses","layers":[
            {"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}
        ]}),
    )
    .unwrap();
    let interval = |material| {
        serde_json::json!({"op":"set_dielectrics","intervals":[
            {"upper":"top","lower":"bottom","thickness_mm":1.53,"material":material}
        ]})
    };
    assert!(apply(&mut board, interval(" ")).is_err());
    apply(&mut board, interval("FR-4 / lot β")).unwrap();
    let saved = serde_json::to_value(&board).unwrap();
    let reopened: etchline::model::Board = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(reopened, board);
    assert_eq!(
        saved["physical_stackup"]["dielectrics"][0]["material"],
        "FR-4 / lot β"
    );
}

#[test]
fn dielectric_permittivity_requires_a_physical_representable_value() {
    let mut board = etchline::model::Board::default();
    let apply = |board: &mut etchline::model::Board, edit| {
        etchline::model::edit(
            board,
            serde_json::from_value(edit).unwrap(),
            etchline::parts::get,
        )
    };
    apply(
        &mut board,
        serde_json::json!({"op":"set_copper_thicknesses","layers":[
            {"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}
        ]}),
    )
    .unwrap();
    let interval = |value| {
        serde_json::json!({"op":"set_dielectrics","intervals":[
            {"upper":"top","lower":"bottom","thickness_mm":1.53,"relative_permittivity":value}
        ]})
    };
    for value in [-4.0, 0.0, 1.0, 1.0001, 128.01] {
        assert!(apply(&mut board, interval(value)).is_err());
    }
    apply(&mut board, interval(4.2466)).unwrap();
    let saved = serde_json::to_value(&board).unwrap();
    let interval = &saved["physical_stackup"]["dielectrics"][0];
    assert_eq!(interval["relative_permittivity_milli"], 4247);
    assert!(interval.get("material").is_none());
}

#[test]
fn inspect_reports_asymmetric_conductor_surfaces_from_the_board_midplane() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path.join("board.etch"), None);
    engine.call("apply",serde_json::json!({"revision":0,"edits":[
        {"op":"set_board_thickness","thickness_mm":1.601},
        {"op":"set_copper_layers","inner":["return"]},
        {"op":"set_copper_thicknesses","layers":[
            {"layer":"top","thickness_mm":0.035},{"layer":"return","thickness_mm":0.018},{"layer":"bottom","thickness_mm":0.018}
        ]},
        {"op":"set_dielectrics","intervals":[
            {"upper":"top","lower":"return","thickness_mm":0.12},
            {"upper":"return","lower":"bottom","thickness_mm":1.41}
        ]}
    ]})).unwrap();
    let report = engine
        .call("inspect", serde_json::json!({"view":"stackup"}))
        .unwrap();
    assert_eq!(
        report["physical_stackup"]["conductors"],
        serde_json::json!([
            {"layer":"top","thickness_um":35,"foil_thickness_um":null,"top_um":800.5,"bottom_um":765.5},
            {"layer":"return","thickness_um":18,"foil_thickness_um":null,"top_um":645.5,"bottom_um":627.5},
            {"layer":"bottom","thickness_um":18,"foil_thickness_um":null,"top_um":-782.5,"bottom_um":-800.5}
        ])
    );
}

#[test]
fn physical_layers_require_atomic_replacement_when_order_changes() {
    let mut board = etchline::model::Board::default();
    let apply = |board: &mut etchline::model::Board, edit| {
        etchline::model::edit(
            board,
            serde_json::from_value(edit).unwrap(),
            etchline::parts::get,
        )
    };
    let mut replace = serde_json::json!({"op":"set_physical_stackup","inner":["return"],"thickness_mm":1.2,
        "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"return","thickness_mm":0.018},{"layer":"bottom","thickness_mm":0.035}],
        "dielectrics":[{"upper":"top","lower":"return","thickness_mm":0.12},{"upper":"return","lower":"bottom","thickness_mm":0.992}]
    });
    apply(&mut board, replace.clone()).unwrap();
    let previous = board.clone();
    assert!(
        apply(
            &mut board,
            serde_json::json!({"op":"set_copper_layers","inner":[]})
        )
        .is_err()
    );
    replace["thickness_mm"] = serde_json::json!(1.3);
    assert!(apply(&mut board, replace.clone()).is_err());
    assert_eq!(board, previous);
    replace["dielectrics"][1]["thickness_mm"] = serde_json::json!(1.092);
    apply(&mut board, replace).unwrap();
    assert_eq!(board.thickness_um(), 1300);
}

#[test]
fn format_twenty_nine_gates_physical_stackup_and_retains_legacy_history() {
    let dir = Workspace::new();
    let project = dir.path.join("board.etch");
    let engine = Engine::new(&project, None);
    engine.call("apply",serde_json::json!({"revision":0,"edits":[{"op":"set_copper_layers","inner":["return"]}]})).unwrap();
    let legacy: Value = serde_json::from_slice(&fs::read(&project).unwrap()).unwrap();
    assert_eq!(legacy["format"], 2);
    engine.call("apply",serde_json::json!({"revision":1,"edits":[{"op":"set_copper_thicknesses","layers":[
        {"layer":"top","thickness_mm":0.035},{"layer":"return","thickness_mm":0.018},{"layer":"bottom","thickness_mm":0.035}
    ]}]})).unwrap();
    let mut saved: Value = serde_json::from_slice(&fs::read(&project).unwrap()).unwrap();
    assert_eq!(saved["format"], 29);
    let old = engine
        .call(
            "inspect",
            serde_json::json!({"revision":1,"view":"stackup"}),
        )
        .unwrap();
    assert!(old.get("physical_stackup").is_none());
    saved["format"] = serde_json::json!(28);
    fs::write(&project, serde_json::to_vec(&saved).unwrap()).unwrap();
    let error = engine
        .call("inspect", serde_json::json!({"view":"stackup"}))
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("requires Etchline project format 29"),
        "{error:?}"
    );
}

#[test]
fn cli_and_mcp_share_the_physical_stackup_layer_table() {
    let dir = Workspace::new();
    let project = dir.path.join("board.etch");
    let edit = serde_json::json!({"revision":0,"edits":[{
        "op":"set_physical_stackup","inner":["return"],
        "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"return","thickness_mm":0.018},{"layer":"bottom","thickness_mm":0.035}],
        "dielectrics":[{"upper":"top","lower":"return","thickness_mm":0.12},{"upper":"return","lower":"bottom","thickness_mm":1.392}]
    }]});
    let batch = dir.path.join("stackup.json");
    fs::write(&batch, serde_json::to_vec(&edit["edits"]).unwrap()).unwrap();
    assert_eq!(
        cli("apply", &project, &["0", batch.to_str().unwrap()])["revision"],
        1
    );
    let engine = Engine::new(&project, None);
    let direct = engine
        .call("inspect", serde_json::json!({"view":"stackup"}))
        .unwrap();
    assert_eq!(direct, cli("inspect", &project, &["--stackup"]));
    engine
        .call(
            "apply",
            serde_json::json!({"revision":1,"edits":[{"op":"clear_physical_stackup"}]}),
        )
        .unwrap();
    let latest = cli("inspect", &project, &["--stackup"]);
    assert_eq!(
        latest["copper_layers"],
        serde_json::json!(["top", "return", "bottom"])
    );
    assert!(latest.get("physical_stackup").is_none());
}

#[test]
fn cross_section_preserves_conductor_and_dielectric_order_and_dimensions() {
    let dir = Workspace::new();
    let project = dir.path.join("board.etch");
    let engine = Engine::new(&project, None);
    engine.call("apply",serde_json::json!({"revision":0,"edits":[{
        "op":"set_physical_stackup","inner":["return"],
        "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"return","thickness_mm":0.018},{"layer":"bottom","thickness_mm":0.035}],
        "dielectrics":[{"upper":"top","lower":"return","thickness_mm":0.12,"material":"Core & prepreg"},
            {"upper":"return","lower":"bottom","thickness_mm":1.392}]
    }]})).unwrap();
    let response = cli("export", &project, &["--stackup-svg"]);
    let svg = String::from_utf8(artifact(&response, "svg")).unwrap();
    let mut previous = 0;
    for label in [
        "top · finished 35 µm",
        "Core &amp; prepreg · 120 µm",
        "return · finished 18 µm",
        "Dielectric · 1392 µm",
        "bottom · finished 35 µm",
    ] {
        let index = svg.find(label).unwrap();
        assert!(index > previous);
        previous = index;
    }
    assert!(svg.contains("Total 1600 µm"));
}

#[test]
fn trace_current_uses_layer_copper_unless_explicitly_overridden() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path.join("board.etch"), None);
    engine.call("apply",serde_json::json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,10]},
        {"op":"set_copper_thicknesses","layers":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.018}]},
        {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["P.POS"]},
        {"op":"track","id":"TOP","net":"N","side":"top","from":[5,5],"to":[10,5],"width":0.25},
        {"op":"track","id":"BOTTOM","net":"N","side":"bottom","from":[5,5],"to":[10,5],"width":0.25},
        {"op":"dfm_rules","rules":{"trace_current_temperature_rise_c":10}}
    ]})).unwrap();
    let report = || {
        engine
            .call("inspect", serde_json::json!({"view":"dfm"}))
            .unwrap()
    };
    let physical = report();
    let estimate = &physical["trace_current_estimates"];
    assert_eq!(estimate["copper_source"], "physical_stackup");
    assert_eq!(estimate["tracks"][0]["copper_thickness_um"], 18);
    assert_eq!(estimate["tracks"][1]["copper_thickness_um"], 35);
    engine.call("apply",serde_json::json!({"revision":1,"edits":[
        {"op":"dfm_rules","rules":{"trace_current_temperature_rise_c":10,"trace_current_copper_thickness_mm":0.05}}
    ]})).unwrap();
    let manual = report();
    let estimate = &manual["trace_current_estimates"];
    assert_eq!(estimate["copper_source"], "manual");
    assert_eq!(estimate["tracks"][0]["copper_thickness_um"], 50);
    assert_eq!(estimate["tracks"][1]["copper_thickness_um"], 50);
}

#[test]
fn impedance_reference_requires_the_named_return_pour_and_a_covered_projection() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path.join("board.etch"), None);
    engine.call("apply",serde_json::json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_physical_stackup","inner":[],
            "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
            "dielectrics":[{"id":"signal-core","upper":"top","lower":"bottom","thickness_mm":1.53,"relative_permittivity":4.2}]},
        {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        {"op":"connect","net":"RETURN","pads":["P.POS"]},
        {"op":"connect","net":"SIGNAL","pads":["P.GND"]},
        {"op":"net_class","name":"clock","revision":1,"trace_width":0.25,"clearance":0.2,"via_land":0.6,"via_drill":0.3,
            "trace_profile":{"revision":1,"layer":"top","trace_width_mm":0.25,"expected_return_net":"SIGNAL"}},
        {"op":"assign_net_class","net":"SIGNAL","class":"clock"},
        {"op":"copper_pour","id":"return-face","net":"RETURN","layer":"bottom","min":[1,1],"max":[18,10],"connection":"solid"},
        {"op":"track","id":"S","net":"SIGNAL","side":"top","from":[8,7],"to":[15,7],"width":0.25},
        {"op":"track","id":"R","net":"RETURN","side":"top","from":[8,8],"to":[15,8],"width":0.25}
    ]})).unwrap();
    let set = |net: &str| {
        serde_json::json!({"revision":1,"edits":[
            {"op":"set_reference_planes","references":[{"signal_layer":"top","pour":"return-face","net":net,"net_class":"clock"}]}
        ]})
    };
    assert!(engine.call("apply", set("GND")).is_err());
    engine.call("apply", set("RETURN")).unwrap();
    let report = engine
        .call("inspect", serde_json::json!({"view":"dfm"}))
        .unwrap();
    assert_eq!(report["reference_planes"]["S"][0]["layer"], "bottom");
    assert_eq!(report["reference_planes"]["S"][0]["covered"], false);
    assert_eq!(
        report["reference_planes"]["S"][0]["status"],
        "unexpected_reference_net"
    );
    assert_eq!(
        report["reference_planes"]["S"][0]["expected_reference_net"],
        "SIGNAL"
    );
    assert_eq!(
        report["reference_planes"]["S"][0]["expected_reference_net_matches"],
        false
    );
    engine.call("apply", serde_json::json!({"revision":2,"edits":[
        {"op":"net_class","name":"clock","revision":2,"trace_width":0.25,"clearance":0.2,"via_land":0.6,"via_drill":0.3,
            "trace_profile":{"revision":2,"layer":"top","trace_width_mm":0.25,"expected_return_net":"RETURN"}}
    ]})).unwrap();
    let report = engine
        .call("inspect", serde_json::json!({"view":"dfm"}))
        .unwrap();
    assert_eq!(report["reference_planes"]["S"][0]["covered"], true);
    assert_eq!(
        report["reference_planes"]["S"][0]["expected_reference_net"],
        "RETURN"
    );
    assert_eq!(
        report["reference_planes"]["S"][0]["expected_reference_net_matches"],
        true
    );
    assert_eq!(report["reference_planes"]["S"][0]["net_class"], "clock");
    assert_eq!(report["reference_planes"]["R"].as_array().unwrap().len(), 0);
    assert_eq!(report["reference_planes"]["S"][0]["track_id"], "S");
    assert_eq!(
        report["reference_planes"]["S"][0]["reference_islands"][0],
        "pour/return-face/region/1"
    );
    assert!(engine.call("apply",serde_json::json!({"revision":2,"edits":[
        {"op":"set_reference_planes","references":[{"signal_layer":"top","pour":"return-face","net":"RETURN","net_class":"unknown-class"}]}
    ]})).is_err());
    let derived = &report["microstrip_impedance_estimates"];
    assert_eq!(derived["geometry_source"], "physical_stackup");
    assert_eq!(derived["tracks"][0]["reference_plane_distance_um"], 1530);
    let geometry = &derived["tracks"][0]["reference_geometry"];
    assert_eq!(geometry["source"], "physical_stackup");
    assert_eq!(geometry["stackup_revision"], 3);
    assert_eq!(geometry["signal_layer"], "top");
    assert_eq!(geometry["reference_pour"], "return-face");
    assert_eq!(geometry["reference_net"], "RETURN");
    assert_eq!(geometry["reference_layer"], "bottom");
    assert_eq!(geometry["dielectric_interval_id"], "signal-core");
    assert_eq!(geometry["measured_dielectric_thickness_um"], 1530);
    assert_eq!(geometry["relative_permittivity_milli"], 4200);
    let impedance = derived["tracks"][0]["characteristic_impedance_milli_ohm"].clone();
    engine.call("apply",serde_json::json!({"revision":3,"edits":[
        {"op":"dfm_rules","rules":{"microstrip_reference_plane_distance_mm":1.53,"microstrip_relative_permittivity":4.2}}
    ]})).unwrap();
    let report = engine
        .call("inspect", serde_json::json!({"view":"dfm"}))
        .unwrap();
    let manual = &report["microstrip_impedance_estimates"];
    assert_eq!(manual["geometry_source"], "manual");
    assert_eq!(
        manual["tracks"][0]["reference_geometry"]["source"],
        "manual"
    );
    assert_eq!(
        manual["tracks"][0]["characteristic_impedance_milli_ohm"],
        impedance
    );
}

#[test]
fn reference_review_reports_the_exact_unsupported_span_across_a_plane_split() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path.join("board.etch"), None);
    engine.call("apply",serde_json::json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_physical_stackup","inner":[],
            "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
            "dielectrics":[{"upper":"top","lower":"bottom","thickness_mm":1.53,"relative_permittivity":4.2}]},
        {"op":"place","id":"P1","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        {"op":"place","id":"P2","part":"POWER-2","library_revision":1,"at":[16,4],"rotation":0,"side":"top"},
        {"op":"connect","net":"RETURN","pads":["P1.POS","P2.POS"]},
        {"op":"connect","net":"SIGNAL","pads":["P1.GND"]},
        {"op":"connect","net":"CONTROL","pads":["P2.GND"]},
        {"op":"differential_pair","id":"PAIR","nets":["SIGNAL","CONTROL"],"spacing_mm":1.0,"width_mm":0.25},
        {"op":"copper_pour","id":"split-return","net":"RETURN","layer":"bottom","min":[1,1],"max":[18,10],"cutouts":[[[9.5,1.5],[10.5,1.5],[10.5,9.5],[9.5,9.5]]],"connection":"solid"},
        {"op":"track","id":"SPLIT-TRACE","net":"SIGNAL","side":"top","from":[8,7],"to":[15,7],"width":0.25},
        {"op":"track","id":"PAIR-TRACE","net":"CONTROL","side":"top","from":[8,1.2],"to":[15,1.2],"width":0.25},
        {"op":"arc_track","id":"ARC-SPLIT","net":"SIGNAL","side":"top","from":[8,7],"mid":[10,9],"to":[12,7],"width":0.25},
        {"op":"track","id":"UNSUPPORTED-TRACE","net":"SIGNAL","side":"top","from":[9.6,7],"to":[10.4,7],"width":0.25},
        {"op":"set_reference_planes","references":[{"signal_layer":"top","pour":"split-return","net":"RETURN"}]}
    ]})).unwrap();
    let report = engine
        .call("inspect", serde_json::json!({"view":"dfm"}))
        .unwrap();
    let evidence = &report["reference_planes"]["SPLIT-TRACE"][0];
    assert_eq!(evidence["covered"], false);
    assert_eq!(evidence["status"], "missing_reference_copper");
    assert_eq!(evidence["reference_islands"].as_array().unwrap().len(), 1);
    let spans = evidence["unsupported_intervals"].as_array().unwrap();
    assert_eq!(spans.len(), 1, "{spans:?}");
    assert_eq!(spans[0]["from_um"][1], 7000.0);
    assert_eq!(spans[0]["to_um"][1], 7000.0);
    assert!((spans[0]["from_um"][0].as_f64().unwrap() - 9500.0).abs() < 1.0);
    assert!((spans[0]["to_um"][0].as_f64().unwrap() - 10500.0).abs() < 1.0);
    assert_eq!(evidence["unsupported_length_um"], 1000.0);
    assert_eq!(evidence["supported_length_um"], 6000.0);
    assert_eq!(evidence["coverage_ppm"], 857143);
    let overlay_result = engine
        .call(
            "inspect",
            serde_json::json!({"revision":1,"view":"reference_overlay"}),
        )
        .unwrap();
    assert_eq!(overlay_result["finding_count"], 4);
    let overlay_path = std::path::PathBuf::from(overlay_result["overlay"].as_str().unwrap());
    let overlay: serde_json::Value =
        serde_json::from_slice(&std::fs::read(overlay_path).unwrap()).unwrap();
    let arc_overlay = overlay["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|finding| finding["track_id"] == "ARC-SPLIT")
        .unwrap();
    assert_eq!(arc_overlay["reference_layer"], "bottom");
    assert_eq!(arc_overlay["pour"], "split-return");
    assert!(
        !arc_overlay["unsupported_intervals"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let arc_evidence = &report["reference_planes"]["ARC-SPLIT"][0];
    assert_eq!(arc_evidence["covered"], false);
    let arc_spans = arc_evidence["unsupported_intervals"].as_array().unwrap();
    assert_eq!(arc_spans.len(), 1, "{arc_spans:?}");
    assert!((arc_spans[0]["from_um"][0].as_f64().unwrap() - 9500.0).abs() < 1.0);
    assert!((arc_spans[0]["to_um"][0].as_f64().unwrap() - 10500.0).abs() < 1.0);
    assert!(arc_evidence["unsupported_length_um"].as_f64().unwrap() > 900.0);
    assert!(arc_evidence["supported_length_um"].as_f64().unwrap() > 0.0);
    let fully_unsupported = &report["reference_planes"]["UNSUPPORTED-TRACE"][0];
    assert_eq!(fully_unsupported["unsupported_length_um"], 800.0);
    assert_eq!(fully_unsupported["supported_length_um"], 0.0);
    assert_eq!(fully_unsupported["coverage_ppm"], 0);
    let pair = &report["reference_pair_conditions"][0];
    assert_eq!(pair["pair_id"], "PAIR");
    assert_eq!(pair["status"], "mismatched_reference_conditions");
    assert_eq!(pair["members"].as_array().unwrap().len(), 2);
    assert_eq!(pair["members"][0]["evidence"][0]["pour"], "split-return");
    assert_ne!(
        pair["members"][0]["evidence"][0]["covered"],
        pair["members"][1]["evidence"][0]["covered"]
    );
    engine.call("apply",serde_json::json!({"revision":1,"edits":[
        {"op":"set_reference_planes","references":[{"signal_layer":"top","pour":"split-return","net":"RETURN","split_annotation":"Intentional split for power island isolation"}]}
    ]})).unwrap();
    let reviewed = engine
        .call("inspect", serde_json::json!({"view":"dfm","revision":2}))
        .unwrap();
    let annotated = &reviewed["reference_planes"]["SPLIT-TRACE"][0];
    assert_eq!(annotated["status"], "intentional_split");
    assert_eq!(
        annotated["split_annotation"],
        "Intentional split for power island isolation"
    );
    assert_eq!(
        annotated["unsupported_intervals"],
        evidence["unsupported_intervals"]
    );
    let preview = engine
        .call(
            "apply",
            serde_json::json!({"revision":2,"dry_run":true,"edits":[
                {"op":"delete_copper_pour","id":"split-return"},
                {"op":"copper_pour","id":"split-return","net":"RETURN","layer":"bottom","min":[1,1],"max":[18,10],"connection":"solid"}
            ]}),
        )
        .unwrap();
    let changes = preview["reference_plane_changes"]["changes"]
        .as_array()
        .unwrap();
    assert!(
        changes.iter().any(|change| {
            change["track_id"] == "SPLIT-TRACE"
                && change["affected_intervals"]["cleared_gaps"]
                    .as_array()
                    .is_some_and(|gaps| !gaps.is_empty())
        }),
        "{preview}"
    );
    engine
        .call(
            "apply",
            serde_json::json!({"revision":2,"edits":[
                {"op":"delete_copper_pour","id":"split-return"},
                {"op":"copper_pour","id":"split-return","net":"RETURN","layer":"bottom","min":[1,1],"max":[18,10],"connection":"solid"}
            ]}),
        )
        .unwrap();
    let compared = engine
        .call(
            "inspect",
            serde_json::json!({"revision":3,"view":"stackup","stackup_against":2}),
        )
        .unwrap();
    let reference_changes = &compared["revision_comparison"]["reference_plane_changes"]["changes"];
    assert!(
        reference_changes.as_array().is_some_and(|changes| {
            changes.iter().any(|change| {
                change["track_id"] == "SPLIT-TRACE"
                    && change["affected_intervals"]["cleared_gaps"]
                        .as_array()
                        .is_some_and(|gaps| !gaps.is_empty())
                    && change["plane_assignment"]["after"]["pour"] == "split-return"
                    && change["island_topology"].get("changed").is_some()
            })
        }),
        "{compared}"
    );
    engine
        .call(
            "apply",
            serde_json::json!({"revision":3,"edits":[
                {"op":"acknowledge_reference","track_id":"SPLIT-TRACE","pour":"split-return","reason":"Reviewed return path for this geometry"}
            ]}),
        )
        .unwrap();
    let acknowledged = engine
        .call("inspect", serde_json::json!({"revision":4,"view":"dfm"}))
        .unwrap();
    assert_eq!(
        acknowledged["reference_planes"]["SPLIT-TRACE"][0]["acknowledgment"]["state"],
        "current"
    );
    engine
        .call(
            "apply",
            serde_json::json!({"revision":4,"edits":[
                {"op":"delete_copper_pour","id":"split-return"},
                {"op":"copper_pour","id":"split-return","net":"RETURN","layer":"bottom","min":[1,1],"max":[18,10],"cutouts":[[[9.5,1.5],[10.5,1.5],[10.5,9.5],[9.5,9.5]]],"connection":"solid"}
            ]}),
        )
        .unwrap();
    let stale = engine
        .call("inspect", serde_json::json!({"revision":5,"view":"dfm"}))
        .unwrap();
    assert_eq!(
        stale["reference_planes"]["SPLIT-TRACE"][0]["acknowledgment"]["state"],
        "stale"
    );
}

#[test]
fn reference_transition_finds_a_nearby_return_via_spanning_both_plane_layers() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path.join("board.etch"), None);
    engine.call("apply",serde_json::json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_physical_stackup","inner":[],
            "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
            "dielectrics":[{"upper":"top","lower":"bottom","thickness_mm":1.53,"relative_permittivity":4.2}]},
        {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        {"op":"connect","net":"RETURN","pads":["P.POS"]},
        {"op":"connect","net":"SIGNAL","pads":["P.GND"]},
        {"op":"copper_pour","id":"return-top","net":"RETURN","layer":"top","min":[1,1],"max":[18,10],"connection":"solid"},
        {"op":"copper_pour","id":"return-bottom","net":"RETURN","layer":"bottom","min":[1,1],"max":[18,10],"connection":"solid"},
        {"op":"via","id":"SIGNAL-TRANSITION","net":"SIGNAL","at":[10,6],"diameter":0.6,"drill":0.3},
        {"op":"via","id":"RETURN-STITCH","net":"RETURN","at":[10.5,6],"diameter":0.6,"drill":0.3},
        {"op":"set_reference_planes","references":[
            {"signal_layer":"top","pour":"return-bottom","net":"RETURN"},
            {"signal_layer":"bottom","pour":"return-top","net":"RETURN"}
        ]}
    ]})).unwrap();
    let report = engine
        .call("inspect", serde_json::json!({"view":"dfm"}))
        .unwrap();
    let transition = report["reference_transitions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|transition| transition["signal_via_id"] == "SIGNAL-TRANSITION")
        .unwrap();
    assert_eq!(transition["status"], "matched_stitching_contact");
    assert_eq!(
        transition["stitching_contacts"][0]["via_id"],
        "RETURN-STITCH"
    );
    assert_eq!(transition["stitching_contacts"][0]["distance_um"], 500.0);
    assert_eq!(transition["from_reference"]["net"], "RETURN");
    assert_eq!(transition["to_reference"]["net"], "RETURN");
}

#[test]
fn reference_findings_are_idempotent_after_repeating_the_same_plane_refill() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path.join("board.etch"), None);
    engine
        .call(
            "apply",
            serde_json::json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[20,12]},
                {"op":"set_physical_stackup","inner":[],"copper":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],"dielectrics":[{"upper":"top","lower":"bottom","thickness_mm":1.53,"relative_permittivity":4.2}]},
                {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
                {"op":"connect","net":"RETURN","pads":["P.POS"]},
                {"op":"connect","net":"SIGNAL","pads":["P.GND"]},
                {"op":"copper_pour","id":"return-plane","net":"RETURN","layer":"bottom","min":[1,1],"max":[18,10],"cutouts":[[[9.5,1.5],[10.5,1.5],[10.5,9.5],[9.5,9.5]]],"connection":"solid"},
                {"op":"track","id":"TRACE","net":"SIGNAL","side":"top","from":[8,7],"to":[15,7],"width":0.25},
                {"op":"set_reference_planes","references":[{"signal_layer":"top","pour":"return-plane","net":"RETURN"}]}
            ]}),
        )
        .unwrap();
    let before = engine
        .call("inspect", serde_json::json!({"revision":1,"view":"dfm"}))
        .unwrap();
    engine
        .call(
            "apply",
            serde_json::json!({"revision":1,"edits":[
                {"op":"delete_copper_pour","id":"return-plane"},
                {"op":"copper_pour","id":"return-plane","net":"RETURN","layer":"bottom","min":[1,1],"max":[18,10],"cutouts":[[[9.5,1.5],[10.5,1.5],[10.5,9.5],[9.5,9.5]]],"connection":"solid"}
            ]}),
        )
        .unwrap();
    let after = engine
        .call("inspect", serde_json::json!({"revision":2,"view":"dfm"}))
        .unwrap();
    assert_eq!(
        before["reference_planes"], after["reference_planes"],
        "repeating an identical refill must preserve support intervals and island IDs"
    );
}

#[test]
fn signal_via_reports_missing_reference_island_when_no_stitch_contacts_plane() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path.join("board.etch"), None);
    engine.call("apply",serde_json::json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_physical_stackup","inner":[],
            "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
            "dielectrics":[{"upper":"top","lower":"bottom","thickness_mm":1.53,"relative_permittivity":4.2}]},
        {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        {"op":"connect","net":"RETURN","pads":["P.POS"]},
        {"op":"connect","net":"SIGNAL","pads":["P.GND"]},
        {"op":"copper_pour","id":"return-top","net":"RETURN","layer":"top","min":[1,1],"max":[18,10],"connection":"solid"},
        {"op":"copper_pour","id":"return-bottom","net":"RETURN","layer":"bottom","min":[1,1],"max":[18,10],"cutouts":[[[8,4],[12,4],[12,8],[8,8]]],"connection":"solid"},
        {"op":"via","id":"SIGNAL-TRANSITION","net":"SIGNAL","at":[10,6],"diameter":0.6,"drill":0.3},
        {"op":"via","id":"RETURN-STITCH","net":"RETURN","at":[10.5,6],"diameter":0.6,"drill":0.3},
        {"op":"set_reference_planes","references":[
            {"signal_layer":"top","pour":"return-bottom","net":"RETURN"},
            {"signal_layer":"bottom","pour":"return-top","net":"RETURN"}
        ]}
    ]})).unwrap();
    let report = engine
        .call("inspect", serde_json::json!({"view":"dfm"}))
        .unwrap();
    let transition = report["reference_transitions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|transition| transition["signal_via_id"] == "SIGNAL-TRANSITION")
        .unwrap();
    assert_eq!(transition["status"], "missing_reference_continuity");
    assert_eq!(
        transition["from_reference_islands"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        transition["to_reference_islands"].as_array().unwrap().len(),
        1
    );
    assert!(
        transition["stitching_contacts"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn stripline_diagnoses_asymmetry_between_two_explicit_return_planes() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path.join("board.etch"), None);
    let set = |upper, lower| {
        serde_json::json!({"op":"set_physical_stackup","inner":["signal"],
        "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"signal","thickness_mm":0.018},{"layer":"bottom","thickness_mm":0.035}],
        "dielectrics":[{"upper":"top","lower":"signal","thickness_mm":upper,"relative_permittivity":4.2},
            {"upper":"signal","lower":"bottom","thickness_mm":lower,"relative_permittivity":4.2}]})
    };
    let planes = serde_json::json!({"op":"set_reference_planes","references":[
        {"signal_layer":"signal","pour":"upper","net":"RETURN"},{"signal_layer":"signal","pour":"lower","net":"RETURN"}
    ]});
    engine.call("apply",serde_json::json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        set(0.756,0.756),
        {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        {"op":"connect","net":"RETURN","pads":["P.POS"]},
        {"op":"connect","net":"SIGNAL","pads":["P.GND"]},
        {"op":"copper_pour","id":"upper","net":"RETURN","layer":"top","min":[1,1],"max":[18,10],"connection":"solid"},
        {"op":"copper_pour","id":"lower","net":"RETURN","layer":"bottom","min":[1,1],"max":[18,10],"connection":"solid"},
        {"op":"inner_track","id":"S","net":"SIGNAL","layer":"signal","from":[8,7],"to":[15,7],"width":0.25},
        planes.clone()
    ]})).unwrap();
    let inspect = || {
        engine
            .call("inspect", serde_json::json!({"view":"dfm"}))
            .unwrap()
    };
    assert_eq!(
        inspect()["stripline_impedance_estimates"]["tracks"][0]["plane_separation_um"],
        1530
    );
    engine
        .call(
            "apply",
            serde_json::json!({"revision":1,"edits":[set(0.75,0.762),planes]}),
        )
        .unwrap();
    let result = inspect();
    assert_eq!(result["stripline_impedance_estimates"]["track_count"], 0);
    assert_eq!(
        result["stripline_impedance_estimates"]["diagnostics"][0]["reason"],
        "asymmetric stripline dielectric thickness or permittivity is unsupported"
    );
}

#[test]
fn fabrication_stackup_reconciles_each_physical_conductor_with_its_real_gerber_member() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path.join("board.etch"), None);
    engine.call("apply",serde_json::json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_physical_stackup","inner":["signal","plane"],
            "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"signal","thickness_mm":0.018},
                {"layer":"plane","thickness_mm":0.018},{"layer":"bottom","thickness_mm":0.035}],
            "dielectrics":[{"upper":"top","lower":"signal","thickness_mm":0.12},
                {"upper":"signal","lower":"plane","thickness_mm":1.154},
                {"upper":"plane","lower":"bottom","thickness_mm":0.22}]}
    ]})).unwrap();
    let export = engine
        .call("export", serde_json::json!({"format":"fab"}))
        .unwrap();
    let files = readers::zip(&artifact(&export, "zip"));
    let manifest: Value = serde_json::from_slice(&files["manifest.json"]).unwrap();
    assert_eq!(manifest["fabrication_stackup"], "stackup.json");
    let table: Value = serde_json::from_slice(&files["stackup.json"]).unwrap();
    assert_eq!(table["total_thickness_um"], 1600);
    let names = ["top", "signal", "plane", "bottom"];
    let filenames = [
        "copper-top.gbr",
        "copper-L2.gbr",
        "copper-L3.gbr",
        "copper-bottom.gbr",
    ];
    for (index, (name, filename)) in names.into_iter().zip(filenames).enumerate() {
        let row = &table["copper_layers"][index];
        assert_eq!(row["layer"], name);
        assert_eq!(row["gerber"], filename);
        assert!(files.contains_key(filename));
        assert_eq!(manifest["copper_layers"][index]["file"], filename);
    }
    assert_eq!(table["copper_layers"][1]["top_um"], 645.0);
    assert_eq!(table["copper_layers"][2]["bottom_um"], -545.0);
    engine
        .call(
            "apply",
            serde_json::json!({"revision":1,"edits":[{"op":"clear_physical_stackup"}]}),
        )
        .unwrap();
    let legacy = engine
        .call("export", serde_json::json!({"format":"fab"}))
        .unwrap();
    let files = readers::zip(&artifact(&legacy, "zip"));
    assert!(!files.contains_key("stackup.json"));
}

#[test]
fn fabrication_edge_fixture_cross_checks_independent_readers() {
    let mut board = Board::default();
    let mut edits: Vec<etchline::model::Edit> =
        serde_json::from_str(include_str!("../fixtures/fab-edge-cases.json")).unwrap();
    edits.push(
        serde_json::from_value(serde_json::json!({"op":"board_slot","id":"fixture-slot",
            "slot":{"center":[8,17],"width":0.6,"length":3.0,"rotation":0}
        }))
        .unwrap(),
    );
    for edit in edits {
        etchline::model::edit(&mut board, edit, etchline::parts::get).unwrap();
    }
    let result = etchline::fab::Bundle::build(etchline::fab::Snapshot {
        revision: 1,
        board: &board,
    })
    .unwrap();
    let files = result.files();
    for file in [
        "copper-top.gbr",
        "copper-bottom.gbr",
        "mask-top.gbr",
        "mask-bottom.gbr",
    ] {
        readers::gerber(files[file].as_bytes(), &board);
    }
    let (outline, _) = readers::gerber(files["outline.gbr"].as_bytes(), &board);
    assert_eq!(outline.len(), 4);
    let slots = readers::slots(files["non-plated.drl"].as_bytes(), &board, false);
    assert_eq!(slots.get(&[[6800, 17000], [9200, 17000]]), Some(&600));
}

#[test]
fn independent_gerber_and_drill_readers_reconcile_a_two_by_three_panel() {
    let dir = Workspace::new();
    let project = dir.path.join("board.etch");
    let engine = Engine::new(&project, None);
    engine.call("apply",serde_json::json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[10,8]},
        {"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        {"op":"board_slot","id":"mount","slot":{"center":[7,5],"length":2,"width":0.6,"rotation":0}}
    ]})).unwrap();
    let output = engine
        .call(
            "export",
            serde_json::json!({"format":"panel","stencil":true,"panel":{
                "rows":2,"columns":3,"gap_mm":[2,2],"rail_mm":2,"route_width_mm":1
            }}),
        )
        .unwrap();
    let files = readers::zip(&artifact(&output, "zip"));
    let manifest: Value = serde_json::from_slice(&files["manifest.json"]).unwrap();
    let bounds = manifest["panel_size_um"].as_array().unwrap();
    let mut panel = Board::default();
    let extent = |index: usize| bounds[index].as_i64().unwrap() as f64 / 1000.0;
    etchline::model::edit(
        &mut panel,
        serde_json::from_value(serde_json::json!({
            "op":"outline","min":[0,-extent(1)],"max":[extent(0),0]
        }))
        .unwrap(),
        etchline::parts::get,
    )
    .unwrap();
    let gerber =
        gerber_parser::parse(std::io::BufReader::new(files["copper-top.gbr"].as_slice())).unwrap();
    assert!(gerber.errors().is_empty(), "{:?}", gerber.errors());
    use gerber_parser::gerber_types::{Command, DCode, FunctionCode, Operation};
    let flashes = gerber
        .commands()
        .iter()
        .filter(|command| {
            matches!(
                command,
                Command::FunctionCode(FunctionCode::DCode(DCode::Operation(Operation::Flash(
                    Some(_)
                ))))
            )
        })
        .count();
    assert_eq!(flashes, 12);
    let slots = readers::slots(&files["non-plated.drl"], &panel, false);
    assert_eq!(slots.len(), 6);
    let csv = String::from_utf8_lossy(&files["panel-placement.csv"]);
    assert_eq!(csv.lines().skip(1).count(), 6);
    assert!(csv.contains("R02C03/R,R02C03,R"));
}
