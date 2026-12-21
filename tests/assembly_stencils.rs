#[path = "support/mcp.rs"]
mod mcp;

use etchline::engine::Engine;
use etchline::model::Side;
use etchline::project::with_project;
use gerber_parser::gerber_types::{
    Aperture, Command, Coordinates, DCode, ExtendedCode, FileAttribute, FileFunction, FilePolarity,
    FunctionCode, Operation, Position, Unit,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufReader, Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::Command as Process;

const BIN: &str = env!("CARGO_BIN_EXE_etchline");
const USB_BASELINE: &str = "a58d764644dfbc085517bcf22cdf5d68b45d37c0b593a967f963a818157a8125";
type Point = [i32; 2];
type Segment = (Point, Point, i32);

struct Run {
    root: PathBuf,
    project: PathBuf,
    artifacts: PathBuf,
    retained: bool,
}

impl Run {
    fn new(name: &str) -> Self {
        let output = std::env::var_os("ETCHLINE_ASSEMBLY_DEMO_DIR");
        let root = if let Some(path) = &output {
            let parent = std::path::absolute(path).unwrap();
            fs::create_dir_all(&parent).unwrap();
            parent.join(name)
        } else {
            std::env::temp_dir().join(format!("etchline-assembly-{}-{name}", std::process::id()))
        };
        fs::create_dir(&root).expect("use a fresh assembly demonstration directory");
        Self {
            project: root.join("board.etch"),
            artifacts: root.join("artifacts"),
            root,
            retained: output.is_some(),
        }
    }

    fn engine(&self) -> Engine {
        Engine::new(&self.project, Some(self.artifacts.clone()))
    }

    fn cli_export(&self, revision: &str, options: &[&str]) -> Value {
        let output = Process::new(BIN)
            .arg("export")
            .arg(&self.project)
            .arg(revision)
            .arg(self.root.join("cli"))
            .args(options)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        if !self.retained && !std::thread::panicking() {
            fs::remove_dir_all(&self.root).unwrap();
        }
    }
}

fn file(reply: &Value, key: &str) -> Vec<u8> {
    fs::read(reply[key].as_str().unwrap()).unwrap()
}

fn members(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut member = archive.by_index(index).unwrap();
            let mut bytes = Vec::new();
            member.read_to_end(&mut bytes).unwrap();
            (member.name().into(), bytes)
        })
        .collect()
}

fn um(mm: f64) -> i32 {
    let scaled = 1000.0 * mm;
    assert!((scaled - scaled.round()).abs() < 0.01, "{mm}");
    scaled.round() as i32
}

fn sorted(mut segments: Vec<Segment>) -> Vec<Segment> {
    segments.sort_unstable();
    segments
}

fn gerber(data: &[u8], function: FileFunction, polarity: FilePolarity) -> Vec<Segment> {
    let parsed = gerber_parser::parse(BufReader::new(data)).unwrap();
    assert!(parsed.errors().is_empty(), "{:?}", parsed.errors());
    assert_eq!(parsed.units, Some(Unit::Millimeters));
    let format = parsed.format_specification.as_ref().unwrap();
    assert_eq!((format.integer, format.decimal), (4, 6));
    let mut found = (false, false);
    let mut width = None;
    let mut position = None;
    let mut strokes = Vec::new();
    let point = |value: &Coordinates| [value.x.unwrap(), value.y.unwrap()].map(|n| um(n.into()));
    for command in parsed.commands() {
        match command {
            Command::ExtendedCode(ExtendedCode::FileAttribute(FileAttribute::FileFunction(
                kind,
            ))) => {
                assert_eq!(*kind, function);
                found.0 = true;
            }
            Command::ExtendedCode(ExtendedCode::FileAttribute(FileAttribute::FilePolarity(
                value,
            ))) => {
                assert_eq!(*value, polarity);
                found.1 = true;
            }
            Command::FunctionCode(FunctionCode::DCode(DCode::SelectAperture(code))) => {
                let Aperture::Circle(circle) = &parsed.apertures[code] else {
                    panic!("expected a circular aperture");
                };
                width = Some(um(circle.diameter));
            }
            Command::FunctionCode(FunctionCode::DCode(DCode::Operation(operation))) => {
                match operation {
                    Operation::Move(Some(at)) => position = Some(point(at)),
                    Operation::Interpolate(Some(at), None) => {
                        let end = point(at);
                        strokes.push((position.replace(end).unwrap(), end, width.unwrap()));
                    }
                    Operation::Flash(Some(at)) => {
                        let at = point(at);
                        strokes.push((at, at, width.unwrap()));
                        position = Some(at);
                    }
                    other => panic!("unexpected aperture operation {other:?}"),
                }
            }
            Command::ExtendedCode(
                ExtendedCode::LoadMirroring(_)
                | ExtendedCode::LoadRotation(_)
                | ExtendedCode::LoadScaling(_),
            ) => panic!("expected explicit coordinates"),
            _ => {}
        }
    }
    assert_eq!(found, (true, true));
    sorted(strokes)
}

