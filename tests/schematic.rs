#[path = "support/mcp.rs"]
mod mcp;

use etchline::engine::Engine;
use etchline::project::with_project;
use roxmltree::{Document, Node};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_etchline");

struct Run {
    root: PathBuf,
    retained: bool,
}

impl Run {
    fn new(name: &str, retain: bool) -> Self {
        let retained = retain
            .then(|| std::env::var_os("ETCHLINE_SCHEMATIC_DEMO_DIR"))
            .flatten();
        let root = retained.as_ref().map_or_else(
            || {
                std::env::temp_dir()
                    .join(format!("etchline-schematic-{}-{name}", std::process::id()))
            },
            PathBuf::from,
        );
        fs::create_dir(&root).expect("the verification needs a new directory");
        Self {
            root,
            retained: retained.is_some(),
        }
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        if !self.retained && !std::thread::panicking() {
            fs::remove_dir_all(&self.root).unwrap();
        }
    }
}

fn fixture() -> Vec<Value> {
    serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap()
}

fn read(path: &Value) -> Vec<u8> {
    fs::read(path.as_str().unwrap()).unwrap()
}

fn report(reply: &Value) -> Value {
    serde_json::from_slice(&read(&reply["report"])).unwrap()
}

fn expected_usb_nets() -> Value {
    // The routing fixture lists the intended physical pads for all seven nets.
    let nets: BTreeMap<_, _> = fixture()
        .into_iter()
        .filter(|edit| edit["op"] == "connect")
        .map(|edit| {
            let mut pads = edit["pads"].as_array().unwrap().clone();
            pads.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
            (edit["net"].as_str().unwrap().to_owned(), pads)
        })
        .collect();
    json!(nets)
}

fn check_usb_report(report: &Value, uart_pins: [&str; 3]) {
    assert_eq!(report["issues"], json!([]));
    assert_eq!(report["nets"], expected_usb_nets());
    let symbols = report["symbols"].as_array().unwrap();
    assert_eq!(symbols.len(), 6);
    let counts = [
        ("C1", "C-0805", 2),
        ("C2", "C-0805", 2),
        ("C3", "C-0805", 2),
        ("J1", "USB-CABLE", 5),
        ("J2", "UART-TEST-3", 3),
        ("U1", "FT232RL", 28),
    ];
    for (reference, part, count) in counts {
        let symbol = symbols
            .iter()
            .find(|symbol| symbol["reference"] == reference)
            .unwrap();
        assert_eq!(symbol["part"], part);
        assert_eq!(symbol["library_revision"], 1);
        assert_eq!(symbol["electrical_pads"].as_array().unwrap().len(), count);
        let pin_defs = symbol["definition"]["pins"].as_array().unwrap();
        assert_eq!(pin_defs.len(), count);
        let nets = report["nets"].as_object().unwrap();
        for pin in pin_defs {
            let number = pin["number"].as_str().unwrap();
            let pad = if reference == "J2" {
                let i = uart_pins.iter().position(|p| *p == number).unwrap();
                ["TX", "RX", "GND"][i]
            } else {
                number
            };
            let endpoint = format!("{reference}.{pad}");
            let pin_report = &report["pins"][format!("{reference}.{number}")];
            assert_eq!(pin_report["pad"], pad);
            assert_eq!(
                pin_report["nets"],
                json!(
                    nets.iter()
                        .filter_map(|(net, pads)| pads
                            .as_array()
                            .unwrap()
                            .contains(&json!(endpoint))
                            .then_some(net))
                        .collect::<Vec<_>>()
                )
            );
        }
    }
}

fn svg_layout_and_connections(bytes: &[u8], report: &Value) {
    let text = std::str::from_utf8(bytes).unwrap();
    let doc = Document::parse(text).unwrap();
    let root = doc.root_element();
    assert_eq!(root.tag_name().name(), "svg");
    let number = |node: Node<'_, '_>, key| node.attribute(key).unwrap().parse::<f64>().unwrap();
    let bounds: Vec<f64> = root
        .attribute("viewBox")
        .unwrap()
        .split_whitespace()
        .map(|v| v.parse().unwrap())
        .collect();
    let mut text_boxes = Vec::<(&str, [f64; 4])>::new();
    for node in doc
        .descendants()
        .filter(|node| node.has_tag_name(("http://www.w3.org/2000/svg", "text")))
    {
        assert!(
            node.attribute("transform").is_none(),
            "default layout is horizontal"
        );
        let value = node.text().unwrap();
        let size = number(node, "font-size");
        let [x, y] = [number(node, "x"), number(node, "y")];
        let width = value.chars().count() as f64 * size * 0.61;
        let offset = match node.attribute("text-anchor").unwrap() {
            "start" => 0.0,
            "end" => width,
            "middle" => width / 2.0,
            _ => unreachable!(),
        };
        let bbox = [
            x - offset,
            y - size * 0.8,
            x - offset + width,
            y + size * 0.22,
        ];
        assert!(
            bbox[0] >= bounds[0]
                && bbox[1] >= bounds[1]
                && bbox[2] <= bounds[0] + bounds[2]
                && bbox[3] <= bounds[1] + bounds[3],
            "clipped: {value}"
        );
        for (other, b) in &text_boxes {
            assert!(
                bbox[2] <= b[0] || bbox[0] >= b[2] || bbox[3] <= b[1] || bbox[1] >= b[3],
                "overlap: {value} and {other}"
            );
        }
        text_boxes.push((value, bbox));
    }
    let mut groups = 0;
    for node in doc
        .descendants()
        .filter(|node| node.has_attribute("data-pin"))
    {
        let pin = node.attribute("data-pin").unwrap();
        let entry = &report["pins"][pin];
        assert_eq!(
            node.attribute("data-pad").unwrap(),
            entry["pad"].as_str().unwrap()
        );
        let nets = entry["nets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|net| net.as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(node.attribute("data-nets").unwrap(), nets.join(" "));
        let label = node
            .children()
            .find(|node| node.attribute("class") == Some("net-label"));
        if nets.is_empty() {
            assert!(label.is_none(), "{pin}");
        } else if let Some(label) = label {
            assert_eq!(label.text().unwrap(), nets[0], "{pin}");
            assert_eq!(
                node.children()
                    .filter(|node| node.attribute("stroke") == Some("#006652"))
                    .count(),
                2
            );
        } else {
            assert!(
                doc.descendants()
                    .any(|wire| wire.attribute("data-net") == Some(nets[0])
                        && wire
                            .attribute("data-endpoints")
                            .unwrap()
                            .split_whitespace()
                            .any(|id| id == pin)),
                "connected pin has neither a wire nor a label: {pin}"
            );
        }
        groups += 1;
    }
    assert_eq!(groups, 42);
}

fn zip_without_manifest(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    use std::io::{Cursor, Read};
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..zip.len())
        .filter_map(|i| {
            let mut file = zip.by_index(i).unwrap();
            if file.name() == "manifest.json" {
                return None;
            }
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).unwrap();
            Some((file.name().to_owned(), bytes))
        })
        .collect()
}

#[test]
fn usb_uart_schematic_workflows() {
    let run = Run::new("usb", true);
    replay_usb_uart_schematic(OsStr::new(BIN), &run);
}

#[test]
#[ignore = "requires both stripped release executables"]
fn compare_schematic_release_archives() {
    let baseline = std::env::var_os("ETCHLINE_M5_BIN").expect("set ETCHLINE_M5_BIN");
    let current = std::env::var_os("ETCHLINE_M6_BIN").expect("set ETCHLINE_M6_BIN");
    let baseline = replay_usb_uart_schematic(&baseline, &Run::new("m5", false));
    let current = replay_usb_uart_schematic(&current, &Run::new("m6", false));
    assert!(
        baseline == current,
        "same-revision schematic fabrication archives changed"
    );
    println!("Matched the full PCB revision 2 and schematic revision 3 fabrication ZIPs");
}

fn replay_usb_uart_schematic(bin: &OsStr, run: &Run) -> [Vec<u8>; 3] {
    let cli = |args: &[&str]| {
        let output = Command::new(bin).args(args).output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let board = run.root.join("board-to-schematic.etch");
    let authored = run.root.join("schematic-to-board.etch");
    let board_artifacts = run.root.join("from-board");
    let authored_artifacts = run.root.join("from-schematic");
    let board_path = board.to_str().unwrap();
    let board_output = board_artifacts.to_str().unwrap();

    // CI creates the legacy on-disk shape with the original PCB-only API. A retained
    // Milestone 4 native project can be supplied to exercise a file from that release.
    let old_head = if let Some(path) = std::env::var_os("ETCHLINE_LEGACY_USB_PROJECT") {
        fs::copy(path, &board).unwrap();
        cli(&["tx", board_path, "status"])["revision"]
            .as_u64()
            .unwrap()
    } else {
        cli(&["apply", board_path, "0", "fixtures/usb-uart.json"]);
        assert_eq!(cli(&["route", board_path, "1"])["unresolved"], json!([]));
        2
    };
    let old = old_head.to_string();
    let original = fs::read(&board).unwrap();
    let native: Value = serde_json::from_slice(&original).unwrap();
    let old_board = &native["revisions"][old_head as usize]["board"];
    assert!(old_board.get("schematic").is_none());
    let artifact = |revision, format| cli(&["export", board_path, revision, board_output, format]);
    let old_fab = artifact(&old, "--fab");
    assert_eq!(old_fab["check_status"], "pass");
    let old_zip = read(&old_fab["zip"]);
    let old_svg = read(&artifact(&old, "--svg")["svg"]);
    let automatic = read(&artifact(&old, "--schematic")["svg"]);
    assert_eq!(
        fs::read(&board).unwrap(),
        original,
        "read-only commands altered legacy project"
    );
    let generate = run.root.join("generate.json");
    fs::write(
        &generate,
        r#"[{"op":"schematic_power_flag","net":"GND","enabled":true},{"op":"schematic_power_flag","net":"VBUS","enabled":true},{"op":"generate_schematic"}]"#,
    )
    .unwrap();
    cli(&["apply", board_path, &old, generate.to_str().unwrap()]);
    let generated_head = old_head + 1;
    let generated = generated_head.to_string();
    let reopened: Value = serde_json::from_slice(&fs::read(&board).unwrap()).unwrap();
    let mut generated_board = reopened["revisions"][generated_head as usize]["board"].clone();
    assert_eq!(
        generated_board
            .as_object_mut()
            .unwrap()
            .remove("schematic")
            .unwrap()["layout"]
            .as_object()
            .unwrap()
            .len(),
        6
    );
    assert_eq!(
        &generated_board, old_board,
        "schematic generation changed PCB data"
    );
    assert_eq!(old_svg, read(&artifact(&generated, "--svg")["svg"]));
    assert_eq!(old_zip, read(&artifact(&old, "--fab")["zip"]));
    let generated_fab = artifact(&generated, "--fab");
    assert_eq!(generated_fab["check_status"], "pass");
    let generated_zip = read(&generated_fab["zip"]);
    assert_eq!(
        zip_without_manifest(&old_zip),
        zip_without_manifest(&generated_zip)
    );
    let schematic = report(&cli(&[
        "inspect",
        board_path,
        &generated,
        board_output,
        "--schematic",
    ]));
    check_usb_report(&schematic, ["TX", "RX", "GND"]);
    let generated_svg = read(&artifact(&generated, "--schematic")["svg"]);
    assert_eq!(automatic, generated_svg);
    assert_eq!(
        generated_svg,
        read(&artifact(&generated, "--schematic")["svg"])
    );
    svg_layout_and_connections(&generated_svg, &schematic);

    let trace = fs::File::create(run.root.join("schematic-to-board-requests.jsonl")).unwrap();
    let mut mcp = mcp::Session::spawn(bin, &authored, &authored_artifacts, Some(trace));
    assert_eq!(
        mcp.request("tools/list", json!({})).0["tools"]
            .as_array()
            .unwrap()
            .len(),
        7
    );
    let mut schematic_edits = Vec::new();
    let mut placement_edits = Vec::new();
    for mut edit in fixture() {
        match edit["op"].as_str().unwrap() {
            "outline" => placement_edits.push(edit),
            "footprint" => schematic_edits.push(edit),
            "place" => {
                schematic_edits.push(json!({"op":"add_component","id":edit["id"],
                    "part":edit["part"],"library_revision":edit["library_revision"]}));
                if edit["id"] == "J2" {
                    schematic_edits.push(json!({"op":"define_symbol","id":"J2","name":"UART test & debug",
                        "pins":[
                            {"number":"1","pad":"TX","label":"TX","at":[-76,0],"kind":"passive","required":true},
                            {"number":"2","pad":"RX","label":"RX","at":[-76,24],"kind":"passive","required":true},
                            {"number":"3","pad":"GND","label":"GND","at":[-76,48],"kind":"passive","required":true}
                        ]}));
                }
                let fields = edit.as_object_mut().unwrap();
                fields.remove("part");
                fields.remove("library_revision");
                edit["op"] = json!("place_component");
                placement_edits.push(edit);
            }
            "connect" => {
                let pins: Vec<_> = edit["pads"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|pad| match pad.as_str().unwrap() {
                        "J2.TX" => "J2.1",
                        "J2.RX" => "J2.2",
                        "J2.GND" => "J2.3",
                        other => other,
                    })
                    .collect();
                schematic_edits.push(json!({"op":"connect_pins","net":edit["net"],"pins":pins}));
            }
            op => panic!("unexpected fixture edit {op}"),
        }
    }
    schematic_edits.extend([
        json!({"op":"schematic_power_flag","net":"GND","enabled":true}),
        json!({"op":"schematic_power_flag","net":"VBUS","enabled":true}),
        json!({"op":"no_connect","pin":"U1.2","marked":true}),
        json!({"op":"generate_schematic"}),
    ]);
    let (created, _) = mcp.tool("apply", json!({"revision":0,"edits":schematic_edits}));
    assert_eq!(created["nets_missing_board_pads"]["count"], 7);
    let (unplaced, _) = mcp.tool("inspect", json!({"view":"schematic","revision":1}));
    let unplaced = report(&unplaced);
    check_usb_report(&unplaced, ["1", "2", "3"]);
    assert!(
        unplaced["symbols"]
            .as_array()
            .unwrap()
            .iter()
            .all(|symbol| symbol["placed"] == false)
    );
    assert_eq!(unplaced["pins"]["U1.2"]["no_connect"], true);
    let (svg, _) = mcp.tool("export", json!({"format":"schematic","revision":1}));
    let svg = read(&svg["svg"]);
    assert!(
        std::str::from_utf8(&svg)
            .unwrap()
            .contains("UART test &amp; debug")
    );
    svg_layout_and_connections(&svg, &unplaced);

    let (placed, _) = mcp.tool("apply", json!({"revision":1,"edits":placement_edits}));
    assert_eq!(placed, json!({"revision":2}));
    let (routed, _) = mcp.tool("apply", json!({"revision":2,"route":"route"}));
    assert_eq!(routed["unresolved"], json!([]));
    let (drc, _) = mcp.tool("inspect", json!({"revision":3}));
    assert_eq!(drc["issue_count"], 0);
    let (erc, _) = mcp.tool("inspect", json!({"revision":3,"view":"erc"}));
    assert_eq!(erc["issue_count"], 0);
    let (fab, _) = mcp.tool("export", json!({"revision":3,"format":"fab"}));
    assert_eq!(fab["check_status"], "pass");
    let authored_zip = read(&fab["zip"]);
    assert_eq!(
        zip_without_manifest(&old_zip),
        zip_without_manifest(&authored_zip)
    );
    let (placed_svg, _) = mcp.tool("export", json!({"format":"schematic","revision":3}));
    let placed_svg = read(&placed_svg["svg"]);
    assert!(
        !std::str::from_utf8(&placed_svg)
            .unwrap()
            .contains("class=\"placement-status\"")
    );
    let (placed_report, _) = mcp.tool("inspect", json!({"revision":3,"view":"schematic"}));
    svg_layout_and_connections(
        &placed_svg,
        &serde_json::from_slice(&read(&placed_report["report"])).unwrap(),
    );
    mcp.close();
    assert_eq!(
        cli(&["tx", authored.to_str().unwrap(), "status"])["revision"],
        3
    );
    [old_zip, generated_zip, authored_zip]
}

fn apply(engine: &Engine, revision: u64, edits: Value) -> Value {
    engine
        .call("apply", json!({"revision":revision,"edits":edits}))
        .unwrap()
}

#[test]
fn auto_layout_wires_short_links_and_keeps_manual_overrides_until_relayout() {
    let run = Run::new("visual-layout", false);
    let engine = Engine::new(run.root.join("led.etch"), None);
    let edits: Value = serde_json::from_str(include_str!("../fixtures/led.json")).unwrap();
    let long = "Z_INTENTIONALLY_LONG_NET_NAME_FOR_COLLISION_AND_VIEWBOX_TESTING";
    apply(&engine, 0, edits);
    let inspect = || report(&engine.call("inspect", json!({"view":"schematic"})).unwrap());
    let svg = || {
        read(
            &engine
                .call("export", json!({"format":"schematic"}))
                .unwrap()["svg"],
        )
    };
    let normal = svg();
    let parsed = Document::parse(std::str::from_utf8(&normal).unwrap()).unwrap();
    assert!(
        parsed
            .descendants()
            .any(|n| n.attribute("class") == Some("wire"))
    );
    apply(
        &engine,
        1,
        json!([
            {"op":"disconnect","net":"GND","pads":["D1.K","J1.GND"]},
            {"op":"connect","net":long,"pads":["D1.K","J1.GND"]}
        ]),
    );
    let auto = svg();
    let parsed = Document::parse(std::str::from_utf8(&auto).unwrap()).unwrap();
    assert!(
        parsed
            .descendants()
            .any(|n| n.attribute("class") == Some("net-label") && n.text() == Some(long))
    );
    assert_eq!(svg(), auto);
    assert_eq!(inspect()["layout_diagnostics"]["overlap_count"], 0);

    apply(
        &engine,
        2,
        json!([
            {"op":"move_symbol","id":"D1","at":[10,10],"rotation":90},
            {"op":"move_symbol","id":"R1","at":[10,10],"rotation":90},
            {"op":"move_label","pin":"D1.K","at":[900,600]},
            {"op":"move_label","pin":"J1.GND","at":[900,600]},
            {"op":"generate_schematic"}
        ]),
    );
    let manual = inspect();
    assert_eq!(manual["layout"]["D1"], json!({"at":[10,10],"rotation":90}));
    assert_eq!(manual["label_positions"]["D1.K"], json!([900, 600]));
    assert!(
        manual["layout_diagnostics"]["overlap_count"]
            .as_u64()
            .unwrap()
            > 0
    );
    let image = svg();
    let parsed = Document::parse(std::str::from_utf8(&image).unwrap()).unwrap();
    let root = parsed.root_element();
    let box_values: Vec<i32> = root
        .attribute("viewBox")
        .unwrap()
        .split_whitespace()
        .map(|n| n.parse().unwrap())
        .collect();
    assert!(box_values[0] + box_values[2] > 900 + (long.len() as i32 * 8));
    assert!(box_values[1] + box_values[3] > 600);
    let pcb = |revision| {
        etchline::project::with_project(&run.root.join("led.etch"), false, |project| {
            let board = project.board(revision)?;
            Ok((board.components.clone(), board.nets.clone()))
        })
        .unwrap()
    };
    apply(&engine, 3, json!([{"op":"relayout_schematic"}]));
    assert_eq!(inspect()["label_positions"], json!({}));
    assert_eq!(inspect()["layout_diagnostics"]["overlap_count"], 0);
    assert_eq!(pcb(3), pcb(4));
    assert_eq!(svg(), auto);
}

#[test]
fn dense_layout_packs_related_port_symbols_into_readable_rows() {
    let run = Run::new("dense-visual-layout", false);
    let engine = Engine::new(run.root.join("dense.etch"), None);
    let mut edits =
        vec![json!({"op":"add_component","id":"U1","part":"FT232RL","library_revision":1})];
    for i in 1..=4 {
        let port = format!("J{i}");
        edits.push(json!({"op":"add_component","id":port,"part":"USB-CABLE","library_revision":1}));
        for (pin, row) in [("DM", 0), ("DP", 1)] {
            let index = 2 * i + row;
            let resistor = format!("R{index}");
            edits.push(
                json!({"op":"add_component","id":resistor,"part":"R-0805","library_revision":1}),
            );
            edits.push(json!({"op":"connect","net":format!("SIG{index}"),
                "pads":[format!("U1.{index}"),format!("{port}.{pin}"),format!("{resistor}.1")]}));
        }
    }
    apply(&engine, 0, json!(edits));
    let result = report(&engine.call("inspect", json!({"view":"schematic"})).unwrap());
    assert_eq!(result["layout_diagnostics"]["overlap_count"], 0);
    for i in 1..=4 {
        let port = &result["layout"][format!("J{i}")]["at"];
        for row in 0..=1 {
            let resistor = &result["layout"][format!("R{}", 2 * i + row)]["at"];
            let distance: i64 = (0..2)
                .map(|axis| (port[axis].as_i64().unwrap() - resistor[axis].as_i64().unwrap()).abs())
                .sum();
            assert!(distance < 350, "R near its corresponding port");
        }
    }
    let file = engine
        .call("export", json!({"format":"schematic"}))
        .unwrap();
    let svg = std::fs::read_to_string(file["svg"].as_str().unwrap()).unwrap();
    let doc = Document::parse(&svg).unwrap();
    let bounds: Vec<i32> = doc
        .root_element()
        .attribute("viewBox")
        .unwrap()
        .split_whitespace()
        .map(|item| item.parse().unwrap())
        .collect();
    assert!(bounds[2] >= bounds[3], "wide layout: {bounds:?}");
}

#[test]
fn schematic_revisions_and_electrical_errors() {
    let run = Run::new("erc", false);
    let file = run.root.join("erc.etch");
    let engine = Engine::new(&file, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"add_component","id":"C1","part":"C-0805","library_revision":1},
            {"op":"define_symbol","id":"C1","name":"Custom cap","pins":[
                {"number":"A","pad":"1","label":"A","at":[-100,0],"kind":"output","required":true},
                {"number":"B","pad":"2","label":"B","at":[100,0],"kind":"output"},
                {"number":"C","pad":"2","label":"C","at":[100,25]},
                {"number":"D","label":"D","at":[100,50]},
                {"number":"E","pad":"absent","label":"E","at":[100,75]}
            ]},
            {"op":"no_connect","pin":"C1.A","marked":true},
            {"op":"generate_schematic"}
        ]),
    );
    let inspect = |revision| {
        report(
            &engine
                .call("inspect", json!({"revision":revision,"view":"schematic"}))
                .unwrap(),
        )
    };
    let issues = inspect(1)["issues"].as_array().unwrap().clone();
    let count = |code: &str| issues.iter().filter(|issue| issue["code"] == code).count();
    assert_eq!(count("invalid_pin_mapping"), 4);
    assert_eq!(count("duplicate_pad_mapping"), 1);
    assert_eq!(count("dangling_required_pin"), 0);
    assert!(
        engine
            .call(
                "apply",
                json!({"revision":1,"edits":[
                    {"op":"connect_pins","net":"NET","pins":["C1.B"]}
                ]})
            )
            .unwrap_err()
            .to_string()
            .contains("no unique")
    );
    engine
        .call(
            "tx",
            json!({"action":"checkpoint","revision":1,"name":"drawing"}),
        )
        .unwrap();
    apply(
        &engine,
        1,
        json!([
            {"op":"define_symbol","id":"C1","name":"Two outputs","pins":[
                {"number":"A","pad":"1","label":"A","at":[-100,0],"kind":"output","required":true},
                {"number":"B","pad":"2","label":"B","at":[100,0],"kind":"output"}
            ]},
            {"op":"footprint","id":"EXTRA","revision":1,"description":"Test footprint","source":"Test",
              "pads":{"P":{"at":[0,0],"diameter":1}}},
            {"op":"add_component","id":"J1","part":"EXTRA","library_revision":1},
            {"op":"connect_pins","net":"OUT","pins":["C1.A","C1.B","J1.P"]},
            {"op":"move_symbol","id":"C1","at":[-300,480],"rotation":90},
            {"op":"move_label","pin":"C1.A","at":[-450,325]},
            {"op":"generate_schematic"}
        ]),
    );
    let second = inspect(2);
    assert_eq!(
        second["layout"]["C1"],
        json!({"at":[-300,480],"rotation":90})
    );
    assert_eq!(second["label_positions"]["C1.A"], json!([-450, 325]));
    assert_eq!(second["pins"]["C1.A"]["no_connect"], true);
    assert_eq!(second["coverage"]["missing_pin_types"], json!(["J1.P"]));
    for code in [
        "connected_no_connect",
        "multiple_outputs",
        "pin_direction_conflict",
    ] {
        assert!(
            second["issues"]
                .as_array()
                .unwrap()
                .iter()
                .any(|issue| issue["code"] == code)
        );
    }
    let cli = Command::new(BIN)
        .args(["inspect", file.to_str().unwrap(), "2", "--erc"])
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli_reply: Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert!(
        report(&cli_reply)["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| {
                issue["code"] == "pin_direction_conflict"
                    && issue["net"] == "OUT"
                    && issue["pins"] == json!(["C1.A", "C1.B"])
                    && issue["directions"] == json!(["output", "output"])
            })
    );
    let svg = read(
        &engine
            .call("export", json!({"format":"schematic"}))
            .unwrap()["svg"],
    );
    let doc = Document::parse(std::str::from_utf8(&svg).unwrap()).unwrap();
    assert!(
        doc.descendants()
            .any(|node| node.text() == Some("EXTRA (generic)"))
    );
    let moved = doc
        .descendants()
        .find(|node| {
            node.attribute("class") == Some("net-label")
                && node.parent().unwrap().attribute("data-pin") == Some("C1.A")
        })
        .unwrap();
    assert_eq!(
        (moved.attribute("x"), moved.attribute("y")),
        (Some("-450"), Some("325"))
    );
    assert!(
        doc.descendants()
            .any(|node| node.attribute("transform").is_some())
    );

    let saved = fs::read(&file).unwrap();
    let stale = engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"move_symbol","id":"C1","at":[0,0]}
            ]}),
        )
        .unwrap_err();
    assert!(stale.to_string().contains("stale_revision"));
    assert_eq!(saved, fs::read(&file).unwrap());
    let conflict = engine
        .call(
            "apply",
            json!({"revision":2,"edits":[
                {"op":"connect_pins","net":"OTHER","pins":["C1.A"]}
            ]}),
        )
        .unwrap_err();
    assert!(conflict.to_string().contains("already assigned"));
    assert_eq!(saved, fs::read(&file).unwrap());
    engine
        .call("tx", json!({"action":"undo","revision":2}))
        .unwrap();
    let undone = inspect(3);
    assert_eq!(undone["layout"], inspect(1)["layout"]);
    assert_eq!(undone["issues"], inspect(1)["issues"]);
    engine
        .call(
            "tx",
            json!({"action":"restore","revision":3,"name":"drawing"}),
        )
        .unwrap();
    apply(
        &engine,
        4,
        json!([{"op":"no_connect","pin":"C1.A","marked":false}]),
    );
    assert!(
        inspect(5)["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "dangling_required_pin")
    );

    // Simulate an inconsistent native file to verify the diagnostic even though
    // the regular edit path rejects assigning a pad to two nets atomically.
    with_project(&file, true, |p| {
        p.apply(5, |board| {
            board.nets.insert("A".into(), ["C1.1".into()].into());
            board.nets.insert("B".into(), ["C1.1".into()].into());
            Ok(())
        })
    })
    .unwrap();
    assert!(
        inspect(6)["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "conflicting_pin_assignments")
    );
    apply(
        &engine,
        6,
        json!([{"op":"define_symbol","id":"C1","name":"Partial symbol","pins":[
            {"number":"A","pad":"1","label":"A","at":[-100,0],"kind":"output","required":true}
        ]}]),
    );
    assert!(
        inspect(7)["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "unmapped_pad" && issue["endpoint"] == "C1.2")
    );
}

#[test]
fn erc_reports_floating_inputs_but_respects_no_connect_and_net_membership() {
    let run = Run::new("floating-input", false);
    let engine = Engine::new(run.root.join("floating.etch"), None);
    apply(
        &engine,
        0,
        json!([
            {"op":"add_component","id":"U1","part":"C-0805","library_revision":1},
            {"op":"define_symbol","id":"U1","name":"Input test","pins":[
                {"number":"IN","pad":"1","label":"IN","at":[100,0],"kind":"input","required":true}
            ]},
            {"op":"generate_schematic"}
        ]),
    );
    let inspect = |revision| {
        report(
            &engine
                .call("inspect", json!({"revision":revision,"view":"erc"}))
                .unwrap(),
        )
    };
    let has_floating = |report: &Value| {
        report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "floating_input" && issue["endpoint"] == "U1.IN")
    };
    assert!(has_floating(&inspect(1)));
    apply(
        &engine,
        1,
        json!([{"op":"no_connect","pin":"U1.IN","marked":true}]),
    );
    assert!(!has_floating(&inspect(2)));
    apply(
        &engine,
        2,
        json!([
            {"op":"no_connect","pin":"U1.IN","marked":false},
            {"op":"add_component","id":"R1","part":"R-0805","library_revision":1},
            {"op":"connect_pins","net":"SIGNAL","pins":["U1.IN","R1.1"]}
        ]),
    );
    assert!(!has_floating(&inspect(3)));
}

#[test]
fn revisioned_schematic_sheet_ownership_is_validated_and_cli_visible() {
    let run = Run::new("sheet-organization", false);
    let project = run.root.join("sheets.etch");
    let edits = run.root.join("sheets.json");
    fs::write(
        &edits,
        json!([
            {"op":"add_component","id":"U1","part":"C-0805","library_revision":1},
            {"op":"add_component","id":"C2","part":"C-0805","library_revision":1},
            {"op":"add_schematic_sheet","id":"power","name":"Power"},
            {"op":"assign_symbol_sheet","id":"U1","sheet":"power"}
        ])
        .to_string(),
    )
    .unwrap();
    let output = Command::new(BIN)
        .args([
            "apply",
            project.to_str().unwrap(),
            "0",
            edits.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let engine = Engine::new(&project, None);
    let sheet_report = report(
        &engine
            .call("inspect", json!({"revision":1,"view":"schematic"}))
            .unwrap(),
    );
    assert_eq!(sheet_report["sheets"]["saved"]["power"], "Power");
    assert_eq!(sheet_report["sheets"]["symbol_ownership"]["U1"], "power");
    assert_eq!(
        sheet_report["symbols"]
            .as_array()
            .unwrap()
            .iter()
            .map(|symbol| symbol["reference"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["C2"]
    );

    let inspect = Command::new(BIN)
        .args([
            "inspect",
            project.to_str().unwrap(),
            "1",
            "--schematic",
            "--sheet",
            "power",
        ])
        .output()
        .unwrap();
    assert!(
        inspect.status.success(),
        "{}",
        String::from_utf8_lossy(&inspect.stderr)
    );
    let inspect: Value = serde_json::from_slice(&inspect.stdout).unwrap();
    let selected = report(&inspect);
    assert_eq!(selected["selected_sheet"], "power");
    assert_eq!(selected["symbols"].as_array().unwrap().len(), 1);
    assert_eq!(selected["symbols"][0]["reference"], "U1");

    let export = Command::new(BIN)
        .args([
            "export",
            project.to_str().unwrap(),
            "1",
            "--schematic",
            "--sheet",
            "power",
        ])
        .output()
        .unwrap();
    assert!(
        export.status.success(),
        "{}",
        String::from_utf8_lossy(&export.stderr)
    );
    let export: Value = serde_json::from_slice(&export.stdout).unwrap();
    let svg = fs::read_to_string(export["svg"].as_str().unwrap()).unwrap();
    assert!(svg.contains("U1"));
    assert!(!svg.contains("C2"));

    let before = fs::read(&project).unwrap();
    for edit in [
        json!({"op":"add_schematic_sheet","id":"power","name":"Other"}),
        json!({"op":"delete_schematic_sheet","id":"power"}),
    ] {
        assert!(
            engine
                .call("apply", json!({"revision":1,"edits":[edit]}))
                .is_err()
        );
        assert_eq!(fs::read(&project).unwrap(), before);
    }
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"assign_symbol_sheet","id":"U1","sheet":"root"},
                {"op":"rename_schematic_sheet","id":"power","name":"Supply"}
            ]}),
        )
        .unwrap();
    let mut session = mcp::Session::spawn(BIN, &project, &run.root.join("mcp"), None);
    let (mcp_sheet, _) = session.tool(
        "inspect",
        json!({"revision":1,"view":"schematic","sheet":"power"}),
    );
    let mcp_sheet = report(&mcp_sheet);
    assert_eq!(mcp_sheet["selected_sheet"], "power");
    assert_eq!(mcp_sheet["symbols"].as_array().unwrap().len(), 1);
    session.tool(
        "apply",
        json!({"revision":2,"edits":[{"op":"delete_schematic_sheet","id":"power"}]}),
    );
    session.close();
    let final_report = report(
        &engine
            .call("inspect", json!({"revision":3,"view":"schematic"}))
            .unwrap(),
    );
    assert_eq!(final_report["sheets"]["saved"], json!({}));
    assert_eq!(final_report["sheets"]["symbol_ownership"], json!({}));
}

