#[path = "support/mcp.rs"]
mod mcp;

use etchline::engine::Engine;
use gerber_parser::gerber_types::{
    Aperture, Command, Coordinates, DCode, ExtendedCode, FileAttribute, FileFunction, FunctionCode,
    Operation, Position, Unit,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufReader, Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::Command as Process;

const BIN: &str = env!("CARGO_BIN_EXE_etchline");
type Point = [i64; 2];
type Segment = (Point, Point, i64);

struct Demo {
    root: PathBuf,
    keep: bool,
}

impl Demo {
    fn new(name: &str) -> Self {
        let output = std::env::var_os("ETCHLINE_SILKSCREEN_DEMO_DIR");
        let root = match &output {
            Some(parent) => {
                let parent = std::path::absolute(parent).unwrap();
                fs::create_dir_all(&parent).unwrap();
                parent.join(name)
            }
            None => std::env::temp_dir()
                .join(format!("etchline-silkscreen-{}-{name}", std::process::id())),
        };
        fs::create_dir(&root).expect("use a fresh silkscreen demonstration directory");
        Self {
            root,
            keep: output.is_some(),
        }
    }
}

impl Drop for Demo {
    fn drop(&mut self) {
        if !self.keep && !std::thread::panicking() {
            fs::remove_dir_all(&self.root).unwrap();
        }
    }
}

fn file(reply: &Value, key: &str) -> Vec<u8> {
    fs::read(reply[key].as_str().unwrap()).unwrap()
}

fn json_file(reply: &Value) -> Value {
    serde_json::from_slice(&file(reply, "report")).unwrap()
}

fn zip_members(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|i| {
            let mut member = archive.by_index(i).unwrap();
            let mut bytes = Vec::new();
            member.read_to_end(&mut bytes).unwrap();
            (member.name().into(), bytes)
        })
        .collect()
}

fn manifest(files: &BTreeMap<String, Vec<u8>>) -> Value {
    serde_json::from_slice(&files["manifest.json"]).unwrap()
}

fn um(mm: f64) -> i64 {
    let scaled = mm * 1000.0;
    assert!((scaled - scaled.round()).abs() < 1e-6);
    scaled.round() as i64
}

fn read_gerber(data: &[u8], side: Position) -> Vec<Segment> {
    let parsed = gerber_parser::parse(BufReader::new(data)).unwrap();
    assert!(parsed.errors().is_empty(), "{:?}", parsed.errors());
    assert_eq!(parsed.units, Some(Unit::Millimeters));
    let format = parsed.format_specification.as_ref().unwrap();
    assert_eq!((format.integer, format.decimal), (4, 6));
    let legend = FileFunction::Legend {
        pos: side,
        index: None,
    };
    let mut found_legend = false;
    let coord =
        |point: &Coordinates| [point.x.unwrap(), point.y.unwrap()].map(|n| um(f64::from(n)));
    let mut width = None;
    let mut current = None;
    let mut strokes = Vec::new();
    for command in parsed.commands() {
        match command {
            Command::ExtendedCode(ExtendedCode::FileAttribute(FileAttribute::FileFunction(
                kind,
            ))) => {
                assert_eq!(*kind, legend);
                found_legend = true;
            }
            Command::FunctionCode(FunctionCode::DCode(DCode::SelectAperture(code))) => {
                let Aperture::Circle(circle) = &parsed.apertures[code] else {
                    panic!("expected a circular aperture");
                };
                width = Some(um(circle.diameter));
            }
            Command::FunctionCode(FunctionCode::DCode(DCode::Operation(operation))) => {
                match operation {
                    Operation::Move(Some(point)) => current = Some(coord(point)),
                    Operation::Interpolate(Some(point), None) => {
                        let end = coord(point);
                        strokes.push((current.replace(end).unwrap(), end, width.unwrap()));
                    }
                    Operation::Flash(Some(point)) => {
                        let point = coord(point);
                        strokes.push((point, point, width.unwrap()));
                        current = Some(point);
                    }
                    other => panic!("unexpected legend operation {other:?}"),
                }
            }
            Command::ExtendedCode(
                ExtendedCode::LoadMirroring(_) | ExtendedCode::LoadRotation(_),
            ) => {
                panic!("an export must use explicit coordinates in the shared fabrication frame")
            }
            _ => {}
        }
    }
    assert!(found_legend);
    strokes.sort_unstable();
    strokes
}