fn svg(data: &[u8], layer: &str, side: &str) -> BTreeMap<String, Segment> {
    let source = std::str::from_utf8(data).unwrap();
    let doc = roxmltree::Document::parse(source).unwrap();
    assert_eq!(doc.root_element().attribute("data-view"), Some(side));
    let group = format!("{layer}-{side}");
    doc.descendants()
        .find(|node| node.attribute("id") == Some(group.as_str()))
        .unwrap()
        .children()
        .filter(|node| node.is_element())
        .map(|node| {
            let number = |name| node.attribute(name).unwrap().parse::<f64>().unwrap();
            let coords = |x, y| [um(number(x)), um(number(y))];
            let segment = match node.tag_name().name() {
                "circle" => {
                    let at = coords("cx", "cy");
                    (at, at, um(2.0 * number("r")))
                }
                "line" => (
                    coords("x1", "y1"),
                    coords("x2", "y2"),
                    um(number("stroke-width")),
                ),
                tag => panic!("unexpected aperture element {tag}"),
            };
            (node.attribute("data-item").unwrap().to_owned(), segment)
        })
        .collect()
}

fn check_top_paste(project: &Path, preview: &[u8], layer: &[u8], dnp: Option<&str>) -> usize {
    with_project(project, false, |project| {
        let board = project.board(3)?;
        let mut expected_gerber = Vec::new();
        let mut expected_svg = BTreeMap::new();
        for reference in ["C1", "C2", "C3", "U1"]
            .into_iter()
            .filter(|id| Some(*id) != dnp)
        {
            for (pin, pad) in &board.components[reference].pads {
                assert_eq!(pad.side, Side::Top);
                assert!(pad.drill.is_none());
                expected_svg.insert(format!("{reference}.{pin}"), (pad.a, pad.b, pad.diameter));
                // Reference outline [0,0] to [38,27] mm.
                let fab = |[x, y]: Point| [x, 27000 - y];
                expected_gerber.push((fab(pad.a), fab(pad.b), pad.diameter));
            }
        }
        let count = expected_gerber.len();
        assert_eq!(svg(preview, "paste", "top"), expected_svg);
        assert_eq!(
            gerber(
                layer,
                FileFunction::Paste(Position::Top),
                FilePolarity::Positive
            ),
            sorted(expected_gerber)
        );
        Ok(count)
    })
    .unwrap()
}

#[test]
fn usb_uart_variants_match_across_zip_and_preview() {
    let run = Run::new("usb-uart");
    let transcript = fs::File::create(run.root.join("mcp.jsonl")).unwrap();
    let mut mcp = mcp::Session::spawn(BIN, &run.project, &run.artifacts, Some(transcript));
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    mcp.tool("apply", json!({"revision":0,"edits":edits}));
    let (routed, _) = mcp.tool("apply", json!({"revision":1,"route":"route"}));
    assert_eq!(routed["revision"], 2);
    let (legacy, _) = mcp.tool("export", json!({"format":"fab","revision":2}));
    assert_eq!(
        format!("{:x}", Sha256::digest(file(&legacy, "zip"))),
        USB_BASELINE
    );
    mcp.tool(
        "apply",
        json!({"revision":2,"edits":[
            {"op":"assembly_variant","name":"full","populate":{}},
            {"op":"assembly_variant","name":"partial","populate":{"C2":false,"C3":true}}
        ]}),
    );
    let (variants, _) = mcp.tool("inspect", json!({"view":"assembly"}));
    assert_eq!(
        variants["variants"],
        json!({"full":{},"partial":{"C2":false,"C3":true}})
    );
    let (historical, _) = mcp.tool("inspect", json!({"view":"assembly","revision":2}));
    assert_eq!(historical["variants"], json!({}));

    let export = |mcp: &mut mcp::Session, variant: &str, dnp: Option<&str>| {
        let request = json!({"format":"fab","revision":3,"variant":variant,"stencil":true});
        let (reply, _) = mcp.tool("export", request.clone());
        assert_eq!(reply["check_status"], "pass");
        let bytes = file(&reply, "zip");
        assert_eq!(file(&mcp.tool("export", request).0, "zip"), bytes);
        let cli = run.cli_export("3", &["--fab", "--variant", variant, "--stencil"]);
        assert_eq!(file(&cli, "zip"), bytes);
        let (preview, _) = mcp.tool(
            "export",
            json!({"format":"paste","side":"top","variant":variant}),
        );
        let cli_preview = run.cli_export("3", &["--paste", "--side", "top", "--variant", variant]);
        let preview = file(&preview, "svg");
        assert_eq!(file(&cli_preview, "svg"), preview);
        let contents = members(&bytes);
        let manifest: Value = serde_json::from_slice(&contents["manifest.json"]).unwrap();
        assert_eq!(manifest["source_revision"], 3);
        assert_eq!(manifest["assembly"]["variant"], variant);
        assert_eq!(
            manifest["assembly"]["dnp_references"],
            json!(dnp.into_iter().collect::<Vec<_>>())
        );
        assert_eq!(
            manifest["stencil"],
            json!({"requested":true,"layers":["paste-top.gbr"],"disabled_apertures":[]})
        );
        assert_eq!(
            manifest["omitted_files"]["paste-bottom.gbr"],
            "no_paste_apertures"
        );
        (
            reply["zip"].clone(),
            check_top_paste(&run.project, &preview, &contents["paste-top.gbr"], dnp),
            contents,
        )
    };
    let (full_zip, full_count, full) = export(&mut mcp, "full", None);
    let (partial_zip, partial_count, partial) = export(&mut mcp, "partial", Some("C2"));
    assert_ne!(full_zip, partial_zip);
    assert_eq!((full_count, partial_count), (34, 32));
    assert_eq!(
        full.keys().collect::<Vec<_>>(),
        partial.keys().collect::<Vec<_>>()
    );
    for (name, bytes) in &full {
        if !matches!(
            name.as_str(),
            "bom.csv"
                | "placement.csv"
                | "paste-top.gbr"
                | "manifest.json"
                | "procurement-notes.csv"
        ) {
            assert_eq!(*bytes, partial[name], "{name}");
        }
    }
    let text =
        |files: &BTreeMap<String, Vec<u8>>, name| String::from_utf8(files[name].clone()).unwrap();
    assert_eq!(
        text(&full, "bom.csv").replace(",3,C1 C2 C3", ",2,C1 C3"),
        text(&partial, "bom.csv")
    );
    assert!(text(&full, "bom.csv").contains(",3,C1 C2 C3"));
    let placement = text(&full, "placement.csv");
    assert!(placement.lines().any(|line| line.starts_with("C2,")));
    assert_eq!(
        placement
            .split_inclusive('\n')
            .filter(|line| !line.starts_with("C2,"))
            .collect::<String>(),
        text(&partial, "placement.csv")
    );
    assert!(!text(&full, "procurement-notes.csv").contains("full,C2,USB-CABLE,1,no,blocked"));
    assert!(
        text(&partial, "procurement-notes.csv")
            .contains("partial,C2,C-0805,1,no,blocked,not_populated_by_variant")
    );

    let (without_stencil, _) = mcp.tool("export", json!({"format":"fab","variant":"partial"}));
    assert_ne!(without_stencil["zip"], partial_zip);
    let without_stencil = members(&file(&without_stencil, "zip"));
    assert!(!without_stencil.contains_key("paste-top.gbr"));
    assert_eq!(without_stencil["bom.csv"], partial["bom.csv"]);
    assert_eq!(without_stencil["placement.csv"], partial["placement.csv"]);
    mcp.tool("tx", json!({"action":"undo","revision":3}));
    let (after_undo, _) = mcp.tool("inspect", json!({"view":"assembly"}));
    assert_eq!(after_undo["revision"], 4);
    assert_eq!(after_undo["variants"], json!({}));
    assert_eq!(after_undo["reconciliation"]["reconciled"], true);
    let engine = run.engine();
    let unknown = engine
        .call("export", json!({"format":"fab","variant":"partial"}))
        .unwrap_err();
    assert!(
        unknown
            .to_string()
            .contains("unknown assembly variant partial")
    );
    let (still_historical, _) = mcp.tool(
        "export",
        json!({"format":"fab","revision":3,"variant":"partial","stencil":true}),
    );
    assert_eq!(members(&file(&still_historical, "zip")), partial);
    mcp.close();
    if run.retained {
        println!("USB-to-UART {full_count}/{partial_count} apertures\n{full_zip}\n{partial_zip}");
    }
}