#[test]
fn sheet_ports_report_net_and_direction_mismatches() {
    let run = Run::new("sheet-ports", false);
    let project = run.root.join("ports.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"add_component","id":"C1","part":"C-0805","library_revision":1},
            {"op":"add_component","id":"C2","part":"C-0805","library_revision":1},
            {"op":"connect_pins","net":"VBUS","pins":["C1.1","C1.2"]},
            {"op":"connect_pins","net":"GND","pins":["C2.1","C2.2"]},
            {"op":"track","id":"vbus-route","net":"VBUS","side":"top","from":[5,5],"to":[8,5],"width":0.25},
            {"op":"track","id":"gnd-route","net":"GND","side":"top","from":[5,8],"to":[8,8],"width":0.25},
            {"op":"add_schematic_sheet","id":"power","name":"Power"},
            {"op":"add_schematic_sheet","id":"regulator","name":"Regulator"},
            {"op":"set_schematic_sheet_parent","id":"regulator","parent":"power"},
            {"op":"schematic_port","sheet":"root","name":"SUPPLY","net":"VBUS","direction":"output"},
            {"op":"schematic_port","sheet":"power","name":"SUPPLY","net":"VBUS","direction":"input"},
            {"op":"schematic_port","sheet":"regulator","name":"SUPPLY","net":"VBUS","direction":"output"}
        ]),
    );
    let inspect = |revision| {
        report(
            &engine
                .call("inspect", json!({"revision":revision,"view":"erc"}))
                .unwrap(),
        )
    };
    let codes = |value: &Value| {
        value["issues"]
            .as_array()
            .unwrap()
            .iter()
            .map(|issue| issue["code"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert!(
        !codes(&inspect(1))
            .iter()
            .any(|code| code == "sheet_port_net_mismatch")
    );
    assert!(
        !codes(&inspect(1))
            .iter()
            .any(|code| code == "sheet_port_direction_mismatch")
    );
    let root_export = engine
        .call(
            "export",
            json!({"revision":1,"format":"schematic","sheet":"root"}),
        )
        .unwrap();
    let root_svg = fs::read_to_string(root_export["svg"].as_str().unwrap()).unwrap();
    assert!(root_svg.contains("SUPPLY"));
    assert!(root_svg.contains("VBUS"));
    assert!(root_svg.contains("output"));
    let child_export = engine
        .call(
            "export",
            json!({"revision":1,"format":"schematic","sheet":"power"}),
        )
        .unwrap();
    let child_svg = fs::read_to_string(child_export["svg"].as_str().unwrap()).unwrap();
    assert!(child_svg.contains("SUPPLY"));
    assert!(child_svg.contains("input"));

    apply(
        &engine,
        1,
        json!([
            {"op":"schematic_port","sheet":"power","name":"SUPPLY","net":"GND","direction":"input"},
        ]),
    );
    let all = inspect(2);
    let historical = inspect(1);
    assert_eq!(historical["net_groups"]["VBUS"], json!(["C1.1", "C1.2"]));
    assert_eq!(all["net_groups"]["VBUS"], json!(["C1.1", "C1.2"]));
    assert_eq!(all["net_groups"]["GND"], json!(["C2.1", "C2.2"]));
    assert!(
        codes(&all)
            .iter()
            .any(|code| code == "sheet_port_net_mismatch")
    );
    let selected = report(
        &engine
            .call(
                "inspect",
                json!({"revision":2,"view":"erc","sheet":"power"}),
            )
            .unwrap(),
    );
    assert!(
        codes(&selected)
            .iter()
            .any(|code| code == "sheet_port_net_mismatch")
    );

    apply(
        &engine,
        2,
        json!([{"op":"schematic_port","sheet":"power","name":"SUPPLY","net":"GND","direction":"output"}]),
    );
    assert!(
        codes(&inspect(3))
            .iter()
            .any(|code| code == "sheet_port_direction_mismatch")
    );
    apply(
        &engine,
        3,
        json!([
            {"op":"delete_schematic_port","sheet":"regulator","name":"SUPPLY"},
            {"op":"delete_schematic_sheet","id":"regulator"},
            {"op":"delete_schematic_port","sheet":"root","name":"SUPPLY"}
        ]),
    );
    assert!(
        codes(&inspect(4))
            .iter()
            .any(|code| code == "missing_parent_port")
    );
    let before = fs::read(&project).unwrap();
    let error = engine
        .call(
            "apply",
            json!({"revision":4,"edits":[{"op":"delete_schematic_sheet","id":"power"}]}),
        )
        .unwrap_err();
    assert!(error.to_string().contains("still has declared ports"));
    assert_eq!(fs::read(&project).unwrap(), before);
    assert!(engine
        .call("apply", json!({"revision":4,"edits":[{"op":"schematic_port","sheet":"unknown","name":"SUPPLY","net":"VBUS","direction":"input"}]}))
        .is_err());
    assert_eq!(fs::read(&project).unwrap(), before);
    assert!(engine
        .call("apply", json!({"revision":4,"edits":[{"op":"disconnect_pins","net":"GND","pins":["C2.1","C2.2"]}]}))
        .is_err());
    assert_eq!(fs::read(&project).unwrap(), before);
}

#[test]
fn explicit_nested_port_bindings_resolve_across_engine_cli_and_mcp() {
    let run = Run::new("resolved-port-bindings", false);
    let source = run.root.join("source.etch");
    let engine = Engine::new(&source, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"outline","min":[1,1],"max":[20,15]},
            {"op":"add_component","id":"C1","part":"C-0805","library_revision":1},
            {"op":"add_component","id":"C2","part":"C-0805","library_revision":1},
            {"op":"connect_pins","net":"VBUS","pins":["C1.1","C1.2"]},
            {"op":"connect_pins","net":"GND","pins":["C2.1","C2.2"]},
            {"op":"track","id":"vbus-route","net":"VBUS","side":"top","from":[5,5],"to":[8,5],"width":0.25},
            {"op":"track","id":"gnd-route","net":"GND","side":"top","from":[5,8],"to":[8,8],"width":0.25},
            {"op":"add_schematic_sheet","id":"power","name":"Power"},
            {"op":"add_schematic_sheet","id":"regulator","name":"Regulator"},
            {"op":"set_schematic_sheet_parent","id":"regulator","parent":"power"},
            {"op":"schematic_port","sheet":"root","name":"SUPPLY","net":"VBUS","direction":"output"},
            {"op":"schematic_port","sheet":"power","name":"SUPPLY","net":"VBUS","direction":"input"},
            {"op":"schematic_port","sheet":"regulator","name":"SUPPLY","net":"VBUS","direction":"output"}
        ]),
    );
    let legacy = fs::read(&source).unwrap();
    let cli_project = run.root.join("cli.etch");
    let mcp_project = run.root.join("mcp.etch");
    fs::write(&cli_project, &legacy).unwrap();
    fs::write(&mcp_project, &legacy).unwrap();
    let edits = json!([
        {"op":"schematic_port","sheet":"power","name":"SUPPLY","net":"GND","direction":"input"},
        {"op":"bind_schematic_port","child_sheet":"power","port_name":"SUPPLY"},
        {"op":"bind_schematic_port","child_sheet":"regulator","port_name":"SUPPLY"}
    ]);
    let engine_apply = engine
        .call("apply", json!({"revision":1,"edits":edits}))
        .unwrap();
    let batch = run.root.join("bind.json");
    fs::write(&batch, serde_json::to_vec(&edits).unwrap()).unwrap();
    let cli = Command::new(BIN)
        .args([
            "apply",
            cli_project.to_str().unwrap(),
            "1",
            batch.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli_apply: Value = serde_json::from_slice(&cli.stdout).unwrap();
    let mut mcp = mcp::Session::spawn(BIN, &mcp_project, &run.root.join("mcp-artifacts"), None);
    let mcp_apply = mcp.tool("apply", json!({"revision":1,"edits":edits})).0;
    assert_eq!(engine_apply["revision"], 2);
    assert_eq!(cli_apply["revision"], engine_apply["revision"]);
    assert_eq!(mcp_apply["revision"], engine_apply["revision"]);

    let expected = report(
        &engine
            .call("inspect", json!({"revision":2,"view":"erc"}))
            .unwrap(),
    );
    assert_eq!(
        expected["net_groups"]["GND"],
        json!(["C1.1", "C1.2", "C2.1", "C2.2"])
    );
    let nests = report(
        &engine
            .call("inspect", json!({"revision":2,"view":"ratsnest"}))
            .unwrap(),
    );
    assert_eq!(
        nests["nets"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        ["GND"]
    );
    engine
        .call(
            "apply",
            json!({"revision":2,"edits":[
                {"op":"clear_route","net":"VBUS"},
                {"op":"clear_route","net":"GND"}
            ]}),
        )
        .unwrap();
    let kicad = engine
        .call("export", json!({"revision":3,"format":"kicad_pcb"}))
        .unwrap();
    let kicad_text = fs::read_to_string(kicad["kicad_pcb"].as_str().unwrap()).unwrap();
    assert!(!kicad_text.contains("\"VBUS\""));
    assert!(kicad_text.contains("(net 1 \"GND\")"));
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&source).unwrap()).unwrap()["format"],
        7
    );
    let cli_inspect = Command::new(BIN)
        .args(["inspect", cli_project.to_str().unwrap(), "2", "--erc"])
        .output()
        .unwrap();
    assert!(
        cli_inspect.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_inspect.stderr)
    );
    let cli_report = report(&serde_json::from_slice::<Value>(&cli_inspect.stdout).unwrap());
    let mcp_report = report(&mcp.tool("inspect", json!({"revision":2,"view":"erc"})).0);
    assert_eq!(cli_report["net_groups"], expected["net_groups"]);
    assert_eq!(mcp_report["net_groups"], expected["net_groups"]);
    let rules = report(&engine.call("inspect", json!({"revision":2})).unwrap());
    assert!(
        rules["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "stale_route")
    );

    let invalid = json!([{"op":"bind_schematic_port","child_sheet":"power","port_name":"MISSING"}]);
    let bad_batch = run.root.join("bad-bind.json");
    fs::write(&bad_batch, serde_json::to_vec(&invalid).unwrap()).unwrap();
    let before_cli = fs::read(&cli_project).unwrap();
    let bad_cli = Command::new(BIN)
        .args([
            "apply",
            cli_project.to_str().unwrap(),
            "2",
            bad_batch.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!bad_cli.status.success());
    assert_eq!(fs::read(&cli_project).unwrap(), before_cli);
    let before_mcp = fs::read(&mcp_project).unwrap();
    let (mcp_error, _, _) = mcp.exchange(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":2,"edits":invalid}}),
    );
    assert_eq!(mcp_error["isError"], true);
    assert_eq!(fs::read(&mcp_project).unwrap(), before_mcp);
    assert_eq!(
        engine
            .call("tx", json!({"action":"undo","revision":3}))
            .unwrap()["revision"],
        4
    );
    assert_eq!(
        report(
            &engine
                .call("inspect", json!({"revision":4,"view":"erc"}))
                .unwrap()
        )["net_groups"]["GND"],
        json!(["C1.1", "C1.2", "C2.1", "C2.2"])
    );
    engine
        .call("tx", json!({"action":"undo","revision":4}))
        .unwrap();
    let undone = report(
        &engine
            .call("inspect", json!({"revision":5,"view":"erc"}))
            .unwrap(),
    );
    assert_eq!(undone["net_groups"]["VBUS"], json!(["C1.1", "C1.2"]));
    assert_eq!(undone["net_groups"]["GND"], json!(["C2.1", "C2.2"]));
    mcp.close();
}

#[test]
fn binding_conflicting_net_rules_rolls_back_atomically() {
    let run = Run::new("binding-rule-conflict", false);
    let project = run.root.join("conflict.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"add_component","id":"C1","part":"C-0805","library_revision":1},
            {"op":"connect_pins","net":"A","pins":["C1.1"]},
            {"op":"connect_pins","net":"B","pins":["C1.2"]},
            {"op":"net_class","name":"class-a","revision":1,"trace_width":0.25,"clearance":0.2,"via_land":0.8,"via_drill":0.4},
            {"op":"net_class","name":"class-b","revision":1,"trace_width":0.3,"clearance":0.25,"via_land":0.9,"via_drill":0.45},
            {"op":"assign_net_class","net":"A","class":"class-a"},
            {"op":"assign_net_class","net":"B","class":"class-b"},
            {"op":"add_schematic_sheet","id":"child","name":"Child"},
            {"op":"schematic_port","sheet":"root","name":"P","net":"A","direction":"output"},
            {"op":"schematic_port","sheet":"child","name":"P","net":"B","direction":"input"}
        ]),
    );
    let before = fs::read(&project).unwrap();
    let error = engine
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"bind_schematic_port","child_sheet":"child","port_name":"P"}]}),
        )
        .unwrap_err();
    assert!(error.to_string().contains("conflicting net classes"));
    assert_eq!(fs::read(&project).unwrap(), before);
}

#[test]
fn schematic_sheet_hierarchy_rejects_cycles_and_parent_removal() {
    let run = Run::new("sheet-hierarchy", false);
    let project = run.root.join("hierarchy.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"add_schematic_sheet","id":"power","name":"Power"},
            {"op":"add_schematic_sheet","id":"regulator","name":"Regulator"},
            {"op":"set_schematic_sheet_parent","id":"regulator","parent":"power"}
        ]),
    );
    let hierarchy_report = report(
        &engine
            .call("inspect", json!({"revision":1,"view":"schematic"}))
            .unwrap(),
    );
    assert_eq!(hierarchy_report["sheets"]["parents"]["regulator"], "power");

    let before = fs::read(&project).unwrap();
    for edit in [
        json!({"op":"set_schematic_sheet_parent","id":"power","parent":"regulator"}),
        json!({"op":"delete_schematic_sheet","id":"power"}),
        json!({"op":"set_schematic_sheet_parent","id":"regulator","parent":"missing"}),
    ] {
        assert!(
            engine
                .call("apply", json!({"revision":1,"edits":[edit]}))
                .is_err()
        );
        assert_eq!(fs::read(&project).unwrap(), before);
    }
    apply(
        &engine,
        1,
        json!([
            {"op":"set_schematic_sheet_parent","id":"regulator","parent":"root"},
            {"op":"delete_schematic_sheet","id":"power"}
        ]),
    );
    assert_eq!(
        report(
            &engine
                .call("inspect", json!({"revision":2,"view":"schematic"}))
                .unwrap()
        )["sheets"]["saved"],
        json!({"regulator":"Regulator"})
    );
}

#[test]
fn cli_can_create_and_inspect_nested_schematic_sheets() {
    let run = Run::new("sheet-hierarchy-cli", false);
    let project = run.root.join("cli-hierarchy.etch");
    let edits = run.root.join("hierarchy.json");
    fs::write(
        &edits,
        json!([
            {"op":"add_schematic_sheet","id":"power","name":"Power"},
            {"op":"add_schematic_sheet","id":"regulator","name":"Regulator"},
            {"op":"set_schematic_sheet_parent","id":"regulator","parent":"power"}
        ])
        .to_string(),
    )
    .unwrap();
    let applied = Command::new(BIN)
        .args([
            "apply",
            project.to_str().unwrap(),
            "0",
            edits.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        applied.status.success(),
        "{}",
        String::from_utf8_lossy(&applied.stderr)
    );
    let inspected = Command::new(BIN)
        .args([
            "inspect",
            project.to_str().unwrap(),
            "1",
            "--schematic",
            "--sheet",
            "regulator",
        ])
        .output()
        .unwrap();
    assert!(
        inspected.status.success(),
        "{}",
        String::from_utf8_lossy(&inspected.stderr)
    );
    let reply: Value = serde_json::from_slice(&inspected.stdout).unwrap();
    let inspect = report(&reply);
    assert_eq!(inspect["selected_sheet"], "regulator");
    assert_eq!(inspect["sheets"]["parents"]["regulator"], "power");
}

#[test]
fn schematic_reports_power_output_conflicts_with_logic_outputs() {
    let run = Run::new("mixed-driver-erc", false);
    let project = run.root.join("mixed-driver.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"footprint","id":"ERC-TEST","revision":1,"description":"ERC test","source":"test",
              "pads":{"1":{"at":[0,0],"diameter":1},"2":{"at":[2,0],"diameter":1}}},
            {"op":"add_component","id":"U1","part":"ERC-TEST","library_revision":1},
            {"op":"define_symbol","id":"U1","name":"Mixed drivers","pins":[
                {"number":"1","pad":"1","label":"OUT","at":[-80,0],"kind":"output"},
                {"number":"2","pad":"2","label":"PWR_OUT","at":[80,0],"kind":"power_out"}
            ]},
            {"op":"connect_pins","net":"DRIVEN","pins":["U1.1","U1.2"]}
        ]),
    );

    let reply = engine
        .call("inspect", json!({"revision":1,"view":"erc"}))
        .unwrap();
    let issues = report(&reply)["issues"].as_array().unwrap().clone();
    assert!(issues.iter().any(|issue| {
        issue["code"] == "pin_direction_conflict"
            && issue["net"] == "DRIVEN"
            && issue["pins"] == json!(["U1.1", "U1.2"])
            && issue["directions"] == json!(["output", "power_out"])
    }));
}

#[test]
fn power_flags_and_power_outputs_resolve_power_input_erc() {
    let run = Run::new("power-erc", false);
    let project = run.root.join("power.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"add_component","id":"C1","part":"C-0805","library_revision":1},
            {"op":"connect_pins","net":"VCC","pins":["C1.1","C1.2"]},
            {"op":"define_symbol","id":"C1","name":"Load","pins":[
                {"number":"1","pad":"1","label":"VCC","at":[-80,0],"kind":"power_in","required":true},
                {"number":"2","pad":"2","label":"GND","at":[-80,24],"kind":"passive","required":true}
            ]}
        ]),
    );
    let has_unpowered = |revision| {
        report(
            &engine
                .call("inspect", json!({"revision":revision,"view":"erc"}))
                .unwrap(),
        )["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "unpowered_power_input" && issue["net"] == "VCC")
    };
    assert!(has_unpowered(1));

    let edits = run.root.join("power-flag.json");
    fs::write(
        &edits,
        json!([{"op":"schematic_power_flag","net":"VCC","enabled":true}]).to_string(),
    )
    .unwrap();
    let output = Command::new(BIN)
        .args([
            "apply",
            project.to_str().unwrap(),
            "1",
            edits.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!has_unpowered(2));

    let mut session = mcp::Session::spawn(BIN, &project, &run.root.join("mcp"), None);
    session.tool(
        "apply",
        json!({"revision":2,"edits":[{"op":"schematic_power_flag","net":"VCC","enabled":false}]}),
    );
    let (reply, _) = session.tool("inspect", json!({"revision":3,"view":"erc"}));
    assert!(
        report(&reply)["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| { issue["code"] == "unpowered_power_input" && issue["net"] == "VCC" })
    );
    session.close();
    let before = fs::read(&project).unwrap();
    assert!(engine
        .call("apply", json!({"revision":3,"edits":[{"op":"schematic_power_flag","net":"MISSING","enabled":true}]}))
        .is_err());
    assert_eq!(fs::read(&project).unwrap(), before);
}

#[test]
fn changed_assignments_require_route_resolution() {
    let run = Run::new("stale", false);
    let file = run.root.join("stale.etch");
    let engine = Engine::new(&file, None);
    apply(&engine, 0, json!(fixture()));
    assert_eq!(
        engine
            .call("apply", json!({"revision":1,"route":"route"}))
            .unwrap()["unresolved"],
        json!([])
    );
    let removed = apply(
        &engine,
        2,
        json!([
            {"op":"disconnect_pins","net":"TXD","pins":["J2.TX","U1.1"]},
            {"op":"connect_pins","net":"TX_RENAMED","pins":["J2.TX","U1.1"]}
        ]),
    );
    assert_eq!(removed["stale_nets"]["nets"], json!(["TXD"]));
    with_project(&file, false, |project| {
        assert_eq!(project.board(2)?.tracks, project.board(3)?.tracks);
        assert_eq!(project.board(2)?.vias, project.board(3)?.vias);
        assert!(!project.board(3)?.nets.contains_key("TXD"));
        Ok(())
    })
    .unwrap();
    let schematic = report(
        &engine
            .call("inspect", json!({"revision":3,"view":"schematic"}))
            .unwrap(),
    );
    assert_eq!(schematic["pins"]["U1.1"]["nets"], json!(["TX_RENAMED"]));
    let draft = engine
        .call("export", json!({"revision":3,"format":"fab"}))
        .unwrap();
    assert_eq!(draft["check_status"], "fail");
    let drc = report(&engine.call("inspect", json!({"revision":3})).unwrap());
    assert!(
        drc["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "stale_route" && issue["net"] == "TXD")
    );
    assert_eq!(
        engine
            .call("apply", json!({"revision":3,"route":"route TXD"}))
            .unwrap()["unresolved"],
        json!([{"net":"TXD","reason":"stale_route"}])
    );
    let cleared = engine
        .call(
            "apply",
            json!({"revision":4,"edits":[{"op":"clear_route","net":"TXD"}],
        "route":"route TX_RENAMED"}),
        )
        .unwrap();
    assert_eq!(cleared["unresolved"], json!([]));
    assert!(cleared.get("stale_nets").is_none(), "{cleared}");
    assert_eq!(
        engine
            .call("export", json!({"revision":5,"format":"fab"}))
            .unwrap()["check_status"],
        "pass"
    );

    apply(
        &engine,
        5,
        json!([
            {"op":"add_component","id":"R4","part":"R-0805","library_revision":1},
            {"op":"connect_pins","net":"TX_RENAMED","pins":["R4.1"]}
        ]),
    );
    let drc = report(&engine.call("inspect", json!({"revision":6})).unwrap());
    for code in ["missing_board_pad", "unplaced_component", "stale_route"] {
        assert!(
            drc["issues"]
                .as_array()
                .unwrap()
                .iter()
                .any(|issue| issue["code"] == code)
        );
    }
}

#[test]
fn nested_bindings_preserve_each_local_net_and_ignore_unbound_sibling_ports() {
    let run = Run::new("nested-ports-with-sibling", false);
    let project = run.root.join("local-names.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"add_component","id":"C1","part":"C-0805","library_revision":1},
            {"op":"add_component","id":"C2","part":"C-0805","library_revision":1},
            {"op":"add_component","id":"C3","part":"C-0805","library_revision":1},
            {"op":"add_component","id":"C4","part":"C-0805","library_revision":1},
            {"op":"connect_pins","net":"ROOT_SUPPLY","pins":["C1.1"]},
            {"op":"connect_pins","net":"CHILD_SUPPLY","pins":["C2.1"]},
            {"op":"connect_pins","net":"LEAF_SUPPLY","pins":["C3.1"]},
            {"op":"connect_pins","net":"ISOLATED_SUPPLY","pins":["C4.1"]},
            {"op":"add_schematic_sheet","id":"power","name":"Power"},
            {"op":"add_schematic_sheet","id":"leaf","name":"Leaf"},
            {"op":"add_schematic_sheet","id":"leaf2","name":"Leaf 2"},
            {"op":"set_schematic_sheet_parent","id":"leaf","parent":"power"},
            {"op":"set_schematic_sheet_parent","id":"leaf2","parent":"power"},
            {"op":"schematic_port","sheet":"root","name":"SUPPLY","net":"ROOT_SUPPLY","direction":"bidirectional"},
            {"op":"schematic_port","sheet":"power","name":"SUPPLY","net":"CHILD_SUPPLY","direction":"bidirectional"},
            {"op":"schematic_port","sheet":"leaf","name":"SUPPLY","net":"LEAF_SUPPLY","direction":"bidirectional"},
            {"op":"schematic_port","sheet":"leaf2","name":"SUPPLY","net":"ISOLATED_SUPPLY","direction":"bidirectional"},
            {"op":"bind_schematic_port","child_sheet":"power","port_name":"SUPPLY"},
            {"op":"bind_schematic_port","child_sheet":"leaf","port_name":"SUPPLY"}
        ]),
    );
    let saved: etchline::project::Project =
        serde_json::from_slice(&fs::read(&project).unwrap()).unwrap();
    let board = saved.board(1).unwrap();
    let ports = serde_json::to_value(&board.schematic).unwrap();
    for (sheet, net) in [
        ("root", "ROOT_SUPPLY"),
        ("power", "CHILD_SUPPLY"),
        ("leaf", "LEAF_SUPPLY"),
        ("leaf2", "ISOLATED_SUPPLY"),
    ] {
        assert_eq!(ports["ports"][sheet]["SUPPLY"]["net"], net);
    }
    assert_eq!(board.nets.len(), 4);
    let data = report(
        &engine
            .call("inspect", json!({"view":"erc","revision":1}))
            .unwrap(),
    );
    assert_eq!(
        data["net_groups"]["CHILD_SUPPLY"],
        json!(["C1.1", "C2.1", "C3.1"])
    );
    assert_eq!(data["net_groups"]["ISOLATED_SUPPLY"], json!(["C4.1"]));
}

#[test]
fn sheet_template_definitions_round_trip_and_duplicate_ids_are_atomic() {
    let run = Run::new("sheet-template-definitions", false);
    let project = run.root.join("templates.etch");
    let engine = Engine::new(&project, None);
    let definition = json!({"op":"define_sheet_template","id":"cell","name":"Cell","ports":[
        {"name":"POWER","net":"VCC","direction":"input"}
    ]});
    let preview = engine
        .call(
            "apply",
            json!({"revision":0,"dry_run":true,"edits":[definition]}),
        )
        .unwrap();
    assert_eq!(preview["changed"], true);
    assert!(!project.exists());
    apply(&engine, 0, json!([definition]));
    let bytes = fs::read(&project).unwrap();
    let duplicate = engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"define_sheet_template","id":"cell","name":"Overwrite"}
            ]}),
        )
        .unwrap_err();
    assert!(
        duplicate
            .to_string()
            .contains("template cell already exists")
    );
    assert_eq!(fs::read(&project).unwrap(), bytes);
    etchline::project::with_project(&project, false, |project| {
        let board = project.board(1)?;
        let schematic = serde_json::to_value(&board.schematic).unwrap();
        assert_eq!(
            schematic["templates"]["cell"]["ports"]["POWER"]["net"],
            "VCC"
        );
        assert!(board.nets.is_empty());
        Ok(())
    })
    .unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap()["format"],
        22
    );
    engine
        .call("tx", json!({"action":"undo","revision":1}))
        .unwrap();
    etchline::project::with_project(&project, false, |project| {
        assert!(
            serde_json::to_value(&project.board(2)?.schematic)
                .unwrap()
                .get("templates")
                .is_none()
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn sheet_template_children_reject_cycles_with_full_deterministic_path_atomically() {
    let run = Run::new("sheet-template-cycle", false);
    let project = run.root.join("templates.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"root-cell","name":"Root"},
            {"op":"define_sheet_template","id":"branch-cell","name":"Branch"},
            {"op":"define_sheet_template","id":"leaf-cell","name":"Leaf"}
        ]),
    );
    apply(
        &engine,
        1,
        json!([
            {"op":"set_sheet_template_children","id":"root-cell","children":[
                {"name":"branch","template":"branch-cell"}]},
            {"op":"set_sheet_template_children","id":"branch-cell","children":[
                {"name":"leaf","template":"leaf-cell"}]}
        ]),
    );
    let before = fs::read(&project).unwrap();
    let error = engine
        .call(
            "apply",
            json!({"revision":2,"edits":[
                {"op":"set_sheet_template_children","id":"leaf-cell","children":[
                    {"name":"back","template":"root-cell"}]}
            ]}),
        )
        .unwrap_err();
    assert!(
        error.to_string().contains(
            "schematic template cycle: branch-cell -> leaf-cell -> root-cell -> branch-cell"
        ),
        "{error}"
    );
    let structured: Value = serde_json::from_str(&error.to_string()).unwrap();
    assert_eq!(
        structured["details"]["template_cycle"],
        json!(["branch-cell", "leaf-cell", "root-cell", "branch-cell"])
    );
    assert_eq!(fs::read(&project).unwrap(), before);
    assert_eq!(
        engine.call("tx", json!({"action":"status"})).unwrap()["revision"],
        2
    );
}

#[test]
fn template_dependency_validation_rejects_unknown_and_duplicate_children_atomically() {
    let run = Run::new("sheet-template-invalid-child", false);
    let project = run.root.join("templates.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"parent","name":"Parent"},
            {"op":"define_sheet_template","id":"child","name":"Child"}
        ]),
    );
    let before = fs::read(&project).unwrap();
    for children in [
        json!([{"name":"missing","template":"not-defined"}]),
        json!([{"name":"dup","template":"child"},{"name":"dup","template":"child"}]),
    ] {
        assert!(
            engine
                .call(
                    "apply",
                    json!({"revision":1,"edits":[
                        {"op":"set_sheet_template_children","id":"parent","children":children}
                    ]})
                )
                .is_err()
        );
        assert_eq!(fs::read(&project).unwrap(), before);
    }
}