fn from_source(data: &Value, side: &str, project: impl Fn(Point) -> Point) -> Vec<Segment> {
    let point = |v: &Value| [v[0].as_i64().unwrap(), v[1].as_i64().unwrap()];
    let mut all: Vec<_> = data["strokes"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|mark| mark.as_array().unwrap())
        .filter(|stroke| stroke["side"] == side)
        .map(|stroke| {
            (
                project(point(&stroke["a"])),
                project(point(&stroke["b"])),
                stroke["width"].as_i64().unwrap(),
            )
        })
        .collect();
    all.sort_unstable();
    all
}

fn read_svg(data: &[u8], side: &str) -> Vec<Segment> {
    let doc = roxmltree::Document::parse(std::str::from_utf8(data).unwrap()).unwrap();
    assert_eq!(doc.root_element().attribute("data-view"), Some(side));
    let group = format!("silk-{side}");
    let other = if side == "top" {
        "silk-bottom"
    } else {
        "silk-top"
    };
    assert!(
        !doc.descendants()
            .any(|node| node.attribute("id") == Some(other))
    );
    let mut strokes: Vec<_> = doc
        .descendants()
        .find(|node| node.attribute("id") == Some(group.as_str()))
        .unwrap()
        .children()
        .filter(|node| node.is_element())
        .map(|node| {
            assert!(node.has_attribute("data-item"));
            let number = |name| node.attribute(name).unwrap().parse::<f64>().unwrap();
            match node.tag_name().name() {
                "circle" => {
                    let point = [number("cx"), number("cy")].map(um);
                    (point, point, um(2.0 * number("r")))
                }
                "line" => (
                    [number("x1"), number("y1")].map(um),
                    [number("x2"), number("y2")].map(um),
                    um(number("stroke-width")),
                ),
                other => panic!("unexpected SVG element {other}"),
            }
        })
        .collect();
    strokes.sort_unstable();
    strokes
}

