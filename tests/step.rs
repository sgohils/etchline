#[path = "support/experimental.rs"]
mod experimental;

use etchline::engine::Engine;
use serde_json::Value;
use serde_json::json;
use std::fs;
use std::process::Command;

const READER: &str = r#"
import json, sys, OCP
from OCP.BRepAdaptor import BRepAdaptor_Surface
from OCP.BRepBndLib import BRepBndLib
from OCP.BRepCheck import BRepCheck_Analyzer
from OCP.BRepGProp import BRepGProp
from OCP.Bnd import Bnd_Box
from OCP.GeomAbs import GeomAbs_Cylinder
from OCP.GProp import GProp_GProps
from OCP.IFSelect import IFSelect_RetDone
from OCP.STEPControl import STEPControl_Reader
from OCP.TopAbs import TopAbs_FACE, TopAbs_SOLID
from OCP.TopExp import TopExp_Explorer
from OCP.TopoDS import TopoDS

def entities(shape, kind):
    explorer = TopExp_Explorer(shape, kind)
    while explorer.More():
        yield explorer.Current()
        explorer.Next()

reader = STEPControl_Reader()
status = reader.ReadFile(sys.argv[1])
if status != IFSelect_RetDone:
    sys.exit(str(status))
transferred = reader.TransferRoots()
shape = reader.OneShape()
bounds = Bnd_Box()
BRepBndLib.AddOptimal_s(shape, bounds)
properties = GProp_GProps()
BRepGProp.VolumeProperties_s(shape, properties)
cylinders = []
for face in entities(shape, TopAbs_FACE):
    surface = BRepAdaptor_Surface(TopoDS.Face(face))
    if surface.GetType() == GeomAbs_Cylinder:
        cylinder = surface.Cylinder()
        cylinders.append([cylinder.Location().X(), cylinder.Location().Y(),
                          cylinder.Radius(), surface.FirstVParameter(), surface.LastVParameter()])
print(json.dumps(dict(version=OCP.__version__, roots=transferred,
    valid=BRepCheck_Analyzer(shape).IsValid(), solids=len(list(entities(shape, TopAbs_SOLID))),
    bounds=[bounds.CornerMin().Coord(), bounds.CornerMax().Coord()],
    volume=properties.Mass(), cylinders=cylinders)))
"#;

#[test]
fn straight_polygon_profile_with_cutouts_exports_deterministically() {
    let root = std::env::temp_dir().join(format!(
        "etchline-step-profile-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let project = root.join("board.etch");
    let artifacts = root.join("artifacts");
    let engine = Engine::new(&project, Some(artifacts));
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[12,10]},
                {"op":"board_profile","outer":[[0,0],[12,0],[10,10],[0,10],[0,0]],
                    "cutouts":[[[2,2],[4,2],[4,4],[2,4],[2,2]]]},
                {"op":"hole","id":"mount","at":[8,5],"diameter":0.8}
            ]}),
        )
        .unwrap();
    let export = || {
        let reply = engine
            .call(
                "export",
                json!({"revision":1,"format":"step","board_only":true,"experimental":true}),
            )
            .unwrap();
        fs::read(reply["step"].as_str().unwrap()).unwrap()
    };
    let first = export();
    let second = export();
    assert_eq!(first, second);
    let text = String::from_utf8(first).unwrap();
    assert!(text.contains("MANIFOLD_SOLID_BREP('Board'"));
    assert!(text.contains("CIRCLE(''"));
    assert!(text.matches("FACE_BOUND").count() >= 3);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn native_board_arcs_export_as_deterministic_tessellated_step_profiles() {
    let root = std::env::temp_dir().join(format!(
        "etchline-step-arc-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let project = root.join("board.etch");
    let engine = Engine::new(&project, Some(root.join("artifacts")));
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"board_profile","outer_segments":[
                {"type":"arc","start":[0,5],"mid":[5,0],"end":[10,5]},
                {"type":"line","start":[10,5],"end":[10,10]},
                {"type":"line","start":[10,10],"end":[0,10]},
                {"type":"line","start":[0,10],"end":[0,5]}
            ],"cutout_segments":[[
                {"type":"arc","start":[4,7],"mid":[5,6],"end":[6,7]},
                {"type":"arc","start":[6,7],"mid":[5,8],"end":[4,7]}
            ]]}]}),
        )
        .unwrap();
    let export = || {
        engine
            .call(
                "export",
                json!({"revision":1,"format":"step","board_only":true,"experimental":true}),
            )
            .unwrap()
    };
    let first = export();
    assert_eq!(first["tessellated_board_arcs"]["count"], 3);
    assert_eq!(first["tessellated_board_arcs"]["tolerance_um"], 10.0);
    let first_bytes = fs::read(first["step"].as_str().unwrap()).unwrap();
    assert!(String::from_utf8_lossy(&first_bytes).contains("MANIFOLD_SOLID_BREP('Board'"));
    assert_eq!(
        fs::read(export()["step"].as_str().unwrap()).unwrap(),
        first_bytes
    );
    fs::remove_dir_all(root).unwrap();
}