#[test]
fn bottom_adjustments_share_mask_paste_preview_and_gerber_geometry() {
    let run = Run::new("bottom");
    let engine = run.engine();
    let edits: Value =
        serde_json::from_str(include_str!("../fixtures/assembly-stencils.json")).unwrap();
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let pads = |revision| {
        let reply = engine
            .call("inspect", json!({"revision":revision,"view":"pads"}))
            .unwrap();
        serde_json::from_slice::<Value>(&file(&reply, "report")).unwrap()["pads"].clone()
    };
    assert_eq!(pads(1)["M1.1"]["mask_expansion_mm"], 0.05);
    assert_eq!(pads(1)["M1.1"]["paste_expansion_mm"], 0.1);
    assert_eq!(pads(1)["D1.A"]["paste_enabled"], false);
    assert_eq!(
        engine.call("inspect", json!({"revision":1})).unwrap()["issue_count"],
        0
    );

    engine.call("apply", json!({"revision":1,"edits":[
        {"op":"pad_apertures","pad":"M1.1","settings":{"mask_expansion":0.2}},
        {"op":"pad_apertures","pad":"M1.2","settings":{"mask_enabled":false}},
        {"op":"place","id":"C1","part":"C-0805","library_revision":1,"at":[-0.5,4],"rotation":0,"side":"top"}
    ]})).unwrap();
    let effective = pads(2);
    assert_eq!(
        effective["M1.1"],
        json!({"mask_expansion_mm":0.2,"paste_expansion_mm":0.1,
        "mask_enabled":true,"paste_enabled":true,"paste_eligible":true,"side":"bottom"})
    );
    assert_eq!(effective["M1.2"]["mask_enabled"], false);
    assert_eq!(effective["M1.2"]["paste_expansion_mm"], -0.1);
    assert_eq!(effective["M1.3"]["paste_enabled"], false);

    let stencil = |revision| {
        engine.call(
            "export",
            json!({"format":"fab","stencil":true,"revision":revision}),
        )
    };
    let reply = stencil(2).unwrap();
    assert_eq!(reply["issue_summary"], json!({"silk_mask_clearance":1}));
    let bytes = file(&reply, "zip");
    assert_eq!(file(&stencil(2).unwrap(), "zip"), bytes);
    let contents = members(&bytes);
    let manifest: Value = serde_json::from_slice(&contents["manifest.json"]).unwrap();
    assert_eq!(
        manifest["stencil"],
        json!({"requested":true,"layers":["paste-top.gbr","paste-bottom.gbr"],
        "disabled_apertures":["M1.3"]})
    );
    assert!(contents.contains_key("plated.drl"));
    assert!(contents.contains_key("non-plated.drl"));
    assert!(
        String::from_utf8_lossy(&contents["bom.csv"])
            .contains("LED-5MM,1,LED-5MM,through_hole,1,D1")
    );
    assert!(!String::from_utf8_lossy(&contents["placement.csv"]).contains("D1"));

    let preview = |revision, layer, side| {
        let reply = engine
            .call(
                "export",
                json!({"revision":revision,"format":layer,"side":side}),
            )
            .unwrap();
        svg(&file(&reply, "svg"), layer, side)
    };
    let bottom = preview(2, "paste", "bottom");
    // M1 is mounted bottom at [4,8] and rotated 90 degrees.
    with_project(&run.project, false, |project| {
        let board = project.board(2)?;
        let pad = board.pad("M1.1")?;
        assert_eq!((pad.a, pad.b), ([4500, 9000], [4500, 8000]));
        assert_eq!(board.pad("M1.2")?.a, [4500, 7000]);
        Ok(())
    })
    .unwrap();
    assert_eq!(
        bottom,
        BTreeMap::from([
            ("M1.1".into(), ([12500, 7000], [12500, 6000], 800)),
            ("M1.2".into(), ([12500, 5000], [12500, 5000], 400)),
        ])
    );
    let fab_point = |[x, y]: Point| [20000 - x, 14000 - y];
    let fab_segments = |view: &BTreeMap<String, Segment>| {
        sorted(
            view.values()
                .map(|&(a, b, width)| (fab_point(a), fab_point(b), width))
                .collect(),
        )
    };
    assert_eq!(
        gerber(
            &contents["paste-bottom.gbr"],
            FileFunction::Paste(Position::Bottom),
            FilePolarity::Positive
        ),
        fab_segments(&bottom)
    );
    assert_eq!(
        gerber(
            &contents["paste-top.gbr"],
            FileFunction::Paste(Position::Top),
            FilePolarity::Positive
        ),
        vec![
            ([1550, 12000], [1550, 12000], 1100),
            ([3450, 12000], [3450, 12000], 1100)
        ]
    );
    assert_eq!(
        preview(2, "paste", "top")
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["C1.1", "C1.2"]
    );
    assert!(preview(1, "paste", "top").is_empty());

    let mask = preview(2, "mask", "bottom");
    assert_eq!(mask["M1.1"], ([12500, 7000], [12500, 6000], 1000));
    assert!(!mask.contains_key("M1.2"));
    assert!(mask.contains_key("M1.3"));
    assert!(mask.contains_key("D1.A"));
    assert!(mask.contains_key("hole/H1"));
    assert_eq!(
        gerber(
            &contents["mask-bottom.gbr"],
            FileFunction::SolderMask {
                pos: Position::Bottom,
                index: None
            },
            FilePolarity::Negative
        ),
        fab_segments(&mask)
    );

    for change in [
        json!({"op":"assembly_variant","name":"unknown","populate":{"M2":false}}),
        json!({"op":"assembly_variant","name":"unknown","populate":{"M2":true}}),
        json!({"op":"pad_apertures","pad":"M1.9","settings":{}}),
        json!({"op":"pad_apertures","pad":"M1.1","settings":{"mask_expansion":-0.3}}),
    ] {
        let id = if change["op"] == "assembly_variant" {
            "M2"
        } else {
            change["pad"].as_str().unwrap()
        };
        let error = engine
            .call("apply", json!({"revision":2,"edits":[change]}))
            .unwrap_err();
        assert!(error.to_string().contains(id), "{error}");
    }
    engine
        .call(
            "apply",
            json!({"revision":2,"edits":[
                {"op":"pad_apertures","pad":"M1.1","settings":{"paste_expansion":-0.3}},
                {"op":"pad_apertures","pad":"D1.A","settings":{"paste_enabled":true}},
                {"op":"assembly_variant","name":"top-only","populate":{"M1":false,"D1":false}}
            ]}),
        )
        .unwrap();
    for args in [
        json!({"format":"fab","stencil":true}),
        json!({"format":"paste","side":"bottom"}),
    ] {
        let error = engine.call("export", args).unwrap_err().to_string();
        assert!(
            error.contains("invalid solder-paste aperture dimensions for pad M1.1"),
            "{error}"
        );
        assert!(
            error.contains("unsupported solder-paste aperture for pad D1.A"),
            "{error}"
        );
    }
    assert!(!fs::read_dir(&run.artifacts).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("board-r3-fab-stencil")
    }));
    assert!(engine.call("export", json!({"format":"fab"})).is_ok());
    let only_top = engine
        .call(
            "export",
            json!({"format":"fab","stencil":true,"variant":"top-only"}),
        )
        .unwrap();
    let only_top = members(&file(&only_top, "zip"));
    assert!(!only_top.contains_key("paste-bottom.gbr"));
    assert_eq!(only_top["paste-top.gbr"], contents["paste-top.gbr"]);
    assert!(only_top.contains_key("plated.drl"));
    assert_eq!(file(&stencil(2).unwrap(), "zip"), bytes);
    engine
        .call("tx", json!({"revision":3,"action":"undo"}))
        .unwrap();
    assert_eq!(pads(4), effective);
    assert_eq!(preview(4, "paste", "bottom"), bottom);

    engine
        .call(
            "apply",
            json!({"revision":4,"edits":[
                {"op":"pad_apertures","pad":"M1.1","settings":{}}
            ]}),
        )
        .unwrap();
    assert_eq!(pads(5)["M1.1"], pads(1)["M1.1"]);
    assert_eq!(engine.call("inspect", json!({})).unwrap()["issue_count"], 0);
}