#[test]
fn instance_paths_round_trip_without_conflating_sibling_prefixes() {
    let run = Run::new("qualified-instance-paths", false);
    let path = run.root.join("templates.etch");
    let engine = Engine::new(&path, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"cell","name":"Cell"},
            {"op":"define_sheet_template","id":"wrapper","name":"Wrapper"},
            {"op":"set_sheet_template_children","id":"wrapper","children":[{"name":"U1","template":"cell"}]},
            {"op":"instantiate_sheet_template","path":"root/U1","template":"wrapper"},
            {"op":"instantiate_sheet_template","path":"root/U10","template":"cell"}
        ]),
    );
    let before = fs::read(&path).unwrap();
    etchline::project::with_project(&path, false, |project| {
        let schematic = serde_json::to_value(&project.board(1)?.schematic).unwrap();
        assert_eq!(
            schematic["template_instances"],
            json!({"root/U1":"wrapper","root/U10":"cell"})
        );
        assert!(schematic.get("sheets").is_none());
        Ok(())
    })
    .unwrap();
    for (path_value, template) in [
        ("root/U1", "cell"),
        ("root//X", "cell"),
        ("root/../X", "cell"),
        ("root/U1/X", "cell"),
        ("leaf/X", "cell"),
        ("root/U2", "missing"),
    ] {
        assert!(
            engine
                .call(
                    "apply",
                    json!({"revision":1,"edits":[
                        {"op":"instantiate_sheet_template","path":path_value,"template":template}
                    ]})
                )
                .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), before);
    }
}

#[test]
fn schematic_expansion_checks_depth_and_total_instances_before_saving() {
    let templates = (0..=16).map(|level| json!({
        "op":"define_sheet_template","id":format!("level-{level}"),"name":format!("Level {level}")
    })).collect::<Vec<_>>();
    for (case, depth, width, extra) in [("count", 8, 2, true), ("depth", 15, 1, false)] {
        let run = Run::new(case, false);
        let project = run.root.join("limits.etch");
        let engine = Engine::new(&project, None);
        let mut edits = templates.clone();
        for level in 0..depth {
            let children = (0..width)
                .map(|child| {
                    json!({
                        "name":format!("unit-{child}"),"template":format!("level-{}",level+1)
                    })
                })
                .collect::<Vec<_>>();
            edits.push(json!({
                "op":"set_sheet_template_children","id":format!("level-{level}"),"children":children
            }));
        }
        edits.push(
            json!({"op":"instantiate_sheet_template","path":"root/first","template":"level-0"}),
        );
        if extra {
            edits.push(json!({"op":"instantiate_sheet_template","path":"root/single","template":"level-16"}));
        }
        apply(&engine, 0, json!(edits));
        let before = fs::read(&project).unwrap();
        let (attempt, expected) = if extra {
            (
                json!({"op":"instantiate_sheet_template","path":"root/one-too-many","template":"level-16"}),
                "exceeds 512 instances",
            )
        } else {
            (
                json!({"op":"set_sheet_template_children","id":"level-15","children":[
                    {"name":"too-deep","template":"level-16"}
                ]}),
                "exceeds depth 16",
            )
        };
        for dry_run in [true, false] {
            let error = engine
                .call(
                    "apply",
                    json!({"revision":1,"dry_run":dry_run,"edits":[attempt]}),
                )
                .unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
            assert_eq!(fs::read(&project).unwrap(), before);
        }
    }
}

#[test]
fn repeated_nested_templates_expand_symbols_with_distinct_local_identities() {
    let run = Run::new("instance-symbols", false);
    let project = run.root.join("symbols.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"wrap","name":"Wrap"},
            {"op":"define_sheet_template","id":"cell","name":"Cell"},
            {"op":"set_sheet_template_symbols","id":"cell","symbols":[
                {"local_ref":"C1","part":"C-0805","library_revision":1}
            ]},
            {"op":"set_sheet_template_children","id":"wrap","children":[{"name":"sample","template":"cell"}]},
            {"op":"instantiate_sheet_template","path":"root/U1","template":"wrap"},
            {"op":"instantiate_sheet_template","path":"root/U10","template":"wrap"}
        ]),
    );
    etchline::project::with_project(&project, false, |project| {
        let found = project.board(1)?.schematic.expanded_template_symbols()?;
        assert_eq!(
            found
                .iter()
                .map(|identity| identity.path.as_str())
                .collect::<Vec<_>>(),
            ["root/U1/sample", "root/U10/sample"]
        );
        assert!(found.iter().all(|identity| identity.local_ref == "C1"
            && identity.part == "C-0805"
            && identity.library_revision == 1));
        assert!(project.board(1)?.unplaced.is_empty());
        Ok(())
    })
    .unwrap();
    let before = fs::read(&project).unwrap();
    let duplicate = engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"set_sheet_template_symbols","id":"cell","symbols":[
                    {"local_ref":"C1","part":"C-0805","library_revision":1},
                    {"local_ref":"C1","part":"C-0805","library_revision":1}
                ]}
            ]}),
        )
        .unwrap_err();
    assert!(duplicate.to_string().contains("duplicate template symbol"));
    assert_eq!(fs::read(&project).unwrap(), before);
}

#[test]
fn inserting_a_sibling_does_not_renumber_existing_template_references() {
    let run = Run::new("stable-sheet-refs", false);
    let project = run.root.join("references.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"add_component","id":"C1","part":"C-0805","library_revision":1},
            {"op":"define_sheet_template","id":"cell","name":"Cell"},
            {"op":"set_sheet_template_symbols","id":"cell","symbols":[
                {"local_ref":"C1","part":"C-0805","library_revision":1}
            ]},
            {"op":"instantiate_sheet_template","path":"root/U10","template":"cell"}
        ]),
    );
    apply(
        &engine,
        1,
        json!([
            {"op":"instantiate_sheet_template","path":"root/U1","template":"cell"}
        ]),
    );
    etchline::project::with_project(&project, false, |project| {
        assert_eq!(
            project
                .board(1)?
                .schematic
                .template_reference("root/U10", "C1"),
            Some("C2")
        );
        let current = &project.board(2)?.schematic;
        assert_eq!(current.template_reference("root/U10", "C1"), Some("C2"));
        assert_eq!(current.template_reference("root/U1", "C1"), Some("C3"));
        Ok(())
    })
    .unwrap();
    let before = fs::read(&project).unwrap();
    let conflict = engine
        .call(
            "apply",
            json!({"revision":2,"edits":[
                {"op":"add_component","id":"C2","part":"C-0805","library_revision":1}
            ]}),
        )
        .unwrap_err();
    assert!(
        conflict
            .to_string()
            .contains("reserved by a sheet template")
    );
    assert_eq!(fs::read(&project).unwrap(), before);
}

#[test]
fn equal_local_net_names_remain_distinct_in_sibling_instances() {
    let run = Run::new("template-net-identity", false);
    let project = run.root.join("net-scope.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"cell","name":"Cell","ports":[
                {"name":"SUPPLY","net":"VCC","direction":"input"}
            ]},
            {"op":"set_sheet_template_nets","id":"cell","nets":["DATA","VCC"]},
            {"op":"instantiate_sheet_template","path":"root/U10","template":"cell"}
        ]),
    );
    apply(
        &engine,
        1,
        json!([{"op":"instantiate_sheet_template","path":"root/U1","template":"cell"}]),
    );
    etchline::project::with_project(&project, false, |project| {
        let prior = project.board(1)?.schematic.expanded_template_nets()?;
        let board = project.board(2)?;
        let all = board.schematic.expanded_template_nets()?;
        let data = all
            .iter()
            .filter(|entry| entry.local_net == "DATA")
            .collect::<Vec<_>>();
        assert_eq!(
            data.iter()
                .map(|entry| entry.path.as_str())
                .collect::<Vec<_>>(),
            ["root/U1", "root/U10"]
        );
        assert_ne!(data[0], data[1]);
        assert!(prior.iter().all(|net| all.contains(net)));
        assert_eq!(all.len(), 4);
        assert!(board.nets.is_empty());
        Ok(())
    })
    .unwrap();
}

#[test]
fn explicit_template_ports_connect_two_children_to_one_parent_supply() {
    let run = Run::new("template-bindings", false);
    let project = run.root.join("supply.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"input","name":"Input","ports":[
                {"name":"POWER","net":"VCC","direction":"input"}
            ]},
            {"op":"define_sheet_template","id":"supply","name":"Supply"},
            {"op":"set_sheet_template_nets","id":"supply","nets":["VBUS"]},
            {"op":"set_sheet_template_children","id":"supply","children":[
                {"name":"J1","template":"input"},{"name":"J2","template":"input"},{"name":"J3","template":"input"}
            ]},
            {"op":"set_sheet_template_bindings","id":"supply","bindings":[
                {"child":"J1","port":"POWER","parent_net":"VBUS"},
                {"child":"J2","port":"POWER","parent_net":"VBUS"}
            ]},
            {"op":"instantiate_sheet_template","path":"root/U","template":"supply"}
        ]),
    );
    etchline::project::with_project(&project, false, |project| {
        let nets = project.board(1)?.schematic.resolved_template_nets()?;
        assert_eq!(nets["root/U/J1/VCC"], nets["root/U/VBUS"]);
        assert_eq!(nets["root/U/J2/VCC"], nets["root/U/VBUS"]);
        assert_ne!(nets["root/U/J3/VCC"], nets["root/U/VBUS"]);
        Ok(())
    })
    .unwrap();
    let before = fs::read(&project).unwrap();
    for binding in [
        json!({"child":"missing","port":"POWER","parent_net":"VBUS"}),
        json!({"child":"J1","port":"missing","parent_net":"VBUS"}),
        json!({"child":"J1","port":"POWER","parent_net":"missing"}),
    ] {
        let result = engine.call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"set_sheet_template_bindings","id":"supply","bindings":[binding]}
            ]}),
        );
        assert!(result.is_err());
        assert_eq!(fs::read(&project).unwrap(), before);
    }
}

#[test]
fn conflicting_outputs_identify_both_ports_inside_a_nested_instance() {
    let run = Run::new("nested-drivers", false);
    let project = run.root.join("drivers.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"channel","name":"Channel","ports":[
                {"name":"OUT","net":"SIGNAL","direction":"output"}
            ]},
            {"op":"define_sheet_template","id":"hub","name":"Hub"},
            {"op":"set_sheet_template_nets","id":"hub","nets":["BUS"]},
            {"op":"set_sheet_template_children","id":"hub","children":[
                {"name":"A","template":"channel"},{"name":"B","template":"channel"}
            ]},
            {"op":"define_sheet_template","id":"wrapper","name":"Wrapper"},
            {"op":"set_sheet_template_children","id":"wrapper","children":[{"name":"mid","template":"hub"}]},
            {"op":"instantiate_sheet_template","path":"root/U","template":"wrapper"}
        ]),
    );
    let before = fs::read(&project).unwrap();
    let error=engine.call("apply",json!({"revision":1,"edits":[
        {"op":"set_sheet_template_bindings","id":"hub","bindings":[
            {"child":"A","port":"OUT","parent_net":"BUS"},{"child":"B","port":"OUT","parent_net":"BUS"}
        ]}
    ]})).unwrap_err();
    let details: Value = serde_json::from_str(&error.to_string()).unwrap();
    assert_eq!(
        details["details"]["template_drivers"],
        json!({
            "net":"root/U/mid/BUS","first":"root/U/mid/A/OUT","second":"root/U/mid/B/OUT"
        })
    );
    assert_eq!(fs::read(&project).unwrap(), before);
}

#[test]
fn repeated_connector_pins_expand_to_separate_parent_nets_and_references() {
    let run = Run::new("template-pins", false);
    let project = run.root.join("pins.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"connector","name":"Connector","ports":[
                {"name":"POWER","net":"VCC","direction":"input"}
            ]},
            {"op":"set_sheet_template_symbols","id":"connector","symbols":[
                {"local_ref":"J1","part":"POWER-2","library_revision":1}
            ]},
            {"op":"set_sheet_template_pins","id":"connector","connections":[
                {"pin":"J1.POS","net":"VCC"}
            ]},
            {"op":"define_sheet_template","id":"parent","name":"Parent"},
            {"op":"set_sheet_template_nets","id":"parent","nets":["SUPPLY_A","SUPPLY_B"]},
            {"op":"set_sheet_template_children","id":"parent","children":[
                {"name":"front","template":"connector"},{"name":"rear","template":"connector"}
            ]},
            {"op":"set_sheet_template_bindings","id":"parent","bindings":[
                {"child":"front","port":"POWER","parent_net":"SUPPLY_A"},
                {"child":"rear","port":"POWER","parent_net":"SUPPLY_B"}
            ]},
            {"op":"instantiate_sheet_template","path":"root/U","template":"parent"}
        ]),
    );
    etchline::project::with_project(&project, false, |project| {
        let board = project.board(1)?;
        let expanded = board.schematic.expanded_template_pins(board)?;
        let nets = board.schematic.resolved_template_nets()?;
        assert_eq!(expanded[0].reference, "J1");
        assert_eq!(expanded[1].reference, "J2");
        for (pin, parent) in expanded.iter().zip(["SUPPLY_A", "SUPPLY_B"]) {
            assert_eq!(pin.pad, "POS");
            assert_eq!(pin.net, nets[&format!("root/U/{parent}")]);
        }
        assert_ne!(expanded[0].net, expanded[1].net);
        Ok(())
    })
    .unwrap();
}

#[test]
fn conflicting_template_net_classes_name_both_instance_nets_before_mutation() {
    let run = Run::new("template-rule-conflict", false);
    let project = run.root.join("rules.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"net_class","name":"wide","revision":1,"trace_width":0.35,"clearance":0.2,"via_land":0.6,"via_drill":0.3},
            {"op":"define_sheet_template","id":"cell","name":"Cell","ports":[{"name":"IN","net":"VCC","direction":"input"}]},
            {"op":"define_sheet_template","id":"parent","name":"Parent"},
            {"op":"set_sheet_template_nets","id":"parent","nets":["BUS"]},
            {"op":"set_sheet_template_children","id":"parent","children":[{"name":"child","template":"cell"}]},
            {"op":"set_sheet_template_net_classes","id":"cell","rules":[{"net":"VCC","class":"wide"}]},
            {"op":"set_sheet_template_net_classes","id":"parent","rules":[{"net":"BUS","class":"default"}]},
            {"op":"instantiate_sheet_template","path":"root/U","template":"parent"}
        ]),
    );
    let before = fs::read(&project).unwrap();
    let error=engine.call("apply",json!({"revision":1,"edits":[
        {"op":"set_sheet_template_bindings","id":"parent","bindings":[{"child":"child","port":"IN","parent_net":"BUS"}]}
    ]})).unwrap_err();
    let parsed: Value = serde_json::from_str(&error.to_string()).unwrap();
    let origins = &parsed["details"]["template_rules"];
    assert_eq!(origins["first"], "root/U/BUS");
    assert_eq!(origins["second"], "root/U/child/VCC");
    assert_eq!(fs::read(&project).unwrap(), before);
}

#[test]
fn expanded_erc_attributes_the_open_input_to_the_unwired_sibling() {
    let run = Run::new("template-open-pin", false);
    let project = run.root.join("inputs.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"channel","name":"Channel","ports":[
                {"name":"IN","net":"SIGNAL","direction":"input"}
            ]},
            {"op":"set_sheet_template_symbols","id":"channel","symbols":[
                {"local_ref":"U1","part":"FT232RL","library_revision":1}
            ]},
            {"op":"set_sheet_template_pins","id":"channel","connections":[{"pin":"U1.26","net":"SIGNAL"}]},
            {"op":"define_sheet_template","id":"parent","name":"Parent"},
            {"op":"set_sheet_template_nets","id":"parent","nets":["DRIVE"]},
            {"op":"set_sheet_template_symbols","id":"parent","symbols":[
                {"local_ref":"R1","part":"R-0805","library_revision":1}
            ]},
            {"op":"set_sheet_template_pins","id":"parent","connections":[{"pin":"R1.1","net":"DRIVE"}]},
            {"op":"set_sheet_template_children","id":"parent","children":[
                {"name":"wired","template":"channel"},{"name":"open","template":"channel"}
            ]},
            {"op":"set_sheet_template_bindings","id":"parent","bindings":[
                {"child":"wired","port":"IN","parent_net":"DRIVE"}
            ]},
            {"op":"instantiate_sheet_template","path":"root/U","template":"parent"}
        ]),
    );
    let data = report(&engine.call("inspect", json!({"view":"erc"})).unwrap());
    let issues = data["issues"].as_array().unwrap();
    assert!(
        issues.contains(&json!({
            "code":"floating_input","instance":"root/U/open","endpoint":"root/U/open/U1.26",
            "source_path":"root/U/open/U1.26"
        })),
        "{issues:?}"
    );
    let reopened = Engine::new(&project, None);
    let reopened_issues = report(&reopened.call("inspect", json!({"view":"erc"})).unwrap());
    assert_eq!(reopened_issues["issues"], data["issues"]);
    assert!(
        issues
            .iter()
            .all(|issue| issue["endpoint"] != "root/U/wired/U1.26")
    );
}

fn two_template_terminals() -> Value {
    json!([
        {"op":"outline","min":[0,0],"max":[24,16]},
        {"op":"define_sheet_template","id":"source","name":"Source"},
        {"op":"set_sheet_template_nets","id":"source","nets":["POWER"]},
        {"op":"set_sheet_template_symbols","id":"source","symbols":[
            {"local_ref":"J1","part":"POWER-2","library_revision":1},
            {"local_ref":"J2","part":"POWER-2","library_revision":1}
        ]},
        {"op":"set_sheet_template_pins","id":"source","connections":[
            {"pin":"J1.POS","net":"POWER"},{"pin":"J2.POS","net":"POWER"}
        ]},
        {"op":"instantiate_sheet_template","path":"root/U","template":"source"},
        {"op":"project_sheet_templates"}
    ])
}

#[test]
fn projected_template_pads_participate_in_board_ratsnest_and_pour_connectivity() {
    let run = Run::new("template-copper", false);
    let project = run.root.join("projected.etch");
    let engine = Engine::new(&project, None);
    apply(&engine, 0, two_template_terminals());
    apply(
        &engine,
        1,
        json!([
            {"op":"place_component","id":"J1","at":[5,5],"rotation":0,"side":"top"},
            {"op":"place_component","id":"J2","at":[16,5],"rotation":0,"side":"top"}
        ]),
    );
    let open = engine
        .call("inspect", json!({"view":"ratsnest","net":"sheet-net-1"}))
        .unwrap();
    assert_eq!(open["connections"], 1);
    apply(
        &engine,
        2,
        json!([
            {"op":"copper_pour","net":"sheet-net-1","layer":"top","min":[0,0],"max":[24,16],"connection":"solid"}
        ]),
    );
    let connected = engine
        .call("inspect", json!({"view":"ratsnest","net":"sheet-net-1"}))
        .unwrap();
    assert_eq!(connected["connections"], 0);
    etchline::project::with_project(&project, false, |history| {
        let board = history.board(3)?;
        assert_eq!(
            board.nets["sheet-net-1"],
            std::collections::BTreeSet::from(["J1.POS".to_owned(), "J2.POS".to_owned()])
        );
        let fill = etchline::pour::fill(board).unwrap();
        assert!(fill.connected_pads.contains("J1.POS"));
        assert!(fill.connected_pads.contains("J2.POS"));
        Ok(())
    })
    .unwrap();
}

#[test]
fn template_edit_preview_reports_affected_parts_and_stale_projected_routes() {
    let run = Run::new("template-projection-preview", false);
    let project = run.root.join("affected.etch");
    let engine = Engine::new(&project, None);
    apply(&engine, 0, two_template_terminals());
    apply(
        &engine,
        1,
        json!([
            {"op":"place_component","id":"J1","at":[5,5],"rotation":0,"side":"top"},
            {"op":"place_component","id":"J2","at":[16,5],"rotation":0,"side":"top"}
        ]),
    );
    engine
        .call("apply", json!({"revision":2,"route":"route sheet-net-1"}))
        .unwrap();
    let before = fs::read(&project).unwrap();
    let edits = json!([
        {"op":"set_sheet_template_nets","id":"source","nets":["POWER","AUX"]},
        {"op":"set_sheet_template_pins","id":"source","connections":[
            {"pin":"J1.POS","net":"POWER"},{"pin":"J2.POS","net":"AUX"}
        ]},
        {"op":"project_sheet_templates"}
    ]);
    let preview = engine
        .call("apply", json!({"revision":3,"edits":edits,"dry_run":true}))
        .unwrap();
    assert_eq!(
        preview["template_changes"],
        json!({
            "affected_parts":[{"reference":"J2","instance":"root/U","local_ref":"J2","change":"modified"}],
            "interface_changes":[],
            "stale_routes":["sheet-net-1"]
        })
    );
    assert_eq!(preview["stale_routes"]["added"], json!(["sheet-net-1"]));
    assert_eq!(fs::read(&project).unwrap(), before);
    apply(&engine, 3, edits);
    etchline::project::with_project(&project, false, |project| {
        let board = project.board(4)?;
        assert!(board.stale_routes.contains("sheet-net-1"));
        assert!(board.nets["sheet-net-1"].contains("J1.POS"));
        assert!(board.nets["sheet-net-2"].contains("J2.POS"));
        Ok(())
    })
    .unwrap();
}

#[test]
fn connector_interface_substitution_reports_changed_keying_and_mounting_facts() {
    let run = Run::new("interface-library-substitution", false);
    let project = run.root.join("interface-substitution.etch");
    let engine = Engine::new(&project, None);
    apply(&engine, 0, two_template_terminals());
    apply(
        &engine,
        1,
        json!([{"op":"set_sheet_template_contact_keys","id":"source","local_ref":"J1","contacts":[
            {"pin":"POS","key":"VCC","mating_position":1,"mounting_side":"front","keying":"polarized-a"}
        ]}]),
    );
    let preview = engine.call("apply", json!({"revision":2,"dry_run":true,"edits":[
        {"op":"set_sheet_template_contact_keys","id":"source","local_ref":"J1","contacts":[
            {"pin":"POS","key":"VCC","mating_position":1,"mounting_side":"back","keying":"polarized-b"}
        ]}
    ]})).unwrap();
    let changes = &preview["template_changes"]["interface_changes"][0];
    assert_eq!(changes["reference"], "J1");
    assert_eq!(changes["contact"], "VCC");
    assert_eq!(changes["before"]["mounting_side"], "front");
    assert_eq!(changes["after"]["mounting_side"], "back");
    assert_eq!(changes["before"]["keying"], "polarized-a");
    assert_eq!(changes["after"]["keying"], "polarized-b");
}

#[test]
fn printed_terminal_label_keeps_physical_pad_and_net_identity() {
    let run = Run::new("printed-terminal-label", false);
    let project = run.root.join("terminal.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"outline","min":[0,0],"max":[12,10]},
            {"op":"footprint","id":"TERMINAL","revision":1,"description":"Labeled test terminal",
                "source":"local fixture","pads":{"CONTACT_A":{"at":[0,0],"diameter":1},
                    "CONTACT_B":{"at":[2.54,0],"diameter":1}},
                "pad_numbers":{"CONTACT_A":"VIN","CONTACT_B":"GND"}},
            {"op":"place","id":"J1","part":"TERMINAL","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
            {"op":"connect","net":"SUPPLY","pads":["J1.CONTACT_A"]}
        ]),
    );
    let exported = engine
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    let text = fs::read_to_string(exported["kicad_pcb"].as_str().unwrap()).unwrap();
    assert!(
        text.contains("(pad \"VIN\""),
        "the printed terminal uses its presentation label"
    );
    assert!(
        text.contains("(net 1 \"SUPPLY\")"),
        "the net remains tied to the physical pad identity"
    );
}

#[test]
fn one_logical_footprint_pin_can_use_two_distinct_physical_contacts() {
    let run = Run::new("logical-pin-physical-contacts", false);
    let project = run.root.join("contacts.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"outline","min":[0,0],"max":[12,10]},
            {"op":"footprint","id":"SHIELDED-TERMINAL","revision":1,"description":"Dual-contact shield terminal",
                "source":"local fixture","pads":{"CONTACT_A":{"at":[0,0],"diameter":1},
                    "CONTACT_B":{"at":[2.54,0],"diameter":1}},
                "logical_pins":{"SHIELD":["CONTACT_A","CONTACT_B"]}},
            {"op":"place","id":"J1","part":"SHIELDED-TERMINAL","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
            {"op":"connect","net":"SHIELD","pads":["J1.CONTACT_A","J1.CONTACT_B"]}
        ]),
    );
    let saved = fs::read_to_string(&project).unwrap();
    assert!(
        saved.contains("\"logical_pin_contacts\""),
        "the logical group is saved with the footprint"
    );
    let exported = engine
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    let text = fs::read_to_string(exported["kicad_pcb"].as_str().unwrap()).unwrap();
    assert!(text.contains("(pad \"CONTACT_A\""));
    assert!(text.contains("(pad \"CONTACT_B\""));
    assert_eq!(text.matches("(net 1 \"SHIELD\")").count(), 3);
}