fn component_envelope_fixture(label: &str) -> (std::path::PathBuf, Engine, Value) {
    let root = std::env::temp_dir().join(format!(
        "etchline-step-components-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let project = root.join("board.etch");
    let engine = Engine::new(&project, Some(root.join("artifacts")));
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[20,10]},
                {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
                {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[15,5],"rotation":90,"side":"bottom"}
            ]}),
        )
        .unwrap();
    let reply = engine
        .call(
            "export",
            json!({"revision":1,"format":"step","experimental":true}),
        )
        .unwrap();
    (root, engine, reply)
}

#[test]
fn assembled_component_envelopes_export_deterministically() {
    let (root, engine, first) = component_envelope_fixture("deterministic");
    assert_eq!(first["step_component_envelopes"], json!(["R1", "R2"]));
    let path = first["step"].as_str().unwrap();
    let bytes = fs::read(path).unwrap();
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(text.contains("MANIFOLD_SOLID_BREP('Board'"));
    assert!(text.contains("MANIFOLD_SOLID_BREP('Component R1'"));
    assert!(text.contains("MANIFOLD_SOLID_BREP('Component R2'"));
    let repeated = engine
        .call(
            "export",
            json!({"revision":1,"format":"step","experimental":true}),
        )
        .unwrap();
    assert_eq!(fs::read(repeated["step"].as_str().unwrap()).unwrap(), bytes);
    let cli_artifacts = root.join("cli-artifacts");
    let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("export")
        .arg(root.join("board.etch"))
        .arg("1")
        .arg(&cli_artifacts)
        .args(["--experimental", "--step"])
        .output()
        .unwrap();
    let cli: Value = serde_json::from_str(&experimental::read_process(output)).unwrap();
    assert_eq!(
        cli["step_component_envelopes"],
        first["step_component_envelopes"]
    );
    assert_eq!(fs::read(cli["step"].as_str().unwrap()).unwrap(), bytes);
    fs::remove_dir_all(root).unwrap();
}

#[test]
#[ignore = "requires ETCHLINE_OCCT_PYTHON with Open CASCADE installed"]
fn open_cascade_reads_component_envelopes() {
    let (root, _engine, reply) = component_envelope_fixture("occt");
    let python = std::env::var_os("ETCHLINE_OCCT_PYTHON").unwrap();
    let output = experimental::read_process(
        Command::new(python)
            .args(["-c", READER])
            .arg(reply["step"].as_str().unwrap())
            .output()
            .unwrap(),
    );
    let report: Value = serde_json::from_str(output.lines().last().unwrap()).unwrap();
    assert_eq!(report["roots"], 1);
    assert_eq!(report["valid"], true);
    assert_eq!(report["solids"], 3);
    let bounds: [[f64; 3]; 2] = serde_json::from_value(report["bounds"].clone()).unwrap();
    assert!(
        bounds[0]
            .iter()
            .zip([0.0, 0.0, -0.55])
            .all(|(a, b)| (a - b).abs() < 1e-8)
    );
    assert!(
        bounds[1]
            .iter()
            .zip([20.0, 10.0, 2.15])
            .all(|(a, b)| (a - b).abs() < 1e-8)
    );
    assert!((report["volume"].as_f64().unwrap() - 322.75).abs() < 1e-5);
    fs::remove_dir_all(root).unwrap();
}