#[test]
fn polygonal_mask_and_paste_offsets_export_and_reject_collapse_atomically() {
    let run = Run::new("polygon-offsets");
    let engine = run.engine();
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[20,12]},
                {"op":"footprint","id":"POLY-SMD","revision":1,"description":"Concave SMD land",
                 "source":"test","assembly":"smd",
                 "pads":{"1":{"at":[0,0],"shape":{"polygon":[[-2,-2],[2,-2],[2,-1],[-1,-1],[-1,2],[-2,2]]}}}},
                {"op":"place","id":"P1","part":"POLY-SMD","library_revision":1,
                 "at":[5,5],"rotation":0,"side":"top"}
            ]}),
        )
        .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"pad_apertures","pad":"P1.1","settings":{"mask_expansion":0.1,"paste_expansion":-0.05}}
            ]}),
        )
        .unwrap();

    let mask = engine
        .call("export", json!({"revision":2,"format":"mask","side":"top"}))
        .unwrap();
    let paste = engine
        .call(
            "export",
            json!({"revision":2,"format":"paste","side":"top"}),
        )
        .unwrap();
    let path_data = |reply: &Value| {
        let source = fs::read_to_string(reply["svg"].as_str().unwrap()).unwrap();
        let document = roxmltree::Document::parse(&source).unwrap();
        document
            .descendants()
            .find(|node| node.attribute("data-item") == Some("P1.1"))
            .unwrap()
            .attribute("d")
            .unwrap()
            .to_owned()
    };
    let mask_path = path_data(&mask);
    let paste_path = path_data(&paste);
    assert_ne!(mask_path, paste_path);

    let fab = engine
        .call(
            "export",
            json!({"revision":2,"format":"fab","stencil":true}),
        )
        .unwrap();
    let members = members(&file(&fab, "zip"));
    for file_name in ["mask-top.gbr", "paste-top.gbr"] {
        let gerber = std::str::from_utf8(&members[file_name]).unwrap();
        assert!(gerber.contains("G36*"), "{file_name} has no polygon region");
    }

    let before = fs::read(&run.project).unwrap();
    let error = engine
        .call(
            "apply",
            json!({"revision":2,"edits":[
                {"op":"pad_apertures","pad":"P1.1","settings":{"mask_expansion":-0.9}}
            ]}),
        )
        .unwrap_err();
    assert!(
        error.to_string().contains("invalid solder-mask aperture"),
        "{error}"
    );
    assert_eq!(fs::read(&run.project).unwrap(), before);
}

