#[path = "support/visual.rs"]
mod readers;

use etchline::engine::Engine;
use readers::Svg;
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;

#[test]
fn svg_reader_checks_physical_frame_drills_and_historical_copper() {
    let directory =
        std::env::temp_dir().join(format!("etchline-visual-svg-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let project = directory.join("board.etch");
    let engine = Engine::new(&project, None);
    let mut edits: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/imports/visual-sides.json")).unwrap();
    edits.push(
        json!({"op":"silk_line","id":"legend","side":"top","from":[4,12],"to":[9,12],"width":0.2}),
    );
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"outline","min":[2,3],"max":[32,23]}]}),
        )
        .unwrap();

    let selected = engine
        .call("export", json!({"format":"svg","revision":1}))
        .unwrap();
    assert_eq!(selected["revision"], 1);
    let svg = Svg::open(Path::new(selected["svg"].as_str().unwrap()));
    svg.frame(20, 15);
    let silk = svg.item("silk-top", "legend");
    assert_eq!(
        (&*silk["x1"], &*silk["y1"], &*silk["stroke-width"]),
        ("2", "9", "0.2")
    );
    let raw = std::fs::read_to_string(selected["svg"].as_str().unwrap()).unwrap();
    let doc = roxmltree::Document::parse(&raw).unwrap();
    assert!(
        doc.descendants()
            .any(|node| node.attribute("data-side") == Some("bottom") && node.text() == Some("B1"))
    );
    let top = svg.item("copper-top", "track/one");
    let bottom = svg.item("copper-bottom", "track/two");
    assert_ne!(top["stroke"], bottom["stroke"]);
    assert_eq!(
        (&*top["x1"], &*top["y1"], &*top["stroke-width"]),
        ("4", "4.05", "0.25")
    );
    assert_eq!((&*bottom["x2"], &*bottom["y2"]), ("17", "9.95"));
    assert_eq!(svg.item("copper-top", "T1.1")["cy"], "4.05");
    assert_eq!(svg.item("copper-bottom", "B1.1")["cy"], "9.95");
    let hole = svg.item("drills", "H1");
    assert_eq!(
        (
            &*hole["cx"],
            &*hole["cy"],
            &*hole["r"],
            &*hole["data-plated"]
        ),
        ("3", "2", "0.5", "false")
    );
    let via = svg.item("drills", "via/v1");
    assert_eq!(
        (&*via["cx"], &*via["cy"], &*via["r"], &*via["data-plated"]),
        ("17", "9.95", "0.15", "true")
    );

    let cli = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("export")
        .arg(&project)
        .arg("2")
        .arg(directory.join("cli"))
        .arg("--svg")
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli: Value = serde_json::from_slice(&cli.stdout).unwrap();
    Svg::open(Path::new(cli["svg"].as_str().unwrap())).frame(30, 20);
    assert!(
        engine
            .call("export", json!({"format":"svg","revision":999}))
            .is_err()
    );
    std::fs::remove_dir_all(directory).unwrap();
}