#[test]
fn internal_short_groups_do_not_bridge_an_isolated_physical_pad() {
    let run = Run::new("footprint-isolated-short-groups", false);
    let project = run.root.join("pad-groups.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"outline","min":[0,0],"max":[12,10]},
            {"op":"footprint","id":"MIXED-PAD-GROUPS","revision":1,"description":"Isolated and shorted contacts",
                "source":"local fixture","pads":{"ISOLATED":{"at":[0,0],"diameter":1},
                    "SHORT_A":{"at":[2.54,0],"diameter":1},"SHORT_B":{"at":[5.08,0],"diameter":1}},
                "internal_shorts":[["SHORT_A","SHORT_B"]]},
            {"op":"place","id":"J1","part":"MIXED-PAD-GROUPS","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
            {"op":"connect","net":"ISOLATED","pads":["J1.ISOLATED"]},
            {"op":"connect","net":"BRIDGE","pads":["J1.SHORT_A","J1.SHORT_B"]}
        ]),
    );
    etchline::project::with_project(&project, false, |history| {
        let board = history.board(1)?;
        assert_eq!(
            board.nets["ISOLATED"],
            std::collections::BTreeSet::from(["J1.ISOLATED".to_owned()])
        );
        assert_eq!(
            board.nets["BRIDGE"],
            std::collections::BTreeSet::from(["J1.SHORT_A".to_owned(), "J1.SHORT_B".to_owned()])
        );
        Ok(())
    })
    .unwrap();
    let saved = fs::read_to_string(&project).unwrap();
    assert!(saved.contains("\"internal_short_groups\":[[\"SHORT_A\",\"SHORT_B\"]]"));
}

#[test]
fn detached_template_sheet_keeps_board_references_and_routed_connectivity() {
    let run = Run::new("detach-template", false);
    let project = run.root.join("detached.etch");
    let engine = Engine::new(&project, None);
    apply(&engine, 0, two_template_terminals());
    apply(
        &engine,
        1,
        json!([
            {"op":"place_component","id":"J1","at":[5,5],"rotation":0,"side":"top"},
            {"op":"place_component","id":"J2","at":[16,5],"rotation":0,"side":"top"}
        ]),
    );
    engine
        .call("apply", json!({"revision":2,"route":"route sheet-net-1"}))
        .unwrap();
    apply(
        &engine,
        3,
        json!([{"op":"detach_sheet_template","path":"root/U"}]),
    );
    etchline::project::with_project(&project, false, |project| {
        let previous = project.board(3)?;
        let current = project.board(4)?;
        assert_eq!(current.components, previous.components);
        assert_eq!(current.nets, previous.nets);
        assert_eq!(current.tracks, previous.tracks);
        assert!(current.schematic.expanded_template_symbols()?.is_empty());
        Ok(())
    })
    .unwrap();
    let detached = report(
        &engine
            .call("inspect", json!({"view":"schematic","sheet":"U"}))
            .unwrap(),
    );
    assert_eq!(
        detached["sheets"]["symbol_ownership"],
        json!({"J1":"U","J2":"U"})
    );
    let ratsnest = engine
        .call("inspect", json!({"view":"ratsnest","net":"sheet-net-1"}))
        .unwrap();
    assert_eq!(ratsnest["connections"], 0);
}

#[test]
fn projected_instance_deletion_refuses_a_locked_route_without_writing() {
    let run = Run::new("locked-instance-deletion", false);
    let project = run.root.join("locked.etch");
    let engine = Engine::new(&project, None);
    apply(&engine, 0, two_template_terminals());
    apply(
        &engine,
        1,
        json!([
            {"op":"place_component","id":"J1","at":[5,5],"rotation":0,"side":"top"},
            {"op":"place_component","id":"J2","at":[16,5],"rotation":0,"side":"top"}
        ]),
    );
    engine
        .call("apply", json!({"revision":2,"route":"route sheet-net-1"}))
        .unwrap();
    let track = etchline::project::with_project(&project, false, |project| {
        Ok(format!(
            "track/{}",
            project.board(3)?.tracks.keys().next().unwrap()
        ))
    })
    .unwrap();
    apply(&engine, 3, json!([{"op":"lock_copper","objects":[track]}]));
    let before = fs::read(&project).unwrap();
    let delete = json!({"op":"delete_sheet_template_instance","path":"root/U"});
    let error = engine
        .call("apply", json!({"revision":4,"edits":[delete]}))
        .unwrap_err();
    assert!(error.to_string().contains(&track), "{error}");
    assert_eq!(fs::read(&project).unwrap(), before);
    apply(
        &engine,
        4,
        json!([{"op":"unlock_copper","objects":[track]},delete]),
    );
    etchline::project::with_project(&project, false, |project| {
        let board = project.board(5)?;
        assert!(board.components.is_empty());
        assert!(board.stale_routes.contains("sheet-net-1"));
        assert_eq!(board.tracks, project.board(4)?.tracks);
        Ok(())
    })
    .unwrap();
}

#[test]
fn template_histories_keep_legacy_snapshots_at_their_original_format() {
    let run = Run::new("template-formats", false);
    let project = run.root.join("versioned.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"add_component","id":"C1","part":"C-0805","library_revision":1},
            {"op":"connect_pins","net":"OLD","pins":["C1.1"]}
        ]),
    );
    let legacy = fs::read(&project).unwrap();
    let original: etchline::project::Project = serde_json::from_slice(&legacy).unwrap();
    apply(&engine, 1, two_template_terminals());
    let format = engine.call("tx", json!({"action":"format"})).unwrap();
    assert_eq!(format["minimum_format"], 25);
    assert!(format["features"].as_array().unwrap().contains(&json!({
        "format":25,"feature":"schematic_template_projection","first_revision":2
    })));
    let snapshot = engine
        .call("tx", json!({"action":"snapshot","revision":1}))
        .unwrap();
    let native = std::path::Path::new(snapshot["native"].as_str().unwrap());
    etchline::project::with_project(native, false, |snapshot| {
        assert_eq!(snapshot.board(0)?, original.board(1)?);
        assert!(
            snapshot
                .board(0)?
                .schematic
                .expanded_template_symbols()?
                .is_empty()
        );
        Ok(())
    })
    .unwrap();
    let snapshot_data: Value = serde_json::from_slice(&fs::read(native).unwrap()).unwrap();
    assert_eq!(snapshot_data["format"], 1);

    let incompatible = run.root.join("incorrect-format.etch");
    let current = fs::read(&project).unwrap();
    let mut downgraded: Value = serde_json::from_slice(&current).unwrap();
    downgraded["format"] = json!(24);
    fs::write(&incompatible, serde_json::to_vec(&downgraded).unwrap()).unwrap();
    let error = Engine::new(incompatible, None)
        .call("tx", json!({"action":"status"}))
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("projected templates require Etchline project format 25"),
        "{error}"
    );
    assert_eq!(fs::read(&project).unwrap(), current);
}

#[test]
fn template_preview_apply_report_and_undo_match_on_cli_and_mcp() {
    let run = Run::new("template-transports", false);
    let cli = run.root.join("cli.etch");
    let managed = run.root.join("mcp.etch");
    let edits = two_template_terminals();
    let batch = run.root.join("template.json");
    fs::write(&batch, serde_json::to_vec(&edits).unwrap()).unwrap();
    let mut session = mcp::Session::spawn(BIN, &managed, &run.root.join("mcp-artifacts"), None);
    let call_cli = |command: &str, args: &[&str]| {
        let output = Command::new(BIN)
            .arg(command)
            .arg(&cli)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let path = batch.to_str().unwrap();
    assert_eq!(
        call_cli("apply", &["0", path, "--dry-run"]),
        session
            .tool(
                "apply",
                json!({
                    "revision":0,"edits":edits,"dry_run":true
                })
            )
            .0
    );
    assert!(!cli.exists());
    assert!(!managed.exists());
    let mut applied = call_cli("apply", &["0", path]);
    let expected_operations: Vec<_> = edits
        .as_array()
        .unwrap()
        .iter()
        .map(|edit| &edit["op"])
        .collect();
    assert_eq!(
        applied.as_object_mut().unwrap().remove("operations"),
        Some(json!(expected_operations))
    );
    assert_eq!(
        applied,
        session
            .tool(
                "apply",
                json!({
                    "revision":0,"edits":edits
                })
            )
            .0
    );
    let request = run.root.join("inspect.json");
    fs::write(&request, br#"{"view":"sheet_templates"}"#).unwrap();
    let left = report(&call_cli(
        "inspect",
        &["--request", request.to_str().unwrap()],
    ));
    let right = report(&session.tool("inspect", json!({"view":"sheet_templates"})).0);
    assert_eq!(left, right);
    assert_eq!(
        left["references"],
        json!({"root/U/J1":"J1","root/U/J2":"J2"})
    );
    assert_eq!(
        call_cli("tx", &["undo", "1"]),
        session.tool("tx", json!({"action":"undo","revision":1})).0
    );
    assert_eq!(fs::read(&cli).unwrap(), fs::read(&managed).unwrap());
    session.close();
}

#[test]
fn repeated_schematic_channels_export_distinct_kicad_nets_and_one_bom_group() {
    use std::io::Read;

    let run = Run::new("repeated-channel-fabrication", false);
    let project = run.root.join("repeated.etch");
    let engine = Engine::new(&project, None);
    let mut edits = two_template_terminals();
    let batch = edits.as_array_mut().unwrap();
    batch
        .iter_mut()
        .find(|edit| edit["op"] == "set_sheet_template_symbols")
        .unwrap()["symbols"] = json!([
        {"local_ref":"J1","part":"C-0805","library_revision":1},
        {"local_ref":"J2","part":"C-0805","library_revision":1}
    ]);
    batch
        .iter_mut()
        .find(|edit| edit["op"] == "set_sheet_template_pins")
        .unwrap()["connections"] = json!([
        {"pin":"J1.1","net":"POWER"},{"pin":"J2.1","net":"POWER"}
    ]);
    let projection = batch.pop().unwrap();
    batch.push(json!({"op":"instantiate_sheet_template","path":"root/V","template":"source"}));
    batch.push(projection);
    apply(&engine, 0, edits);
    apply(
        &engine,
        1,
        json!([
            {"op":"place_component","id":"J1","at":[5,5],"rotation":0,"side":"top"},
            {"op":"place_component","id":"J2","at":[16,5],"rotation":0,"side":"top"},
            {"op":"place_component","id":"J3","at":[5,11],"rotation":0,"side":"top"},
            {"op":"place_component","id":"J4","at":[16,11],"rotation":0,"side":"top"}
        ]),
    );
    engine
        .call("apply", json!({"revision":2,"route":"route"}))
        .unwrap();
    let fab = engine.call("export", json!({"format":"fab"})).unwrap();
    assert_eq!(fab["check_status"], "pass", "{fab}");
    let mut archive =
        zip::ZipArchive::new(fs::File::open(fab["zip"].as_str().unwrap()).unwrap()).unwrap();
    let mut bom = String::new();
    archive
        .by_name("bom.csv")
        .unwrap()
        .read_to_string(&mut bom)
        .unwrap();
    let mut rows = bom.lines().skip(1);
    let columns = rows.next().unwrap().split(',').collect::<Vec<_>>();
    assert_eq!(columns[0], "C-0805");
    assert_eq!(columns[4], "4");
    assert_eq!(columns[5], "J1 J2 J3 J4");
    assert!(rows.next().is_none());

    let exported = engine
        .call("export", json!({"format":"kicad_pcb"}))
        .unwrap();
    let imported = run.root.join("round-trip.etch");
    Engine::new(&imported, None)
        .call(
            "import",
            json!({
                "revision":0,"format":"kicad_pcb","path":exported["kicad_pcb"]
            }),
        )
        .unwrap();
    let source = etchline::project::with_project(&project, false, |history| {
        Ok(history.board(3)?.nets.clone())
    })
    .unwrap();
    let round_trip = etchline::project::with_project(&imported, false, |history| {
        Ok(history.board(1)?.nets.clone())
    })
    .unwrap();
    assert_eq!(source, round_trip);
    assert_eq!(
        source["sheet-net-1"],
        std::collections::BTreeSet::from(["J1.1".into(), "J2.1".into()])
    );
    assert_eq!(
        source["sheet-net-2"],
        std::collections::BTreeSet::from(["J3.1".into(), "J4.1".into()])
    );
}

#[test]
fn hierarchy_navigation_resolves_a_leaf_using_its_full_instance_path() {
    let run = Run::new("instance-navigation", false);
    let project = run.root.join("navigation.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"wrapper","name":"Wrapper"},
            {"op":"define_sheet_template","id":"leaf","name":"Leaf"},
            {"op":"set_sheet_template_children","id":"wrapper","children":[{"name":"sample","template":"leaf"}]},
            {"op":"instantiate_sheet_template","path":"root/U1","template":"wrapper"},
            {"op":"instantiate_sheet_template","path":"root/U10","template":"wrapper"}
        ]),
    );
    let query = |path: &str| engine.call("inspect", json!({"view":"sheet_templates","sheet":path}));
    let leaf = report(&query("root/U10/sample").unwrap());
    assert_eq!(leaf["selected_instance"]["path"], "root/U10/sample");
    assert_eq!(leaf["selected_instance"]["target"]["parent"], "root/U10");
    assert_eq!(
        leaf["navigation"]["root/U1"]["children"],
        json!(["root/U1/sample"])
    );
    assert!(query("root/U/sample").is_err());
}

#[test]
fn template_instance_boxes_contain_long_labels_and_separate_port_rows() {
    let run = Run::new("instance-boxes", false);
    let project = run.root.join("boxes.etch");
    let engine = Engine::new(&project, None);
    let long = "Very_long_connector_port_that_requires_more_than_default_width";
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"wrapper","name":"Wrapper"},
            {"op":"define_sheet_template","id":"sample","name":"Sample","ports":[
                {"name":long,"net":"SIGNAL","direction":"input"},{"name":"OUTPUT","net":"OUT","direction":"output"}
            ]},
            {"op":"set_sheet_template_children","id":"wrapper","children":[{"name":"leaf","template":"sample"}]},
            {"op":"instantiate_sheet_template","path":"root/U","template":"wrapper"}
        ]),
    );
    let output = engine
        .call("export", json!({"format":"schematic","sheet":"root/U"}))
        .unwrap();
    let text = fs::read_to_string(output["svg"].as_str().unwrap()).unwrap();
    let tree = roxmltree::Document::parse(&text).unwrap();
    let group = tree
        .descendants()
        .find(|node| node.attribute("data-instance") == Some("root/U/leaf"))
        .unwrap();
    let width = group
        .children()
        .find(|node| node.has_tag_name("rect"))
        .unwrap()
        .attribute("width")
        .unwrap()
        .parse::<usize>()
        .unwrap();
    assert!(width > long.len() * 8);
    let rows = group
        .descendants()
        .filter(|node| node.attribute("class") == Some("sheet-port"))
        .map(|node| node.attribute("y").unwrap().parse::<i32>().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 2);
    assert!(rows[0].abs_diff(rows[1]) >= 24);
}

#[test]
fn boundary_pins_use_direction_then_name_order_on_repeated_exports() {
    let run = Run::new("instance-port-order", false);
    let project = run.root.join("port-order.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"module","name":"Module","ports":[
                {"name":"A_OUTPUT","net":"O","direction":"output"},
                {"name":"Z_INPUT","net":"I2","direction":"input"},
                {"name":"M_BIDIRECTIONAL","net":"BI","direction":"bidirectional"},
                {"name":"B_INPUT","net":"I1","direction":"input"}
            ]},
            {"op":"instantiate_sheet_template","path":"root/U","template":"module"}
        ]),
    );
    let export = || {
        let out = engine
            .call("export", json!({"format":"schematic","sheet":"root"}))
            .unwrap();
        fs::read_to_string(out["svg"].as_str().unwrap()).unwrap()
    };
    let first = export();
    assert_eq!(first, export());
    let svg = roxmltree::Document::parse(&first).unwrap();
    assert_eq!(
        svg.descendants()
            .filter_map(|node| node.attribute("data-port"))
            .collect::<Vec<_>>(),
        ["B_INPUT", "Z_INPUT", "M_BIDIRECTIONAL", "A_OUTPUT"]
    );
}

#[test]
fn instance_port_links_name_the_exact_child_sheet_and_its_port_anchor() {
    let run = Run::new("instance-port-links", false);
    let project = run.root.join("port-targets.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"module","name":"Module","ports":[
                {"name":"VIN","net":"SUPPLY","direction":"input"}
            ]},
            {"op":"instantiate_sheet_template","path":"root/U10","template":"module"},
            {"op":"instantiate_sheet_template","path":"root/U1","template":"module"}
        ]),
    );
    let svg = |path| {
        let out = engine
            .call("export", json!({"format":"schematic","sheet":path}))
            .unwrap();
        fs::read_to_string(out["svg"].as_str().unwrap()).unwrap()
    };
    let parent = svg("root");
    let tree = roxmltree::Document::parse(&parent).unwrap();
    for path in ["root/U1", "root/U10"] {
        let href = format!("schematic.svg?sheet={path}#port-VIN");
        assert!(
            tree.descendants()
                .any(|node| node.has_tag_name("a") && node.attribute("href") == Some(&href))
        );
        let text = svg(path);
        let child = roxmltree::Document::parse(&text).unwrap();
        assert_eq!(
            child
                .descendants()
                .filter(|node| node.attribute("id") == Some("port-VIN"))
                .count(),
            1
        );
    }
}

#[test]
fn nested_ports_return_to_their_exact_parent_with_prefix_sharing_siblings() {
    let run = Run::new("instance-parent-links", false);
    let project = run.root.join("parents.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"wrapper","name":"Wrapper"},
            {"op":"define_sheet_template","id":"leaf","name":"Leaf"},
            {"op":"set_sheet_template_children","id":"wrapper","children":[{"name":"leaf","template":"leaf"}]},
            {"op":"instantiate_sheet_template","path":"root/U","template":"wrapper"},
            {"op":"instantiate_sheet_template","path":"root/U10","template":"wrapper"}
        ]),
    );
    for (path, parent) in [("root/U/leaf", "root/U"), ("root/U10/leaf", "root/U10")] {
        let svg = engine
            .call("export", json!({"format":"schematic","sheet":path}))
            .unwrap();
        let text = fs::read_to_string(svg["svg"].as_str().unwrap()).unwrap();
        let tree = roxmltree::Document::parse(&text).unwrap();
        let link = tree
            .descendants()
            .find(|node| node.attribute("class") == Some("instance-parent"))
            .unwrap();
        let href = format!("schematic.svg?sheet={parent}");
        assert_eq!(link.attribute("href"), Some(href.as_str()));
    }
}

#[test]
fn schematic_placement_marker_disappears_after_the_symbol_is_placed() {
    let run = Run::new("template-placement-markers", false);
    let project = run.root.join("placement.etch");
    let engine = Engine::new(&project, None);
    apply(&engine, 0, two_template_terminals());
    let markers = || {
        let out = engine
            .call("export", json!({"format":"schematic","sheet":"root/U"}))
            .unwrap();
        fs::read_to_string(out["svg"].as_str().unwrap())
            .unwrap()
            .matches("class=\"placement-status\"")
            .count()
    };
    assert_eq!(markers(), 2);
    apply(
        &engine,
        1,
        json!([
            {"op":"place_component","id":"J1","at":[5,5],"rotation":0,"side":"top"},
            {"op":"place_component","id":"J2","at":[16,5],"rotation":0,"side":"top"}
        ]),
    );
    assert_eq!(markers(), 0);
}

#[test]
fn archived_hierarchy_links_open_every_sheet_without_a_viewer() {
    use std::io::Read;
    let run = Run::new("offline-sheet-index", false);
    let project = run.root.join("offline.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"wrapper","name":"Wrapper"},
            {"op":"define_sheet_template","id":"leaf","name":"Leaf","ports":[{"name":"VIN","net":"SUPPLY","direction":"input"}]},
            {"op":"set_sheet_template_children","id":"wrapper","children":[{"name":"leaf","template":"leaf"}]},
            {"op":"instantiate_sheet_template","path":"root/U","template":"wrapper"}
        ]),
    );
    let result = engine
        .call("export", json!({"format":"schematic_hierarchy"}))
        .unwrap();
    assert_eq!(result["sheets"], 3);
    let mut zip =
        zip::ZipArchive::new(fs::File::open(result["zip"].as_str().unwrap()).unwrap()).unwrap();
    let mut index = String::new();
    zip.by_name("index.html")
        .unwrap()
        .read_to_string(&mut index)
        .unwrap();
    assert!(index.contains("root/U/leaf"));
    let mut files = std::collections::BTreeMap::new();
    for name in index
        .split("href=\"")
        .skip(1)
        .map(|part| part.split('"').next().unwrap())
    {
        let mut svg = String::new();
        zip.by_name(name).unwrap().read_to_string(&mut svg).unwrap();
        files.insert(name.to_owned(), svg);
    }
    assert_eq!(files.len(), 3);
    for svg in files.values() {
        let tree = roxmltree::Document::parse(svg).unwrap();
        for href in tree.descendants().filter_map(|node| node.attribute("href")) {
            let (page, fragment) = href
                .split_once('#')
                .map_or((href, None), |(page, id)| (page, Some(id)));
            let target = roxmltree::Document::parse(&files[page]).unwrap();
            if let Some(id) = fragment {
                assert!(
                    target
                        .descendants()
                        .any(|node| node.attribute("id") == Some(id))
                );
            }
        }
    }
}

#[test]
fn hierarchy_filenames_are_case_safe_and_stable_when_a_sibling_is_added() {
    use std::io::Read;
    let run = Run::new("hierarchy-filenames", false);
    let project = run.root.join("names.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"cell","name":"Cell"},
            {"op":"instantiate_sheet_template","path":"root/U","template":"cell"},
            {"op":"instantiate_sheet_template","path":"root/u","template":"cell"}
        ]),
    );
    let names = || {
        let archive = engine
            .call("export", json!({"format":"schematic_hierarchy"}))
            .unwrap();
        let mut zip =
            zip::ZipArchive::new(fs::File::open(archive["zip"].as_str().unwrap()).unwrap())
                .unwrap();
        let mut index = String::new();
        zip.by_name("index.html")
            .unwrap()
            .read_to_string(&mut index)
            .unwrap();
        index
            .lines()
            .filter_map(|line| {
                let (name, body) = line.strip_prefix("<li><a href=\"")?.split_once("\">")?;
                Some((body.split_once(" · ")?.0.to_owned(), name.to_owned()))
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let before = names();
    assert_ne!(
        before["root/U"].to_ascii_lowercase(),
        before["root/u"].to_ascii_lowercase()
    );
    apply(
        &engine,
        1,
        json!([{"op":"instantiate_sheet_template","path":"root/A","template":"cell"}]),
    );
    let after = names();
    assert!(
        before
            .iter()
            .all(|(path, name)| after.get(path) == Some(name))
    );
}

#[test]
fn printable_tiles_keep_each_boundary_box_in_its_page_margins() {
    use std::io::Read;
    let run = Run::new("sheet-print-tiles", false);
    let project = run.root.join("print.etch");
    let engine = Engine::new(&project, None);
    let ports=(0..35).map(|index|json!({
        "name":format!("LONG_BOUNDARY_LABEL_{index}"),"net":format!("P{index}"),"direction":"input"
    })).collect::<Vec<_>>();
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"cell","name":"Cell","ports":ports},
            {"op":"instantiate_sheet_template","path":"root/U","template":"cell"}
        ]),
    );
    let result = engine
        .call("export", json!({"format":"schematic_print","sheet":"root"}))
        .unwrap();
    assert!(result["pages"].as_u64().unwrap() >= 2);
    let mut zip =
        zip::ZipArchive::new(fs::File::open(result["zip"].as_str().unwrap()).unwrap()).unwrap();
    let mut body = String::new();
    let page = format!("page-{:03}.svg", result["pages"].as_u64().unwrap());
    zip.by_name(&page)
        .unwrap()
        .read_to_string(&mut body)
        .unwrap();
    let tree = roxmltree::Document::parse(&body).unwrap();
    let bounds = tree
        .root_element()
        .attribute("viewBox")
        .unwrap()
        .split_whitespace()
        .map(|value| value.parse::<i32>().unwrap())
        .collect::<Vec<_>>();
    let boundary = tree
        .descendants()
        .find_map(|node| node.attribute("data-print-box"))
        .unwrap()
        .split_whitespace()
        .map(|value| value.parse::<i32>().unwrap())
        .collect::<Vec<_>>();
    assert!(bounds[0] < boundary[0] && bounds[1] < boundary[1]);
    assert!(bounds[0] + bounds[2] > boundary[0] + boundary[2]);
    assert!(bounds[1] + bounds[3] > boundary[1] + boundary[3]);
}

#[test]
fn schematic_history_diff_separates_port_reassignments_from_template_renames() {
    let run = Run::new("template-connectivity-diff", false);
    let project = run.root.join("diff.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"parent","name":"Parent"},
            {"op":"define_sheet_template","id":"cell","name":"Cell","ports":[{"name":"IN","net":"SIGNAL","direction":"input"}]},
            {"op":"set_sheet_template_nets","id":"parent","nets":["OLD","NEW"]},
            {"op":"set_sheet_template_children","id":"parent","children":[{"name":"sample","template":"cell"}]},
            {"op":"set_sheet_template_bindings","id":"parent","bindings":[{"child":"sample","port":"IN","parent_net":"OLD"}]},
            {"op":"instantiate_sheet_template","path":"root/U","template":"parent"}
        ]),
    );
    apply(
        &engine,
        1,
        json!([
            {"op":"rename_sheet_template","id":"cell","name":"Renamed"},
            {"op":"set_sheet_template_bindings","id":"parent","bindings":[{"child":"sample","port":"IN","parent_net":"NEW"}]}
        ]),
    );
    let result = engine
        .call(
            "inspect",
            json!({
                "view":"compare","revision":2,"against":1,"schematic_diff":true
            }),
        )
        .unwrap();
    let data = report(&result);
    assert_eq!(
        data["schematic_diff"]["instances"]["renamed_instances"],
        json!([
            {"path":"root/U/sample","before":"Cell","after":"Renamed"}
        ])
    );
    assert_eq!(
        data["schematic_diff"]["instances"]["port_reassignments"],
        json!([
            {"instance":"root/U/sample","port":"IN","before":"root/U/OLD","after":"root/U/NEW"}
        ])
    );
}

#[test]
fn schematic_diff_reports_multi_unit_gate_substitutions_separately_from_nets_and_layout() {
    let run = Run::new("multi-unit-diff", false);
    let project = run.root.join("multi-unit-diff.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"footprint","id":"ERC-GATES","revision":1,"description":"two gate symbol","source":"test",
             "pads":{"P1":{"at":[0,0],"diameter":1},"P2":{"at":[2,0],"diameter":1}}},
            {"op":"add_component","id":"U1","part":"ERC-GATES","library_revision":1},
            {"op":"define_symbol","id":"U1","name":"Two gates","pins":[
                {"number":"A/1","pad":"P1","label":"gate A","at":[-100,0],"kind":"passive"},
                {"number":"B/1","pad":"P2","label":"gate B","at":[100,0],"kind":"passive"}
            ]}
        ]),
    );
    apply(
        &engine,
        1,
        json!([{"op":"define_symbol","id":"U1","name":"Two gates","pins":[
            {"number":"A/1","pad":"P2","label":"gate A","at":[-100,0],"kind":"passive"},
            {"number":"B/1","pad":"P1","label":"gate B","at":[100,0],"kind":"passive"}
        ]}]),
    );
    let result = engine
        .call(
            "inspect",
            json!({"view":"compare","revision":2,"against":1,"schematic_diff":true}),
        )
        .unwrap();
    let data = report(&result);
    assert_eq!(
        data["schematic_diff"]["unit_substitutions"],
        json!([
            {"reference":"U1","unit":"A","before_pins":[["1","P1"]],"after_pins":[["1","P2"]]},
            {"reference":"U1","unit":"B","before_pins":[["1","P2"]],"after_pins":[["1","P1"]]}
        ])
    );
    assert_eq!(data["schematic_diff"]["nets"]["added"], json!([]));
    assert_eq!(data["schematic_diff"]["nets"]["removed"], json!([]));
    assert_eq!(data["schematic_diff"]["nets"]["modified"], json!([]));
}