#[test]
fn relative_paste_margin_scales_apertures_with_cli_and_mcp_parity() {
    let mcp_run = Run::new("paste-ratio-mcp");
    let mut server = mcp::Session::spawn(BIN, &mcp_run.project, &mcp_run.artifacts, None);
    let (schema, _) = server.tool("inspect", json!({"topic":"edit:pad_apertures"}));
    assert_eq!(
        schema["help"]["schema"]["properties"]["settings"]["properties"]["paste_margin_ratio"]["minimum"],
        -0.5
    );
    let edits: Value =
        serde_json::from_str(include_str!("../fixtures/assembly-stencils.json")).unwrap();
    server.tool("apply", json!({"revision":0,"edits":edits}));
    server.tool("apply", json!({"revision":1,"edits":[
        {"op":"pad_apertures","pad":"M1.2","settings":{"paste_margin_ratio":-0.25,"paste_expansion":0}}
    ]}));

    let cli_run = Run::new("paste-ratio-cli");
    let fixture = cli_run.root.join("fixture.json");
    let ratio = cli_run.root.join("ratio.json");
    fs::write(
        &fixture,
        include_bytes!("../fixtures/assembly-stencils.json"),
    )
    .unwrap();
    fs::write(&ratio, br#"[{"op":"pad_apertures","pad":"M1.2","settings":{"paste_margin_ratio":-0.25,"paste_expansion":0}}]"#).unwrap();
    for (revision, batch) in [("0", &fixture), ("1", &ratio)] {
        let result = Process::new(BIN)
            .args([
                "apply",
                cli_run.project.to_str().unwrap(),
                revision,
                batch.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }

    for run in [&mcp_run, &cli_run] {
        let engine = run.engine();
        let pads = engine
            .call("inspect", json!({"revision":2,"view":"pads"}))
            .unwrap();
        let pads: Value = serde_json::from_slice(&file(&pads, "report")).unwrap();
        assert_eq!(pads["pads"]["M1.2"]["paste_margin_ratio"], -0.25);
        let reply = engine
            .call(
                "export",
                json!({"revision":2,"format":"paste","side":"bottom"}),
            )
            .unwrap();
        let apertures = svg(&file(&reply, "svg"), "paste", "bottom");
        assert_eq!(apertures["M1.2"], ([12500, 5000], [12500, 5000], 300));
    }
    let engine = mcp_run.engine();
    let before = fs::read(&mcp_run.project).unwrap();
    assert!(
        engine
            .call(
                "apply",
                json!({"revision":2,"edits":[
                    {"op":"pad_apertures","pad":"M1.2","settings":{"paste_margin_ratio":1.1}}
                ]}),
            )
            .is_err()
    );
    assert_eq!(fs::read(&mcp_run.project).unwrap(), before);
    engine
        .call(
            "apply",
            json!({"revision":2,"edits":[
                {"op":"pad_apertures","pad":"M1.2","settings":{"paste_margin_ratio":-0.5,"paste_expansion":0}}
            ]}),
        )
        .unwrap();
    let collapsed = engine
        .call(
            "export",
            json!({"revision":3,"format":"paste","side":"bottom"}),
        )
        .unwrap_err()
        .to_string();
    assert!(collapsed.contains("invalid solder-paste aperture dimensions for pad M1.2"));
    server.close();
}

#[test]
fn assembly_metadata_inherits_footprint_values_and_component_overrides() {
    let run = Run::new("assembly-metadata");
    let mut mcp = mcp::Session::spawn(BIN, &run.project, &run.artifacts, None);
    let (schema, _) = mcp.tool("inspect", json!({"topic":"edit:assembly_metadata"}));
    assert_eq!(
        schema["help"]["schema"]["properties"]["metadata"]["type"],
        "object"
    );
    assert_eq!(
        schema["help"]["schema"]["properties"]["clear"]["items"]["enum"],
        json!([
            "manufacturer",
            "manufacturer_part_number",
            "supplier_sku",
            "package_height"
        ])
    );
    let mut edits: Value =
        serde_json::from_str(include_str!("../fixtures/assembly-stencils.json")).unwrap();
    edits[1]["metadata"] = json!({
        "manufacturer":"Example Devices",
        "manufacturer_part_number":"STENCIL-100",
        "supplier_sku":"SUP-100",
        "package_height_mm":1.25
    });
    mcp.tool("apply", json!({"revision":0,"edits":edits}));
    let override_file = run.root.join("metadata-override.json");
    fs::write(
        &override_file,
        serde_json::to_vec(&json!([{
            "op":"assembly_metadata","id":"M1",
            "metadata":{"manufacturer_part_number":"CUSTOM-200","package_height_mm":2.5},
            "clear":["manufacturer"]
        }]))
        .unwrap(),
    )
    .unwrap();
    let applied = Process::new(BIN)
        .args(["apply", run.project.to_str().unwrap(), "1"])
        .arg(&override_file)
        .output()
        .unwrap();
    assert!(
        applied.status.success(),
        "{}",
        String::from_utf8_lossy(&applied.stderr)
    );

    let engine = run.engine();
    let exported = engine
        .call("export", json!({"revision":2,"format":"fab"}))
        .unwrap();
    let archive = members(&file(&exported, "zip"));
    let bom = String::from_utf8(archive["bom.csv"].clone()).unwrap();
    let placement = String::from_utf8(archive["placement.csv"].clone()).unwrap();
    assert_eq!(
        bom.lines().next().unwrap(),
        "part,library_revision,package,mounting,quantity,references,manufacturer,manufacturer_part_number,supplier_sku,package_height_mm"
    );
    assert!(bom.contains("STENCIL,1,STENCIL,smd,1,M1,,CUSTOM-200,SUP-100,2.500\r"));
    assert!(
        placement
            .lines()
            .next()
            .unwrap()
            .ends_with(",manufacturer,manufacturer_part_number,supplier_sku,package_height_mm")
    );
    assert!(
        placement
            .contains("M1,STENCIL,1,STENCIL,7.000,8.000,bottom,270,,CUSTOM-200,SUP-100,2.500\r")
    );
    let inspected = engine
        .call("inspect", json!({"revision":2,"view":"assembly"}))
        .unwrap();
    assert_eq!(
        inspected["components"]["M1"]["metadata"]["manufacturer_part_number"],
        "CUSTOM-200"
    );
    assert_eq!(
        inspected["components"]["M1"]["cleared"],
        json!(["manufacturer"])
    );

    mcp.tool(
        "apply",
        json!({"revision":2,"edits":[
            {"op":"assembly_metadata","id":"M1","metadata":{},"clear":["supplier_sku"]}
        ]}),
    );
    let (mcp_inspected, _) = mcp.tool("inspect", json!({"revision":3,"view":"assembly"}));
    assert_eq!(
        mcp_inspected["components"]["M1"]["metadata"]["manufacturer"],
        "Example Devices"
    );
    assert_eq!(
        mcp_inspected["components"]["M1"]["metadata"]["supplier_sku"],
        Value::Null
    );
    assert_eq!(
        mcp_inspected["components"]["M1"]["cleared"],
        json!(["supplier_sku"])
    );

    let before = fs::read(&run.project).unwrap();
    let rejected = engine.call(
        "apply",
        json!({"revision":3,"edits":[
            {"op":"assembly_metadata","id":"M1","metadata":{"package_height_mm":0}}
        ]}),
    );
    assert!(rejected.is_err());
    assert_eq!(fs::read(&run.project).unwrap(), before);
    let conflict = engine.call(
        "apply",
        json!({"revision":3,"edits":[
            {"op":"assembly_metadata","id":"M1","metadata":{"manufacturer":"Example"},"clear":["manufacturer"]}
        ]}),
    );
    assert!(conflict.is_err());
    assert_eq!(fs::read(&run.project).unwrap(), before);
    mcp.close();
}

#[test]
fn net_via_tenting_matches_fabrication_and_mask_preview() {
    let run = Run::new("net-tenting");
    let mut mcp = mcp::Session::spawn(BIN, &run.project, &run.artifacts, None);
    let (schema, _) = mcp.tool("inspect", json!({"topic":"edit:net_via_tenting"}));
    assert_eq!(
        schema["help"]["schema"]["properties"]["tenting"]["required"],
        json!(["top", "bottom"])
    );
    mcp.tool("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,15]},
        {"op":"set_copper_layers","inner":["signal","plane"]},
        {"op":"footprint","id":"terminal","revision":1,"description":"Terminal","source":"Test",
            "pads":{"1":{"at":[0,0],"diameter":1}}},
        {"op":"place","id":"A","part":"terminal","library_revision":1,"at":[4,6],"rotation":0,"side":"top"},
        {"op":"connect","net":"GND","pads":["A.1"]},
        {"op":"via","id":"through","net":"GND","at":[8,6],"diameter":0.7,"drill":0.3},
        {"op":"via","id":"down","net":"GND","at":[12,6],"diameter":0.8,"drill":0.4,
            "span":{"from":"plane","to":"bottom"}},
        {"op":"via","id":"buried","net":"GND","at":[16,6],"diameter":0.9,"drill":0.5,
            "span":{"from":"signal","to":"plane"}}
    ]}));
    let (legacy, _) = mcp.tool("export", json!({"revision":1,"format":"fab"}));
    let legacy = members(&file(&legacy, "zip"));
    let before = fs::read(&run.project).unwrap();
    for edit in [
        json!({"op":"net_via_tenting","net":"no-net","tenting":{"top":false,"bottom":false}}),
        json!({"op":"net_via_tenting","net":"GND","tenting":{"top":false}}),
    ] {
        let (reply, _) = mcp.request(
            "tools/call",
            json!({
                "name":"apply","arguments":{"revision":1,"edits":[edit]}
            }),
        );
        assert_eq!(reply["isError"], true, "{reply}");
        assert_eq!(fs::read(&run.project).unwrap(), before);
    }
    mcp.tool(
        "apply",
        json!({"revision":1,"edits":[
            {"op":"net_via_tenting","net":"GND","tenting":{"top":false,"bottom":false}}
        ]}),
    );
    let (kicad, _) = mcp.request(
        "tools/call",
        json!({
            "name":"export","arguments":{"revision":2,"format":"kicad_pcb"}
        }),
    );
    assert_eq!(kicad["isError"], true, "{kicad}");
    assert!(
        kicad
            .to_string()
            .contains("cannot preserve Etchline via tenting")
    );
    let (report, _) = mcp.tool("inspect", json!({"revision":2,"view":"pads"}));
    let report: Value = serde_json::from_slice(&file(&report, "report")).unwrap();
    assert_eq!(
        report["via_mask"]["openings"],
        json!({
            "top":["via/through"], "bottom":["via/down","via/through"]
        })
    );
    let (fab, _) = mcp.tool("export", json!({"revision":2,"format":"fab"}));
    let fab = members(&file(&fab, "zip"));
    let manifest: Value = serde_json::from_slice(&fab["manifest.json"]).unwrap();
    assert_eq!(manifest["solder_mask"]["vias"], report["via_mask"]);
    for (side, position, openings) in [
        (
            "top",
            Position::Top,
            vec![([8000, 9000], [8000, 9000], 700)],
        ),
        (
            "bottom",
            Position::Bottom,
            vec![
                ([8000, 9000], [8000, 9000], 700),
                ([12000, 9000], [12000, 9000], 800),
            ],
        ),
    ] {
        let cli = run.cli_export("2", &["--mask", "--side", side]);
        let preview = svg(&file(&cli, "svg"), "mask", side);
        assert!(preview.contains_key("via/through"));
        assert_eq!(preview.contains_key("via/down"), side == "bottom");
        assert!(!preview.contains_key("via/buried"));
        let name = format!("mask-{side}.gbr");
        let function = FileFunction::SolderMask {
            pos: position,
            index: None,
        };
        let old = gerber(&legacy[&name], function.clone(), FilePolarity::Negative);
        let current = gerber(&fab[&name], function, FilePolarity::Negative);
        assert_eq!(current, sorted(old.into_iter().chain(openings).collect()));
    }
    mcp.tool(
        "apply",
        json!({"revision":2,"edits":[
            {"op":"net_via_tenting","net":"GND","tenting":{"top":true,"bottom":true}}
        ]}),
    );
    let (reset, _) = mcp.tool("export", json!({"revision":3,"format":"fab"}));
    let reset = members(&file(&reset, "zip"));
    assert_eq!(reset["mask-top.gbr"], legacy["mask-top.gbr"]);
    assert_eq!(reset["mask-bottom.gbr"], legacy["mask-bottom.gbr"]);
    let before = fs::read(&run.project).unwrap();
    let (rejected, _) = mcp.request(
        "tools/call",
        json!({
            "name":"apply","arguments":{"revision":3,"edits":[
                {"op":"via_tenting","id":"through","tenting":{"top":false}},
                {"op":"via_tenting","id":"buried","tenting":{"bottom":false}}
            ]}
        }),
    );
    assert_eq!(rejected["isError"], true);
    assert!(
        rejected.to_string().contains("no Bottom face"),
        "{rejected}"
    );
    assert_eq!(fs::read(&run.project).unwrap(), before);
    mcp.tool(
        "apply",
        json!({"revision":3,"edits":[
            {"op":"net_via_tenting","net":"GND","tenting":{"top":false,"bottom":false}},
            {"op":"via_tenting","id":"through","tenting":{"top":true}},
            {"op":"via_tenting","id":"down","tenting":{"bottom":true}}
        ]}),
    );
    let (report, _) = mcp.tool("inspect", json!({"revision":4,"view":"pads"}));
    let report: Value = serde_json::from_slice(&file(&report, "report")).unwrap();
    assert_eq!(
        report["via_mask"]["via_overrides"],
        json!({
            "through":{"top":true}, "down":{"bottom":true}
        })
    );
    assert_eq!(
        report["via_mask"]["openings"],
        json!({
            "top":[], "bottom":["via/through"]
        })
    );
    mcp.tool(
        "apply",
        json!({"revision":4,"edits":[
            {"op":"via_tenting","id":"through","tenting":{}}
        ]}),
    );
    let top = run.cli_export("5", &["--mask", "--side", "top"]);
    assert!(svg(&file(&top, "svg"), "mask", "top").contains_key("via/through"));
    mcp.tool("tx", json!({"action":"undo","revision":5}));
    let top = run.cli_export("6", &["--mask", "--side", "top"]);
    assert!(!svg(&file(&top, "svg"), "mask", "top").contains_key("via/through"));
}