#[test]
#[ignore = "requires ETCHLINE_OCCT_PYTHON with Open CASCADE installed"]
fn open_cascade_checks_offset_drill_and_revisioned_thickness() {
    let root = std::env::temp_dir().join(format!(
        "etchline-step-common-geometry-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let engine = Engine::new(root.join("board.etch"), Some(root.join("artifacts")));
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[1,2],"max":[11,10]},
                {"op":"set_board_thickness","thickness_mm":2.4},
                {"op":"hole","id":"mount","at":[3,4],"diameter":1.2}
            ]}),
        )
        .unwrap();
    let reply = engine
        .call(
            "export",
            json!({"revision":1,"format":"step","board_only":true,"experimental":true}),
        )
        .unwrap();
    let python = std::env::var_os("ETCHLINE_OCCT_PYTHON").unwrap();
    let output = experimental::read_process(
        Command::new(python)
            .args(["-c", READER])
            .arg(reply["step"].as_str().unwrap())
            .output()
            .unwrap(),
    );
    let report: Value = serde_json::from_str(output.lines().last().unwrap()).unwrap();
    assert_eq!(report["valid"], true);
    assert_eq!(report["solids"], 1);
    let bounds: [[f64; 3]; 2] = serde_json::from_value(report["bounds"].clone()).unwrap();
    assert!(bounds[0].iter().all(|value| value.abs() < 1e-8));
    assert!(
        bounds[1]
            .iter()
            .zip([10.0, 8.0, 2.4])
            .all(|(actual, expected)| (actual - expected).abs() < 1e-8)
    );
    let cylinders: Vec<[f64; 5]> = serde_json::from_value(report["cylinders"].clone()).unwrap();
    assert_eq!(cylinders.len(), 2);
    assert!(
        cylinders.iter().all(|face| {
            (face[0] - 2.0).abs() < 1e-8
                && (face[1] - 6.0).abs() < 1e-8
                && (face[2] - 0.6).abs() < 1e-8
                && (face[4] - face[3] - 2.4).abs() < 1e-8
        }),
        "{cylinders:?}"
    );
    let expected_volume = (80.0 - std::f64::consts::PI * 0.6_f64.powi(2)) * 2.4;
    assert!((report["volume"].as_f64().unwrap() - expected_volume).abs() < 1e-5);
    fs::remove_dir_all(root).unwrap();
}