fn cli(project: &Path, action: &str, tail: &[&str]) -> Value {
    let output = Process::new(BIN)
        .arg(action)
        .arg(project)
        .args(tail)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn usb_uart_silkscreen_round_trip() {
    let demo = Demo::new("usb-uart");
    let project = demo.root.join("usb-uart.etch");
    let artifacts = demo.root.join("artifacts");
    let mut session = mcp::Session::spawn(BIN, &project, &artifacts, None);
    let (tools, bytes) = session.request("tools/list", json!({}));
    assert_eq!(tools["tools"].as_array().unwrap().len(), 6);
    let tokenizer = tiktoken_rs::cl100k_base_singleton();
    let tokens = tokenizer.encode_ordinary(&tools.to_string()).len();
    assert!(bytes < 3000, "{bytes} bytes of discovery");
    assert!(tokens < 1000, "{tokens} tokens of discovery");
    println!("Compact discovery: {bytes} bytes, {tokens} cl100k_base result tokens");
    let help = session.tool("inspect", json!({"topic":"edit:silk_text"})).0;
    assert_eq!(
        help["help"]["schema"]["properties"]["align"]["enum"],
        json!(["left", "center", "right"])
    );
    assert_eq!(
        session.tool("inspect", json!({"topic":"silkscreen"})).0["help"]["preview"]["side"],
        "bottom"
    );
    let fixture: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    session.tool("apply", json!({"revision":0,"edits":fixture}));
    assert_eq!(
        session
            .tool("apply", json!({"revision":1,"route":"route"}))
            .0["unresolved"],
        json!([])
    );
    let bare = zip_members(&file(
        &session
            .tool("export", json!({"revision":2,"format":"fab"}))
            .0,
        "zip",
    ));
    assert_eq!(
        manifest(&bare)["omitted_files"]["silk-top.gbr"],
        "no_silkscreen_geometry"
    );
    let markings: Value =
        serde_json::from_str(include_str!("../fixtures/silkscreen/usb-uart.json")).unwrap();
    let applied = session
        .tool("apply", json!({"revision":2,"edits":markings}))
        .0;
    assert_eq!(
        applied["silk_references"],
        json!({"generated":5,"preserved":1,"unplaced":[],"unplaced_count":0})
    );
    let silk = json_file(
        &session
            .tool("inspect", json!({"view":"silkscreen","revision":3}))
            .0,
    );
    assert_eq!(silk["issues"], json!([]));
    assert_eq!(silk["text"]["bridge-ref"]["at"], json!([17000, 6700]));
    let summary = session
        .tool("export", json!({"revision":3,"format":"fab"}))
        .0;
    assert_eq!(summary["check_status"], "pass");
    let bytes = file(&summary, "zip");
    let made = zip_members(&bytes);
    assert_eq!(
        manifest(&made)["omitted_files"]["silk-bottom.gbr"],
        "no_silkscreen_geometry"
    );
    for (name, contents) in &bare {
        if name != "manifest.json" {
            assert_eq!(contents, &made[name], "silkscreen changed {name}");
        }
    }
    let legend = &made["silk-top.gbr"];
    let gerber = read_gerber(legend, Position::Top);
    assert_eq!(gerber, from_source(&silk, "top", |[x, y]| [x, 27000 - y]));
    fs::write(artifacts.join("usb-uart-top.gbr"), legend).unwrap();
    let svg = session
        .tool("export", json!({"revision":3,"format":"svg","side":"top"}))
        .0;
    let visited = read_svg(&file(&svg, "svg"), "top");
    assert_eq!(visited, from_source(&silk, "top", |p| p));
    let raw_svg = std::fs::read_to_string(svg["svg"].as_str().unwrap()).unwrap();
    let doc = roxmltree::Document::parse(&raw_svg).unwrap();
    assert!(
        doc.descendants()
            .filter(|node| node.has_tag_name("text"))
            .all(|node| node.text() != Some("U1"))
    );
    for side in ["top", "bottom"] {
        let rendered = session.tool("export", json!({"revision":3,"side":side})).0;
        let image = file(&rendered, "png");
        let repeat = session.tool("export", json!({"revision":3,"side":side})).0;
        assert_eq!(file(&repeat, "png"), image);
    }
    session.tool(
        "apply",
        json!({"revision":3,"edits":[{"op":"generate_silk_refs"}]}),
    );
    let regenerated = json_file(&session.tool("inspect", json!({"view":"silkscreen"})).0);
    assert_eq!(regenerated["text"], silk["text"]);
    assert_eq!(regenerated["strokes"], silk["strokes"]);
    session.close();

    let changes = demo.root.join("move-and-delete.json");
    fs::write(&changes, r#"[
        {"op":"silk_text","id":"revision","text":"REV B","at":[34,24],"side":"top","rotation":0,"height":1.05,"width":0.17,"align":"right"},
        {"op":"delete_silk","id":"pin-one"}
    ]"#).unwrap();
    assert_eq!(
        cli(&project, "apply", &["4", changes.to_str().unwrap()])["revision"],
        5
    );
    let mut reopened = mcp::Session::spawn(BIN, &project, &artifacts, None);
    let moved = json_file(&reopened.tool("inspect", json!({"view":"silkscreen"})).0);
    assert_eq!(moved["text"]["revision"]["text"], "REV B");
    assert_eq!(moved["text"]["revision"]["at"], json!([34000, 24000]));
    assert!(moved["lines"].get("pin-one").is_none());
    let history = reopened
        .tool("export", json!({"revision":3,"format":"fab"}))
        .0;
    assert_eq!(file(&history, "zip"), bytes);
    reopened.tool("tx", json!({"action":"undo","revision":5}));
    let restored = json_file(&reopened.tool("inspect", json!({"view":"silkscreen"})).0);
    assert_eq!(restored["revision"], 6);
    assert_eq!(restored["strokes"], silk["strokes"]);

    let previous = fs::read(&project).unwrap();
    let rejected = reopened.request("tools/call", json!({"name":"apply","arguments":{"revision":6,"edits":[
        {"op":"delete_silk","id":"revision"},
        {"op":"silk_text","id":"invalid","text":"\u{00b5}USB","at":[1,1],"side":"top","rotation":0,"height":1,"width":0.15}
    ]}})).0;
    assert_eq!(rejected["isError"], true);
    let error: Value =
        serde_json::from_str(rejected["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(error["code"], "invalid_edit");
    assert_eq!(error["edit_index"], 1);
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("printable ASCII")
    );
    assert_eq!(fs::read(&project).unwrap(), previous);
    reopened.close();
    println!(
        "USB-to-UART verified {} top strokes and unchanged fabrication members in {}",
        gerber.len(),
        artifacts.display()
    );
}

#[test]
fn bottom_silkscreen_orientation_and_clearances() {
    let demo = Demo::new("bottom");
    let project = demo.root.join("bottom.etch");
    let artifacts = demo.root.join("artifacts");
    let engine = Engine::new(&project, Some(artifacts.clone()));
    cli(&project, "apply", &["0", "fixtures/silkscreen/bottom.json"]);
    let checked = engine.call("inspect", json!({})).unwrap();
    assert_eq!(checked["issue_count"], 2);
    let silk = json_file(
        &engine
            .call("inspect", json!({"view":"silkscreen"}))
            .unwrap(),
    );
    let issues = silk["issues"].as_array().unwrap();
    assert_eq!(issues.len(), 2);
    assert!(
        issues
            .iter()
            .all(|issue| issue["items"] == json!(["bad-edge"])
                && issue["side"] == "bottom"
                && issue["at_um"] == json!([-1800, 13000]))
    );
    let draft = engine.call("export", json!({"format":"fab"})).unwrap();
    assert_eq!(
        draft["issue_summary"],
        json!({"silk_board_edge":1,"silk_width":1})
    );
    assert!(draft["zip"].as_str().unwrap().ends_with("-draft.zip"));
    let files = zip_members(&file(&draft, "zip"));
    let manifest = manifest(&files);
    assert_eq!(manifest["checks"]["issues"], silk["issues"]);
    assert_eq!(manifest["coordinates"]["bottom_layers_mirrored"], false);
    for (side, position) in [("top", Position::Top), ("bottom", Position::Bottom)] {
        let name = format!("silk-{side}.gbr");
        let plotted = read_gerber(&files[&name], position);
        assert_eq!(
            plotted,
            from_source(&silk, side, |[x, y]| [x + 2000, 15000 - y])
        );
        fs::write(artifacts.join(&name), &files[&name]).unwrap();
        let path = artifacts.to_str().unwrap();
        let svg = cli(&project, "export", &["1", path, "--svg", "--side", side]);
        let drawn = read_svg(&file(&svg, "svg"), side);
        let picture = cli(&project, "export", &["1", path, "--side", side]);
        assert!(
            picture["png"]
                .as_str()
                .unwrap()
                .ends_with(&format!("board-r1-{side}.png"))
        );
        assert_eq!(
            drawn,
            from_source(&silk, side, |[x, y]| {
                [if side == "top" { x + 2000 } else { 22000 - x }, y - 1000]
            })
        );
        if side == "bottom" {
            let png = file(&picture, "png");
            let mut reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
            let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
            let frame = reader.next_frame(&mut pixels).unwrap();
            assert_eq!(frame.color_type, png::ColorType::Rgb);
            // Midpoint of the horizontal segment of the rotated L in the underside frame.
            let at = 241 * frame.line_size + 256 * 3;
            assert_eq!(&pixels[at..at + 3], &[218, 231, 222]);
            for stroke in [
                ([19000, 9000], [18300, 9000], 175),
                ([18300, 9000], [18300, 9400], 175),
            ] {
                assert!(plotted.contains(&stroke));
            }
            for stroke in [
                ([5000, 5000], [5700, 5000], 175),
                ([5700, 5000], [5700, 4600], 175),
            ] {
                assert!(drawn.contains(&stroke));
            }
        }
        println!(
            "Bottom fixture {side} legend has {} parsed strokes in {}",
            plotted.len(),
            artifacts.display()
        );
    }
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"delete_silk","id":"bad-edge"}]}),
        )
        .unwrap();
    let board = engine
        .call("export", json!({"revision":2,"format":"fab"}))
        .unwrap();
    assert_eq!(board["check_status"], "pass");
    assert_eq!(
        file(&draft, "zip"),
        file(
            &engine
                .call("export", json!({"revision":1,"format":"fab"}))
                .unwrap(),
            "zip"
        )
    );
}

#[test]
fn a_reference_with_no_clear_position_is_reported() {
    let demo = Demo::new("unplaced-reference");
    let engine = Engine::new(demo.root.join("tiny.etch"), None);
    let reply = engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[1,1]},
        {"op":"place","id":"C1","part":"C-0805","library_revision":1,"at":[0.5,0.5],"rotation":0,"side":"top"},
        {"op":"generate_silk_refs"}
    ]})).unwrap();
    assert_eq!(
        reply["silk_references"]["unplaced"],
        json!([{"reference":"C1","reason":"no_clear_position"}])
    );
}