#[test]
fn schematic_diff_classifies_electrical_findings_by_stable_pin_path() {
    let run = Run::new("erc-revision-diff", false);
    let project = run.root.join("erc-revision-diff.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"footprint","id":"ERC-DIFF","revision":1,"description":"ERC diff input","source":"test",
             "pads":{"IN":{"at":[0,0],"diameter":1},"OUT":{"at":[2,0],"diameter":1}}},
            {"op":"add_component","id":"U1","part":"ERC-DIFF","library_revision":1},
            {"op":"add_component","id":"R1","part":"ERC-DIFF","library_revision":1},
            {"op":"define_symbol","id":"U1","name":"Input","pins":[
                {"number":"1","pad":"IN","label":"IN","at":[-100,0],"kind":"input","required":true},
                {"number":"2","pad":"OUT","label":"unused","at":[100,0],"kind":"passive"}
            ]},
            {"op":"define_symbol","id":"R1","name":"Tie","pins":[
                {"number":"1","pad":"OUT","label":"OUT","at":[100,0],"kind":"passive"},
                {"number":"2","pad":"IN","label":"unused","at":[-100,0],"kind":"passive"}
            ]}
        ]),
    );
    apply(
        &engine,
        1,
        json!([{"op":"connect","net":"SIGNAL","pads":["U1.IN","R1.OUT"]}]),
    );
    let result = engine
        .call(
            "inspect",
            json!({"view":"compare","revision":2,"against":1,"schematic_diff":true}),
        )
        .unwrap();
    let findings = &report(&result)["schematic_diff"]["electrical_findings"];
    assert_eq!(findings["new"], json!([]));
    assert_eq!(findings["carried"], json!([]));
    assert_eq!(findings["cleared"][0]["code"], "floating_input");
    assert_eq!(findings["cleared"][0]["endpoint"], "U1.1");
}

#[test]
fn erc_waiver_suppresses_one_finding_and_keeps_its_reason_visible() {
    let run = Run::new("erc-waiver", false);
    let project = run.root.join("erc-waiver.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"footprint","id":"ERC-WAIVER","revision":1,"description":"waiver input","source":"test",
             "pads":{"IN":{"at":[0,0],"diameter":1}}},
            {"op":"add_component","id":"U1","part":"ERC-WAIVER","library_revision":1},
            {"op":"add_component","id":"U2","part":"ERC-WAIVER","library_revision":1},
            {"op":"define_symbol","id":"U1","name":"Input one","pins":[
                {"number":"1","pad":"IN","label":"IN","at":[-100,0],"kind":"input","required":true}
            ]},
            {"op":"define_symbol","id":"U2","name":"Input two","pins":[
                {"number":"1","pad":"IN","label":"IN","at":[-100,0],"kind":"input","required":true}
            ]}
        ]),
    );
    apply(
        &engine,
        1,
        json!([{"op":"waive_erc_finding","code":"floating_input","endpoint":"U1.1","reason":"Driven by the external harness during service mode."}]),
    );
    let result = engine
        .call("inspect", json!({"revision":2,"view":"erc"}))
        .unwrap();
    let data = report(&result);
    assert_eq!(
        data["issues"],
        json!([{"code":"floating_input","endpoint":"U2.1"}])
    );
    assert_eq!(
        data["waived_findings"],
        json!([
            {"code":"floating_input","endpoint":"U1.1","waiver_reason":"Driven by the external harness during service mode."}
        ])
    );
    apply(
        &engine,
        2,
        json!([{"op":"connect","net":"SERVICE","pads":["U1.IN","U2.IN"]}]),
    );
    let changed = engine
        .call("inspect", json!({"revision":3,"view":"erc"}))
        .unwrap();
    let changed = report(&changed);
    assert_eq!(changed["stale_waivers"][0]["code"], "floating_input");
    assert_eq!(changed["stale_waivers"][0]["endpoint"], "U1.1");
    assert!(changed["issues"].as_array().unwrap().is_empty());
}

#[test]
fn erc_waiver_scope_applies_to_one_reusable_sheet_only() {
    let run = Run::new("erc-waiver-scope", false);
    let project = run.root.join("erc-waiver-scope.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"footprint","id":"ERC-WAIVER-SCOPE","revision":1,"description":"scoped waiver","source":"test",
             "pads":{"IN":{"at":[0,0],"diameter":1}}},
            {"op":"add_component","id":"U1","part":"ERC-WAIVER-SCOPE","library_revision":1},
            {"op":"add_component","id":"U2","part":"ERC-WAIVER-SCOPE","library_revision":1},
            {"op":"define_symbol","id":"U1","name":"First input","pins":[
                {"number":"1","pad":"IN","label":"IN","at":[-100,0],"kind":"input","required":true}
            ]},
            {"op":"define_symbol","id":"U2","name":"Second input","pins":[
                {"number":"1","pad":"IN","label":"IN","at":[-100,0],"kind":"input","required":true}
            ]},
            {"op":"add_schematic_sheet","id":"A","name":"Reusable A"},
            {"op":"add_schematic_sheet","id":"B","name":"Reusable B"},
            {"op":"assign_symbol_sheet","id":"U1","sheet":"A"},
            {"op":"assign_symbol_sheet","id":"U2","sheet":"B"}
        ]),
    );
    apply(
        &engine,
        1,
        json!([{"op":"waive_erc_finding","code":"floating_input","endpoint":"U1.1","reason":"Harness drives this instance.","scope":"A"}]),
    );
    let selected = engine
        .call("inspect", json!({"revision":2,"view":"erc","sheet":"A"}))
        .unwrap();
    let selected = report(&selected);
    assert!(selected["issues"].as_array().unwrap().is_empty());
    assert_eq!(selected["waived_findings"][0]["endpoint"], "U1.1");
    let sibling = engine
        .call("inspect", json!({"revision":2,"view":"erc","sheet":"B"}))
        .unwrap();
    let sibling = report(&sibling);
    assert_eq!(sibling["issues"][0]["endpoint"], "U2.1");
    assert!(sibling["waived_findings"].as_array().unwrap().is_empty());
}

#[test]
fn symbol_role_preview_lists_new_findings_without_publishing_invalid_changes() {
    let run = Run::new("symbol-role-preview", false);
    let project = run.root.join("symbol-role-preview.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"footprint","id":"ERC-ROLE-PREVIEW","revision":1,"description":"role preview","source":"test",
             "pads":{"P1":{"at":[0,0],"diameter":1}}},
            {"op":"add_component","id":"U1","part":"ERC-ROLE-PREVIEW","library_revision":1},
            {"op":"define_symbol","id":"U1","name":"Role preview","pins":[
            {"number":"1","pad":"P1","label":"SIGNAL","at":[100,0],"kind":"passive","required":true}
            ]}
        ]),
    );
    let preview = engine
        .call(
            "inspect",
            json!({"revision":1,"view":"erc","preview_symbol_role":{
                "reference":"U1","pin":"1","role":"input"
            }}),
        )
        .unwrap();
    assert_eq!(preview["symbol_role_preview"]["accepted"], true);
    assert_eq!(preview["symbol_role_preview"]["persisted"], false);
    assert_eq!(
        preview["symbol_role_preview"]["new_findings"][0]["code"],
        "floating_input"
    );
    let rejected = engine.call(
        "inspect",
        json!({"revision":1,"view":"erc","preview_symbol_role":{
            "reference":"U1","pin":"missing","role":"input"
        }}),
    );
    assert!(rejected.is_err());
    assert_eq!(
        engine
            .call("inspect", json!({"revision":1,"view":"erc"}))
            .unwrap()["revision"],
        1
    );
}

#[test]
fn schematic_diff_keeps_finding_identity_across_symbol_label_and_reference_renames() {
    let run = Run::new("erc-reference-rename", false);
    let project = run.root.join("erc-reference-rename.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"footprint","id":"ERC-RENAME","revision":1,"description":"rename identity","source":"test",
             "pads":{"P1":{"at":[0,0],"diameter":1}}},
            {"op":"add_component","id":"U1","part":"ERC-RENAME","library_revision":1},
            {"op":"define_symbol","id":"U1","name":"Original input","pins":[
                {"number":"1","pad":"P1","label":"OLD LABEL","at":[100,0],"kind":"input","required":true}
            ]}
        ]),
    );
    apply(
        &engine,
        1,
        json!([
            {"op":"rename_component_reference","from":"U1","to":"U2"},
            {"op":"define_symbol","id":"U2","name":"Renamed input","pins":[
                {"number":"1","pad":"P1","label":"NEW LABEL","at":[100,0],"kind":"input","required":true}
            ]}
        ]),
    );
    let result = engine
        .call(
            "inspect",
            json!({"view":"compare","revision":2,"against":1,"schematic_diff":true}),
        )
        .unwrap();
    let findings = &report(&result)["schematic_diff"]["electrical_findings"];
    assert_eq!(findings["new"], json!([]));
    assert_eq!(findings["cleared"], json!([]));
    assert_eq!(findings["carried"][0]["before"]["endpoint"], "U1.1");
    assert_eq!(findings["carried"][0]["after"]["endpoint"], "U2.1");
}

#[test]
fn erc_cli_and_mcp_reports_match_paths_rules_and_waiver_state() {
    let run = Run::new("erc-clients", false);
    let project = run.root.join("erc-clients.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"footprint","id":"ERC-CLIENTS","revision":1,"description":"client comparison","source":"test",
             "pads":{"IN":{"at":[0,0],"diameter":1}}},
            {"op":"add_component","id":"U1","part":"ERC-CLIENTS","library_revision":1},
            {"op":"add_component","id":"U2","part":"ERC-CLIENTS","library_revision":1},
            {"op":"define_symbol","id":"U1","name":"Input one","pins":[
                {"number":"1","pad":"IN","label":"IN","at":[100,0],"kind":"input","required":true}
            ]},
            {"op":"define_symbol","id":"U2","name":"Input two","pins":[
                {"number":"1","pad":"IN","label":"IN","at":[100,0],"kind":"input","required":true}
            ]}
        ]),
    );
    apply(
        &engine,
        1,
        json!([{"op":"waive_erc_finding","code":"floating_input","endpoint":"U1.1","reason":"External fixture driver."}]),
    );
    let cli = Command::new(BIN)
        .args(["inspect", project.to_str().unwrap(), "2", "--erc"])
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli_report = report(&serde_json::from_slice::<Value>(&cli.stdout).unwrap());
    let mut session = mcp::Session::spawn(BIN, &project, &run.root.join("mcp-artifacts"), None);
    let mcp_report = report(
        &session
            .tool("inspect", json!({"revision":2,"view":"erc"}))
            .0,
    );
    for field in [
        "issues",
        "waived_findings",
        "stale_waivers",
        "pins",
        "unit_coverage",
    ] {
        assert_eq!(
            cli_report[field], mcp_report[field],
            "ERC client mismatch for {field}"
        );
    }
    assert_eq!(cli_report["issues"][0]["code"], "floating_input");
    assert_eq!(cli_report["issues"][0]["endpoint"], "U2.1");
    assert_eq!(cli_report["waived_findings"][0]["endpoint"], "U1.1");
    session.close();
}

#[test]
fn reusable_sheet_instances_report_typed_source_and_destination_interfaces() {
    let run = Run::new("typed-interfaces", false);
    let project = run.root.join("typed-interfaces.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"source","name":"Source interface","ports":[
                {"name":"SIGNAL","net":"OUT","direction":"output","role":"source"}
            ]},
            {"op":"define_sheet_template","id":"destination","name":"Destination interface","ports":[
                {"name":"SIGNAL","net":"IN","direction":"input","role":"destination"}
            ]},
            {"op":"define_sheet_template","id":"fixture","name":"Harness fixture"},
            {"op":"set_sheet_template_children","id":"fixture","children":[
                {"name":"source_end","template":"source"},
                {"name":"destination_end","template":"destination"}
            ]},
            {"op":"instantiate_sheet_template","path":"root/harness","template":"fixture"}
        ]),
    );
    let response = engine
        .call("inspect", json!({"revision":1,"view":"sheet_templates"}))
        .unwrap();
    let data = report(&response);
    assert_eq!(
        data["interfaces"],
        json!([
            {"instance":"root/harness/destination_end","port":"SIGNAL","role":"destination"},
            {"instance":"root/harness/source_end","port":"SIGNAL","role":"source"}
        ])
    );
}

#[test]
fn logical_contact_keys_follow_physical_pads_when_pin_rows_are_reordered() {
    let run = Run::new("contact-keys", false);
    let project = run.root.join("contact-keys.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"connector","name":"Connector","ports":[]},
            {"op":"set_sheet_template_nets","id":"connector","nets":["PWR","RETURN"]},
            {"op":"set_sheet_template_symbols","id":"connector","symbols":[
                {"local_ref":"J1","part":"POWER-2","library_revision":1}
            ]},
            {"op":"set_sheet_template_contact_keys","id":"connector","local_ref":"J1","contacts":[
                {"pin":"POS","key":"SUPPLY"},{"pin":"GND","key":"RETURN"}
            ]},
            {"op":"set_sheet_template_pins","id":"connector","connections":[
                {"pin":"J1.POS","net":"PWR"},{"pin":"J1.GND","net":"RETURN"}
            ]},
            {"op":"instantiate_sheet_template","path":"root/J","template":"connector"}
        ]),
    );
    apply(
        &engine,
        1,
        json!([
            {"op":"set_sheet_template_contact_keys","id":"connector","local_ref":"J1","contacts":[
                {"pin":"GND","key":"RETURN"},{"pin":"POS","key":"SUPPLY"}
            ]},
            {"op":"set_sheet_template_pins","id":"connector","connections":[
                {"pin":"J1.GND","net":"RETURN"},{"pin":"J1.POS","net":"PWR"}
            ]}
        ]),
    );
    let response = engine
        .call("inspect", json!({"revision":2,"view":"sheet_templates"}))
        .unwrap();
    let data = report(&response);
    let contacts = data["pins"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pin| {
            (
                pin["pad"].as_str().unwrap(),
                pin["contact_key"].as_str().unwrap(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    assert_eq!(contacts["POS"], "SUPPLY");
    assert_eq!(contacts["GND"], "RETURN");
}

#[test]
fn mating_connector_preview_detects_reversed_contacts_and_missing_required_contact() {
    let run = Run::new("mating-preview", false);
    let project = run.root.join("mating-preview.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"source","name":"Source","ports":[
                {"name":"OUT","net":"OUT","direction":"output","role":"source"}
            ]},
            {"op":"define_sheet_template","id":"destination","name":"Destination","ports":[
                {"name":"IN","net":"IN","direction":"input","role":"destination"}
            ]},
            {"op":"set_sheet_template_nets","id":"source","nets":["RETURN"]},
            {"op":"set_sheet_template_nets","id":"destination","nets":["RETURN"]},
            {"op":"set_sheet_template_symbols","id":"source","symbols":[
                {"local_ref":"J1","part":"POWER-2","library_revision":1}
            ]},
            {"op":"set_sheet_template_symbols","id":"destination","symbols":[
                {"local_ref":"J1","part":"POWER-2","library_revision":1}
            ]},
            {"op":"set_sheet_template_contact_keys","id":"source","local_ref":"J1","contacts":[
                {"pin":"POS","key":"VCC"},{"pin":"GND","key":"RETURN"}
            ]},
            {"op":"set_sheet_template_contact_keys","id":"destination","local_ref":"J1","contacts":[
                {"pin":"GND","key":"VCC"},{"pin":"POS","key":"RETURN"}
            ]},
            {"op":"set_sheet_template_pins","id":"source","connections":[
                {"pin":"J1.POS","net":"OUT"},{"pin":"J1.GND","net":"RETURN"}
            ]},
            {"op":"set_sheet_template_pins","id":"destination","connections":[
                {"pin":"J1.POS","net":"IN"},{"pin":"J1.GND","net":"RETURN"}
            ]},
            {"op":"instantiate_sheet_template","path":"root/SRC","template":"source"},
            {"op":"instantiate_sheet_template","path":"root/DST","template":"destination"}
        ]),
    );
    let response = engine
        .call(
            "inspect",
            json!({"revision":1,"view":"sheet_templates",
        "mating_connector_preview":{"source_instance":"root/SRC","destination_instance":"root/DST",
            "required_contacts":["VCC","RETURN","SIGNAL"]}}),
        )
        .unwrap();
    let preview = &response["mating_connector_preview"];
    assert_eq!(preview["accepted"], false);
    assert_eq!(preview["mismatched_numbering"].as_array().unwrap().len(), 2);
    assert_eq!(
        preview["unmatched_required"],
        json!([
            {"contact":"SIGNAL","missing_from_source":true,"missing_from_destination":true}
        ])
    );
}

#[test]
fn template_contacts_distinguish_spares_from_connected_reserved_contacts() {
    let run = Run::new("contact-reservation", false);
    let project = run.root.join("contact-reservation.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"connector","name":"Connector"},
            {"op":"set_sheet_template_nets","id":"connector","nets":["BUS"]},
            {"op":"set_sheet_template_symbols","id":"connector","symbols":[
                {"local_ref":"J1","part":"R-0805","library_revision":1}
            ]},
            {"op":"set_sheet_template_contact_keys","id":"connector","local_ref":"J1","contacts":[
                {"pin":"1","key":"OPTIONAL_SPARE","state":"spare"},
                {"pin":"2","key":"RESERVED_TEST","state":"reserved"}
            ]},
            {"op":"instantiate_sheet_template","path":"root/J","template":"connector"}
        ]),
    );
    let before = fs::read(&project).unwrap();
    let rejected = engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"set_sheet_template_pins","id":"connector","connections":[
                    {"pin":"J1.2","net":"BUS"}
                ]}
            ]}),
        )
        .unwrap_err();
    assert!(rejected.to_string().contains("reserved connector contact"));
    assert_eq!(fs::read(&project).unwrap(), before);
    let response = engine
        .call("inspect", json!({"revision":1,"view":"sheet_templates"}))
        .unwrap();
    let contacts = report(&response)["contacts"].as_array().unwrap().clone();
    assert!(contacts.iter().any(|contact| {
        contact["key"] == "OPTIONAL_SPARE"
            && contact["state"] == "spare"
            && contact["connected"] == false
    }));
    assert!(contacts.iter().any(|contact| {
        contact["key"] == "RESERVED_TEST"
            && contact["state"] == "reserved"
            && contact["connected"] == false
    }));
}

#[test]
fn mating_connector_map_preserves_pair_shield_and_return_groups() {
    let run = Run::new("conductor-groups", false);
    let project = run.root.join("conductor-groups.etch");
    let engine = Engine::new(&project, None);
    let contacts = json!([
        {"pin":"VBUS","key":"POWER"},
        {"pin":"DM","key":"DATA_MINUS","group":"usb_pair"},
        {"pin":"DP","key":"DATA_PLUS","group":"usb_pair"},
        {"pin":"GND","key":"RETURN","group":"common_return"},
        {"pin":"SHIELD","key":"SHIELD","group":"shield"}
    ]);
    let pins = |net| {
        json!([
            {"pin":"J1.VBUS","net":net},
            {"pin":"J1.DM","net":"DM"},
            {"pin":"J1.DP","net":"DP"},
            {"pin":"J1.GND","net":"GND"},
            {"pin":"J1.SHIELD","net":"SHIELD"}
        ])
    };
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"source","name":"Source","ports":[
                {"name":"OUT","net":"OUT","direction":"output","role":"source"}
            ]},
            {"op":"define_sheet_template","id":"destination","name":"Destination","ports":[
                {"name":"IN","net":"IN","direction":"input","role":"destination"}
            ]},
            {"op":"set_sheet_template_nets","id":"source","nets":["DM","DP","GND","SHIELD"]},
            {"op":"set_sheet_template_nets","id":"destination","nets":["DM","DP","GND","SHIELD"]},
            {"op":"set_sheet_template_symbols","id":"source","symbols":[{"local_ref":"J1","part":"USB-CABLE","library_revision":1}]},
            {"op":"set_sheet_template_symbols","id":"destination","symbols":[{"local_ref":"J1","part":"USB-CABLE","library_revision":1}]},
            {"op":"set_sheet_template_contact_keys","id":"source","local_ref":"J1","contacts":contacts},
            {"op":"set_sheet_template_contact_keys","id":"destination","local_ref":"J1","contacts":contacts},
            {"op":"set_sheet_template_pins","id":"source","connections":pins("OUT")},
            {"op":"set_sheet_template_pins","id":"destination","connections":pins("IN")},
            {"op":"instantiate_sheet_template","path":"root/SRC","template":"source"},
            {"op":"instantiate_sheet_template","path":"root/DST","template":"destination"}
        ]),
    );
    let response = engine
        .call(
            "inspect",
            json!({"revision":1,"view":"sheet_templates",
        "mating_connector_preview":{"source_instance":"root/SRC","destination_instance":"root/DST",
            "required_contacts":["POWER","DATA_MINUS","DATA_PLUS","RETURN","SHIELD"]}}),
        )
        .unwrap();
    let matched = response["mating_connector_preview"]["matched_contacts"]
        .as_array()
        .unwrap();
    for (key, group) in [
        ("DATA_MINUS", "usb_pair"),
        ("DATA_PLUS", "usb_pair"),
        ("RETURN", "common_return"),
        ("SHIELD", "shield"),
    ] {
        let contact = matched
            .iter()
            .find(|entry| entry["contact"] == key)
            .unwrap();
        assert_eq!(contact["source_group"], group);
        assert_eq!(contact["destination_group"], group);
    }
}

#[test]
fn interface_revision_diff_attributes_added_and_removed_required_contacts() {
    let run = Run::new("interface-contact-diff", false);
    let project = run.root.join("interface-contact-diff.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"source","name":"Source interface","ports":[
                {"name":"OUT","net":"OUT","direction":"output","role":"source"}
            ]},
            {"op":"set_sheet_template_symbols","id":"source","symbols":[
                {"local_ref":"J1","part":"POWER-2","library_revision":1}
            ]},
            {"op":"set_sheet_template_contact_keys","id":"source","local_ref":"J1","contacts":[
                {"pin":"POS","key":"VCC"},{"pin":"GND","key":"RETURN"}
            ]},
            {"op":"instantiate_sheet_template","path":"root/CONN","template":"source"}
        ]),
    );
    apply(
        &engine,
        1,
        json!([
            {"op":"set_sheet_template_contact_keys","id":"source","local_ref":"J1","contacts":[
                {"pin":"POS","key":"VCC"},{"pin":"GND","key":"SENSE"}
            ]}
        ]),
    );
    let response = engine
        .call(
            "inspect",
            json!({"view":"compare","revision":2,"against":1,"schematic_diff":true}),
        )
        .unwrap();
    let changes = &report(&response)["schematic_diff"]["interface_contact_changes"];
    assert_eq!(changes["added_required_contacts"][0]["key"], "SENSE");
    assert_eq!(changes["removed_required_contacts"][0]["key"], "RETURN");
    assert_eq!(changes["affected_interfaces"], json!(["root/CONN"]));
}

#[test]
fn harness_definition_exports_deterministic_explicit_conductor_endpoints() {
    let run = Run::new("harness-schedule", false);
    let project = run.root.join("harness-schedule.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"source","name":"Source","ports":[
                {"name":"OUT","net":"OUT","direction":"output","role":"source"}
            ]},
            {"op":"define_sheet_template","id":"destination","name":"Destination","ports":[
                {"name":"IN","net":"IN","direction":"input","role":"destination"}
            ]},
            {"op":"set_sheet_template_nets","id":"source","nets":["RETURN"]},
            {"op":"set_sheet_template_nets","id":"destination","nets":["RETURN"]},
            {"op":"set_sheet_template_symbols","id":"source","symbols":[{"local_ref":"J1","part":"POWER-2","library_revision":1}]},
            {"op":"set_sheet_template_symbols","id":"destination","symbols":[{"local_ref":"J1","part":"POWER-2","library_revision":1}]},
            {"op":"set_sheet_template_contact_keys","id":"source","local_ref":"J1","contacts":[
                {"pin":"POS","key":"VCC"},{"pin":"GND","key":"RETURN"}
            ]},
            {"op":"set_sheet_template_contact_keys","id":"destination","local_ref":"J1","contacts":[
                {"pin":"POS","key":"VCC"},{"pin":"GND","key":"RETURN"}
            ]},
            {"op":"set_sheet_template_pins","id":"source","connections":[
                {"pin":"J1.POS","net":"OUT"},{"pin":"J1.GND","net":"RETURN"}
            ]},
            {"op":"set_sheet_template_pins","id":"destination","connections":[
                {"pin":"J1.POS","net":"IN"},{"pin":"J1.GND","net":"RETURN"}
            ]},
            {"op":"instantiate_sheet_template","path":"root/SRC","template":"source"},
            {"op":"instantiate_sheet_template","path":"root/DST","template":"destination"},
            {"op":"define_harness","id":"H1","source_instance":"root/SRC","destination_instance":"root/DST","contacts":["VCC","RETURN"]}
        ]),
    );
    let response = engine
        .call("inspect", json!({"revision":1,"view":"sheet_templates"}))
        .unwrap();
    let schedules = report(&response)["wiring_schedules"].clone();
    assert_eq!(schedules[0]["id"], "H1");
    let conductors = schedules[0]["conductors"].as_array().unwrap();
    assert_eq!(conductors[0]["contact"], "RETURN");
    assert_eq!(conductors[1]["contact"], "VCC");
    assert_eq!(conductors[1]["source"]["endpoint"], "J1.POS");
    assert_eq!(conductors[1]["destination"]["instance"], "root/DST");
    let response_report = report(&response);
    let wiring_list = response_report["wiring_list"].as_array().unwrap();
    assert_eq!(wiring_list.len(), 2);
    assert_eq!(wiring_list[0]["contact"], "RETURN");
    assert_eq!(wiring_list[0]["signal"], "root/SRC/RETURN");
    assert_eq!(wiring_list[0]["conductor_id"], "H1:RETURN:1");
    let repeated = engine
        .call("inspect", json!({"revision":1,"view":"sheet_templates"}))
        .unwrap();
    assert_eq!(
        report(&repeated)["wiring_list"],
        report(&response)["wiring_list"]
    );
    let copper_before = engine
        .call("inspect", json!({"revision":1,"view":"copper"}))
        .unwrap();
    apply(
        &engine,
        1,
        json!([{"op":"set_harness_variant","id":"H1","variant":"standard",
        "assignments":[{"contact":"VCC","conductor":"PWR"},{"contact":"RETURN","conductor":"RET"}]}]),
    );
    apply(
        &engine,
        2,
        json!([{"op":"set_harness_variant","id":"H1","variant":"alternate",
        "assignments":[{"contact":"VCC","conductor":"AUX"},{"contact":"RETURN","conductor":"RET"}]}]),
    );
    let variants = engine
        .call("inspect", json!({"revision":3,"view":"sheet_templates"}))
        .unwrap();
    assert_eq!(
        report(&variants)["harness_variants"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        report(&variants)["harness_variants"][0]["variant"],
        "alternate"
    );
    let copper_after = engine
        .call("inspect", json!({"revision":3,"view":"copper"}))
        .unwrap();
    assert_eq!(copper_before["copper"], copper_after["copper"]);
    apply(
        &engine,
        3,
        json!([{"op":"assembly_variant","name":"standard","populate":{}}]),
    );
    let assembly = engine
        .call(
            "inspect",
            json!({"revision":4,"view":"assembly","variant":"standard"}),
        )
        .unwrap();
    assert_eq!(assembly["harness_wiring_evidence"]["variant"], "standard");
    assert_eq!(
        assembly["harness_wiring_evidence"]["harnesses"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        assembly["harness_wiring_evidence"]["harnesses"][0]["assignments"]["VCC"],
        "PWR"
    );
    etchline::project::with_project(&project, false, |history| {
        let bundle = etchline::fab::Bundle::build_with_options(
            etchline::fab::Snapshot::select(history, Some(4))?,
            etchline::fab::Options {
                variant: Some("standard"),
                ..Default::default()
            },
        )?;
        let manifest: Value = serde_json::from_str(&bundle.files()["manifest.json"])?;
        let evidence_file = manifest["assembly"]["harness_wiring"]["file"]
            .as_str()
            .unwrap();
        assert_eq!(evidence_file, "harness-wiring.json");
        let evidence: Value = serde_json::from_str(&bundle.files()[evidence_file])?;
        assert_eq!(evidence["revision"], 4);
        assert_eq!(evidence["variant"], "standard");
        assert_eq!(evidence["harnesses"].as_array().unwrap().len(), 1);
        Ok(())
    })
    .unwrap();
    let selected = engine
        .call(
            "inspect",
            json!({"revision":4,"view":"sheet_templates","harness":"H1","variant":"standard"}),
        )
        .unwrap();
    let cli_view = report(&selected)["selected_harness"].clone();
    let mut mcp = mcp::Session::spawn(BIN, &project, &run.root.join("mcp-artifacts"), None);
    let (mcp_selected, _) = mcp.tool(
        "inspect",
        json!({
            "revision":4,"view":"sheet_templates","harness":"H1","variant":"standard"
        }),
    );
    let mcp_view = report(&mcp_selected)["selected_harness"].clone();
    assert_eq!(cli_view["roles"], mcp_view["roles"]);
    assert_eq!(cli_view["wiring"], mcp_view["wiring"]);
    assert_eq!(cli_view["variant"], mcp_view["variant"]);
}

#[test]
fn harness_wye_reports_a_disconnected_branch_without_creating_continuity() {
    let run = Run::new("harness-wye", false);
    let project = run.root.join("harness-wye.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"source","name":"Source","ports":[
                {"name":"OUT","net":"OUT","direction":"output","role":"source"}
            ]},
            {"op":"define_sheet_template","id":"destination","name":"Destination","ports":[
                {"name":"IN","net":"IN","direction":"input","role":"destination"}
            ]},
            {"op":"define_sheet_template","id":"destination_open","name":"Destination with open branch","ports":[
                {"name":"IN","net":"IN","direction":"input","role":"destination"}
            ]},
            {"op":"set_sheet_template_nets","id":"source","nets":["RETURN"]},
            {"op":"set_sheet_template_nets","id":"destination","nets":["RETURN"]},
            {"op":"set_sheet_template_nets","id":"destination_open","nets":["RETURN"]},
            {"op":"set_sheet_template_symbols","id":"source","symbols":[{"local_ref":"J1","part":"POWER-2","library_revision":1}]},
            {"op":"set_sheet_template_symbols","id":"destination","symbols":[{"local_ref":"J1","part":"POWER-2","library_revision":1}]},
            {"op":"set_sheet_template_symbols","id":"destination_open","symbols":[{"local_ref":"J1","part":"POWER-2","library_revision":1}]},
            {"op":"set_sheet_template_contact_keys","id":"source","local_ref":"J1","contacts":[{"pin":"POS","key":"SHIELD"},{"pin":"GND","key":"RETURN"}]},
            {"op":"set_sheet_template_contact_keys","id":"destination","local_ref":"J1","contacts":[{"pin":"POS","key":"SHIELD"},{"pin":"GND","key":"RETURN"}]},
            {"op":"set_sheet_template_contact_keys","id":"destination_open","local_ref":"J1","contacts":[{"pin":"POS","key":"SHIELD"},{"pin":"GND","key":"RETURN"}]},
            {"op":"set_sheet_template_pins","id":"source","connections":[{"pin":"J1.POS","net":"OUT"},{"pin":"J1.GND","net":"RETURN"}]},
            {"op":"set_sheet_template_pins","id":"destination","connections":[{"pin":"J1.POS","net":"IN"},{"pin":"J1.GND","net":"RETURN"}]},
            {"op":"set_sheet_template_pins","id":"destination_open","connections":[{"pin":"J1.GND","net":"RETURN"}]},
            {"op":"instantiate_sheet_template","path":"root/SRC","template":"source"},
            {"op":"instantiate_sheet_template","path":"root/LEFT","template":"destination"},
            {"op":"instantiate_sheet_template","path":"root/RIGHT","template":"destination_open"},
            {"op":"define_harness","id":"W1","source_instance":"root/SRC","destination_instance":"root/LEFT",
                "branch_instances":["root/RIGHT"],"contacts":["SHIELD","RETURN"]},
            {"op":"set_harness_termination","id":"W1","instance":"root/SRC","contact":"SHIELD","termination":"grounded"},
            {"op":"set_harness_termination","id":"W1","instance":"root/LEFT","contact":"SHIELD","termination":"open"}
        ]),
    );
    let response = engine
        .call("inspect", json!({"revision":1,"view":"sheet_templates"}))
        .unwrap();
    let schedule = &report(&response)["wiring_schedules"][0];
    let shield = schedule["conductors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|wire| wire["contact"] == "SHIELD")
        .unwrap();
    assert_eq!(shield["source"]["termination"], "grounded");
    let left = shield["branches"]
        .as_array()
        .unwrap()
        .iter()
        .find(|branch| branch["instance"] == "root/LEFT")
        .unwrap();
    assert_eq!(left["destination"]["termination"], "open");
    let right = shield["branches"]
        .as_array()
        .unwrap()
        .iter()
        .find(|branch| branch["instance"] == "root/RIGHT")
        .unwrap();
    assert_eq!(right["connected"], false);
    assert_eq!(right["destination"], Value::Null);
}