#[test]
#[ignore = "requires ETCHLINE_OCCT_PYTHON with Open CASCADE installed"]
fn open_cascade_reads_polygon_profile_with_cutout_and_drill() {
    let root = std::env::temp_dir().join(format!(
        "etchline-step-profile-occt-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let project = root.join("board.etch");
    let engine = Engine::new(&project, Some(root.join("artifacts")));
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[12,10]},
                {"op":"board_profile","outer":[[0,0],[12,0],[10,10],[0,10],[0,0]],
                    "cutouts":[[[2,2],[4,2],[4,4],[2,4],[2,2]]]},
                {"op":"hole","id":"mount","at":[8,5],"diameter":0.8}
            ]}),
        )
        .unwrap();
    let reply = engine
        .call(
            "export",
            json!({"revision":1,"format":"step","board_only":true,"experimental":true}),
        )
        .unwrap();
    let python = std::env::var_os("ETCHLINE_OCCT_PYTHON").unwrap();
    let output = experimental::read_process(
        Command::new(python)
            .args(["-c", READER])
            .arg(reply["step"].as_str().unwrap())
            .output()
            .unwrap(),
    );
    let report: Value = serde_json::from_str(output.lines().last().unwrap()).unwrap();
    assert_eq!(report["roots"], 1);
    assert_eq!(report["valid"], true);
    assert_eq!(report["solids"], 1);
    let bounds: [[f64; 3]; 2] = serde_json::from_value(report["bounds"].clone()).unwrap();
    assert!(bounds[0].iter().all(|value| value.abs() < 1e-8));
    assert!(
        bounds[1]
            .iter()
            .zip([12.0, 10.0, 1.6])
            .all(|(actual, expected)| (actual - expected).abs() < 1e-8)
    );
    let area = 106.0 - std::f64::consts::PI * 0.4_f64.powi(2);
    assert!((report["volume"].as_f64().unwrap() - area * 1.6).abs() < 1e-5);
    fs::remove_dir_all(root).unwrap();
}

#[test]
#[ignore = "requires ETCHLINE_OCCT_PYTHON with Open CASCADE installed"]
fn open_cascade_reads_tessellated_outer_and_cutout_arcs() {
    let root = std::env::temp_dir().join(format!(
        "etchline-step-arc-occt-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let engine = Engine::new(root.join("board.etch"), Some(root.join("artifacts")));
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"board_profile","outer_segments":[
                {"type":"arc","start":[0,5],"mid":[5,0],"end":[10,5]},
                {"type":"line","start":[10,5],"end":[10,10]},
                {"type":"line","start":[10,10],"end":[0,10]},
                {"type":"line","start":[0,10],"end":[0,5]}
            ],"cutout_segments":[[
                {"type":"arc","start":[4,7],"mid":[5,6],"end":[6,7]},
                {"type":"arc","start":[6,7],"mid":[5,8],"end":[4,7]}
            ]]}]}),
        )
        .unwrap();
    let export = engine
        .call(
            "export",
            json!({"revision":1,"format":"step","board_only":true,"experimental":true}),
        )
        .unwrap();
    let python = std::env::var_os("ETCHLINE_OCCT_PYTHON").unwrap();
    let output = experimental::read_process(
        Command::new(python)
            .args(["-c", READER])
            .arg(export["step"].as_str().unwrap())
            .output()
            .unwrap(),
    );
    let report: Value = serde_json::from_str(output.lines().last().unwrap()).unwrap();
    assert_eq!(report["valid"], true);
    assert_eq!(report["solids"], 1);
    let bounds: [[f64; 3]; 2] = serde_json::from_value(report["bounds"].clone()).unwrap();
    assert!(bounds[0].iter().all(|value| value.abs() < 1e-8));
    assert!(
        bounds[1]
            .iter()
            .zip([10.0, 10.0, 1.6])
            .all(|(a, b)| (a - b).abs() < 1e-8)
    );
    let volume = report["volume"].as_f64().unwrap();
    let expected = (50.0 + std::f64::consts::PI * 25.0 / 2.0 - std::f64::consts::PI) * 1.6;
    assert!((volume - expected).abs() < 0.01, "{volume} vs {expected}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
#[ignore = "requires ETCHLINE_OCCT_PYTHON with Open CASCADE installed"]
fn open_cascade_reads_straight_slot_bore() {
    let root = std::env::temp_dir().join(format!(
        "etchline-step-slot-occt-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let project = root.join("board.etch");
    let engine = Engine::new(&project, Some(root.join("artifacts")));
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[12,10]},
                {"op":"board_slot","id":"key","slot":{"center":[6,5],"width":0.8,"length":2.0}},
                {"op":"footprint","id":"SLOT","revision":1,"description":"Slot test","source":"Etchline test","pads":{"1":{"at":[0,0],"diameter":2.4,"slot":{"center":[0,0],"width":0.8,"length":2.0}}}},
                {"op":"place","id":"J1","part":"SLOT","library_revision":1,"at":[3,5],"rotation":0,"side":"top"}
            ]}),
        )
        .unwrap();
    let reply = engine
        .call(
            "export",
            json!({"revision":1,"format":"step","board_only":true,"experimental":true}),
        )
        .unwrap();
    let python = std::env::var_os("ETCHLINE_OCCT_PYTHON").unwrap();
    let output = experimental::read_process(
        Command::new(python)
            .args(["-c", READER])
            .arg(reply["step"].as_str().unwrap())
            .output()
            .unwrap(),
    );
    let report: Value = serde_json::from_str(output.lines().last().unwrap()).unwrap();
    assert_eq!(report["roots"], 1);
    assert_eq!(report["valid"], true);
    assert_eq!(report["solids"], 1);
    assert_eq!(
        report["bounds"],
        json!([[0.0, 0.0, 0.0], [12.0, 10.0, 1.6]])
    );
    let slot_area = std::f64::consts::PI * 0.4_f64.powi(2) + (2.0 - 0.8) * 0.8;
    assert!(
        (report["volume"].as_f64().unwrap() - (120.0 - 2.0 * slot_area) * 1.6).abs() < 0.004,
        "{report}"
    );
    let cylinders: Vec<[f64; 5]> = serde_json::from_value(report["cylinders"].clone()).unwrap();
    assert!(cylinders.is_empty());
    fs::remove_dir_all(root).unwrap();
}