#[test]
fn exposed_via_drc_checks_webs_and_edges_on_the_open_face() {
    let run = Run::new("via-mask-drc");
    let mut mcp = mcp::Session::spawn(BIN, &run.project, &run.artifacts, None);
    mcp.tool("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,15]},
        {"op":"footprint","id":"terminal","revision":1,"description":"Terminal","source":"Test",
            "pads":{"1":{"at":[0,0],"diameter":1}}},
        {"op":"place","id":"A","part":"terminal","library_revision":1,"at":[12,6],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["A.1"]},
        {"op":"via","id":"shared","net":"N","at":[12,6],"diameter":0.6,"drill":0.3},
        {"op":"via","id":"edge","net":"N","at":[0.5,7],"diameter":0.6,"drill":0.3},
        {"op":"via","id":"near","net":"N","at":[8,5],"diameter":0.6,"drill":0.3},
        {"op":"via","id":"middle","net":"N","at":[8.65,5],"diameter":0.6,"drill":0.3},
        {"op":"via","id":"threshold","net":"N","at":[9.35,5],"diameter":0.6,"drill":0.3},
        {"op":"silk_line","id":"top-marker","side":"top","from":[7.8,5],"to":[8.2,5],"width":0.15}
    ]}));
    let report = |session: &mut mcp::Session, revision| -> Value {
        let (reply, _) = session.tool("inspect", json!({"revision":revision}));
        serde_json::from_slice(&file(&reply, "report")).unwrap()
    };
    let mask_issues = |report: &Value| -> Vec<Value> {
        report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|issue| issue["code"].as_str().unwrap().starts_with("via_mask_"))
            .cloned()
            .collect()
    };
    assert!(mask_issues(&report(&mut mcp, 1)).is_empty());
    mcp.tool(
        "apply",
        json!({"revision":1,"edits":[
            {"op":"net_via_tenting","net":"N","tenting":{"top":false,"bottom":true}}
        ]}),
    );
    let checked = report(&mut mcp, 2);
    assert_eq!(
        mask_issues(&checked),
        vec![
            json!({"code":"via_mask_edge","net":"N","items":["via/edge"],"at_um":[500,7000],"side":"top"}),
            json!({"code":"via_mask_web","net":"N","items":["via/middle","via/near"],"at_um":[8650,5000],"side":"top"})
        ]
    );
    assert!(checked["issues"].as_array().unwrap().iter().any(|issue| {
        issue["code"] == "silk_mask_clearance"
            && issue["items"] == json!(["top-marker", "via/near"])
    }));
    let output = Process::new(BIN)
        .arg("inspect")
        .arg(&run.project)
        .arg("2")
        .arg(run.root.join("cli"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let cli: Value = serde_json::from_slice(&output.stdout).unwrap();
    let cli_report: Value = serde_json::from_slice(&file(&cli, "report")).unwrap();
    assert_eq!(cli_report, checked);
    let (fab, _) = mcp.tool("export", json!({"revision":2,"format":"fab"}));
    let fab = members(&file(&fab, "zip"));
    let manifest: Value = serde_json::from_slice(&fab["manifest.json"]).unwrap();
    assert_eq!(manifest["checks"]["issues"], checked["issues"]);
}