#[test]
fn two_board_mating_study_replays_continuity_reserved_contacts_and_shielding() {
    let run = Run::new("two-board-mating-study", false);
    let project = run.root.join("mating-study.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"source","name":"Controller","ports":[
                {"name":"OUT","net":"OUT","direction":"output","role":"source"}
            ]},
            {"op":"define_sheet_template","id":"destination","name":"Sensor","ports":[
                {"name":"IN","net":"IN","direction":"input","role":"destination"}
            ]},
            {"op":"set_sheet_template_symbols","id":"source","symbols":[
                {"local_ref":"J1","part":"POWER-2","library_revision":1}
            ]},
            {"op":"set_sheet_template_symbols","id":"destination","symbols":[
                {"local_ref":"J1","part":"POWER-2","library_revision":1}
            ]},
            {"op":"set_sheet_template_contact_keys","id":"source","local_ref":"J1","contacts":[
                {"pin":"POS","key":"SHIELD"},{"pin":"GND","key":"PARK","state":"reserved","required":false}
            ]},
            {"op":"set_sheet_template_contact_keys","id":"destination","local_ref":"J1","contacts":[
                {"pin":"POS","key":"SHIELD"},{"pin":"GND","key":"PARK","state":"reserved","required":false}
            ]},
            {"op":"set_sheet_template_pins","id":"source","connections":[{"pin":"J1.POS","net":"OUT"}]},
            {"op":"set_sheet_template_pins","id":"destination","connections":[{"pin":"J1.POS","net":"IN"}]},
            {"op":"instantiate_sheet_template","path":"root/CTRL","template":"source"},
            {"op":"instantiate_sheet_template","path":"root/SENSOR","template":"destination"},
            {"op":"define_harness","id":"H1","source_instance":"root/CTRL","destination_instance":"root/SENSOR","contacts":["SHIELD"]},
            {"op":"set_harness_termination","id":"H1","instance":"root/CTRL","contact":"SHIELD","termination":"grounded"},
            {"op":"set_harness_termination","id":"H1","instance":"root/SENSOR","contact":"SHIELD","termination":"open"}
        ]),
    );
    let response = engine
        .call(
            "inspect",
            json!({"revision":1,"view":"sheet_templates",
        "harness":"H1"}),
        )
        .unwrap();
    let selected = &report(&response)["selected_harness"];
    assert_eq!(selected["wiring"].as_array().unwrap().len(), 1);
    assert_eq!(selected["wiring"][0]["source"]["instance"], "root/CTRL");
    assert_eq!(
        selected["wiring"][0]["destination"]["instance"],
        "root/SENSOR"
    );
    assert_eq!(
        selected["schedule"]["conductors"][0]["source"]["termination"],
        "grounded"
    );
    assert_eq!(
        selected["schedule"]["conductors"][0]["destination"]["termination"],
        "open"
    );
    let inventory = report(&response)["contacts"].as_array().unwrap().clone();
    assert_eq!(
        inventory
            .iter()
            .filter(|contact| contact["key"] == "PARK"
                && contact["state"] == "reserved"
                && contact["connected"] == false)
            .count(),
        2
    );
}

#[test]
fn mating_preview_rejects_reversed_polarity_but_accepts_equivalent_return_contacts() {
    let run = Run::new("interface-polarity", false);
    let project = run.root.join("interface-polarity.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"source","name":"Source","ports":[
                {"name":"OUT","net":"OUT","direction":"output","role":"source"}
            ]},
            {"op":"define_sheet_template","id":"destination","name":"Destination","ports":[
                {"name":"IN","net":"IN","direction":"input","role":"destination"}
            ]},
            {"op":"set_sheet_template_nets","id":"source","nets":["RETURN"]},
            {"op":"set_sheet_template_nets","id":"destination","nets":["GROUND"]},
            {"op":"set_sheet_template_symbols","id":"source","symbols":[{"local_ref":"J1","part":"POWER-2","library_revision":1}]},
            {"op":"set_sheet_template_symbols","id":"destination","symbols":[{"local_ref":"J1","part":"POWER-2","library_revision":1}]},
            {"op":"set_sheet_template_contact_keys","id":"source","local_ref":"J1","contacts":[
                {"pin":"POS","key":"VCC","polarity":"positive"},
                {"pin":"GND","key":"RETURN","polarity":"return","equivalence_group":"common_return"}
            ]},
            {"op":"set_sheet_template_contact_keys","id":"destination","local_ref":"J1","contacts":[
                {"pin":"POS","key":"VCC","polarity":"negative"},
                {"pin":"GND","key":"GROUND","polarity":"return","equivalence_group":"common_return"}
            ]},
            {"op":"set_sheet_template_pins","id":"source","connections":[{"pin":"J1.POS","net":"OUT"},{"pin":"J1.GND","net":"RETURN"}]},
            {"op":"set_sheet_template_pins","id":"destination","connections":[{"pin":"J1.POS","net":"IN"},{"pin":"J1.GND","net":"GROUND"}]},
            {"op":"instantiate_sheet_template","path":"root/SRC","template":"source"},
            {"op":"instantiate_sheet_template","path":"root/DST","template":"destination"}
        ]),
    );
    let response = engine
        .call(
            "inspect",
            json!({"revision":1,"view":"sheet_templates",
        "mating_connector_preview":{"source_instance":"root/SRC","destination_instance":"root/DST",
            "required_contacts":["VCC","RETURN"]}}),
        )
        .unwrap();
    let preview = &response["mating_connector_preview"];
    assert_eq!(preview["accepted"], false);
    assert_eq!(preview["polarity_mismatches"][0]["contact"], "VCC");
    assert_eq!(
        preview["equivalent_contacts"][0]["source_contact"],
        "RETURN"
    );
    assert_eq!(
        preview["equivalent_contacts"][0]["destination_contact"],
        "GROUND"
    );
    assert_eq!(preview["unmatched_required"], json!([]));
}

#[test]
fn mating_preview_accounts_for_backside_mounting_and_keying() {
    let run = Run::new("interface-orientation", false);
    let project = run.root.join("interface-orientation.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"source","name":"Source","ports":[
                {"name":"OUT","net":"OUT","direction":"output","role":"source"}
            ]},
            {"op":"define_sheet_template","id":"destination","name":"Destination","ports":[
                {"name":"IN","net":"IN","direction":"input","role":"destination"}
            ]},
            {"op":"set_sheet_template_symbols","id":"source","symbols":[{"local_ref":"J1","part":"POWER-2","library_revision":1}]},
            {"op":"set_sheet_template_symbols","id":"destination","symbols":[{"local_ref":"J1","part":"POWER-2","library_revision":1}]},
            {"op":"set_sheet_template_contact_keys","id":"source","local_ref":"J1","contacts":[
                {"pin":"POS","key":"A","mating_position":1,"mounting_side":"front","keying":"polarized"},
                {"pin":"GND","key":"B","mating_position":2,"mounting_side":"front","keying":"polarized"}
            ]},
            {"op":"set_sheet_template_contact_keys","id":"destination","local_ref":"J1","contacts":[
                {"pin":"POS","key":"A","mating_position":1,"mounting_side":"back","keying":"polarized"},
                {"pin":"GND","key":"B","mating_position":2,"mounting_side":"back","keying":"polarized"}
            ]},
            {"op":"set_sheet_template_pins","id":"source","connections":[{"pin":"J1.POS","net":"OUT"},{"pin":"J1.GND","net":"OUT"}]},
            {"op":"set_sheet_template_pins","id":"destination","connections":[{"pin":"J1.POS","net":"IN"},{"pin":"J1.GND","net":"IN"}]},
            {"op":"instantiate_sheet_template","path":"root/SRC","template":"source"},
            {"op":"instantiate_sheet_template","path":"root/DST","template":"destination"}
        ]),
    );
    let preview = engine
        .call(
            "inspect",
            json!({"revision":1,"view":"sheet_templates",
        "mating_connector_preview":{"source_instance":"root/SRC","destination_instance":"root/DST",
            "required_contacts":["A","B"]}}),
        )
        .unwrap();
    let preview = &preview["mating_connector_preview"];
    assert_eq!(preview["accepted"], false);
    assert_eq!(
        preview["orientation_mismatches"].as_array().unwrap().len(),
        1
    );
    assert_eq!(preview["keying_mismatches"], json!([]));
    let assembly_report = report(
        &engine
            .call("inspect", json!({"revision":1,"view":"sheet_templates"}))
            .unwrap(),
    );
    let assembly = assembly_report["connector_table"].as_array().unwrap();
    assert!(assembly.iter().any(|row| row["instance"] == "root/DST"
        && row["marking"] == "A"
        && row["mounting_side"] == "back"
        && row["assembly_position"] == -1));
    assert!(assembly.iter().any(|row| row["instance"] == "root/SRC"
        && row["marking"] == "A"
        && row["assembly_position"] == 1));
    apply(
        &engine,
        1,
        json!([{"op":"set_sheet_template_contact_keys","id":"destination","local_ref":"J1","contacts":[
            {"pin":"POS","key":"A","mating_position":2,"mounting_side":"back","keying":"polarized"},
            {"pin":"GND","key":"B","mating_position":1,"mounting_side":"back","keying":"polarized"}
        ]}]),
    );
    let corrected = engine
        .call(
            "inspect",
            json!({"revision":2,"view":"sheet_templates",
        "mating_connector_preview":{"source_instance":"root/SRC","destination_instance":"root/DST",
            "required_contacts":["A","B"]}}),
        )
        .unwrap();
    assert_eq!(corrected["mating_connector_preview"]["accepted"], true);
}

#[test]
fn hierarchical_interface_reports_an_unbound_connector_contact_by_instance_path() {
    let run = Run::new("unbound-interface-contact", false);
    let project = run.root.join("unbound-interface-contact.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"define_sheet_template","id":"connector","name":"Connector","ports":[
                {"name":"SUPPLY","net":"SUPPLY","direction":"output","role":"source"}
            ]},
            {"op":"set_sheet_template_symbols","id":"connector","symbols":[
                {"local_ref":"J1","part":"POWER-2","library_revision":1}
            ]},
            {"op":"set_sheet_template_contact_keys","id":"connector","local_ref":"J1","contacts":[
                {"pin":"POS","key":"VCC"}
            ]},
            {"op":"instantiate_sheet_template","path":"root/POWER","template":"connector"}
        ]),
    );
    let response = engine
        .call("inspect", json!({"revision":1,"view":"sheet_templates"}))
        .unwrap();
    let findings = report(&response)["unbound_interface_contacts"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["diagnostic"], "unbound_connector_contact");
    assert_eq!(findings[0]["instance"], "root/POWER");
    assert_eq!(findings[0]["contact"], "VCC");
    assert_eq!(findings[0]["label_issue"], false);
}

#[test]
fn schematic_archive_flags_export_the_linked_and_printable_workflows() {
    let run = Run::new("schematic-archive-cli", false);
    let project = run.root.join("cli.etch");
    let engine = Engine::new(&project, None);
    apply(&engine, 0, two_template_terminals());
    let path = project.to_str().unwrap();
    let cli = |args: &[&str]| {
        let output = Command::new(BIN).args(args).output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let linked = cli(&["export", path, "1", "--schematic-hierarchy"]);
    assert_eq!(linked["index"], "index.html");
    let printed = cli(&[
        "export",
        path,
        "1",
        "--schematic-print",
        "--sheet",
        "root/U",
    ]);
    assert_eq!(printed["index"], "print.html");
}

#[test]
fn schematic_distinguishes_open_drain_and_bidirectional_driver_rules() {
    let run = Run::new("open-drain-erc", false);
    let project = run.root.join("open-drain.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"footprint","id":"ERC-BUS","revision":1,"description":"ERC bus test","source":"test",
              "pads":{"OD1":{"at":[0,0],"diameter":1},"OD2":{"at":[2,0],"diameter":1},
                       "PU":{"at":[4,0],"diameter":1},"OD3":{"at":[6,0],"diameter":1},
                       "PP":{"at":[8,0],"diameter":1},"IO":{"at":[10,0],"diameter":1}}},
            {"op":"add_component","id":"U1","part":"ERC-BUS","library_revision":1},
            {"op":"define_symbol","id":"U1","name":"Open drain bus","pins":[
                {"number":"1","pad":"OD1","label":"SDA A","at":[-100,0],"kind":"open_drain"},
                {"number":"2","pad":"OD2","label":"SDA B","at":[-100,20],"kind":"open_drain"},
                {"number":"3","pad":"PU","label":"PULLUP","at":[-100,40],"kind":"power_out"},
                {"number":"4","pad":"OD3","label":"FAULT","at":[-100,60],"kind":"open_drain"},
                {"number":"5","pad":"PP","label":"PUSH PULL","at":[-100,80],"kind":"output"},
                {"number":"6","pad":"IO","label":"DATA IO","at":[-100,100],"kind":"bidirectional"}
            ]},
            {"op":"connect_pins","net":"I2C","pins":["U1.1","U1.2","U1.3"]},
            {"op":"connect_pins","net":"FAULT","pins":["U1.4","U1.5"]},
            {"op":"generate_schematic"}
        ]),
    );
    let inspection = report(
        &engine
            .call("inspect", json!({"revision":1,"view":"schematic"}))
            .unwrap(),
    );
    assert_eq!(inspection["pins"]["U1.1"]["kind"], "open_drain");
    assert_eq!(inspection["pins"]["U1.6"]["kind"], "bidirectional");
    assert!(
        !inspection["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| { issue["net"] == "I2C" && issue["code"] == "pin_direction_conflict" })
    );
    assert!(
        inspection["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| {
                issue["net"] == "FAULT"
                    && issue["code"] == "pin_direction_conflict"
                    && issue["directions"] == json!(["open_drain", "output"])
            })
    );
    apply(
        &engine,
        1,
        json!([{"op":"disconnect_pins","net":"FAULT","pins":["U1.4","U1.5"]}]),
    );
    let resolved = report(
        &engine
            .call("inspect", json!({"revision":2,"view":"erc"}))
            .unwrap(),
    );
    assert!(
        !resolved["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| { issue["net"] == "FAULT" && issue["code"] == "pin_direction_conflict" })
    );
}

#[test]
fn schematic_tri_state_enables_resolve_exclusive_drivers_and_flag_contention() {
    let run = Run::new("tri-state-erc", false);
    let project = run.root.join("tri-state.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"footprint","id":"ERC-TRI","revision":1,"description":"tri-state test","source":"test",
              "pads":{"A":{"at":[0,0],"diameter":1},"B":{"at":[2,0],"diameter":1}}},
            {"op":"add_component","id":"U1","part":"ERC-TRI","library_revision":1},
            {"op":"define_symbol","id":"U1","name":"Tri-state pair","pins":[
                {"number":"1","pad":"A","label":"Driver A","at":[-100,0],"kind":"tri_state"},
                {"number":"2","pad":"B","label":"Driver B","at":[-100,20],"kind":"tri_state_disabled"}
            ]},
            {"op":"connect_pins","net":"SHARED","pins":["U1.1","U1.2"]},
            {"op":"generate_schematic"}
        ]),
    );
    let inspect = |revision| {
        report(
            &engine
                .call("inspect", json!({"revision":revision,"view":"schematic"}))
                .unwrap(),
        )
    };
    let exclusive = inspect(1);
    assert!(
        !exclusive["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| { issue["net"] == "SHARED" && issue["code"] == "pin_direction_conflict" })
    );
    assert_eq!(exclusive["pins"]["U1.1"]["kind"], "tri_state");
    assert_eq!(exclusive["pins"]["U1.2"]["kind"], "tri_state_disabled");
    apply(
        &engine,
        1,
        json!([{"op":"define_symbol","id":"U1","name":"Tri-state pair","pins":[
            {"number":"1","pad":"A","label":"Driver A","at":[-100,0],"kind":"tri_state"},
            {"number":"2","pad":"B","label":"Driver B","at":[-100,20],"kind":"tri_state"}
        ]}]),
    );
    let simultaneous = inspect(2);
    assert!(
        simultaneous["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| {
                issue["net"] == "SHARED"
                    && issue["code"] == "pin_direction_conflict"
                    && issue["directions"] == json!(["tri_state", "tri_state"])
            })
    );
}

#[test]
fn schematic_power_roles_distinguish_sources_passive_ties_and_sink_only_rails() {
    let run = Run::new("power-role-erc", false);
    let project = run.root.join("power-roles.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"add_component","id":"C1","part":"C-0805","library_revision":1},
            {"op":"add_component","id":"C2","part":"C-0805","library_revision":1},
            {"op":"add_component","id":"R1","part":"R-0805","library_revision":1},
            {"op":"add_component","id":"U1","part":"C-0805","library_revision":1},
            {"op":"define_symbol","id":"C1","name":"Powered load and tie","pins":[
                {"number":"1","pad":"1","label":"VCC","at":[-100,0],"kind":"power_in"},
                {"number":"2","pad":"2","label":"TIE","at":[-100,20],"kind":"passive"}
            ]},
            {"op":"define_symbol","id":"C2","name":"Sink only","pins":[
                {"number":"1","pad":"1","label":"VDD","at":[-100,0],"kind":"power_in"}
            ]},
            {"op":"define_symbol","id":"R1","name":"Passive tie","pins":[
                {"number":"1","pad":"1","label":"A","at":[-100,0],"kind":"passive"},
                {"number":"2","pad":"2","label":"B","at":[-100,20],"kind":"passive"}
            ]},
            {"op":"define_symbol","id":"U1","name":"Rail source","pins":[
                {"number":"1","pad":"1","label":"VCC","at":[-100,0],"kind":"power_out"}
            ]},
            {"op":"connect_pins","net":"VCC","pins":["U1.1","C1.1","R1.1"]},
            {"op":"connect_pins","net":"TIE","pins":["C1.2","R1.2"]},
            {"op":"connect_pins","net":"SINK_ONLY","pins":["C2.1"]}
        ]),
    );
    let result = report(
        &engine
            .call("inspect", json!({"revision":1,"view":"erc"}))
            .unwrap(),
    );
    let roles = &result["power_roles"];
    assert_eq!(roles["VCC"]["sources"], json!(["U1.1"]));
    assert_eq!(roles["VCC"]["sinks"], json!(["C1.1"]));
    assert_eq!(roles["VCC"]["passive_ties"], json!(["R1.1"]));
    assert_eq!(roles["VCC"]["powered"], true);
    assert_eq!(roles["TIE"]["sources"], json!([]));
    assert_eq!(roles["TIE"]["sinks"], json!([]));
    assert_eq!(roles["TIE"]["passive_ties"], json!(["C1.2", "R1.2"]));
    assert_eq!(roles["TIE"]["powered"], false);
    assert_eq!(roles["SINK_ONLY"]["sinks"], json!(["C2.1"]));
    assert_eq!(roles["SINK_ONLY"]["powered"], false);
    assert!(
        result["issues"].as_array().unwrap().iter().any(|issue| {
            issue["code"] == "unpowered_power_input" && issue["net"] == "SINK_ONLY"
        })
    );
}

#[test]
fn schematic_ports_report_exact_incompatible_voltage_domain_paths() {
    let run = Run::new("voltage-domain-erc", false);
    let project = run.root.join("voltage-domains.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"add_component","id":"C1","part":"C-0805","library_revision":1},
            {"op":"connect_pins","net":"ROOT_VDD","pins":["C1.1"]},
            {"op":"connect_pins","net":"RADIO_VDD","pins":["C1.2"]},
            {"op":"add_schematic_sheet","id":"radio","name":"Radio"},
            {"op":"schematic_port","sheet":"root","name":"SUPPLY","net":"ROOT_VDD","direction":"output","voltage_domain":"3V3"},
            {"op":"schematic_port","sheet":"radio","name":"SUPPLY","net":"RADIO_VDD","direction":"input","voltage_domain":"1V8"},
            {"op":"bind_schematic_port","child_sheet":"radio","port_name":"SUPPLY"}
        ]),
    );
    let report_at = |revision| {
        report(
            &engine
                .call("inspect", json!({"revision":revision,"view":"erc"}))
                .unwrap(),
        )
    };
    let mismatch = report_at(1);
    let finding = mismatch["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|issue| issue["code"] == "voltage_domain_mismatch")
        .unwrap();
    assert_eq!(finding["parent_instance"], "root");
    assert_eq!(finding["child_instance"], "radio");
    assert_eq!(finding["parent_port"], "root/SUPPLY");
    assert_eq!(finding["child_port"], "radio/SUPPLY");
    assert_eq!(finding["parent_domain"], "3V3");
    assert_eq!(finding["child_domain"], "1V8");
    apply(
        &engine,
        1,
        json!([{"op":"schematic_port","sheet":"radio","name":"SUPPLY","net":"RADIO_VDD","direction":"input","voltage_domain":"3V3"}]),
    );
    assert!(
        !report_at(2)["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| { issue["code"] == "voltage_domain_mismatch" })
    );
}

#[test]
fn level_shifter_checks_domain_direction_and_rejects_swapped_signal_pins() {
    let run = Run::new("level-shifter-erc", false);
    let project = run.root.join("level-shifter.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"footprint","id":"ERC-LS","revision":1,"description":"level shifter","source":"test",
              "pads":{"IN":{"at":[0,0],"diameter":1},"OUT":{"at":[2,0],"diameter":1}}},
            {"op":"add_component","id":"U1","part":"ERC-LS","library_revision":1},
            {"op":"define_symbol","id":"U1","name":"1V8 to 3V3 level shifter","pins":[
                {"number":"1","pad":"IN","label":"A","at":[-100,0],"kind":"level_shift_input"},
                {"number":"2","pad":"OUT","label":"B","at":[100,0],"kind":"level_shift_output"}
            ]},
            {"op":"connect_pins","net":"LOW_SIDE","pins":["U1.1"]},
            {"op":"connect_pins","net":"HIGH_SIDE","pins":["U1.2"]},
            {"op":"schematic_port","sheet":"root","name":"LOW_SIDE","net":"LOW_SIDE","direction":"input","voltage_domain":"1V8"},
            {"op":"schematic_port","sheet":"root","name":"HIGH_SIDE","net":"HIGH_SIDE","direction":"output","voltage_domain":"3V3"},
            {"op":"declare_level_shifter","id":"U1","input_pin":"1","output_pin":"2","from_domain":"1V8","to_domain":"3V3"}
        ]),
    );
    let inspect = |revision| {
        report(
            &engine
                .call("inspect", json!({"revision":revision,"view":"erc"}))
                .unwrap(),
        )
    };
    let valid = inspect(1);
    assert!(!valid["issues"].as_array().unwrap().iter().any(|issue| {
        issue["code"] == "reversed_level_shifter"
            || issue["code"] == "level_shifter_domain_mismatch"
    }));
    let reversed = engine
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"declare_level_shifter","id":"U1",
                "input_pin":"1","output_pin":"2","from_domain":"3V3","to_domain":"1V8"}]}),
        )
        .unwrap();
    let reversed_revision = reversed["revision"].as_u64().unwrap();
    assert!(
        inspect(reversed_revision)["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| {
                issue["code"] == "reversed_level_shifter"
                    && issue["input_pin"] == "U1.1"
                    && issue["output_pin"] == "U1.2"
            })
    );
    let before = fs::read(&project).unwrap();
    let error = engine
        .call(
            "apply",
            json!({"revision":reversed_revision,"edits":[{"op":"declare_level_shifter","id":"U1",
                "input_pin":"2","output_pin":"1","from_domain":"1V8","to_domain":"3V3"}]}),
        )
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("must point from a level_shift_input")
    );
    assert_eq!(fs::read(&project).unwrap(), before);
}