#[test]
#[ignore = "requires an independent Open CASCADE reader and the retained USB-to-UART project"]
fn open_cascade_reads_analytic_usb_board() {
    let (path, board) = experimental::reference_export("step", true);
    let python = std::env::var_os("ETCHLINE_OCCT_PYTHON").expect("set ETCHLINE_OCCT_PYTHON");
    let output = experimental::read_process(
        Command::new(python)
            .args(["-c", READER])
            .arg(path)
            .output()
            .unwrap(),
    );
    let report: Value = serde_json::from_str(output.lines().last().unwrap()).unwrap();
    println!("{report}");
    assert_eq!(report["version"], "8.0.1.1");
    assert_eq!(report["roots"], 1);
    assert_eq!(report["valid"], true);
    assert_eq!(report["solids"], 1);
    assert_eq!(
        report["bounds"],
        serde_json::json!([[0.0, 0.0, 0.0], [38.0, 27.0, 1.6]])
    );
    let holes: Vec<_> = etchline::geometry::items(&board)
        .into_iter()
        .filter_map(|item| item.drill.map(|diameter| (item.copper.a, diameter)))
        .chain(board.holes.values().map(|hole| (hole.at, hole.diameter)))
        .map(|([x, y], diameter)| {
            [
                f64::from(x) / 1000.0,
                27.0 - f64::from(y) / 1000.0,
                f64::from(diameter) / 2000.0,
            ]
        })
        .collect();
    let cylinders: Vec<[f64; 5]> = serde_json::from_value(report["cylinders"].clone()).unwrap();
    assert_eq!(cylinders.len(), 2 * holes.len());
    for hole in &holes {
        let faces = cylinders.iter().filter(|face| {
            face[..3]
                .iter()
                .zip(hole)
                .all(|(a, b)| (a - b).abs() < 1e-8)
        });
        assert_eq!(
            faces
                .inspect(|face| assert!((face[4] - face[3] - 1.6).abs() < 1e-8))
                .count(),
            2
        );
    }
    let expected = 1.6
        * (38.0 * 27.0
            - std::f64::consts::PI * holes.iter().map(|hole| hole[2] * hole[2]).sum::<f64>());
    assert!((report["volume"].as_f64().unwrap() - expected).abs() < 1e-5);
}