#[test]
fn schematic_bias_intent_resolves_inputs_but_ordinary_resistance_does_not() {
    let run = Run::new("bias-role-erc", false);
    let project = run.root.join("bias-roles.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"footprint","id":"ERC-INPUTS","revision":1,"description":"bias tests","source":"test",
              "pads":{"I1":{"at":[0,0],"diameter":1},"I2":{"at":[2,0],"diameter":1},"I3":{"at":[4,0],"diameter":1}}},
            {"op":"add_component","id":"U1","part":"ERC-INPUTS","library_revision":1},
            {"op":"add_component","id":"R1","part":"R-0805","library_revision":1},
            {"op":"add_component","id":"R2","part":"R-0805","library_revision":1},
            {"op":"add_component","id":"R3","part":"R-0805","library_revision":1},
            {"op":"define_symbol","id":"U1","name":"Enable inputs","pins":[
                {"number":"1","pad":"I1","label":"FLOAT","at":[-100,0],"kind":"enable_input","required":true},
                {"number":"2","pad":"I2","label":"PULL UP","at":[-100,20],"kind":"enable_input","required":true},
                {"number":"3","pad":"I3","label":"PULL DOWN","at":[-100,40],"kind":"enable_input","required":true}
            ]},
            {"op":"define_symbol","id":"R1","name":"Ordinary resistor","pins":[
                {"number":"1","pad":"1","label":"A","at":[-100,0],"kind":"passive"},
                {"number":"2","pad":"2","label":"B","at":[100,0],"kind":"passive"}
            ]},
            {"op":"define_symbol","id":"R2","name":"Pull-up resistor","pins":[
                {"number":"1","pad":"1","label":"A","at":[-100,0],"kind":"pull_up"},
                {"number":"2","pad":"2","label":"B","at":[100,0],"kind":"passive"}
            ]},
            {"op":"define_symbol","id":"R3","name":"Pull-down resistor","pins":[
                {"number":"1","pad":"1","label":"A","at":[-100,0],"kind":"pull_down"},
                {"number":"2","pad":"2","label":"B","at":[100,0],"kind":"passive"}
            ]},
            {"op":"connect_pins","net":"FLOAT_ENABLE","pins":["U1.1","R1.1"]},
            {"op":"connect_pins","net":"FLOAT_RETURN","pins":["R1.2"]},
            {"op":"connect_pins","net":"PULLUP_ENABLE","pins":["U1.2","R2.1"]},
            {"op":"connect_pins","net":"PULLUP_RAIL","pins":["R2.2"]},
            {"op":"connect_pins","net":"PULLDOWN_ENABLE","pins":["U1.3","R3.1"]},
            {"op":"connect_pins","net":"PULLDOWN_RAIL","pins":["R3.2"]}
        ]),
    );
    let result = report(
        &engine
            .call("inspect", json!({"revision":1,"view":"erc"}))
            .unwrap(),
    );
    let floating: Vec<_> = result["issues"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|issue| issue["code"] == "floating_input")
        .map(|issue| issue["endpoint"].as_str().unwrap())
        .collect();
    assert_eq!(floating, ["U1.1"]);
    assert_eq!(
        result["bias_roles"]["PULLUP_ENABLE"]["pull_up"],
        json!(["R2.1"])
    );
    assert_eq!(
        result["bias_roles"]["PULLDOWN_ENABLE"]["pull_down"],
        json!(["R3.1"])
    );
}

#[test]
fn erc_pin_report_distinguishes_unused_outputs_from_manufacturer_no_connects() {
    let run = Run::new("expected-pin-function", false);
    let engine = Engine::new(run.root.join("pin-functions.etch"), None);
    apply(
        &engine,
        0,
        json!([
            {"op":"add_component","id":"U1","part":"C-0805","library_revision":1},
            {"op":"define_symbol","id":"U1","name":"Documented pin functions","pins":[
                {"number":"OUT","pad":"1","label":"Unused output","at":[-100,0],"kind":"output"},
                {"number":"NC","label":"No connect","at":[-100,20],"kind":"no_connect"}
            ]},
            {"op":"generate_schematic"}
        ]),
    );
    let result = report(
        &engine
            .call("inspect", json!({"revision":1,"view":"erc"}))
            .unwrap(),
    );
    assert_eq!(result["pins"]["U1.OUT"]["expected_function"], "output");
    assert_eq!(result["pins"]["U1.OUT"]["no_connect"], false);
    assert_eq!(result["pins"]["U1.NC"]["expected_function"], "no_connect");
    assert_eq!(result["pins"]["U1.NC"]["no_connect"], true);
}

#[test]
fn multi_unit_symbol_reports_complete_unit_pad_coverage_and_rejects_duplicate_assignment() {
    let run = Run::new("multi-unit-symbol", false);
    let project = run.root.join("multi-unit.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"footprint","id":"ERC-MULTI","revision":1,"description":"two-unit symbol","source":"test",
              "pads":{"P1":{"at":[0,0],"diameter":1},"P2":{"at":[2,0],"diameter":1},
                       "P3":{"at":[4,0],"diameter":1},"P4":{"at":[6,0],"diameter":1}}},
            {"op":"add_component","id":"U1","part":"ERC-MULTI","library_revision":1},
            {"op":"define_symbol","id":"U1","name":"Two logical units","pins":[
                {"number":"A/1","pad":"P1","label":"A1","at":[-100,0],"kind":"input"},
                {"number":"A/2","pad":"P2","label":"A2","at":[100,0],"kind":"output"},
                {"number":"B/1","pad":"P3","label":"B1","at":[-100,24],"kind":"input"},
                {"number":"B/2","pad":"P4","label":"B2","at":[100,24],"kind":"output"}
            ]}
        ]),
    );
    let result = report(
        &engine
            .call("inspect", json!({"revision":1,"view":"erc"}))
            .unwrap(),
    );
    assert_eq!(result["unit_coverage"]["U1"]["A"][0]["number"], "1");
    assert_eq!(result["unit_coverage"]["U1"]["A"][0]["pad"], "P1");
    assert_eq!(result["unit_coverage"]["U1"]["B"][1]["number"], "2");
    assert_eq!(result["unit_coverage"]["U1"]["B"][1]["pad"], "P4");
    assert_eq!(result["pins"]["U1.A/1"]["unit"], "A");
    assert_eq!(result["pins"]["U1.B/1"]["unit"], "B");

    let before = fs::read(&project).unwrap();
    let conflict = engine
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"define_symbol","id":"U1","name":"Conflicting units","pins":[
                {"number":"A/1","pad":"P1","label":"A1","at":[-100,0]},
                {"number":"A/2","pad":"P2","label":"A2","at":[100,0]},
                {"number":"B/1","pad":"P3","label":"B1","at":[-100,24]},
                {"number":"B/2","pad":"P3","label":"B2 duplicate","at":[100,24]}
            ]}]}),
        )
        .unwrap_err();
    assert!(
        conflict
            .to_string()
            .contains("multiple symbol pins map to pad P3")
    );
    assert_eq!(fs::read(&project).unwrap(), before);
}

#[test]
fn shared_power_pads_create_one_board_connection_and_keep_each_unit_reference() {
    let run = Run::new("shared-power-unit", false);
    let project = run.root.join("shared-power.etch");
    let engine = Engine::new(&project, None);
    apply(
        &engine,
        0,
        json!([
            {"op":"footprint","id":"ERC-SHARED","revision":1,"description":"shared power pad","source":"test",
              "pads":{"PWR":{"at":[0,0],"diameter":1},"GND":{"at":[2,0],"diameter":1},
                       "SIG":{"at":[4,0],"diameter":1}}},
            {"op":"add_component","id":"U1","part":"ERC-SHARED","library_revision":1},
            {"op":"add_component","id":"C1","part":"C-0805","library_revision":1},
            {"op":"define_symbol","id":"U1","name":"Shared power unit","pins":[
                {"number":"A/1","pad":"PWR","label":"VCC A","at":[-100,0],"kind":"power_out"},
                {"number":"B/1","pad":"PWR","label":"VCC B","at":[-100,24],"kind":"power_out"},
                {"number":"A/2","pad":"GND","label":"GND","at":[100,0],"kind":"passive"},
                {"number":"B/2","pad":"SIG","label":"SIG","at":[100,24],"kind":"input"}
            ]},
            {"op":"define_symbol","id":"C1","name":"Rail load","pins":[
                {"number":"1","pad":"1","label":"VCC","at":[-100,0],"kind":"power_in"},
                {"number":"2","pad":"2","label":"GND","at":[100,0],"kind":"passive"}
            ]},
            {"op":"connect_pins","net":"VCC","pins":["U1.A/1","U1.B/1","C1.1"]},
            {"op":"generate_schematic"}
        ]),
    );
    let result = report(
        &engine
            .call("inspect", json!({"revision":1,"view":"schematic"}))
            .unwrap(),
    );
    assert_eq!(result["nets"]["VCC"], json!(["C1.1", "U1.PWR"]));
    assert_eq!(result["pins"]["U1.A/1"]["pad"], "PWR");
    assert_eq!(result["pins"]["U1.B/1"]["pad"], "PWR");
    assert_eq!(result["pins"]["U1.A/1"]["unit"], "A");
    assert_eq!(result["pins"]["U1.B/1"]["unit"], "B");
    assert_eq!(
        result["power_roles"]["VCC"]["sources"],
        json!(["U1.A/1", "U1.B/1"])
    );
    assert!(
        !result["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| { issue["code"] == "multiple_outputs" && issue["net"] == "VCC" })
    );
}

#[test]
fn multi_unit_gate_swaps_require_matching_pin_functions() {
    let run = Run::new("gate-swap-erc", false);
    let project = run.root.join("gate-swap.etch");
    let engine = Engine::new(&project, None);
    let pins = |a1: &str, a2: &str, b1: &str| {
        json!([
            {"number":"A/1","pad":a1,"label":"A output 1","at":[-100,0],"kind":"output"},
            {"number":"A/2","pad":a2,"label":"A output 2","at":[100,0],"kind":"output"},
            {"number":"B/1","pad":b1,"label":"B input","at":[-100,24],"kind":"input"}
        ])
    };
    apply(
        &engine,
        0,
        json!([
            {"op":"footprint","id":"ERC-GATES","revision":1,"description":"gate swap test","source":"test",
              "pads":{"P1":{"at":[0,0],"diameter":1},"P2":{"at":[2,0],"diameter":1},
                       "P3":{"at":[4,0],"diameter":1}}},
            {"op":"add_component","id":"U1","part":"ERC-GATES","library_revision":1},
            {"op":"define_symbol","id":"U1","name":"Two outputs and an input","pins":pins("P1", "P2", "P3")}
        ]),
    );
    let swapped = engine
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"define_symbol","id":"U1","name":"Compatible output swap",
                "pins":pins("P2", "P1", "P3")}]}),
        )
        .unwrap();
    assert_eq!(swapped["revision"], 2);
    assert_eq!(
        report(&engine.call("inspect", json!({"view":"erc"})).unwrap())["unit_coverage"]["U1"]["A"]
            [0]["pad"],
        "P2"
    );
    let before = fs::read(&project).unwrap();
    let conflict = engine
        .call(
            "apply",
            json!({"revision":2,"edits":[{"op":"define_symbol","id":"U1","name":"Output input swap",
                "pins":pins("P3", "P1", "P2")}]}),
        )
        .unwrap_err();
    assert!(conflict.to_string().contains("different function"));
    assert_eq!(fs::read(&project).unwrap(), before);
}

#[test]
fn electrical_contract_power_domains_report_exact_hierarchical_crossing_and_boundary() {
    let run = Run::new("electrical-contract-power-domains", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/power_domains.json")).unwrap();
    apply(&engine, 0, fixture);
    let inspect = |revision| {
        with_project(&path, false, |project| {
            project.electrical_contracts_report(revision)
        })
        .unwrap()
    };
    let first = inspect(1);
    assert_eq!(
        first["contracts"][0]["interface_bindings"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        first["contracts"][0]["findings"],
        json!([{"kind":"power_domain_discontinuity",
        "parent_port_path":"root/rack/rail","child_port_path":"root/rack/load/vin",
        "from_domain":"core","to_domain":"io"}])
    );
    apply(
        &engine,
        1,
        json!([{"op":"set_electrical_contract_power_boundaries","id":"power-interface",
        "boundaries":[{"instance":"root/rack/load","port":"vin","from_domain":"core","to_domain":"io"}]}]),
    );
    let second = inspect(2);
    assert_eq!(
        second["contracts"][0]["power_domain_crossings"][0]["declared_boundary"],
        true
    );
    assert_eq!(second["contracts"][0]["findings"], json!([]));
    assert_eq!(inspect(1), first);
}

#[test]
fn electrical_contract_identity_survives_reopen_and_instance_path_change() {
    let run = Run::new("electrical-contract-identity", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/contract_identity.json")).unwrap();
    apply(&engine, 0, fixture["initial"].clone());
    let inspect = |revision| {
        with_project(&path, false, |project| {
            project.electrical_contracts_report(revision)
        })
        .unwrap()
    };
    assert_eq!(inspect(1), inspect(1));
    assert_eq!(
        inspect(1)["contracts"][0],
        json!({
            "id":"regulated-power","template":"regulator","instance_paths":["root/old"]
        })
    );
    apply(&engine, 1, fixture["rename"].clone());
    assert_eq!(
        inspect(2)["contracts"][0],
        json!({
            "id":"regulated-power","template":"regulator","instance_paths":["root/new"]
        })
    );
    assert_eq!(
        inspect(1)["contracts"][0]["instance_paths"],
        json!(["root/old"])
    );
    assert_eq!(
        engine.call("tx", json!({"action":"format"})).unwrap()["format"],
        295
    );
}

#[test]
fn required_contract_boundary_ports_report_a_role_or_the_exact_missing_path() {
    let run = Run::new("required-contract-roles", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/boundary_roles.json")).unwrap();
    apply(&engine, 0, fixture);
    let inspect = |revision| {
        with_project(&path, false, |project| {
            project.electrical_contracts_report(revision)
        })
        .unwrap()
    };
    let incomplete = inspect(1);
    let interface = &incomplete["contracts"][0];
    assert_eq!(
        interface["boundary_ports"],
        json!({"drive":"source","sense":null})
    );
    assert!(interface["findings"].as_array().unwrap().contains(&json!({
        "kind":"missing_boundary_role","port_path":"root/unit/sense"
    })));
    apply(
        &engine,
        1,
        json!([{"op":"set_electrical_contract_ports","id":"interface","ports":[
            {"port":"drive","role":"source"},{"port":"sense","role":"destination"}
        ]}]),
    );
    let complete = inspect(2);
    let interface = &complete["contracts"][0];
    assert_eq!(
        interface["boundary_ports"],
        json!({"drive":"source","sense":"destination"})
    );
    assert!(
        !interface["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| finding["kind"] == "missing_boundary_role")
    );
}

#[test]
fn differential_contract_pair_reports_mapped_and_split_mate_paths() {
    let run = Run::new("differential-contract-pair", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/differential_interface.json")).unwrap();
    apply(&engine, 0, fixture);
    let inspect = |revision| {
        with_project(&path, false, |project| {
            project.electrical_contracts_report(revision)
        })
        .unwrap()
    };
    let mapped = &inspect(1)["contracts"][0];
    assert_eq!(
        mapped["interface_pairs"],
        json!([{
            "first_port_path":"root/pair_demo/leaf/input","second_port_path":"root/pair_demo/leaf/return",
            "first_net":"root/pair_demo/a_supply_net","second_net":"root/pair_demo/a_sense_net","status":"mapped"
        }])
    );
    assert_eq!(mapped["findings"], json!([]));

    apply(
        &engine,
        1,
        json!([{"op":"set_sheet_template_bindings","id":"pair_wrapper","bindings":[
            {"child":"leaf","port":"input","parent_net":"a_supply_net"}
        ]}]),
    );
    let split = &inspect(2)["contracts"][0];
    assert_eq!(split["interface_pairs"][0]["status"], "split");
    assert!(split["findings"].as_array().unwrap().contains(&json!({
        "kind":"split_pair_missing_mate","port_path":"root/pair_demo/leaf/return",
        "mate_port_path":"root/pair_demo/leaf/input"
    })));
}

#[test]
fn named_contract_interface_resolves_parent_net_and_identifies_unmapped_port() {
    let run = Run::new("contract-interface-binding", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    apply(
        &engine,
        0,
        serde_json::from_str(include_str!("fixtures/intent/interface_binding.json")).unwrap(),
    );
    let report = with_project(&path, false, |project| {
        project.electrical_contracts_report(1)
    })
    .unwrap();
    let interface = &report["contracts"][0];
    let binding = &interface["interface_bindings"][0];
    assert_eq!(binding["port_path"], "root/rack/load/vin");
    assert_eq!(binding["parent_net"], "root/rack/supply");
    let canonical = with_project(&path, false, |project| {
        Ok(project.board(1)?.schematic.resolved_template_nets()?["root/rack/load/vin"].clone())
    })
    .unwrap();
    assert_eq!(binding["canonical_net"], canonical);
    assert_eq!(
        interface["findings"],
        json!([{
            "kind":"unmapped_boundary_port","port_path":"root/rack/load/sense"
        }])
    );
}

#[test]
fn nested_contract_inherits_along_bound_branch_and_leaves_parallel_sibling_isolated() {
    let run = Run::new("nested-contract-inheritance", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    apply(
        &engine,
        0,
        serde_json::from_str(include_str!("fixtures/intent/nested_contracts.json")).unwrap(),
    );
    let report = with_project(&path, false, |project| {
        project.electrical_contracts_report(1)
    })
    .unwrap();
    assert_eq!(
        report["contracts"][0]["inherited_ports"],
        json!([
            {"port_path":"root/unit/wired/in","origin_port":"root/unit/intent","role":"destination"},
            {"port_path":"root/unit/wired/leaf/terminal","origin_port":"root/unit/intent","role":"destination"}
        ])
    );
    let expanded = with_project(&path, false, |project| {
        project.board(1)?.schematic.resolved_template_nets()
    })
    .unwrap();
    assert!(expanded.contains_key("root/unit/independent/leaf/local"));
}

#[test]
fn contract_override_is_instance_scoped_and_rejects_undeclared_ports() {
    let run = Run::new("contract-instance-override", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    apply(
        &engine,
        0,
        serde_json::from_str(include_str!("fixtures/intent/contract_override.json")).unwrap(),
    );
    let report = with_project(&path, false, |project| {
        project.electrical_contracts_report(1)
    })
    .unwrap();
    let contract = &report["contracts"][0];
    assert_eq!(contract["boundary_ports"], json!({"sense":null}));
    assert_eq!(
        contract["instance_overrides"]["root/first"],
        json!({"sense":"destination"})
    );
    assert_eq!(
        contract["findings"],
        json!([
            {"kind":"missing_boundary_role","port_path":"root/second/sense"}
        ])
    );
    let error = engine.call("apply",json!({"revision":1,"edits":[{
        "op":"set_electrical_contract_instance_ports","id":"interface","instance":"root/first",
        "ports":[{"port":"other","role":"destination"}]
    }]})).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("not declared by electrical contract")
    );
}

#[test]
fn contract_boundary_direction_accepts_input_to_output_and_reports_both_reversed_paths() {
    let run = Run::new("contract-boundary-direction", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/direction_boundary.json")).unwrap();
    apply(&engine, 0, fixture.clone());
    let report = with_project(&path, false, |project| {
        project.electrical_contracts_report(1)
    })
    .unwrap();
    assert_eq!(report["contracts"][0]["findings"], json!([]));
    apply(
        &engine,
        1,
        json!([
            {"op":"define_sheet_template","id":"reverse-wrapper","name":"Reverse wrapper","ports":[
                {"name":"boundary","net":"signal","direction":"output"}
            ]},
            {"op":"define_sheet_template","id":"receiver","name":"Receiver","ports":[
                {"name":"input","net":"local","direction":"input"}
            ]},
            {"op":"set_sheet_template_children","id":"reverse-wrapper","children":[{"name":"child","template":"receiver"}]},
            {"op":"set_sheet_template_bindings","id":"reverse-wrapper","bindings":[
                {"child":"child","port":"input","parent_net":"signal"}
            ]},
            {"op":"define_electrical_contract","id":"reverse-contract","template":"receiver"},
            {"op":"set_electrical_contract_ports","id":"reverse-contract","ports":[
                {"port":"input","role":"destination"}
            ]},
            {"op":"instantiate_sheet_template","path":"root/reversed","template":"reverse-wrapper"}
        ]),
    );
    let report = with_project(&path, false, |project| {
        project.electrical_contracts_report(2)
    })
    .unwrap();
    let findings = report["contracts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|contract| contract["id"] == "reverse-contract")
        .unwrap()["findings"]
        .clone();
    assert!(findings.as_array().unwrap().contains(&json!({
        "kind":"boundary_direction_mismatch",
        "parent_port_path":"root/reversed/boundary",
        "child_port_path":"root/reversed/child/input",
        "parent_direction":"output",
        "child_direction":"input"
    })));
}

#[test]
fn identical_local_contract_pins_are_isolated_between_template_instances() {
    let run = Run::new("intent-instance-isolation", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/instance_isolation.json")).unwrap();
    apply(&engine, 0, fixture);
    let report = with_project(&path, false, |project| {
        project.electrical_contracts_report(1)
    })
    .unwrap();

    let contract = &report["contracts"][0];
    assert_eq!(
        contract["instance_paths"],
        json!(["root/left", "root/right"])
    );
    assert_eq!(contract["membership"].as_array().unwrap().len(), 2);
    for (index, instance) in ["root/left", "root/right"].iter().enumerate() {
        assert_eq!(
            contract["membership"][index]["net"],
            format!("{instance}/pwr")
        );
        assert_eq!(
            contract["membership"][index]["allowed_members"],
            json!([format!("{instance}/J1.POS")])
        );
    }
    assert_eq!(
        contract["findings"],
        json!([
            {"kind":"forbidden_member","port_path":"root/left/out","object_path":"root/left/J2.POS"},
            {"kind":"forbidden_member","port_path":"root/right/out","object_path":"root/right/J2.POS"}
        ])
    );
}

#[test]
fn electrical_contract_undo_and_checkpoint_redo_match_fresh_evaluations() {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/undo_redo.json")).unwrap();
    let run = Run::new("intent-undo-redo", false);
    let path = run.root.join("history.etch");
    let engine = Engine::new(&path, None);
    apply(&engine, 0, fixture["initial"].clone());
    let initial = with_project(&path, false, |project| {
        project.electrical_contracts_report(1)
    })
    .unwrap();

    apply(&engine, 1, fixture["edit"].clone());
    let edited = with_project(&path, false, |project| {
        project.electrical_contracts_report(2)
    })
    .unwrap();
    engine
        .call(
            "tx",
            json!({"action":"checkpoint","revision":2,"name":"intent-edited"}),
        )
        .unwrap();

    engine
        .call("tx", json!({"action":"undo","revision":2}))
        .unwrap();
    let undone = with_project(&path, false, |project| {
        project.electrical_contracts_report(3)
    })
    .unwrap();
    assert_eq!(undone["contracts"], initial["contracts"]);

    engine
        .call(
            "tx",
            json!({"action":"restore","revision":3,"name":"intent-edited"}),
        )
        .unwrap();
    let redone = with_project(&path, false, |project| {
        project.electrical_contracts_report(4)
    })
    .unwrap();
    assert_eq!(redone["contracts"], edited["contracts"]);

    // Evaluate each state again from fixture edits in a separate project so the
    // equality above also checks history restoration against fresh reports.
    let fresh_run = Run::new("intent-undo-redo-fresh", false);
    let fresh_path = fresh_run.root.join("fresh.etch");
    let fresh_engine = Engine::new(&fresh_path, None);
    apply(&fresh_engine, 0, fixture["initial"].clone());
    let fresh_initial = with_project(&fresh_path, false, |project| {
        project.electrical_contracts_report(1)
    })
    .unwrap();
    assert_eq!(undone["contracts"], fresh_initial["contracts"]);
    apply(&fresh_engine, 1, fixture["edit"].clone());
    let fresh_edited = with_project(&fresh_path, false, |project| {
        project.electrical_contracts_report(2)
    })
    .unwrap();
    assert_eq!(redone["contracts"], fresh_edited["contracts"]);
}

#[test]
fn electrical_contract_reports_only_the_forbidden_qualified_member() {
    let run = Run::new("intent-membership", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let fixture = serde_json::from_str(include_str!("fixtures/intent/membership.json")).unwrap();
    apply(&engine, 0, fixture);
    let result = with_project(&path, false, |project| {
        project.electrical_contracts_report(1)
    })
    .unwrap();
    let contract = &result["contracts"][0];
    assert_eq!(contract["membership"][0]["net"], "root/unit/pwr");
    assert_eq!(
        contract["membership"][0]["allowed_members"],
        json!(["root/unit/J1.POS"])
    );
    assert_eq!(
        contract["findings"],
        json!([{
            "kind":"forbidden_member","port_path":"root/unit/out","object_path":"root/unit/J2.POS"
        }])
    );
}

#[test]
fn one_source_contract_reports_both_qualified_drivers_when_a_second_connects() {
    let run = Run::new("intent-source-cardinality", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/cardinality.json")).unwrap();
    apply(&engine, 0, fixture["initial"].clone());
    let inspect = |revision| {
        with_project(&path, false, |project| {
            project.electrical_contracts_report(revision)
        })
        .unwrap()
    };
    let first = inspect(1);
    assert_eq!(
        first["contracts"][0]["source_cardinality"][0]["sources"],
        json!(["root/unit/U1.1"])
    );
    assert_eq!(first["contracts"][0]["findings"], json!([]));
    apply(&engine, 1, fixture["extra_source"].clone());
    assert_eq!(
        inspect(2)["contracts"][0]["findings"],
        json!([{
            "kind":"source_cardinality","port_path":"root/unit/out","expected":1,"actual":2,
            "sources":["root/unit/U1.1","root/unit/U2.1"]
        }])
    );
}

#[test]
fn contract_aliases_resolve_across_boundary_without_merging_similar_names() {
    let run = Run::new("contract-net-aliases", false);
    let project = run.root.join("board.etch");
    let engine = Engine::new(&project, None);
    let edits = serde_json::from_str(include_str!("fixtures/intent/aliases.json")).unwrap();
    apply(&engine, 0, edits);
    with_project(&project, false, |project| {
        let nets = project.board(1)?.schematic.resolved_template_nets()?;
        assert_eq!(nets["root/scope/signal"], nets["root/scope/cell/data"]);
        assert_eq!(
            nets["root/scope/cell/data"],
            nets["root/scope/cell/data-alias"]
        );
        assert_ne!(
            nets["root/scope/cell/data-alias"],
            nets["root/scope/cell/data-alias-2"]
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn contract_provenance_records_the_declaration_and_full_top_to_leaf_paths() {
    let run = Run::new("contract-provenance", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/provenance.json")).unwrap();
    assert_eq!(fixture["source"], "nested_contracts.json");
    apply(
        &engine,
        0,
        serde_json::from_str(include_str!("fixtures/intent/nested_contracts.json")).unwrap(),
    );
    let report = with_project(&path, false, |project| {
        project.electrical_contracts_report(1)
    })
    .unwrap();
    assert_eq!(
        report["contracts"][0]["resolved_requirements"],
        fixture["expected"]
    );
}

#[test]
fn conflicting_inherited_contract_roles_report_both_source_locations_once() {
    let run = Run::new("inherited-contract-conflict", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let edits =
        serde_json::from_str(include_str!("fixtures/intent/inherited_conflict.json")).unwrap();
    apply(&engine, 0, edits);
    let report = with_project(&path, false, |project| {
        project.electrical_contracts_report(1)
    })
    .unwrap();
    assert_eq!(
        report["conflicts"],
        json!([{
            "kind":"inherited_role_conflict","port_path":"root/unit/child/out",
            "ancestor":{"contract_id":"ancestor","template":"wrapper","instance_path":"root/unit","port":"feed"},
            "ancestor_role":"destination",
            "child":{"contract_id":"child","template":"cell","instance_path":"root/unit/child","port":"out"},
            "child_role":"source"
        }])
    );
}

#[test]
fn optional_port_policy_allows_only_the_named_instance_to_be_unbound() {
    let run = Run::new("optional-contract-ports", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let edits = serde_json::from_str(include_str!("fixtures/intent/optional_ports.json")).unwrap();
    apply(&engine, 0, edits);
    let report = with_project(&path, false, |project| {
        project.electrical_contracts_report(1)
    })
    .unwrap();
    let contract = &report["contracts"][0];
    assert_eq!(
        contract["optional_ports"],
        json!({"root/unit/optional":["data"]})
    );
    assert_eq!(contract["interface_bindings"], json!([]));
    assert_eq!(
        contract["findings"],
        json!([{
            "kind":"unmapped_boundary_port","port_path":"root/unit/required/data"
        }])
    );
}

#[test]
fn exact_contract_preserves_intended_pins_and_reports_unexpected_schematic_members() {
    let run = Run::new("schematic-contract-crosscheck", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/schematic_crosscheck.json")).unwrap();
    apply(&engine, 0, fixture["initial"].clone());
    let report = |revision| {
        with_project(&path, false, |project| {
            project.electrical_contracts_report(revision)
        })
        .unwrap()
    };
    let before = report(1);
    let contract = &before["contracts"][0];
    assert_eq!(contract["findings"], json!([]));
    assert_eq!(
        contract["membership"][0]["expected_members"],
        json!(["root/unit/J1.POS"])
    );
    assert_eq!(
        contract["membership"][0]["actual_members"],
        json!(["root/unit/J1.POS"])
    );
    apply(&engine, 1, fixture["add_member"].clone());
    let after = report(2);
    let contract = &after["contracts"][0];
    assert_eq!(
        contract["membership"][0]["expected_members"],
        json!(["root/unit/J1.POS"])
    );
    assert_eq!(
        contract["membership"][0]["allowed_members"],
        json!(["root/unit/J1.POS"])
    );
    assert_eq!(
        contract["membership"][0]["actual_members"],
        json!(["root/unit/J1.POS", "root/unit/J2.POS"])
    );
    assert_eq!(
        contract["findings"],
        json!([{
            "kind":"unexpected_member","port_path":"root/unit/out","object_path":"root/unit/J2.POS"
        }])
    );
}

#[test]
fn board_contract_check_links_wrong_physical_net_to_schematic_pin() {
    let run = Run::new("physical-contract-crosscheck", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/board_crosscheck.json")).unwrap();
    apply(&engine, 0, fixture["initial"].clone());
    let report = |revision| {
        with_project(&path, false, |project| {
            project.electrical_contracts_report(revision)
        })
        .unwrap()
    };
    let before = report(1);
    assert_eq!(before["contracts"][0]["findings"], json!([]));
    assert_eq!(
        before["contracts"][0]["board_membership"][0]["actual_board_net"],
        "sheet-net-1"
    );
    apply(&engine, 1, fixture["wrong_net"].clone());
    assert_eq!(
        report(2)["contracts"][0]["findings"],
        json!([{
            "kind":"board_net_mismatch","port_path":"root/unit/out","schematic_path":"root/unit/J1.POS",
            "board_path":"J1.POS","schematic_net":"root/unit/pwr",
            "expected_board_net":"sheet-net-1","actual_board_net":"other"
        }])
    );
    assert_eq!(report(1), before);
}

#[test]
fn required_logical_contract_pin_reports_unbound_footprint_identity() {
    let run = Run::new("unbound-contract-pad", false);
    let path = run.root.join("board.etch");
    let catalog = run.root.join("catalog.json");
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/unbound_pads.json")).unwrap();
    fs::write(&catalog, serde_json::to_vec(&fixture["catalog"]).unwrap()).unwrap();
    let engine = Engine::new(&path, None)
        .with_catalogs(vec![catalog])
        .unwrap();
    apply(&engine, 0, fixture["edits"].clone());
    let report = with_project(&path, false, |project| {
        project.electrical_contracts_report(1)
    })
    .unwrap();
    assert_eq!(
        report["contracts"][0]["membership"][0]["allowed_members"],
        json!(["root/dut/J1.1"])
    );
    assert_eq!(
        report["contracts"][0]["findings"],
        json!([{
            "kind":"unbound_physical_pin","port_path":"root/dut/signal","object_path":"root/dut/J1.NC",
            "sheet":"root/dut","symbol":"J1","pin":"NC","footprint":"review:OPEN-CONTACT","library_revision":1
        }])
    );
}

#[test]
fn explicit_contract_no_connect_does_not_excuse_another_missing_pin() {
    let run = Run::new("contract-no-connect", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let edits =
        serde_json::from_str(include_str!("fixtures/intent/no_connect_contract.json")).unwrap();
    apply(&engine, 0, edits);
    let report = with_project(&path, false, |project| {
        project.electrical_contracts_report(1)
    })
    .unwrap();
    assert_eq!(
        report["contracts"][0]["membership"][0]["no_connect_members"],
        json!(["root/unit/C1.2"])
    );
    assert_eq!(
        report["contracts"][0]["findings"],
        json!([{
            "kind":"missing_allowed_member","port_path":"root/unit/sense","object_path":"root/unit/C2.2"
        }])
    );
}

#[test]
fn electrical_contract_revision_delta_reports_added_cleared_and_unchanged_findings() {
    let run = Run::new("electrical-contract-revision-delta", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/revision_delta.json")).unwrap();
    apply(&engine, 0, fixture["initial"].clone());
    apply(&engine, 1, fixture["repair_and_add"].clone());
    let delta = with_project(&path, false, |project| {
        project.electrical_contracts_revision_delta(1, 2)
    })
    .unwrap();
    assert_eq!(delta["added"].as_array().unwrap().len(), 1);
    assert_eq!(delta["cleared"].as_array().unwrap().len(), 1);
    assert_eq!(delta["unchanged"].as_array().unwrap().len(), 1);
    assert_eq!(delta["added"][0]["identity"]["contract_id"], "added-role");
    assert_eq!(
        delta["cleared"][0]["identity"]["contract_id"],
        "cleared-role"
    );
    assert_eq!(
        delta["unchanged"][0]["identity"]["contract_id"],
        "unchanged-role"
    );
    assert_eq!(
        delta["added"][0]["identity"]["object_path"],
        "root/unit/sense_c"
    );
    assert_eq!(
        delta["unchanged"][0]["identity"]["object_path"],
        "root/unit/sense_b"
    );
}

#[test]
fn ancestor_mapping_edit_invalidates_warm_contract_report_and_matches_reopened_project() {
    let run = Run::new("contract-report-invalidation", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/cache_invalidation.json")).unwrap();
    apply(&engine, 0, fixture["initial"].clone());
    let recomputed = with_project(&path, true, |project| {
        let before = project.electrical_contracts_report(1)?;
        assert_eq!(project.electrical_contracts_report(1)?, before);
        assert_eq!(
            before["contracts"][0]["interface_bindings"][0]["port_path"],
            "root/rack/load/vin"
        );
        let edit = serde_json::from_value(fixture["change"].clone())?;
        project.apply(1, |board| {
            etchline::model::edit(board, edit, etchline::parts::get)
        })?;
        let updated = project.electrical_contracts_report(2)?;
        assert_eq!(
            updated["contracts"][0]["interface_bindings"][0]["port_path"],
            "root/rack/load/sense"
        );
        assert_eq!(
            updated["contracts"][0]["findings"][0]["port_path"],
            "root/rack/load/vin"
        );
        assert_eq!(project.electrical_contracts_report(1)?, before);
        Ok(updated)
    })
    .unwrap();
    assert_eq!(
        with_project(&path, false, |project| project
            .electrical_contracts_report(2))
        .unwrap(),
        recomputed
    );
}

#[test]
fn electrical_contract_cli_summary_counts_instances_and_findings_in_stable_order() {
    let run = Run::new("contract-cli-summary", false);
    let project = run.root.join("board.etch");
    let engine = Engine::new(&project, None);
    let fixture = serde_json::from_str(include_str!("fixtures/intent/cli_summary.json")).unwrap();
    apply(&engine, 0, fixture);
    let output = Command::new(BIN)
        .arg("inspect")
        .arg(&project)
        .args(["1", "--electrical-contracts"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let summary: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        summary,
        json!({"revision":1,"contracts":[
            {"id":"a-missing-role","resolved_instance_count":2,"finding_count":2},
            {"id":"cli-input","resolved_instance_count":2,"finding_count":0}
        ]})
    );
}

#[test]
fn electrical_contract_mcp_inspection_preserves_revision_and_declaration_paths() {
    let run = Run::new("contract-mcp-provenance", false);
    let project = run.root.join("board.etch");
    let artifacts = run.root.join("artifacts");
    let engine = Engine::new(&project, None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/mcp_revisions.json")).unwrap();
    apply(&engine, 0, fixture["initial"].clone());
    apply(&engine, 1, fixture["second_revision"].clone());
    let mut session = mcp::Session::spawn(BIN, &project, &artifacts, None);
    for expected in fixture["expected"].as_array().unwrap() {
        let (response, _) = session.tool(
            "inspect",
            json!({
                "view":"electrical_contracts","revision":expected["revision"]
            }),
        );
        assert_eq!(response["requested_revision"], expected["revision"]);
        assert_eq!(response["source_paths"], expected["source_paths"]);
        assert_eq!(response["revision"], expected["revision"]);
        assert_eq!(
            response["contracts"][0]["resolved_requirements"][0]["declaration"]["instance_path"],
            expected["source_paths"][0]
        );
    }
    session.close();
}

#[test]
fn cli_exports_connectivity_pin_sets_and_stable_finding_identity() {
    let run = Run::new("connectivity-contract-export", false);
    let project = run.root.join("board.etch");
    let engine = Engine::new(&project, None);
    let expected: Value =
        serde_json::from_str(include_str!("fixtures/intent/report.json")).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/schematic_crosscheck.json")).unwrap();
    assert_eq!(expected["source"], "schematic_crosscheck.json");
    apply(&engine, 0, fixture["initial"].clone());
    apply(&engine, 1, fixture["add_member"].clone());
    let export = |name| {
        let output_dir = run.root.join(name);
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
            .arg("export")
            .arg(&project)
            .arg("2")
            .arg(&output_dir)
            .arg("--electrical-contracts")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["revision"], expected["revision"]);
        fs::read(output_dir.join("electrical-contracts-r2.json")).unwrap()
    };
    let bytes = export("out");
    assert_eq!(bytes, export("elsewhere"));
    let document: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(document["schema_version"], 1);
    let membership = &document["contracts"][0]["membership"][0];
    assert_eq!(membership["expected_members"], expected["expected_members"]);
    assert_eq!(membership["actual_members"], expected["actual_members"]);
    assert_eq!(document["finding_index"][0]["id"], expected["finding_id"]);
}

#[test]
fn electrical_contract_findings_suggest_distinct_repairs_at_the_affected_paths() {
    let run = Run::new("contract-finding-hints", false);
    let cases = [
        (
            include_str!("fixtures/intent/interface_binding.json"),
            false,
        ),
        (
            include_str!("fixtures/intent/inherited_conflict.json"),
            false,
        ),
        (include_str!("fixtures/intent/board_crosscheck.json"), true),
    ];
    let expected: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/intent/recovery_hints.json")).unwrap();
    for (index, ((input, board_case), wanted)) in cases.into_iter().zip(expected).enumerate() {
        let path = run.root.join(format!("case-{index}.etch"));
        let engine = Engine::new(&path, None);
        let fixture: Value = serde_json::from_str(input).unwrap();
        let revision = if board_case {
            apply(&engine, 0, fixture["initial"].clone());
            apply(&engine, 1, fixture["wrong_net"].clone());
            2
        } else {
            apply(&engine, 0, fixture);
            1
        };
        let bytes = fs::read(&path).unwrap();
        let report = with_project(&path, false, |project| {
            project.electrical_contracts_report(revision)
        })
        .unwrap();
        let hints = report["recovery_hints"].as_array().unwrap();
        assert_eq!(hints.len(), 1, "{report}");
        for (field, value) in wanted.as_object().unwrap() {
            assert_eq!(hints[0][field], *value, "{field}");
        }
        assert!(!hints[0]["message"].as_str().unwrap().is_empty());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn electrical_contract_duplicate_ids_in_nested_instances() {
    let run = Run::new("contract-duplicate-nested", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/duplicate_ids.json")).unwrap();
    apply(&engine, 0, fixture["initial"].clone());
    let before = fs::read(&path).unwrap();
    let error = engine
        .call("apply", json!({"revision":1,"edits":fixture["duplicate"]}))
        .unwrap_err()
        .to_string();
    for expected in ["shared-contract", "root/device/left", "root/device/right"] {
        assert!(error.contains(expected), "{error}");
    }
    assert_eq!(fs::read(&path).unwrap(), before);
    with_project(&path, false, |project| {
        assert_eq!(project.head(), 1);
        let report = project.electrical_contracts_report(1)?;
        assert_eq!(
            report["contracts"][0]["instance_paths"],
            json!(["root/device/left"])
        );
        assert_eq!(report["contracts"].as_array().unwrap().len(), 1);
        Ok(())
    })
    .unwrap();
}

#[test]
fn electrical_contract_expansion_order_is_deterministic() {
    let run = Run::new("contract-report-order", false);
    let inspect = |name: &str, input: &str| {
        let path = run.root.join(name);
        let engine = Engine::new(&path, None);
        apply(&engine, 0, serde_json::from_str(input).unwrap());
        with_project(&path, false, |project| {
            project.electrical_contracts_report(1)
        })
        .unwrap()
    };
    let first = inspect("a.etch", include_str!("fixtures/intent/order_a.json"));
    let second = inspect("b.etch", include_str!("fixtures/intent/order_b.json"));
    assert_eq!(first["contracts"].as_array().unwrap().len(), 2);
    for (index, path) in ["root/unit/a", "root/unit/b"].into_iter().enumerate() {
        assert_eq!(
            first["contracts"][index]["resolved_requirements"][0]["declaration"]["instance_path"],
            path
        );
    }
    assert_eq!(
        serde_json::to_vec(&first).unwrap(),
        serde_json::to_vec(&second).unwrap()
    );
}

#[test]
fn legacy_project_contract_report_preserves_connectivity_and_saved_bytes() {
    let run = Run::new("legacy-contract-report", false);
    let path = run.root.join("legacy-project.etch");
    fs::write(&path, include_bytes!("fixtures/intent/legacy_project.json")).unwrap();
    let original = fs::read(&path).unwrap();
    let native: Value = serde_json::from_slice(&original).unwrap();
    assert_eq!(native["format"], 1);
    assert!(
        native["revisions"][native["head"].as_u64().unwrap() as usize]["board"]
            .get("schematic")
            .is_none()
    );

    let nets_before = with_project(&path, false, |project| {
        Ok(project.board(project.head())?.nets.clone())
    })
    .unwrap();
    assert!(!nets_before.is_empty(), "legacy project has no netlist");
    assert!(
        nets_before.values().any(|pins| pins.len() >= 2),
        "legacy project has no connected pins"
    );

    let contract_report = with_project(&path, false, |project| {
        project.electrical_contracts_report(project.head())
    })
    .unwrap();
    assert_eq!(contract_report["contracts"], json!([]));
    assert_eq!(contract_report["conflicts"], json!([]));

    let nets_after = with_project(&path, false, |project| {
        Ok(project.board(project.head())?.nets.clone())
    })
    .unwrap();
    assert_eq!(
        nets_after, nets_before,
        "contract inspection changed connectivity"
    );
    assert_eq!(
        fs::read(&path).unwrap(),
        original,
        "read-only inspection rewrote the legacy project"
    );
}

#[test]
fn contract_migration_previews_only_explicit_legacy_roles_without_writing() {
    let run = Run::new("legacy-annotation-preview", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let edits =
        serde_json::from_str(include_str!("fixtures/intent/legacy_annotations.json")).unwrap();
    apply(&engine, 0, edits);
    let before = fs::read(&path).unwrap();
    let request = json!({"revision":1,"view":"electrical_contract_migration"});
    let preview = engine.call("inspect", request.clone()).unwrap();
    assert_eq!(preview["revision"], 1);
    assert_eq!(preview["snapshot_sha256"].as_str().unwrap().len(), 64);
    assert_eq!(
        preview["proposals"],
        json!([{
            "id":"sensor","template":"sensor","ports":[{
                "port":"signal","role":"destination","net":"input","source_path":"templates/sensor/ports/signal"
            }]
        }])
    );
    assert_eq!(preview["conflicts"], json!([]));
    assert_eq!(preview, engine.call("inspect", request).unwrap());
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn reviewed_contract_migration_appends_a_revision_and_preserves_the_parent() {
    let run = Run::new("reviewed-contract-migration", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let history: Value =
        serde_json::from_str(include_str!("fixtures/intent/migration.json")).unwrap();
    assert_eq!(history["source"], "legacy_annotations.json");
    apply(
        &engine,
        0,
        serde_json::from_str(include_str!("fixtures/intent/legacy_annotations.json")).unwrap(),
    );
    let preview = engine
        .call(
            "inspect",
            json!({"revision":1,"view":"electrical_contract_migration"}),
        )
        .unwrap();
    assert_eq!(preview["proposals"], history["proposals"]);
    let before = fs::read(&path).unwrap();
    let mut reviewed = json!({
        "op":"apply_electrical_contract_migration",
        "snapshot_sha256":preview["snapshot_sha256"],"proposals":history["proposals"]
    });
    reviewed["proposals"][0]["ports"][0]["role"] = json!("source");
    let rejected = engine
        .call("apply", json!({"revision":1,"edits":[reviewed]}))
        .unwrap_err();
    assert!(rejected.to_string().contains("reviewed proposals"));
    assert_eq!(fs::read(&path).unwrap(), before);
    reviewed["proposals"][0]["ports"][0]["role"] = json!("destination");
    apply(&engine, 1, json!([reviewed]));
    with_project(&path, false, |project| {
        assert_eq!(project.head(), 2);
        let old = project.electrical_contracts_report(1)?;
        let new = project.electrical_contracts_report(2)?;
        assert_eq!(old["contracts"], json!([]));
        assert_eq!(new["contracts"][0]["id"], "sensor");
        assert_eq!(
            new["contracts"][0]["boundary_ports"],
            json!({"signal":"destination"})
        );
        assert_eq!(project.board(1)?.nets, project.board(2)?.nets);
        Ok(())
    })
    .unwrap();
    engine
        .call("tx", json!({"action":"undo","revision":2}))
        .unwrap();
    let restored = with_project(&path, false, |project| {
        project.electrical_contracts_report(3)
    })
    .unwrap();
    assert_eq!(restored["contracts"], json!([]));
}

#[test]
fn reviewed_contract_migration_refuses_a_swapped_board_net_without_publication() {
    let run = Run::new("contract-migration-projection", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let fixture: Value = serde_json::from_str(include_str!(
        "fixtures/intent/migration_board_mismatch.json"
    ))
    .unwrap();
    apply(&engine, 0, fixture["initial"].clone());
    apply(&engine, 1, fixture["wrong_net"].clone());
    let preview = engine
        .call(
            "inspect",
            json!({"revision":2,"view":"electrical_contract_migration"}),
        )
        .unwrap();
    let before = fs::read(&path).unwrap();
    let error = engine
        .call(
            "apply",
            json!({"revision":2,"edits":[{
                "op":"apply_electrical_contract_migration",
                "snapshot_sha256":preview["snapshot_sha256"],"proposals":preview["proposals"]
            }]}),
        )
        .unwrap_err()
        .to_string();
    for expected in [
        "board net mismatch",
        "root/unit/J1.POS",
        "sheet-net-1",
        "other",
    ] {
        assert!(error.contains(expected), "{error}");
    }
    assert_eq!(fs::read(&path).unwrap(), before);
    with_project(&path, false, |project| {
        assert_eq!(project.head(), 2);
        assert_eq!(
            project.electrical_contracts_report(2)?["contracts"],
            json!([])
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn electrical_board_exception_waives_only_one_same_net_deviation() {
    let run = Run::new("scoped-board-exception", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/scoped_exception.json")).unwrap();
    apply(&engine, 0, fixture["initial"].clone());
    apply(&engine, 1, fixture["wrong_net"].clone());
    apply(&engine, 2, fixture["approval"].clone());
    with_project(&path, false, |project| {
        let before = project.electrical_contracts_report(2)?;
        assert_eq!(
            before["contracts"][0]["findings"].as_array().unwrap().len(),
            2
        );
        let after = project.electrical_contracts_report(3)?;
        let contract = &after["contracts"][0];
        assert_eq!(contract["findings"].as_array().unwrap().len(), 1);
        assert_eq!(contract["findings"][0]["board_path"], "J2.POS");
        assert_eq!(contract["excepted"].as_array().unwrap().len(), 1);
        assert_eq!(contract["excepted"][0]["id"], "approved-test");
        assert_eq!(contract["excepted"][0]["finding"]["board_path"], "J1.POS");
        Ok(())
    })
    .unwrap();
}

#[test]
fn electrical_board_exception_expires_after_the_approved_pad_net_changes() {
    let run = Run::new("board-exception-expiry", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/scoped_exception.json")).unwrap();
    let change: Value =
        serde_json::from_str(include_str!("fixtures/intent/exception_expiry.json")).unwrap();
    assert_eq!(change["source"], "scoped_exception.json");
    apply(&engine, 0, fixture["initial"].clone());
    apply(&engine, 1, fixture["wrong_net"].clone());
    apply(&engine, 2, fixture["approval"].clone());
    apply(&engine, 3, change["reassign"].clone());
    with_project(&path, false, |project| {
        let earlier = project.electrical_contracts_report(3)?;
        assert_eq!(
            earlier["contracts"][0]["excepted"][0]["id"],
            "approved-test"
        );
        let current = project.electrical_contracts_report(4)?;
        let contract = &current["contracts"][0];
        assert_eq!(contract["excepted"], json!([]));
        let stale = &contract["stale_exceptions"][0];
        assert_eq!(stale["id"], "approved-test");
        assert_eq!(stale["approved_mapping"]["actual_board_net"], "other");
        assert_eq!(stale["current_mapping"]["actual_board_net"], "changed");
        assert_eq!(contract["findings"][0]["board_path"], "J1.POS");
        assert_eq!(contract["findings"][0]["actual_board_net"], "changed");
        assert_eq!(
            contract["findings"][1],
            earlier["contracts"][0]["findings"][0]
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn electrical_contract_coverage_counts_each_resolved_port_once() {
    let run = Run::new("contract-coverage", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    apply(
        &engine,
        0,
        serde_json::from_str(include_str!("fixtures/intent/coverage.json")).unwrap(),
    );
    let report = with_project(&path, false, |project| {
        project.electrical_contracts_report(1)
    })
    .unwrap();
    let coverage = &report["coverage"];
    assert_eq!(
        coverage["counts"],
        json!({"required":4,"satisfied":1,"excepted":1,"unbound":1,"failed":1})
    );
    let by_port: BTreeMap<_, _> = coverage["ports"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["port_path"].as_str().unwrap(),
                row["status"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        by_port,
        BTreeMap::from([
            ("root/finish/fail", "failed"),
            ("root/finish/ready", "satisfied"),
            ("root/unit/optional/data", "excepted"),
            ("root/unit/required/data", "unbound")
        ])
    );
    assert_eq!(coverage["ports"].as_array().unwrap().len(), by_port.len());
}

#[test]
fn board_path_trace_resolves_projected_pins_to_their_contract_declarations() {
    let run = Run::new("contract-board-path-trace", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let trace: Value =
        serde_json::from_str(include_str!("fixtures/intent/path_trace.json")).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/board_crosscheck.json")).unwrap();
    assert_eq!(trace["source"], "board_crosscheck.json");
    apply(&engine, 0, fixture["initial"].clone());
    apply(&engine, 1, fixture["wrong_net"].clone());
    let report = engine
        .call(
            "inspect",
            json!({"view":"electrical_contracts","revision":2}),
        )
        .unwrap();
    let board_paths = report["board_paths"].as_object().unwrap();
    assert_eq!(board_paths.len(), 1);
    assert_eq!(
        board_paths[trace["pad"].as_str().unwrap()],
        json!([trace["expected"]])
    );
}

#[test]
fn footprint_pin_swap_preserves_contract_membership_only_after_board_reprojection() {
    let run = Run::new("footprint-pin-swap-contract", false);
    let path = run.root.join("board.etch");
    let catalog = run.root.join("catalog.json");
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/pin_swap.json")).unwrap();
    fs::write(&catalog, serde_json::to_vec(&fixture["catalog"]).unwrap()).unwrap();
    let engine = Engine::new(&path, None)
        .with_catalogs(vec![catalog])
        .unwrap();
    apply(&engine, 0, fixture["initial"].clone());
    let report = |revision| {
        with_project(&path, false, |project| {
            project.electrical_contracts_report(revision)
        })
        .unwrap()
    };
    let initial = report(1);
    assert_eq!(initial["contracts"][0]["findings"], json!([]));
    assert_eq!(
        initial["contracts"][0]["board_membership"][0]["board_path"],
        "J1.A"
    );
    apply(&engine, 1, fixture["without_projection"].clone());
    let wrong = report(2);
    let findings = wrong["contracts"][0]["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 2);
    assert_eq!(findings[0]["kind"], "board_net_mismatch");
    assert_eq!(findings[0]["schematic_path"], "root/device/J1.1");
    assert_eq!(findings[0]["board_path"], "J1.B");
    assert_eq!(findings[0]["expected_board_net"], "sheet-net-1");
    assert_eq!(findings[0]["actual_board_net"], "sheet-net-2");
    engine
        .call("tx", json!({"action":"undo","revision":2}))
        .unwrap();
    apply(&engine, 3, fixture["with_projection"].clone());
    let correct = report(4);
    assert_eq!(correct["contracts"][0]["findings"], json!([]));
    let rows = &correct["contracts"][0]["board_membership"];
    assert_eq!(rows[0]["board_path"], "J1.B");
    assert_eq!(rows[0]["actual_board_net"], "sheet-net-1");
    assert_eq!(rows[1]["board_path"], "J1.A");
    assert_eq!(rows[1]["actual_board_net"], "sheet-net-2");
}

#[test]
fn repeated_nested_contract_blocks_bound_instance_expansion_work() {
    let run = Run::new("intent-repeated-blocks", false);
    let path = run.root.join("board.etch");
    let engine = Engine::new(&path, None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/repeated_blocks.json")).unwrap();
    apply(&engine, 0, fixture["edits"].clone());
    let report = with_project(&path, false, |project| {
        project.electrical_contracts_report(1)
    })
    .unwrap();
    let contract = &report["contracts"][0];
    let paths = contract["instance_paths"].as_array().unwrap();
    let count = fixture["instances"].as_u64().unwrap() as usize;
    assert_eq!(paths.len(), count);
    assert_eq!(paths[0], "root/rack/slot-000");
    assert_eq!(paths[count - 1], "root/rack/slot-099");
    assert_eq!(
        contract["resolved_requirements"].as_array().unwrap().len(),
        count
    );
    assert_eq!(
        contract["interface_bindings"].as_array().unwrap().len(),
        count
    );
    assert_eq!(contract["findings"], json!([]));
    let visited = report["expansion_metrics"]["visited_instances"]
        .as_u64()
        .unwrap();
    assert!(visited <= fixture["visit_ceiling"].as_u64().unwrap());
    assert_eq!(visited, count as u64 + 1);
}

#[test]
fn electrical_contract_evidence_replays_detached_snapshot_and_revision_identity() {
    use std::io::Read;
    let run = Run::new("contract-evidence-replay", false);
    let path = run.root.join("board.etch");
    let artifacts = run.root.join("original");
    let detached = run.root.join("detached");
    fs::create_dir(&detached).unwrap();
    let engine = Engine::new(&path, Some(artifacts.clone()));
    let request: Value =
        serde_json::from_str(include_str!("fixtures/intent/evidence.json")).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/intent/board_crosscheck.json")).unwrap();
    assert_eq!(request["source"], "board_crosscheck.json");
    apply(&engine, 0, fixture["initial"].clone());
    apply(&engine, 1, fixture["wrong_net"].clone());
    let published = engine
        .call(
            "export",
            json!({"format":"electrical_contract_evidence","revision":request["revision"]}),
        )
        .unwrap();
    let archive_path = detached.join("review.zip");
    fs::copy(
        artifacts.join("electrical-contract-evidence-r2.zip"),
        &archive_path,
    )
    .unwrap();
    let mut archive = zip::ZipArchive::new(fs::File::open(archive_path).unwrap()).unwrap();
    let actual: Vec<_> = archive.file_names().map(str::to_owned).collect();
    assert_eq!(json!(actual), request["members"]);
    for name in ["manifest.json", "connectivity.json", "project.etch"] {
        let mut member = Vec::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_end(&mut member)
            .unwrap();
        fs::write(detached.join(name), member).unwrap();
    }
    let manifest: Value =
        serde_json::from_slice(&fs::read(detached.join("manifest.json")).unwrap()).unwrap();
    let mut report: Value =
        serde_json::from_slice(&fs::read(detached.join("connectivity.json")).unwrap()).unwrap();
    assert_eq!(manifest, published["manifest"]);
    assert_eq!(manifest["source"]["revision"], request["revision"]);
    assert_eq!(manifest["source"]["parent"], 1);
    assert_eq!(report["revision"], request["revision"]);
    assert_eq!(
        report["finding_index"][0]["finding"]["board_path"],
        request["expected_pad"]
    );
    assert_eq!(
        report["finding_index"][0]["id"]["kind"],
        request["expected_finding"]
    );

    let reopened = detached.join("project.etch");
    let replay_engine = Engine::new(&reopened, Some(detached.join("replay")));
    let replay = replay_engine
        .call(
            "export",
            json!({"format":"electrical_contracts","revision":0}),
        )
        .unwrap();
    assert_eq!(replay["revision"], manifest["replay_revision"]);
    let replay_path = detached.join("replay/electrical-contracts-r0.json");
    let replay_report: Value = serde_json::from_slice(&fs::read(replay_path).unwrap()).unwrap();
    report["revision"] = manifest["replay_revision"].clone();
    assert_eq!(replay_report, report);
    with_project(&reopened, false, |project| {
        assert_eq!(project.head(), 0);
        assert_eq!(
            project.electrical_contract_migration_preview(0)?["snapshot_sha256"],
            manifest["source"]["snapshot_id"]
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn documented_contract_workflow_reports_and_corrects_a_swapped_pad() {
    let run = Run::new("documented-contract-flow", false);
    let text = include_str!("../docs/electrical-contracts.md");
    let (_, after_marker) = text.split_once("```sh etchline-verify\n").unwrap();
    let (script, _) = after_marker.split_once("\n```").unwrap();
    let fixture_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures");
    let search_paths = std::iter::once(PathBuf::from(BIN).parent().unwrap().to_owned()).chain(
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect::<Vec<_>>(),
    );
    let output = Command::new("bash")
        .args(["-eu", "-o", "pipefail", "-c", script])
        .env("PATH", std::env::join_paths(search_paths).unwrap())
        .env("ETCHLINE_FIXTURES", fixture_root)
        .current_dir(&run.root)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}
