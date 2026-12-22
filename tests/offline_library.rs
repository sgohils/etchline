#[path = "support/mcp.rs"]
mod mcp;

use etchline::{engine::Engine, library::Catalog, project::Project};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_etchline");
const PART: &str = "etchline-ref:UART-TEST-3";

struct Workspace {
    root: PathBuf,
    retain: bool,
}

impl Workspace {
    fn new(retain_at: Option<PathBuf>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let retain = retain_at.is_some();
        let root = retain_at.unwrap_or_else(|| {
            std::env::temp_dir().join(format!(
                "etchline-library-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ))
        });
        fs::create_dir(&root).unwrap();
        Self { root, retain }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if !self.retain {
            fs::remove_dir_all(&self.root).unwrap();
        }
    }
}

fn fixture() -> Vec<Value> {
    serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap()
}

fn publish() -> Value {
    serde_json::from_str(include_str!("../fixtures/library/uart-publish.json")).unwrap()
}

fn json_at(path: &Path) -> Value {
    serde_json::from_reader(File::open(path).unwrap()).unwrap()
}

fn read_reply_path(reply: &Value, field: &str) -> PathBuf {
    reply[field].as_str().unwrap().into()
}

fn board_at(path: &Path) -> etchline::model::Board {
    let project: Project = serde_json::from_reader(File::open(path).unwrap()).unwrap();
    project.board(project.head()).unwrap().clone()
}

#[test]
fn built_in_part_inventory_has_valid_symbol_mappings_and_footprints() {
    let root = Workspace::new(None);
    let path = root.path("builtins.etch");
    let client = engine(&path, &[]);
    let ids = [
        "LED-5MM",
        "R-0805",
        "C-0805",
        "POWER-2",
        "FT232RL",
        "USB-CABLE",
    ];
    let mut edits = vec![json!({"op":"outline","min":[0,0],"max":[100,100]})];
    for (index, part) in ids.iter().enumerate() {
        let reference = format!("U{}", index + 1);
        edits.push(json!({"op":"add_component","id":reference,"part":part,"library_revision":1}));
        edits.push(json!({"op":"place_component","id":reference,"at":[10.0+index as f64*12.0,50.0],"rotation":0,"side":"top"}));
    }
    let result = client.call("apply", json!({"revision":0,"edits":edits}));
    assert!(
        result.is_ok(),
        "built-in inventory failed validation: {result:?}"
    );
    let board = board_at(&path);
    for (index, part) in ids.iter().enumerate() {
        let reference = format!("U{}", index + 1);
        let component = &board.components[&reference];
        assert_eq!(component.part, *part);
        assert!(!component.pads.is_empty(), "{part} has no footprint pads");
        assert!(component.pads.values().all(|pad| pad.diameter > 0));
    }
    let reply = client.call("inspect", json!({"view":"schematic"})).unwrap();
    let schematic = json_at(&read_reply_path(&reply, "report"));
    let mapping_errors = schematic["issues"].as_array().unwrap().iter().any(|issue| {
        matches!(
            issue["code"].as_str(),
            Some("unmapped_pad" | "duplicate_pad_mapping" | "invalid_pin_mapping")
        )
    });
    assert!(
        !mapping_errors,
        "invalid built-in symbol mapping: {schematic}"
    );
    for symbol in schematic["symbols"].as_array().unwrap() {
        let electrical: std::collections::BTreeSet<_> = symbol["electrical_pads"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pad| pad.as_str().unwrap())
            .collect();
        let mut mapped = std::collections::BTreeSet::new();
        for pin in symbol["definition"]["pins"].as_array().unwrap() {
            if let Some(pad) = pin["pad"].as_str() {
                assert!(mapped.insert(pad), "duplicate mapping to {pad}: {symbol}");
            }
        }
        assert_eq!(mapped, electrical, "incomplete symbol mapping: {symbol}");
    }
}

#[test]
fn catalog_qualification_is_bound_to_a_named_drawing_and_exact_footprint_revision() {
    let root = Workspace::new(None);
    let project = root.path("qualified.etch");
    let catalog = root.path("qualified-catalog.json");
    let client = engine(&project, &[&catalog]);
    seed(&client);
    let mut request = publish();
    request["metadata"]["qualification"] = json!({
        "drawing":{"document":"drawings/uart-rev-d.pdf","revision":"D"},
        "footprint_revision":1,"reviewer":"fixture-review"
    });
    client.call("library", request.clone()).unwrap();
    let saved = Catalog::open(&catalog).unwrap();
    let record = saved
        .parts()
        .iter()
        .find(|part| part.key.qualified() == PART)
        .unwrap();
    assert_eq!(
        record
            .metadata
            .qualification
            .as_ref()
            .unwrap()
            .drawing
            .document,
        "drawings/uart-rev-d.pdf"
    );
    assert_eq!(
        record
            .metadata
            .qualification
            .as_ref()
            .unwrap()
            .footprint_revision,
        1
    );
    assert_eq!(
        record.metadata.verification,
        etchline::library::Verification::SourceChecked
    );

    request["metadata"]["qualification"]["footprint_revision"] = json!(2);
    let error = client.call("library", request).unwrap_err().to_string();
    assert!(error.contains("qualification cites footprint revision 2"));
}

#[test]
fn qualification_policy_accepts_only_approved_mechanical_package_families() {
    let root = Workspace::new(None);
    let project = root.path("package-family.etch");
    let catalog = root.path("package-family.json");
    let client = engine(&project, &[&catalog]);
    seed(&client);
    let mut compact = publish();
    compact["metadata"]["package_family"] = json!("qfn-32");
    compact["metadata"]["qualification"] = json!({
        "drawing":{"document":"drawings/controller.pdf","revision":"C"},
        "footprint_revision":1,"reviewer":"hardware-review",
        "permitted_package_families":["qfn-32","qfn-32-wide"]
    });
    client.call("library", compact.clone()).unwrap();

    let mut wide = compact.clone();
    wide["key"]["part"] = json!("UART-TEST-3-WIDE");
    wide["metadata"]["package"] = json!("UART-TEST-3-WIDE");
    wide["metadata"]["package_family"] = json!("qfn-32-wide");
    client.call("library", wide.clone()).unwrap();
    let saved = Catalog::open(&catalog).unwrap();
    let first = saved
        .parts()
        .iter()
        .find(|part| part.metadata.package_family.as_deref() == Some("qfn-32"))
        .unwrap();
    let second = saved
        .parts()
        .iter()
        .find(|part| part.metadata.package_family.as_deref() == Some("qfn-32-wide"))
        .unwrap();
    assert_eq!(first.metadata.electrical, second.metadata.electrical);
    assert_ne!(
        first.metadata.package_family,
        second.metadata.package_family
    );
    assert_eq!(first.metadata.qualification, second.metadata.qualification);

    wide["key"]["part"] = json!("UART-TEST-3-BGA");
    wide["metadata"]["package"] = json!("UART-TEST-3-BGA");
    wide["metadata"]["package_family"] = json!("bga-32");
    let error = client.call("library", wide).unwrap_err().to_string();
    assert!(error.contains("package family is not permitted"));
}

#[test]
fn retired_catalog_part_remains_available_to_existing_saved_projects() {
    let root = Workspace::new(None);
    let project = root.path("retired-part.etch");
    let catalog = root.path("retired-part.json");
    let client = engine(&project, &[&catalog]);
    seed(&client);
    let mut request = publish();
    request["metadata"]["lifecycle"] = json!("retired");
    client.call("library", request).unwrap();
    client.call("apply", json!({"revision":1,"edits":[
        {"op":"use_part","part":PART,"library_revision":1,"catalog":0},
        {"op":"place","id":"J3","part":PART,"library_revision":1,"at":[18,8],"rotation":0,"side":"top"}
    ]})).unwrap();
    let report = client
        .call("find", json!({"queries":[PART],"exact":true,"source":true}))
        .unwrap();
    assert_eq!(
        report["results"][0]["parts"][0]["metadata"]["lifecycle"],
        "retired"
    );
    let opened = client.call("inspect", json!({"view":"board"})).unwrap();
    assert_eq!(opened["revision"], 2);
    assert_eq!(board_at(&project).components["J3"].library_revision, 1);
}

#[test]
fn catalog_search_explains_replacement_package_pin_and_electrical_differences() {
    let root = Workspace::new(None);
    let project = root.path("replacement-metadata.etch");
    let catalog = root.path("replacement-metadata.json");
    let client = engine(&project, &[&catalog]);
    seed(&client);
    let mut request = publish();
    request["metadata"]["replacements"] = json!([{
        "key":{"namespace":"etchline-ref","part":"UART-TEST-3-WIDE","revision":1},
        "reason":"Approved for the same interface after board review",
        "package_compatible":false,"pin_compatible":true,
        "electrical_differences":["Package family is wider; voltage ratings are unchanged"]
    }]);
    client.call("library", request).unwrap();
    let report = client
        .call("find", json!({"queries":[PART],"exact":true,"source":true}))
        .unwrap();
    let candidate = &report["results"][0]["parts"][0]["metadata"]["replacements"][0];
    assert_eq!(candidate["key"]["part"], "UART-TEST-3-WIDE");
    assert_eq!(candidate["package_compatible"], false);
    assert_eq!(candidate["pin_compatible"], true);
    assert!(
        candidate["electrical_differences"][0]
            .as_str()
            .unwrap()
            .contains("voltage ratings")
    );
}

#[test]
fn upgrade_rejects_pin_remap_that_would_move_assigned_nets_across_attached_routes() {
    let root = Workspace::new(None);
    let catalog = root.path("pin-crossing.json");
    let mut edits = fixture();
    edits.push(uart_symbol());
    uart_revision(&root, &catalog, 1, edits.clone(), None);
    edits[1]["pads"]["TX"]["at"] = json!([0, 0.25]);
    let symbol = edits.last_mut().unwrap();
    symbol["pins"][0]["pad"] = json!("RX");
    symbol["pins"][1]["pad"] = json!("TX");
    uart_revision(&root, &catalog, 2, edits, None);

    let path = root.path("pin-crossing.etch");
    let design = engine(&path, &[&catalog]);
    design.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[38,27]},
        {"op":"use_part","part":PART,"library_revision":1,"catalog":0},
        {"op":"place","id":"J2","part":PART,"library_revision":1,"at":[5,8],"side":"top","rotation":0},
        {"op":"connect","net":"TXD","pads":["J2.TX"]},
        {"op":"connect","net":"RXD","pads":["J2.RX"]},
        {"op":"track","id":"tx-route","net":"TXD","side":"top","from":[5,8],"to":[9,8],"width":0.25}
    ]})).unwrap();
    let before = fs::read(&path).unwrap();
    let mut target = publish()["key"].clone();
    target["revision"] = json!(2);
    let error = design.call("apply", json!({"revision":1,"edits":[{
        "op":"upgrade_part","reference":"J2","from":publish()["key"],"target":target,"catalog":0,
        "pin_map":[{"from":"TX","to":"RX"},{"from":"RX","to":"TX"},{"from":"GND","to":"GND"}]
    }]})).unwrap_err().to_string();
    assert!(error.contains("attached copper"));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn upgrade_preview_reports_aperture_changes_and_new_courtyard_conflicts() {
    let root = Workspace::new(None);
    let catalog = root.path("physical-impact.json");
    let mut edits = fixture();
    edits[1]["courtyard"] = json!({"min":[-1,-1],"max":[1,1]});
    uart_revision(&root, &catalog, 1, edits.clone(), None);
    edits[1]["courtyard"] = json!({"min":[-10,-10],"max":[10,10]});
    edits[1]["pads"]["TX"]["apertures"] = json!({"paste_expansion":0.1});
    uart_revision(&root, &catalog, 2, edits, None);
    let saved_catalog = Catalog::open(&catalog).unwrap();
    assert_eq!(
        saved_catalog
            .parts()
            .iter()
            .find(|part| part.key.revision == 2)
            .unwrap()
            .footprint
            .geometry
            .courtyard,
        Some(etchline::model::Rect {
            min: [-10000, -10000],
            max: [10000, 10000]
        })
    );

    let design = engine(&root.path("physical-impact.etch"), &[&catalog]);
    design.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[38,27]},
        {"op":"use_part","part":PART,"library_revision":1},
        {"op":"place","id":"J2","part":PART,"library_revision":1,"at":[10,10],"rotation":0,"side":"top"},
        {"op":"place","id":"J3","part":PART,"library_revision":1,"at":[18,10],"rotation":0,"side":"top"}
    ]})).unwrap();
    let mut target = publish()["key"].clone();
    target["revision"] = json!(2);
    let preview = design
        .call(
            "library",
            json!({"action":"preview_upgrade","reference":"J2","target":target}),
        )
        .unwrap()["upgrade"]
        .clone();
    assert_eq!(preview["aperture_changes"], json!(["TX"]));
    assert_eq!(
        preview["placement_impact"]["assembly_conflict"], true,
        "{:?}",
        preview["placement_impact"]
    );
    assert!(
        preview["placement_impact"]["introduced_issues"]
            .to_string()
            .contains("courtyard_overlap")
    );
}

#[test]
fn saved_substitution_decision_reports_catalog_drift_from_preview_inputs() {
    let root = Workspace::new(None);
    let catalog = root.path("substitution-drift.json");
    let edits = fixture();
    uart_revision(&root, &catalog, 1, edits.clone(), None);
    uart_revision(&root, &catalog, 2, edits, None);
    let project = root.path("substitution-drift.etch");
    let design = engine(&project, &[&catalog]);
    design
        .call("apply", json!({"revision":0,"edits":[
            {"op":"outline","min":[0,0],"max":[38,27]},
            {"op":"use_part","part":PART,"library_revision":1,"catalog":0},
            {"op":"place","id":"J2","part":PART,"library_revision":1,"at":[10,10],"side":"top","rotation":0}
        ]}))
        .unwrap();
    let mut target = publish()["key"].clone();
    target["revision"] = json!(2);
    let preview = design
        .call(
            "library",
            json!({"action":"preview_upgrade","reference":"J2","target":target,"catalog":0}),
        )
        .unwrap()["upgrade"]
        .clone();
    let digest = preview["input_digest"].as_str().unwrap().to_owned();
    assert_eq!(digest.len(), 64);
    assert_eq!(preview["catalog_drift"], false);
    design
        .call(
            "apply",
            json!({"revision":1,"edits":[{
                "op":"record_substitution_decision","id":"J2",
                "original":{"namespace":"supplier-a","part":"UART-ALT-3","revision":1},
                "selected":publish()["key"],"reason":"reviewed source substitution",
                "sources":[{"document":"drawings/uart.pdf","revision":"A"}],
                "input_digest":digest
            }]}),
        )
        .unwrap();

    let mut changed = json_at(&catalog);
    let part = changed["catalog"]["parts"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|part| part["key"]["revision"] == 2)
        .unwrap();
    part["metadata"]["manufacturer"] = json!("Changed supplier identity");
    fs::write(&catalog, serde_json::to_vec(&changed).unwrap()).unwrap();

    let mut target = publish()["key"].clone();
    target["revision"] = json!(2);
    let current = design
        .call(
            "library",
            json!({"action":"preview_upgrade","reference":"J2","target":target,"catalog":0}),
        )
        .unwrap()["upgrade"]
        .clone();
    assert_ne!(current["input_digest"], digest);
    assert_eq!(current["catalog_drift"], true);
}

#[test]
fn catalog_rejects_ambiguous_ordering_aliases_with_both_source_rows() {
    let root = Workspace::new(None);
    let catalog = root.path("alias-import.json");
    let project = root.path("alias-import.etch");
    let design = engine(&project, &[&catalog]);
    seed(&design);
    let mut first = publish();
    first["metadata"]["manufacturer_aliases"] = json!(["UART-ALT-3"]);
    first["metadata"]["verification"] = json!("source_checked");
    first["metadata"]["sources"] =
        json!([{"document":"reviewed-aliases.csv:2","revision":"batch-A"}]);
    design.call("library", first).unwrap();

    let mut second = publish();
    second["key"]["part"] = json!("UART-ALT-3");
    second["metadata"]["manufacturer_part_number"] = json!("UART-ALT-3");
    second["metadata"]["verification"] = json!("source_checked");
    second["metadata"]["sources"] =
        json!([{"document":"reviewed-aliases.csv:7","revision":"batch-A"}]);
    let error = design.call("library", second).unwrap_err().to_string();
    assert!(error.contains("ambiguous manufacturer ordering alias UART-ALT-3"));
    assert!(error.contains("reviewed-aliases.csv:2"));
    assert!(error.contains("reviewed-aliases.csv:7"));
}

#[test]
fn discontinued_component_upgrade_replays_offline_and_rolls_back_bad_candidate() {
    let root = Workspace::new(None);
    let source_catalog = root.path("discontinued-source.json");
    let mut changed = fixture();
    changed[1]["pads"]["TX"]["at"] = json!([0, 0.25]);
    changed.push(uart_symbol());
    changed.last_mut().unwrap()["pins"][0]["pad"] = json!("RX");
    changed.last_mut().unwrap()["pins"][1]["pad"] = json!("TX");
    uart_revision(&root, &source_catalog, 1, fixture(), None);
    uart_revision(&root, &source_catalog, 2, fixture(), None);
    uart_revision(&root, &source_catalog, 3, changed, None);

    let source = Catalog::open(&source_catalog).unwrap();
    let keys: Vec<_> = (1..=3)
        .map(|revision| {
            let mut key = publish()["key"].clone();
            key["revision"] = json!(revision);
            key
        })
        .collect();
    let source_project = root.path("discontinued-pack.etch");
    let pack = root.path("discontinued.zip");
    let packer = engine(&source_project, &[&source_catalog]);
    packer
        .call("apply", json!({"revision":0,"edits":fixture()}))
        .unwrap();
    packer
        .call(
            "library",
            json!({"action":"export_pack","catalog":0,"path":pack,"parts":keys}),
        )
        .unwrap();

    let offline_catalog = root.path("discontinued-offline.json");
    let project = root.path("discontinued-offline.etch");
    let offline = engine(&project, &[&offline_catalog]);
    offline
        .call(
            "library",
            json!({"action":"import_pack","catalog":0,"path":pack}),
        )
        .unwrap();
    let replay = Catalog::open(&offline_catalog).unwrap();
    for revision in 1..=3 {
        let mut key: etchline::library::Key =
            serde_json::from_value(publish()["key"].clone()).unwrap();
        key.revision = revision;
        assert_eq!(
            source.get(&key),
            replay.get(&key),
            "revision {revision} source parity"
        );
    }

    offline
        .call("apply", json!({"revision":0,"edits":[
            {"op":"outline","min":[0,0],"max":[38,27]},
            {"op":"use_part","part":PART,"library_revision":1,"catalog":0},
            {"op":"place","id":"J2","part":PART,"library_revision":1,"at":[5,8],"side":"top","rotation":0},
            {"op":"connect","net":"TXD","pads":["J2.TX"]},
            {"op":"track","id":"tx-route","net":"TXD","side":"top","from":[5,8],"to":[9,8],"width":0.25}
        ]}))
        .unwrap();
    let mut from = publish()["key"].clone();
    from["revision"] = json!(1);
    let mut safe_target = from.clone();
    safe_target["revision"] = json!(2);
    let review = offline
        .call(
            "library",
            json!({"action":"preview_upgrade","reference":"J2","target":safe_target,"catalog":0}),
        )
        .unwrap();
    assert_eq!(
        review["upgrade"]["comparison"]["compatibility"],
        "identical"
    );
    offline
        .call(
            "apply",
            json!({"revision":1,"edits":[{
                "op":"upgrade_part","reference":"J2","from":from,"target":safe_target,"catalog":0
            }]}),
        )
        .unwrap();
    assert_eq!(board_at(&project).tracks.len(), 1);
    let before = fs::read(&project).unwrap();
    let mut bad_target = publish()["key"].clone();
    bad_target["revision"] = json!(3);
    let error = offline
        .call("apply", json!({"revision":2,"edits":[{
            "op":"upgrade_part","reference":"J2","from":safe_target,"target":bad_target,"catalog":0,
            "pin_map":[{"from":"TX","to":"RX"},{"from":"RX","to":"TX"},{"from":"GND","to":"GND"}]
        }]}))
        .unwrap_err()
        .to_string();
    assert!(error.contains("different electrical roles"), "{error}");
    assert_eq!(fs::read(&project).unwrap(), before);
}

#[test]
fn overlapping_local_catalog_matches_remain_distinct_and_deterministic() {
    let root = Workspace::new(None);
    let first_catalog = root.path("local-source-a.json");
    let second_catalog = root.path("local-source-b.json");
    let project = root.path("local-sources.etch");
    let design = engine(&project, &[&first_catalog, &second_catalog]);
    seed(&design);
    let mut first = publish();
    first["key"]["namespace"] = json!("supplier-a");
    first["key"]["part"] = json!("ORDER-A");
    first["metadata"]["manufacturer"] = json!("Common Devices");
    first["metadata"]["manufacturer_part_number"] = json!("CD-100");
    first["metadata"]["package"] = json!("QFN-24");
    design.call("library", first).unwrap();

    let mut second = publish();
    second["catalog"] = json!(1);
    second["key"]["namespace"] = json!("supplier-b");
    second["key"]["part"] = json!("ORDER-B");
    second["metadata"]["manufacturer"] = json!("Common Devices");
    second["metadata"]["manufacturer_part_number"] = json!("CD-100");
    second["metadata"]["package"] = json!("QFN-24");
    design.call("library", second).unwrap();

    let query = json!({
        "queries":["CD-100"],"exact":true,"package":"QFN-24","source":true
    });
    let first_result = design.call("find", query.clone()).unwrap();
    let second_result = design.call("find", query).unwrap();
    assert_eq!(first_result, second_result);
    assert_eq!(first_result["results"][0]["ambiguous"], true);
    assert_eq!(
        first_result["results"][0]["matching_catalogs"],
        json!([0, 1])
    );
    assert_eq!(
        first_result["results"][0]["parts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|part| part["part"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["supplier-a:ORDER-A", "supplier-b:ORDER-B"]
    );
}

#[test]
fn publication_rejects_a_required_logical_pin_without_a_physical_contact() {
    let part: etchline::library::Part = serde_json::from_value(json!({
        "key":{"namespace":"review","part":"MISSING-CONTACT","revision":1},
        "footprint_units":"um",
        "footprint":{"id":"MISSING-CONTACT","revision":1,"description":"Fixture",
            "source":"Fixture","pads":{"CONTACT":{"a":[0,0],"b":[0,0],"diameter":1000,"drill":null}}},
        "symbol":{"name":"Missing contact","pins":[
            {"number":"1","label":"SIG","pad":null,"at":[0,0],"kind":"input","required":true}
        ]},
        "metadata":{"package":"MISSING-CONTACT","verification":"unverified","sources":[]},
        "model":null
    })).unwrap();
    let error = part.validate().unwrap_err();
    assert!(
        error
            .to_string()
            .contains("required logical pin 1 has no physical contact")
    );
}

fn pack_files(path: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut reader = zip::ZipArchive::new(File::open(path).unwrap()).unwrap();
    (0..reader.len())
        .map(|index| {
            let mut file = reader.by_index(index).unwrap();
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).unwrap();
            (file.name().to_owned(), bytes)
        })
        .collect()
}

fn cli(options: &[&str], args: &[&str]) -> Value {
    let result = Command::new(BIN).args(options).args(args).output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}

fn engine(project: &Path, catalogs: &[&Path]) -> Engine {
    Engine::new(project, None)
        .with_catalogs(catalogs.iter().map(|path| path.to_path_buf()).collect())
        .unwrap()
}

fn seed(engine: &Engine) {
    engine
        .call("apply", json!({"revision":0,"edits":fixture()}))
        .unwrap();
}

fn export_pack(catalog: usize, path: &Path) -> Value {
    json!({"action":"export_pack","catalog":catalog,"path":path,"parts":[publish()["key"]]})
}

#[test]
fn slotted_rectangular_lands_survive_pack_and_offline_placement() {
    let root = Workspace::new(None);
    let source = root.path("source.json");
    let destination = root.path("destination.json");
    let original = root.path("source.etch");
    let replay = root.path("offline.etch");
    let pack = root.path("connector.zip");
    let importer = engine(&original, &[&source]);
    importer
        .call(
            "import",
            json!({"revision":0,"format":"kicad",
        "path":"fixtures/imports/broader-connector.kicad_mod"}),
        )
        .unwrap();
    let placement = json!({"op":"place","id":"J","part":"BROADER-CONNECTOR","library_revision":1,
        "at":[8,13],"rotation":90,"side":"bottom"});
    importer
        .call("apply", json!({"revision":1,"edits":[placement]}))
        .unwrap();
    let key = json!({"namespace":"verify","part":"BROADER-CONNECTOR","revision":1});
    importer
        .call(
            "library",
            json!({"action":"publish","catalog":0,"revision":2,"component":"J",
        "key":key,"metadata":{"package":"BROADER-CONNECTOR","verification":"source_checked",
        "sources":[{"document":"fixtures/imports/broader-connector.kicad_mod"}]}}),
        )
        .unwrap();
    importer
        .call(
            "library",
            json!({"action":"export_pack","catalog":0,"path":pack,"parts":[key]}),
        )
        .unwrap();
    let offline = engine(&replay, &[&destination]);
    assert_eq!(
        offline
            .call(
                "library",
                json!({"action":"import_pack","catalog":0,"path":pack})
            )
            .unwrap()["added"],
        1
    );
    let mut placement = placement;
    placement["part"] = json!("verify:BROADER-CONNECTOR");
    offline.call("apply", json!({"revision":0,"edits":[
        {"op":"use_part","part":"verify:BROADER-CONNECTOR","library_revision":1,"catalog":0},
        placement
    ]})).unwrap();
    assert_eq!(
        board_at(&replay).components["J"].pads,
        board_at(&original).components["J"].pads
    );
}

#[test]
fn uart_reference_round_trip_through_mcp() {
    let root = Workspace::new(std::env::var_os("ETCHLINE_LIBRARY_DEMO_DIR").map(PathBuf::from));
    let original = root.path("original.etch");
    let replay = root.path("replay.etch");
    let source = root.path("source.json");
    let fresh = root.path("fresh.json");
    let pack = root.path("uart-library.zip");
    let original_engine = engine(&original, &[&source]);
    seed(&original_engine);
    original_engine
        .call("apply", json!({"revision":1,"route":"route"}))
        .unwrap();
    let mut publication = publish();
    publication["preview"] = json!(true);
    assert_eq!(
        original_engine.call("library", publication).unwrap()["added"],
        1
    );
    assert!(!source.exists());
    let publish_file = root.path("publish.json");
    fs::write(&publish_file, publish().to_string()).unwrap();
    let published = cli(
        &["--catalog", source.to_str().unwrap()],
        &[
            "library",
            original.to_str().unwrap(),
            publish_file.to_str().unwrap(),
        ],
    );
    assert_eq!(published["part"], PART);
    assert_eq!(published["added"], 1);
    assert_eq!(
        original_engine.call("library", publish()).unwrap()["added"],
        0
    );
    let mut export = export_pack(0, &pack);
    export["preview"] = json!(true);
    let preview = original_engine.call("library", export).unwrap();
    assert!(!pack.exists());
    let result = original_engine
        .call("library", export_pack(0, &pack))
        .unwrap();
    assert_eq!(result["bytes"], preview["bytes"]);
    let catalog_arg = ["--catalog", fresh.to_str().unwrap()];
    let mut session = mcp::Session::spawn_with_options(
        BIN,
        &replay,
        &root.path("replay-artifacts"),
        None,
        &catalog_arg,
        &[],
    );
    let (discovery, _) = session.request("tools/list", json!({}));
    assert!(
        discovery["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == "library")
    );
    let mut import = json!({"action":"import_pack","catalog":0,"path":pack,"preview":true});
    let (preview, _) = session.tool("library", import.clone());
    assert_eq!(preview["added"], 1);
    assert_eq!(preview["parts"], json!([publish()["key"]]));
    let import_file = root.path("import-preview.json");
    fs::write(&import_file, import.to_string()).unwrap();
    assert_eq!(
        cli(
            &catalog_arg,
            &[
                "library",
                replay.to_str().unwrap(),
                import_file.to_str().unwrap()
            ],
        ),
        preview
    );
    assert!(!fresh.exists());
    import["preview"] = json!(false);
    assert_eq!(session.tool("library", import.clone()).0["added"], 1);
    assert_eq!(session.tool("library", import).0["added"], 0);
    assert_eq!(Catalog::open(&fresh).unwrap().parts().len(), 1);
    let query = json!({"queries":["UART-TEST-3"],"exact":true,"limit":1});
    let (found, wire) = session.tool("find", query.clone());
    assert_eq!(
        found["results"][0]["parts"],
        json!([{"part":PART,"library_revision":1,"catalog":0}])
    );
    let query_file = root.path("find.json");
    fs::write(&query_file, query.to_string()).unwrap();
    assert_eq!(
        cli(
            &catalog_arg,
            &[
                "find",
                replay.to_str().unwrap(),
                "--batch",
                query_file.to_str().unwrap()
            ]
        ),
        found
    );
    let payload = serde_json::to_vec(&found).unwrap().len();
    assert!(wire <= 256, "{wire} wire bytes");
    println!(
        "UART pack {} bytes, find {payload} JSON bytes and {wire} MCP wire bytes",
        result["bytes"]
    );

    let mut edits = fixture();
    edits[1] = json!({"op":"use_part","part":PART,"library_revision":1,"catalog":0});
    edits[4]["part"] = json!(PART);
    for (index, pin) in [(12, "GND"), (13, "TX"), (14, "RX")] {
        let edit = &mut edits[index];
        let pads = edit["pads"].take();
        edit.as_object_mut().unwrap().remove("pads");
        edit["pins"] = pads;
        edit["op"] = json!("connect_pins");
        assert!(
            edit["pins"]
                .as_array()
                .unwrap()
                .contains(&json!(format!("J2.{pin}")))
        );
    }
    assert_eq!(
        session.tool("apply", json!({"revision":0,"edits":edits})).0["revision"],
        1
    );
    session.close();

    // Reopen the native project in a new MCP process with no catalog.
    fs::rename(&fresh, root.path("offline-catalog.json")).unwrap();
    let mut offline = mcp::Session::spawn(BIN, &replay, &root.path("offline-artifacts"), None);
    assert_eq!(
        offline
            .tool("apply", json!({"revision":1,"route":"route"}))
            .0["revision"],
        2
    );
    let original_board = board_at(&original);
    let replay_board = board_at(&replay);
    assert_eq!(
        replay_board.components["J2"].pads,
        original_board.components["J2"].pads
    );
    assert_eq!(replay_board.nets, original_board.nets);
    assert_eq!(replay_board.tracks, original_board.tracks);
    assert_eq!(replay_board.vias, original_board.vias);
    let schematic = json!({"view":"schematic"});
    let before = original_engine.call("inspect", schematic.clone()).unwrap();
    let after = offline.tool("inspect", schematic).0;
    let before = json_at(&read_reply_path(&before, "report"));
    let after = json_at(&read_reply_path(&after, "report"));
    for field in ["pins", "nets", "issues"] {
        assert_eq!(before[field], after[field], "{field}");
    }
    assert_eq!(after["pins"]["J2.TX"]["nets"], json!(["TXD"]));
    assert_eq!(after["pins"]["J2.RX"]["nets"], json!(["RXD"]));
    assert_eq!(after["pins"]["J2.GND"]["nets"], json!(["GND"]));

    let fab = json!({"format":"fab"});
    let before = original_engine.call("export", fab.clone()).unwrap();
    let after = offline.tool("export", fab).0;
    assert_eq!(before["check_status"], "pass");
    assert_eq!(after["check_status"], "pass");
    let mut before = pack_files(&read_reply_path(&before, "zip"));
    let mut after = pack_files(&read_reply_path(&after, "zip"));
    let bom = |bytes: Vec<u8>| {
        let text = String::from_utf8(bytes)
            .unwrap()
            .replace(PART, "UART-TEST-3");
        let mut rows: Vec<_> = text.lines().map(str::to_owned).collect();
        rows.sort();
        rows
    };
    assert_eq!(
        bom(before.remove("bom.csv").unwrap()),
        bom(after.remove("bom.csv").unwrap())
    );
    let mut first_manifest: Value =
        serde_json::from_slice(&before.remove("manifest.json").unwrap()).unwrap();
    let mut replay_manifest: Value =
        serde_json::from_slice(&after.remove("manifest.json").unwrap()).unwrap();
    let digest = |board: &etchline::model::Board| {
        use sha2::{Digest, Sha256};
        json!(format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(board).unwrap())
        ))
    };
    assert_eq!(
        first_manifest
            .as_object_mut()
            .unwrap()
            .remove("board_sha256"),
        Some(digest(&original_board))
    );
    assert_eq!(
        replay_manifest
            .as_object_mut()
            .unwrap()
            .remove("board_sha256"),
        Some(digest(&replay_board))
    );
    assert_eq!(first_manifest, replay_manifest);
    assert_eq!(before, after, "manufacturing payload");
    offline.close();
}

#[test]
fn conflicting_pack_and_concurrent_writes_preserve_committed_revisions() {
    let root = Workspace::new(None);
    let project = root.path("board.etch");
    let target = root.path("target.json");
    let other = root.path("other.json");
    let pack = root.path("conflict.zip");
    let engine = engine(&project, &[&target, &other]);
    seed(&engine);
    engine.call("library", publish()).unwrap();
    let snapshot = fs::read(&target).unwrap();
    let mut unequal = publish();
    unequal["metadata"]["package"] = json!("DIFFERENT");
    let error = engine.call("library", unequal.clone()).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("revision conflict for etchline-ref:UART-TEST-3@1")
    );
    assert_eq!(fs::read(&target).unwrap(), snapshot);
    unequal["catalog"] = json!(1);
    engine.call("library", unequal.clone()).unwrap();
    let mut novel = unequal;
    novel["key"]["namespace"] = json!("aaa");
    engine.call("library", novel.clone()).unwrap();
    let mut export = export_pack(1, &pack);
    export["parts"]
        .as_array_mut()
        .unwrap()
        .push(novel["key"].clone());
    engine.call("library", export).unwrap();
    for preview in [true, false] {
        let result = engine.call(
            "library",
            json!({
                "action":"import_pack","catalog":0,"path":pack,"preview":preview
            }),
        );
        if preview {
            let preview = result.unwrap();
            assert_eq!(preview["added"], 0);
            assert_eq!(preview["plan"]["part_conflicts"], json!([publish()["key"]]));
        } else {
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("revision conflict")
            );
        }
        assert_eq!(fs::read(&target).unwrap(), snapshot);
    }

    // Independent processes acquire the same catalog lock before merging.
    let mut writers = Vec::new();
    for revision in [2, 3, 4, 2] {
        let mut request = publish();
        request["key"]["revision"] = json!(revision);
        let path = root.path(&format!("publish-{}.json", writers.len()));
        fs::write(&path, request.to_string()).unwrap();
        writers.push(
            Command::new(BIN)
                .args(["--catalog", target.to_str().unwrap(), "library"])
                .arg(&project)
                .arg(path)
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap(),
        );
    }
    let added: u64 = writers
        .into_iter()
        .map(|child| {
            let output = child.wait_with_output().unwrap();
            assert!(output.status.success());
            serde_json::from_slice::<Value>(&output.stdout).unwrap()["added"]
                .as_u64()
                .unwrap()
        })
        .sum();
    assert_eq!(added, 3);
    let catalog = Catalog::open(&target).unwrap();
    let revisions: Vec<_> = catalog
        .parts()
        .iter()
        .map(|part| part.key.revision)
        .collect();
    assert_eq!(revisions, [1, 2, 3, 4]);
}

#[test]
fn publication_validates_geometry_mapping_provenance_and_model_units() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    let project = root.path("board.etch");
    let design = engine(&project, &[&catalog]);
    seed(&design);
    let mut request = publish();
    let missing = root.path("missing-model.json");
    request["model"] = json!(missing);
    let error = design.call("library", request.clone()).unwrap_err();
    assert!(error.to_string().contains("cannot open model"));
    fs::write(&missing, r#"{"units":"mm","triangles":[]}"#).unwrap();
    let error = design.call("library", request.clone()).unwrap_err();
    assert!(error.to_string().contains("expected `um`"));
    request.as_object_mut().unwrap().remove("model");

    request["metadata"]["sources"] = json!([]);
    let error = design.call("library", request).unwrap_err();
    assert!(error.to_string().contains("source_checked requires"));
    let mut request = publish();
    let mut revision = 1;
    for (pads, expected) in [
        (["ABSENT", "RX", "GND"], "missing or non-electrical pad"),
        (["RX", "RX", "GND"], "multiple symbol pins map to pad RX"),
        (["TX", "RX", ""], "electrical pad GND has no symbol pin"),
    ] {
        let pins = ["TX", "RX", "GND"].into_iter().zip(pads)
            .filter(|(_, pad)| !pad.is_empty())
            .enumerate().map(|(row, (pin, pad))| {
                json!({"number":pin,"label":pin,"pad":pad,"at":[-48,row * 24],"kind":"passive"})
            }).collect::<Vec<_>>();
        design
            .call(
                "apply",
                json!({"revision":revision,"edits":[
                    {"op":"define_symbol","id":"J2","name":"Invalid UART symbol","pins":pins}
                ]}),
            )
            .unwrap();
        revision += 1;
        request["revision"] = json!(revision);
        let error = design.call("library", request.clone()).unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
    assert!(!catalog.exists());

    let bad = root.path("bad-geometry.etch");
    let bad = engine(&bad, &[&catalog]);
    let mut edits = fixture();
    edits[1]["pads"]["TX"]["drill"] = json!(2);
    bad.call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let error = bad.call("library", publish()).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("invalid footprint geometry for pad TX")
    );
    assert!(!catalog.exists());

    let mut pins = vec![json!({"number":"NC","label":"NC","at":[48,0],"kind":"no_connect"})];
    pins.extend(["TX", "RX", "GND"].into_iter().enumerate().map(
        |(row, pin)| json!({"number":pin,"label":pin,"pad":pin,"at":[-48,row*24],"kind":"passive"}),
    ));
    design
        .call(
            "apply",
            json!({"revision":revision,"edits":[
                {"op":"define_symbol","id":"J2","name":"UART with no-connect marker","pins":pins}
                ,{"op":"schematic_power_flag","net":"GND","enabled":true}
                ,{"op":"schematic_power_flag","net":"VBUS","enabled":true}
            ]}),
        )
        .unwrap();
    request["revision"] = json!(revision + 1);
    design.call("library", request).unwrap();
    let report = design.call("inspect", json!({"view":"schematic"})).unwrap();
    let report = json_at(&read_reply_path(&report, "report"));
    assert_eq!(report["issues"], json!([]));
    assert_eq!(
        report["pins"]["J2.NC"],
        json!({"unit":"A","pin_number":"NC","pad":null,"kind":"no_connect",
            "expected_function":"no_connect","no_connect":true,"nets":[]})
    );
}

#[test]
fn model_pack_preserves_exact_bytes_and_falls_back_when_asset_is_missing() {
    let root = Workspace::new(None);
    let original = root.path("original.etch");
    let replay = root.path("model.etch");
    let source = root.path("source.json");
    let fresh = root.path("fresh.json");
    let pack = root.path("model-library.zip");
    let design = engine(&original, &[&source]);
    seed(&design);
    let mut request = publish();
    let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/library/uart-wire-model.json");
    request["model"] = json!(model);
    design.call("library", request).unwrap();
    design.call("library", export_pack(0, &pack)).unwrap();
    let files = pack_files(&pack);
    let members: Vec<_> = files
        .iter()
        .filter(|(name, _)| name.starts_with("models/"))
        .collect();
    assert_eq!(members.len(), 1);
    assert_eq!(members[0].1, &fs::read(&model).unwrap());

    let client = engine(&replay, &[&fresh]);
    let import = json!({"action":"import_pack","catalog":0,"path":pack});
    client.call("library", import.clone()).unwrap();
    client.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[38,27]},
        {"op":"use_part","part":PART,"library_revision":1},
        {"op":"place","id":"J2","part":PART,"library_revision":1,"at":[5,8],"side":"bottom","rotation":90}
    ]})).unwrap();
    let query = json!({"queries":[PART],"exact":true,"assets":true});
    let status = |client: &Engine| {
        client.call("find", query.clone()).unwrap()["results"][0]["parts"][0]["model"]["status"]
            .clone()
    };
    assert_eq!(status(&client), "available");
    let export = |client: &Engine| client.call("export", json!({"format":"glb"})).unwrap();
    let exact = export(&client);
    let report = json_at(&read_reply_path(&exact, "report"));
    assert_eq!(report["exact_component_models"], json!(["J2"]));
    assert_eq!(report["missing_component_models"], json!([]));
    let glb = gltf::Gltf::open(read_reply_path(&exact, "glb")).unwrap();
    let mesh = glb
        .nodes()
        .find(|node| node.name() == Some("bottom/body/J2"))
        .unwrap()
        .mesh()
        .unwrap();
    let primitive = mesh.primitives().next().unwrap();
    let positions: Vec<_> = primitive
        .reader(|_| glb.blob.as_deref())
        .read_positions()
        .unwrap()
        .collect();
    assert_eq!(positions.len(), 12);
    for (axis, expected) in [0.0054_f32, -0.000835, 0.0085].into_iter().enumerate() {
        assert!(
            (positions[0][axis] - expected).abs() < 1e-8,
            "{positions:?}"
        );
    }

    let studio = |client: &Engine| {
        client
            .call("export", json!({"format":"glb","render":{}}))
            .unwrap()
    };
    let studio_exact = studio(&client);
    let report = json_at(&read_reply_path(&studio_exact, "report"));
    assert_eq!(report["component_models"]["imported"], json!(["J2"]));
    let mut missing = json_at(&fresh);
    missing["catalog"]["models"] = json!({});
    fs::write(&fresh, missing.to_string()).unwrap();
    assert_eq!(status(&client), "missing");
    let fallback = json_at(&read_reply_path(&export(&client), "report"));
    assert_eq!(fallback["missing_component_models"], json!(["J2"]));
    assert_eq!(fallback["approximate_component_bodies"], json!(["J2"]));
    assert!(fallback.get("exact_component_models").is_none());
    let studio_fallback = studio(&client);
    let report = json_at(&read_reply_path(&studio_fallback, "report"));
    assert_eq!(report["component_models"]["missing_assets"], json!(["J2"]));
    assert_eq!(
        report["component_models"]["bare_terminations"],
        json!(["J2"])
    );
    assert_eq!(report["component_models"]["imported"], json!([]));
    assert_eq!(client.call("library", import).unwrap()["added"], 0);
    assert_eq!(status(&client), "available");
    assert_eq!(status(&engine(&replay, &[])), "missing");
}

#[test]
fn new_revision_preserves_an_existing_parts_geometry_and_symbol_mapping() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    let source = engine(&root.path("original.etch"), &[&catalog]);
    seed(&source);
    source.call("library", publish()).unwrap();

    let project = root.path("placed.etch");
    let design = engine(&project, &[&catalog]);
    design.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[38,27]},
        {"op":"use_part","part":PART,"library_revision":1},
        {"op":"place","id":"J2","part":PART,"library_revision":1,"at":[5,8],"side":"top","rotation":0}
    ]})).unwrap();
    let old = board_at(&project).components["J2"].clone();

    let workshop = engine(&root.path("correction.etch"), &[&catalog]);
    let mut edits = fixture();
    edits[1]["pads"]["RX"]["at"] = json!([0, 2.1]);
    edits.push(json!({"op":"define_symbol","id":"J2","name":"UART revised",
    "pins":[
        {"number":"TX","label":"TX","pad":"RX","at":[-48,0],"kind":"passive"},
        {"number":"RX","label":"RX","pad":"TX","at":[-48,24],"kind":"passive"},
        {"number":"GND","label":"GND","pad":"GND","at":[-48,48],"kind":"passive"}
    ]}));
    workshop
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let mut correction = publish();
    correction["key"]["revision"] = json!(2);
    correction["metadata"]["verification"] = json!("unverified");
    workshop.call("library", correction).unwrap();

    let edit = json!({"op":"define_symbol","id":"J2","name":"Override","pins":[]});
    let error = design
        .call("apply", json!({"revision":1,"edits":[edit]}))
        .unwrap_err();
    assert!(error.to_string().contains("pinned to its catalog revision"));
    design
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"use_part","part":PART,"library_revision":2},
                {"op":"add_component","id":"J3","part":PART,"library_revision":2},
                {"op":"connect_pins","net":"TXD","pins":["J2.TX","J3.TX"]},
                {"op":"place_component","id":"J3","at":[15,8],"side":"top","rotation":0}
            ]}),
        )
        .unwrap();
    let board = board_at(&project);
    assert_eq!(board.components["J2"], old);
    assert_eq!(board.components["J3"].library_revision, 2);
    assert_eq!(board.components["J3"].pads["RX"].a, [15_000, 10_100]);
    assert_eq!(
        board.nets["TXD"],
        ["J2.TX".to_owned(), "J3.RX".to_owned()].into()
    );
    let report = engine(&project, &[])
        .call("inspect", json!({"view":"schematic"}))
        .unwrap();
    let report = json_at(&read_reply_path(&report, "report"));
    assert_eq!(report["pins"]["J2.TX"]["pad"], "TX");
    assert_eq!(report["pins"]["J3.TX"]["pad"], "RX");
}

#[cfg(unix)]
#[test]
fn cli_resolves_and_installs_parts_from_a_non_utf8_catalog() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let root = Workspace::new(None);
    let catalog = root
        .root
        .join(OsString::from_vec(b"catalog-\xff.json".to_vec()));
    let source = engine(&root.path("source.etch"), &[&catalog]);
    seed(&source);
    source.call("library", publish()).unwrap();
    let catalog_bytes = fs::read(&catalog).unwrap();

    let project = root.path("destination.etch");
    let query = root.path("query.json");
    fs::write(
        &query,
        json!({"queries":[PART],"exact":true,"source":true}).to_string(),
    )
    .unwrap();
    let find = Command::new(BIN)
        .arg("--catalog")
        .arg(&catalog)
        .arg("find")
        .arg(&project)
        .arg("--batch")
        .arg(&query)
        .output()
        .unwrap();
    assert!(find.status.success(), "{:?}", find.stderr);
    let found: Value = serde_json::from_slice(&find.stdout).unwrap();
    let parts = found["results"][0]["parts"].as_array().unwrap();
    let part = parts.iter().find(|part| part["part"] == PART).unwrap();
    assert_eq!(part["catalog"], 0);
    assert_eq!(part["metadata"]["sources"][0]["revision"], "b6a268b");

    let batch = root.path("install.json");
    fs::write(
        &batch,
        json!([{"op":"use_part","part":PART,"library_revision":1,"catalog":0}]).to_string(),
    )
    .unwrap();
    let install = Command::new(BIN)
        .arg("--catalog")
        .arg(&catalog)
        .arg("apply")
        .arg(&project)
        .arg("0")
        .arg(&batch)
        .output()
        .unwrap();
    assert!(install.status.success(), "{:?}", install.stderr);
    let board = board_at(&project);
    assert_eq!(board.library[PART][&1].key.qualified(), PART);
    assert_eq!(
        board.library[PART][&1].metadata.sources[0]
            .revision
            .as_deref(),
        Some("b6a268b")
    );
    assert_eq!(fs::read(&catalog).unwrap(), catalog_bytes);
}

#[test]
fn filtered_search_is_ranked_and_exact_catalog_matches_are_disambiguated() {
    let root = Workspace::new(None);
    let first = root.path("first.json");
    let second = root.path("second.json");
    let project = root.path("source.etch");
    let catalogs = [&*first, &*second];
    let design = engine(&project, &catalogs);
    seed(&design);
    let mut request = publish();
    request["metadata"]["manufacturer_part_number"] = json!("REF-UART-3");
    design.call("library", request.clone()).unwrap();
    request["catalog"] = json!(1);
    request["metadata"]["package"] = json!("TERMINAL-3");
    request["metadata"]["manufacturer"] = json!("Example Devices");
    request["metadata"]["supplier_sku"] = json!("STOCK-3");
    request["metadata"]["package_height_um"] = json!(3200);
    request["metadata"]["verification"] = json!("unverified");
    design.call("library", request).unwrap();
    let query = json!({"queries":["REF-UART-3"],"limit":1,"exact":true});
    let ambiguous = design.call("find", query.clone()).unwrap();
    assert_eq!(ambiguous["results"][0]["ambiguous"], true);
    assert_eq!(ambiguous["results"][0]["matching_catalogs"], json!([0, 1]));
    assert_eq!(ambiguous["results"][0]["parts"][0]["catalog"], 0);
    assert_eq!(design.call("find", query).unwrap(), ambiguous);

    let found = design
        .call(
            "find",
            json!({
                "queries":[" ref-uart-3 "],"exact":true,"limit":1,"package":"terminal-3",
                "electrical":{"signals":"UART","pitch":"2.54 mm"},"verification":"unverified",
                "pins":true,"source":true,"assets":true
            }),
        )
        .unwrap();
    let result = &found["results"][0];
    assert!(result.get("ambiguous").is_none());
    let part = &result["parts"][0];
    assert_eq!(part["catalog"], 1);
    assert_eq!(part["pins"][0]["pad"], "TX");
    assert_eq!(part["metadata"]["sources"][0]["revision"], "b6a268b");
    assert_eq!(part["model"]["status"], "none");
    let found = design
        .call(
            "find",
            json!({
                "queries":["FT232RL","UART-TEST-3"],"exact":true,"limit":5
            }),
        )
        .unwrap();
    assert_eq!(found["results"][0]["parts"][0]["part"], "FT232RL");
    assert_eq!(found["results"][1]["parts"][0]["part"], "UART-TEST-3");
    assert_eq!(found["results"][1]["parts"][1]["part"], PART);

    let project = root.path("blank.etch");
    let client = engine(&project, &catalogs);
    let mut edit = json!({"op":"use_part","part":PART,"library_revision":1});
    let error = client
        .call("apply", json!({"revision":0,"edits":[edit]}))
        .unwrap_err();
    assert!(error.to_string().contains("ambiguous catalog part"));
    assert!(!project.exists());
    edit["catalog"] = json!(1);
    client
        .call("apply", json!({"revision":0,"edits":[edit]}))
        .unwrap();
    assert_eq!(
        board_at(&project).library[PART][&1].metadata.package,
        "TERMINAL-3"
    );
    assert_eq!(
        board_at(&project).library[PART][&1]
            .metadata
            .manufacturer
            .as_deref(),
        Some("Example Devices")
    );
    assert_eq!(
        board_at(&project).library[PART][&1]
            .metadata
            .package_height_um,
        Some(3200)
    );
    edit["catalog"] = json!(0);
    let error = client
        .call("apply", json!({"revision":1,"edits":[edit]}))
        .unwrap_err();
    assert!(error.to_string().contains("project revision conflict"));
}

#[test]
fn approved_manufacturer_alias_matches_exactly_without_matching_nearby_codes() {
    let root = Workspace::new(None);
    let catalog = root.path("manufacturer-alias.json");
    let project = root.path("manufacturer-alias.etch");
    let design = engine(&project, &[&catalog]);
    seed(&design);
    let mut request = publish();
    request["metadata"]["manufacturer_part_number"] = json!("ORDER-731A");
    request["metadata"]["manufacturer_aliases"] = json!(["ACME-X9"]);
    design.call("library", request).unwrap();

    let approved = design
        .call("find", json!({"queries":["acme x9"],"exact":true}))
        .unwrap();
    assert_eq!(approved["results"][0]["parts"][0]["part"], PART);
    let near_match = design
        .call("find", json!({"queries":["ACME-X90"],"exact":true}))
        .unwrap();
    assert!(
        near_match["results"][0]["parts"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let saved = Catalog::open(&catalog).unwrap();
    let part = saved
        .parts()
        .iter()
        .find(|part| part.key.qualified() == PART)
        .unwrap();
    assert!(part.matches_manufacturer_part_number("acme-x9"));
    assert!(!part.matches_manufacturer_part_number("acme-x90"));
}

#[test]
fn catalog_ratings_round_trip_units_and_tolerance_without_conversion() {
    let root = Workspace::new(None);
    let catalog = root.path("ratings.json");
    let project = root.path("ratings.etch");
    let design = engine(&project, &[&catalog]);
    seed(&design);
    let mut request = publish();
    request["metadata"]["ratings"] = json!({
        "resistance":{"value":1000,"unit":"ohm","tolerance_ppm":10000},
        "voltage":{"value":16,"unit":"V"}
    });
    design.call("library", request).unwrap();

    let saved = Catalog::open(&catalog).unwrap();
    let part = saved
        .parts()
        .iter()
        .find(|part| part.key.qualified() == PART)
        .unwrap();
    assert_eq!(part.metadata.ratings["resistance"].value, 1000);
    assert_eq!(part.metadata.ratings["resistance"].unit, "ohm");
    assert_eq!(
        part.metadata.ratings["resistance"].tolerance_ppm,
        Some(10000)
    );
    assert_eq!(part.metadata.ratings["voltage"].value, 16);
    assert_eq!(part.metadata.ratings["voltage"].unit, "V");
    assert_eq!(part.metadata.ratings["voltage"].tolerance_ppm, None);
}

#[test]
fn candidate_search_filters_minimum_rating_and_package_from_offline_metadata() {
    let root = Workspace::new(None);
    let catalog = root.path("rating-search.json");
    let project = root.path("rating-search.etch");
    let design = engine(&project, &[&catalog]);
    seed(&design);
    let mut high = publish();
    high["metadata"]["package"] = json!("SOT-23");
    high["metadata"]["ratings"] = json!({"voltage":{"value":16,"unit":"V"}});
    design.call("library", high.clone()).unwrap();

    let mut low = high;
    low["key"]["part"] = json!("UART-LOWV-3");
    low["metadata"]["ratings"]["voltage"]["value"] = json!(5);
    design.call("library", low).unwrap();
    let found = design
        .call(
            "find",
            json!({"queries":["UART"],"package":"SOT-23","minimum_ratings":{"voltage":{"value":12,"unit":"V"}}}),
        )
        .unwrap();
    let parts = found["results"][0]["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0]["part"], PART);
}

#[test]
fn qualification_search_distinguishes_missing_drawing_from_pin_failure() {
    let root = Workspace::new(None);
    let catalog = root.path("qualification-findings.json");
    let project = root.path("qualification-findings.etch");
    let design = engine(&project, &[&catalog]);
    seed(&design);
    let mut request = publish();
    request["metadata"]["verification"] = json!("unverified");
    request["metadata"]["sources"] = json!([]);
    request["metadata"]["replacements"] = json!([{
        "key":{"namespace":"etchline-ref","part":"UART-ALT-3","revision":1},
        "reason":"captured qualification fixture","package_compatible":true,"pin_compatible":false
    }]);
    design.call("library", request).unwrap();
    let found = design
        .call(
            "find",
            json!({"queries":["UART-TEST-3"],"exact":true,"source":true}),
        )
        .unwrap();
    let part = found["results"][0]["parts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|part| part["part"] == PART)
        .unwrap();
    let findings = &part["qualification_findings"];
    assert_eq!(findings[0]["code"], "missing_drawing");
    assert_eq!(findings[0]["status"], "missing_evidence");
    assert_eq!(findings[1]["code"], "pin_incompatibility");
    assert_eq!(findings[1]["status"], "failed_rule");
    assert!(findings[0]["action"].as_str().unwrap().contains("drawing"));
    assert!(
        findings[1]["action"]
            .as_str()
            .unwrap()
            .contains("pin remap")
    );
}

#[test]
fn library_pack_preserves_substitution_recommendations_for_offline_search() {
    let root = Workspace::new(None);
    let source_catalog = root.path("substitutions-source.json");
    let destination_catalog = root.path("substitutions-offline.json");
    let source_project = root.path("substitutions-source.etch");
    let offline_project = root.path("substitutions-offline.etch");
    let pack = root.path("substitutions.zip");
    let source = engine(&source_project, &[&source_catalog]);
    seed(&source);
    let mut request = publish();
    request["metadata"]["replacements"] = json!([{
        "key":{"namespace":"etchline-ref","part":"UART-ALT-3","revision":1},
        "reason":"same package and signal order","package_compatible":true,"pin_compatible":true,
        "electrical_differences":["voltage range differs"]
    }]);
    source.call("library", request).unwrap();
    source.call("library", export_pack(0, &pack)).unwrap();

    let offline = engine(&offline_project, &[&destination_catalog]);
    offline
        .call(
            "library",
            json!({"action":"import_pack","catalog":0,"path":pack}),
        )
        .unwrap();
    let found = offline
        .call(
            "find",
            json!({"queries":["UART-TEST-3"],"exact":true,"source":true}),
        )
        .unwrap();
    let part = found["results"][0]["parts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|part| part["part"] == PART)
        .unwrap();
    assert_eq!(
        part["metadata"]["replacements"][0]["reason"],
        "same package and signal order"
    );
    assert_eq!(
        part["metadata"]["replacements"][0]["key"]["part"],
        "UART-ALT-3"
    );
    assert_eq!(
        part["metadata"]["replacements"][0]["electrical_differences"],
        json!(["voltage range differs"])
    );
}

#[test]
fn inventory_comparison_classifies_added_retired_substituted_and_modified_revisions() {
    let root = Workspace::new(None);
    let source_path = root.path("inventory-source.json");
    let project = root.path("inventory-source.etch");
    let design = engine(&project, &[&source_path]);
    seed(&design);
    design.call("library", publish()).unwrap();
    let source = Catalog::open(&source_path).unwrap();
    let empty = Catalog::default();
    let added = empty.compare_inventory(&source);
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].status, etchline::library::InventoryStatus::Added);
    let retired = source.compare_inventory(&empty);
    assert_eq!(
        retired[0].status,
        etchline::library::InventoryStatus::Retired
    );

    let mut modified_snapshot = json_at(&source_path);
    modified_snapshot["catalog"]["parts"][0]["metadata"]["supplier_sku"] = json!("SKU-NEW");
    let modified_path = root.path("inventory-modified.json");
    fs::write(
        &modified_path,
        serde_json::to_vec(&modified_snapshot).unwrap(),
    )
    .unwrap();
    let modified = Catalog::open(&modified_path).unwrap();
    assert_eq!(
        source.compare_inventory(&modified)[0].status,
        etchline::library::InventoryStatus::Modified
    );

    let mut substituted_snapshot = json_at(&source_path);
    substituted_snapshot["catalog"]["parts"][0]["metadata"]["replacements"] = json!([{
        "key":{"namespace":"etchline-ref","part":"UART-ALT-3","revision":1},
        "reason":"qualified alternate","package_compatible":true,"pin_compatible":true
    }]);
    let substituted_path = root.path("inventory-substituted.json");
    fs::write(
        &substituted_path,
        serde_json::to_vec(&substituted_snapshot).unwrap(),
    )
    .unwrap();
    let substituted = Catalog::open(&substituted_path).unwrap();
    assert_eq!(
        source.compare_inventory(&substituted)[0].status,
        etchline::library::InventoryStatus::Substituted
    );
}

#[test]
fn unpublishing_blocks_new_placement_and_preserves_qualification_evidence() {
    let root = Workspace::new(None);
    let catalog = root.path("unpublish.json");
    let project = root.path("unpublish-source.etch");
    let source = engine(&project, &[&catalog]);
    seed(&source);
    let mut request = publish();
    request["metadata"]["qualification"] = json!({
        "drawing":{"document":"drawings/uart-rev-d.pdf","revision":"D"},
        "footprint_revision":1,"reviewer":"fixture-review"
    });
    source.call("library", request).unwrap();
    assert_eq!(
        source
            .call(
                "library",
                json!({"action":"unpublish","catalog":0,"key":publish()["key"]})
            )
            .unwrap()["unpublished"],
        true
    );
    let retired = Catalog::open(&catalog).unwrap();
    let part = retired
        .parts()
        .iter()
        .find(|part| part.key.qualified() == PART)
        .unwrap();
    assert_eq!(
        part.metadata.lifecycle,
        etchline::library::Lifecycle::Obsolete
    );
    assert_eq!(part.metadata.sources[0].document, "fixtures/usb-uart.json");
    assert_eq!(
        part.metadata
            .qualification
            .as_ref()
            .unwrap()
            .drawing
            .revision
            .as_deref(),
        Some("D")
    );

    let new_project = root.path("unpublish-new-placement.etch");
    let consumer = engine(&new_project, &[&catalog]);
    let error = consumer
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[20,20]},
                {"op":"use_part","part":PART,"library_revision":1,"catalog":0}
            ]}),
        )
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("no longer available for new placement")
    );
    assert!(!new_project.exists());
}

#[test]
fn malformed_packs_leave_existing_catalog_untouched() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    let source = engine(&root.path("board.etch"), &[&catalog]);
    seed(&source);
    let mut request = publish();
    request["model"] =
        json!(Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/library/uart-wire-model.json"));
    source.call("library", request).unwrap();
    let pack = root.path("valid.zip");
    source.call("library", export_pack(0, &pack)).unwrap();
    let snapshot = fs::read(&catalog).unwrap();
    let files = pack_files(&pack);
    let member = "parts/0000.json";
    let model = files
        .keys()
        .find(|file| file.starts_with("models/"))
        .unwrap();
    let bad = root.path("invalid.zip");
    let reject = |expected: &str| {
        for preview in [false, true] {
            let error = source
                .call(
                    "library",
                    json!({"action":"import_pack","catalog":0,"path":bad,"preview":preview}),
                )
                .unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
            assert_eq!(fs::read(&catalog).unwrap(), snapshot);
        }
    };
    let write_zip = |modified: BTreeMap<String, Vec<u8>>| {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(File::create(&bad).unwrap());
        for (name, data) in modified {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(&data).unwrap();
        }
        zip.finish().unwrap();
    };
    let mut modified = files.clone();
    modified.get_mut(member).unwrap()[0] = b' ';
    write_zip(modified);
    reject("SHA-256 mismatch");
    let mut modified = files.clone();
    modified.remove(model);
    write_zip(modified);
    reject("missing or unexpected members");
    let mut modified = files.clone();
    let escaped = modified.remove(member).unwrap();
    modified.insert("../outside.json".into(), escaped);
    write_zip(modified);
    reject("pack member parts/0000.json");
    assert!(!root.path("outside.json").exists());
    let mut modified = files.clone();
    let mut manifest: Value = serde_json::from_slice(&modified["manifest.json"]).unwrap();
    manifest["parts"][0]["key"]["revision"] = json!(99);
    modified.insert(
        "manifest.json".into(),
        serde_json::to_vec(&manifest).unwrap(),
    );
    write_zip(modified);
    reject("part identity differs from manifest");

    let mut bytes = fs::read(&pack).unwrap();
    let offset = {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
        usize::try_from(archive.by_name(member).unwrap().header_start()).unwrap() + 30
    };
    assert_eq!(&bytes[offset..offset + member.len()], member.as_bytes());
    bytes[offset..offset + member.len()].copy_from_slice(b"../outside.json");
    fs::write(&bad, &bytes).unwrap();
    reject("invalid local ZIP member");
}

#[test]
fn project_and_artifact_paths_cannot_overwrite_configured_catalogs() {
    let root = Workspace::new(None);
    let project = root.path("board.etch");
    let catalog = root.path("board-r1.glb");
    let design = Engine::new(&project, Some(root.root.clone()))
        .with_catalogs(vec![catalog.clone()])
        .unwrap();
    seed(&design);
    design.call("library", publish()).unwrap();
    let snapshot = fs::read(&catalog).unwrap();
    let error = design.call("export", json!({"format":"glb"})).unwrap_err();
    assert!(error.to_string().contains("overlaps a catalog"));
    let error = design
        .call("library", export_pack(0, &root.path("board-r1.glb.lock")))
        .unwrap_err();
    assert!(error.to_string().contains("overlaps a catalog"));
    assert_eq!(fs::read(&catalog).unwrap(), snapshot);
    let pending = root.path("board.etch.pending");
    assert!(
        Engine::new(&project, None)
            .with_catalogs(vec![pending])
            .is_err()
    );
}

#[test]
fn mixed_pad_stack_round_trips_through_an_offline_pack_and_routes() {
    let root = Workspace::new(None);
    let original = root.path("original.etch");
    let replay = root.path("replay.etch");
    let source = root.path("source.json");
    let target = root.path("target.json");
    let pack = root.path("stack.zip");
    let publisher = engine(&original, &[&source]);
    publisher
        .call(
            "import",
            json!({"revision":0, "format":"kicad",
        "path":"fixtures/imports/broader-connector.kicad_mod"}),
        )
        .unwrap();
    let layers = json!({"op":"set_copper_layers","inner":["wide","bare"]});
    let mut place = json!({"op":"place","id":"J","part":"BROADER-CONNECTOR","library_revision":1,
        "at":[8,13],"rotation":90,"side":"bottom"});
    publisher
        .call("apply", json!({"revision":1,"edits":[layers,place]}))
        .unwrap();
    let pad = &board_at(&original).components["J"].pads["1"];
    let anchor = pad.a.map(|v| f64::from(v) / 1000.0);
    publisher.call("apply", json!({"revision":2,"edits":[
        {"op":"set_pad_stack","pad":"J.1","overrides":[
            {"layer":"wide","land":{"mode":"replace","geometry":{"a":anchor,"b":anchor,"diameter":4.8}}},
            {"layer":"bare","land":{"mode":"suppress"}}
        ]}
    ]})).unwrap();
    let key = json!({"namespace":"verify","part":"BROADER-CONNECTOR","revision":1});
    publisher
        .call(
            "library",
            json!({"action":"publish","catalog":0,"revision":3,"component":"J",
        "key":key}),
        )
        .unwrap();
    publisher
        .call(
            "library",
            json!({"action":"export_pack","catalog":0,"path":pack,"parts":[key]}),
        )
        .unwrap();

    let offline = engine(&replay, &[&target]);
    offline
        .call(
            "library",
            json!({"action":"import_pack","catalog":0,"path":pack}),
        )
        .unwrap();
    assert_eq!(json_at(&target)["version"], 2);
    place["part"] = json!("verify:BROADER-CONNECTOR");
    offline.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[30,24]},
        layers,
        {"op":"use_part","part":"verify:BROADER-CONNECTOR","library_revision":1,"catalog":0},
        place,
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[22,12],"rotation":0,"side":"bottom"},
        {"op":"connect","net":"SIG","pads":["J.1","R1.1"]}
    ]})).unwrap();
    assert_eq!(
        board_at(&replay).components["J"].pads,
        board_at(&original).components["J"].pads
    );
    assert_eq!(json_at(&replay)["format"], 9);
    let routed = offline
        .call("apply", json!({"revision":1,"route":"route SIG"}))
        .unwrap();
    assert_eq!(routed["unresolved"], json!([]), "{routed}");
    assert_eq!(
        board_at(&replay).components["J"].pads,
        board_at(&original).components["J"].pads
    );
    assert!(!board_at(&replay).tracks.is_empty());
}

fn uart_revision(
    root: &Workspace,
    catalog: &Path,
    revision: u32,
    edits: Vec<Value>,
    model: Option<&Path>,
) {
    let project = root.path(&format!("uart-{revision}.etch"));
    let design = engine(&project, &[catalog]);
    design
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let mut request = publish();
    request["key"]["revision"] = json!(revision);
    if let Some(model) = model {
        request["model"] = json!(model);
    }
    design.call("library", request).unwrap();
}

fn compare_uart(design: &Engine, from: u32, to: u32) -> etchline::model::Result<Value> {
    let mut before = publish()["key"].clone();
    before["revision"] = json!(from);
    let mut after = before.clone();
    after["revision"] = json!(to);
    design.call(
        "library",
        json!({"action":"compare","catalog":0,"from":before,"to":after}),
    )
}

fn uart_symbol() -> Value {
    json!({"op":"define_symbol","id":"J2","name":"UART test",
    "pins":[
        {"number":"TX","label":"TX","pad":"TX","at":[-48,0],"kind":"passive"},
        {"number":"RX","label":"RX","pad":"RX","at":[-48,24],"kind":"passive"},
        {"number":"GND","label":"GND","pad":"GND","at":[-48,48],"kind":"passive"}
    ]})
}

#[test]
fn catalog_comparison_distinguishes_pin_moves_from_electrical_changes() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    let mut edits = fixture();
    edits.push(uart_symbol());
    uart_revision(&root, &catalog, 1, edits.clone(), None);
    let symbol = edits.last_mut().unwrap();
    symbol["pins"][0]["at"] = json!([-48, -8]);
    symbol["pins"][1]["kind"] = json!("input");
    uart_revision(&root, &catalog, 2, edits, None);

    let design = engine(&root.path("unused.etch"), &[&catalog]);
    let diff = compare_uart(&design, 1, 2).unwrap();
    let pins = diff["pins"].as_array().unwrap();
    assert_eq!(pins.len(), 2);
    assert_eq!(pins[0]["number"], "RX");
    assert_eq!(pins[0]["electrical_changed"], true);
    assert_eq!(pins[0]["position_changed"], false);
    assert_eq!(pins[1]["number"], "TX");
    assert_eq!(pins[1]["electrical_changed"], false);
    assert_eq!(pins[1]["position_changed"], true);
    assert!(
        compare_uart(&design, 1, 3)
            .unwrap_err()
            .to_string()
            .contains("@3")
    );
}

#[test]
fn catalog_comparison_lists_moved_copper_and_changed_drills() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    let mut edits = fixture();
    edits[1]["pads"]["TX"]
        .as_object_mut()
        .unwrap()
        .remove("drill");
    uart_revision(&root, &catalog, 1, edits.clone(), None);
    edits[1]["pads"]["TX"]["drill"] = json!(0.9);
    edits[1]["pads"]["RX"]["at"] = json!([0, 2.4]);
    edits[1]["pads"]["RX"]["diameter"] = json!(1.5);
    uart_revision(&root, &catalog, 2, edits, None);
    let diff = compare_uart(&engine(&root.path("unused.etch"), &[&catalog]), 1, 2).unwrap();
    assert_eq!(diff["pads"].as_array().unwrap().len(), 2);
    assert_eq!(diff["pads"][0]["name"], "RX");
    assert_eq!(diff["pads"][0]["fields"], json!(["position", "copper"]));
    assert_eq!(diff["pads"][0]["after"]["a"], json!([0, 2400]));
    assert_eq!(diff["pads"][1]["name"], "TX");
    assert_eq!(diff["pads"][1]["fields"], json!(["drill"]));
    assert_eq!(diff["pads"][1]["before"]["drill"], Value::Null);
    assert_eq!(diff["pads"][1]["after"]["drill"], 900);
}

#[test]
fn catalog_comparison_reports_pin_swaps_with_equal_pin_counts() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    let mut edits = fixture();
    edits.push(uart_symbol());
    uart_revision(&root, &catalog, 1, edits.clone(), None);
    let symbol = edits.last_mut().unwrap();
    symbol["pins"][0]["pad"] = json!("RX");
    symbol["pins"][1]["pad"] = json!("TX");
    uart_revision(&root, &catalog, 2, edits, None);
    let design = engine(&root.path("unused.etch"), &[&catalog]);
    let diff = compare_uart(&design, 1, 2).unwrap();
    assert_eq!(diff["pads"], json!([]));
    assert_eq!(diff["pin_mapping_permutations"], json!([["RX", "TX"]]));
    assert_eq!(diff["pins"][0]["mapping_changed"], true);
    assert_eq!(diff["pins"][1]["mapping_changed"], true);
    assert_eq!(
        compare_uart(&design, 2, 2).unwrap()["pin_mapping_permutations"],
        json!([])
    );
}

#[test]
fn catalog_comparison_uses_model_bytes_instead_of_source_paths() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    let model = root.path("original.json");
    let copy = root.path("renamed.json");
    let bytes = include_bytes!("../fixtures/library/uart-wire-model.json");
    fs::write(&model, bytes).unwrap();
    fs::write(&copy, bytes).unwrap();
    uart_revision(&root, &catalog, 1, fixture(), Some(&model));
    uart_revision(&root, &catalog, 2, fixture(), Some(&copy));
    let mut formatted = bytes.to_vec();
    formatted.extend(b"\n");
    fs::write(&copy, formatted).unwrap();
    uart_revision(&root, &catalog, 3, fixture(), Some(&copy));

    let design = engine(&root.path("unused.etch"), &[&catalog]);
    assert!(compare_uart(&design, 1, 2).unwrap()["model"].is_null());
    let change = compare_uart(&design, 2, 3).unwrap()["model"].clone();
    assert_ne!(change["before"]["sha256"], change["after"]["sha256"]);
    assert_eq!(change["before"]["bytes"], bytes.len());
    assert_eq!(change["after"]["bytes"], bytes.len() + 1);
}

#[test]
fn catalog_comparison_classifies_metadata_separately_from_electrical_and_physical_changes() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    let mut edits = fixture();
    edits.push(uart_symbol());
    uart_revision(&root, &catalog, 1, edits.clone(), None);
    edits[1]["description"] = json!("Three soldered UART test wires, verified drawing");
    uart_revision(&root, &catalog, 2, edits.clone(), None);
    edits[1]["pads"]["TX"]["at"] = json!([0, 0.1]);
    uart_revision(&root, &catalog, 3, edits.clone(), None);
    let symbol = edits.last_mut().unwrap();
    symbol["pins"][0]["pad"] = json!("RX");
    symbol["pins"][1]["pad"] = json!("TX");
    uart_revision(&root, &catalog, 4, edits, None);

    let design = engine(&root.path("unused.etch"), &[&catalog]);
    for (revision, expected) in [
        (1, "identical"),
        (2, "metadata_only"),
        (3, "footprint_review_required"),
        (4, "pin_migration_required"),
    ] {
        assert_eq!(
            compare_uart(&design, 1, revision).unwrap()["compatibility"],
            expected
        );
    }
}

#[test]
fn exact_consumer_lookup_includes_unplaced_and_schematic_only_symbols_offline() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    uart_revision(&root, &catalog, 1, fixture(), None);
    uart_revision(&root, &catalog, 2, fixture(), None);
    let path = root.path("design.etch");
    let design = engine(&path, &[&catalog]);
    design.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[38,27]},
        {"op":"use_part","part":PART,"library_revision":1},
        {"op":"use_part","part":PART,"library_revision":2},
        {"op":"place","id":"A1","part":PART,"library_revision":1,"at":[5,8],"side":"top","rotation":0},
        {"op":"add_component","id":"B1","part":PART,"library_revision":1},
        {"op":"add_component","id":"B2","part":PART,"library_revision":2},
        {"op":"define_sheet_template","id":"UART","name":"UART channel"},
        {"op":"set_sheet_template_symbols","id":"UART","symbols":[{"local_ref":"J1","part":PART,"library_revision":1}]},
        {"op":"instantiate_sheet_template","path":"root/U","template":"UART"}
    ]})).unwrap();
    let offline = engine(&path, &[]);
    let found = offline
        .call(
            "library",
            json!({"action":"consumers","key":publish()["key"]}),
        )
        .unwrap();
    assert_eq!(
        found["consumers"],
        json!([
            {"reference":"A1","state":"placed"},
            {"reference":"B1","state":"unplaced"},
            {"reference":"J1","state":"schematic_only","template_path":"root/U","local_ref":"J1"}
        ])
    );
}

#[test]
fn part_upgrade_preview_reports_displaced_pads_and_locked_tracks_without_writing() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    let mut edits = fixture();
    uart_revision(&root, &catalog, 1, edits.clone(), None);
    edits[1]["pads"]["TX"]["at"] = json!([0, 0.25]);
    uart_revision(&root, &catalog, 2, edits, None);
    let path = root.path("design.etch");
    let design = engine(&path, &[&catalog]);
    design.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[38,27]},
        {"op":"use_part","part":PART,"library_revision":1},
        {"op":"place","id":"J2","part":PART,"library_revision":1,"at":[5,8],"side":"top","rotation":0},
        {"op":"connect","net":"TXD","pads":["J2.TX"]},
        {"op":"track","id":"tx","net":"TXD","side":"top","from":[5,8],"to":[9,8],"width":0.25},
        {"op":"lock_copper","objects":["track/tx"]}
    ]})).unwrap();
    let before = fs::read(&path).unwrap();
    let mut target = publish()["key"].clone();
    target["revision"] = json!(2);
    let report = design
        .call(
            "library",
            json!({"action":"preview_upgrade","reference":"J2","target":target}),
        )
        .unwrap();
    assert_eq!(
        report["upgrade"]["pad_movements"],
        json!([
            {"pad":"TX","before_um":[5000,8000],"after_um":[5000,8250],
                "copper":[{"object":"track/tx","net":"TXD","locked":true}]}
        ])
    );
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn pin_migration_preview_requires_a_complete_one_to_one_explicit_map() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    let mut edits = fixture();
    edits.push(uart_symbol());
    uart_revision(&root, &catalog, 1, edits.clone(), None);
    let symbol = edits.last_mut().unwrap();
    symbol["pins"][0]["pad"] = json!("RX");
    symbol["pins"][1]["pad"] = json!("TX");
    uart_revision(&root, &catalog, 2, edits, None);
    let design = engine(&root.path("design.etch"), &[&catalog]);
    design
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"use_part","part":PART,"library_revision":1},
                {"op":"add_component","id":"J2","part":PART,"library_revision":1}
            ]}),
        )
        .unwrap();
    let mut target = publish()["key"].clone();
    target["revision"] = json!(2);
    let mut request = json!({"action":"preview_upgrade","reference":"J2","target":target});
    assert_eq!(
        design.call("library", request.clone()).unwrap()["upgrade"]["pin_map_required"],
        true
    );
    request["pin_map"] =
        json!([{"from":"TX","to":"TX"},{"from":"RX","to":"TX"},{"from":"GND","to":"GND"}]);
    assert!(
        design
            .call("library", request.clone())
            .unwrap_err()
            .to_string()
            .contains("multiple source")
    );
    request["pin_map"][1]["to"] = json!("RX");
    let upgrade = design.call("library", request.clone()).unwrap()["upgrade"].clone();
    assert_eq!(upgrade["pad_map"], json!({"TX":"RX","RX":"TX","GND":"GND"}));
    request["pin_map"].as_array_mut().unwrap().pop();
    assert!(
        design
            .call("library", request)
            .unwrap_err()
            .to_string()
            .contains("missing explicit migration")
    );
}

#[test]
fn metadata_upgrade_preserves_board_geometry_copper_and_prior_revision() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    let mut edits = fixture();
    uart_revision(&root, &catalog, 1, edits.clone(), None);
    edits[1]["description"] = json!("Reviewed UART footprint");
    uart_revision(&root, &catalog, 2, edits, None);
    let path = root.path("design.etch");
    let design = engine(&path, &[&catalog]);
    design.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[38,27]},
        {"op":"use_part","part":PART,"library_revision":1},
        {"op":"place","id":"J2","part":PART,"library_revision":1,"at":[5,8],"side":"top","rotation":90},
        {"op":"add_component","id":"J3","part":PART,"library_revision":1},
        {"op":"connect","net":"TXD","pads":["J2.TX","J3.TX"]},
        {"op":"track","id":"tx","net":"TXD","side":"top","from":[5,8],"to":[9,8],"width":0.25},
        {"op":"lock_copper","objects":["track/tx"]}
    ]})).unwrap();
    let mut before = board_at(&path);
    let from = publish()["key"].clone();
    let mut target = from.clone();
    target["revision"] = json!(2);
    design
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"upgrade_part","reference":"J2","from":from,"target":target},
                {"op":"upgrade_part","reference":"J3","from":from,"target":target}
            ]}),
        )
        .unwrap();
    let mut after = board_at(&path);
    assert_eq!(after.components["J2"].library_revision, 2);
    assert_eq!(after.unplaced["J3"].library_revision, 2);
    assert!(after.library[PART].contains_key(&1));
    after.library = before.library.clone();
    before.components.get_mut("J2").unwrap().library_revision = 2;
    before.unplaced.get_mut("J3").unwrap().library_revision = 2;
    assert_eq!(
        serde_json::to_value(before).unwrap(),
        serde_json::to_value(after).unwrap()
    );
}

#[test]
fn footprint_upgrade_refuses_locked_copper_then_redraws_the_placed_part_atomically() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    let mut edits = fixture();
    uart_revision(&root, &catalog, 1, edits.clone(), None);
    edits[1]["pads"]["TX"]["at"] = json!([0, 0.25]);
    uart_revision(&root, &catalog, 2, edits, None);
    let path = root.path("design.etch");
    let design = engine(&path, &[&catalog]);
    design.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[38,27]},
        {"op":"use_part","part":PART,"library_revision":1},
        {"op":"place","id":"J2","part":PART,"library_revision":1,"at":[5,8],"side":"top","rotation":0},
        {"op":"connect","net":"TXD","pads":["J2.TX"]},
        {"op":"track","id":"tx","net":"TXD","side":"top","from":[5,8],"to":[9,8],"width":0.25},
        {"op":"lock_copper","objects":["track/tx"]}
    ]})).unwrap();
    let from = publish()["key"].clone();
    let mut target = from.clone();
    target["revision"] = json!(2);
    let upgrade = json!({"op":"upgrade_part","reference":"J2","from":from,"target":target});
    let before = fs::read(&path).unwrap();
    let err = design
        .call("apply", json!({"revision":1,"edits":[upgrade]}))
        .unwrap_err();
    assert!(err.to_string().contains("locked copper track/tx"), "{err}");
    assert_eq!(before, fs::read(&path).unwrap());
    design
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"unlock_copper","objects":["track/tx"]},
                {"op":"delete_copper","id":"track/tx"},upgrade
            ]}),
        )
        .unwrap();
    let board = board_at(&path);
    assert_eq!(board.components["J2"].library_revision, 2);
    assert_eq!(board.components["J2"].at, [5000, 8000]);
    assert_eq!(board.components["J2"].pads["TX"].a, [5000, 8250]);
    assert_eq!(board.nets["TXD"].iter().next().unwrap(), "J2.TX");
}

#[test]
fn batch_upgrade_rolls_back_earlier_parts_if_the_last_reference_is_locked() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    let mut edits = fixture();
    uart_revision(&root, &catalog, 1, edits.clone(), None);
    edits[1]["description"] = json!("Revised description");
    uart_revision(&root, &catalog, 2, edits, None);
    let path = root.path("design.etch");
    let design = engine(&path, &[&catalog]);
    design.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[38,27]},
        {"op":"use_part","part":PART,"library_revision":1},
        {"op":"place","id":"J2","part":PART,"library_revision":1,"at":[5,8],"side":"top","rotation":0},
        {"op":"place","id":"J3","part":PART,"library_revision":1,"at":[10,8],"side":"top","rotation":0},
        {"op":"set_component_lock","id":"J3","locked":true}
    ]})).unwrap();
    let from = publish()["key"].clone();
    let mut target = from.clone();
    target["revision"] = json!(2);
    let batch = json!({"op":"upgrade_parts","upgrades":[
        {"reference":"J2","from":from,"target":target},
        {"reference":"J3","from":from,"target":target}
    ]});
    let before = fs::read(&path).unwrap();
    let err = design
        .call("apply", json!({"revision":1,"edits":[batch]}))
        .unwrap_err();
    assert!(err.to_string().contains("unlock component J3"), "{err}");
    assert_eq!(before, fs::read(&path).unwrap());
    design
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"set_component_lock","id":"J3","locked":false},batch
            ]}),
        )
        .unwrap();
    let board = board_at(&path);
    for reference in ["J2", "J3"] {
        assert_eq!(board.components[reference].library_revision, 2);
    }
}

#[test]
fn project_dependency_manifest_pins_sorted_revisions_and_model_content() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/library/uart-wire-model.json");
    uart_revision(&root, &catalog, 1, fixture(), Some(&model));
    uart_revision(&root, &catalog, 2, fixture(), None);
    uart_revision(&root, &catalog, 3, fixture(), None);
    let path = root.path("design.etch");
    let design = engine(&path, &[&catalog]);
    design
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"use_part","part":PART,"library_revision":2},
                {"op":"use_part","part":PART,"library_revision":3},
                {"op":"use_part","part":PART,"library_revision":1},
                {"op":"add_component","id":"J2","part":PART,"library_revision":2},
                {"op":"add_component","id":"J1","part":PART,"library_revision":1}
            ]}),
        )
        .unwrap();
    let offline = engine(&path, &[]);
    let destination = root.path("dependencies.json");
    let reply = offline
        .call(
            "library",
            json!({"action":"dependency_manifest","path":destination}),
        )
        .unwrap();
    let saved = json_at(&destination);
    assert_eq!(reply["manifest"], saved);
    let parts = saved["dependencies"].as_array().unwrap();
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0]["key"]["revision"], 1);
    assert_eq!(parts[1]["key"]["revision"], 2);
    assert_eq!(parts[0]["part_sha256"].as_str().unwrap().len(), 64);
    assert_eq!(parts[0]["model_sha256"].as_str().unwrap().len(), 64);
    assert!(parts[1]["model_sha256"].is_null());
}

#[test]
fn offline_dependency_audit_detects_exact_revision_and_model_drift() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/library/uart-wire-model.json");
    uart_revision(&root, &catalog, 1, fixture(), Some(&model));
    uart_revision(&root, &catalog, 2, fixture(), None);
    let path = root.path("design.etch");
    let design = engine(&path, &[&catalog]);
    design
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"use_part","part":PART,"library_revision":1},
                {"op":"use_part","part":PART,"library_revision":2},
                {"op":"add_component","id":"J1","part":PART,"library_revision":1},
                {"op":"add_component","id":"J2","part":PART,"library_revision":2}
            ]}),
        )
        .unwrap();
    let request = json!({"action":"audit_dependencies","catalog":0});
    let clean = design.call("library", request.clone()).unwrap();
    assert_eq!(clean["dependencies"][0]["part"], "match");
    assert_eq!(clean["dependencies"][0]["model"], "match");
    let mut altered = json_at(&catalog);
    let parts = altered["catalog"]["parts"].as_array_mut().unwrap();
    parts.pop();
    parts[0]["metadata"]["package"] = json!("Different package metadata");
    let models = altered["catalog"]["models"].as_object_mut().unwrap();
    *models.values_mut().next().unwrap() = json!("altered asset bytes");
    let bytes = serde_json::to_vec(&altered).unwrap();
    fs::write(&catalog, &bytes).unwrap();
    let audit = design.call("library", request).unwrap();
    assert_eq!(audit["dependencies"][0]["part"], "digest_mismatch");
    assert_eq!(audit["dependencies"][0]["model"], "digest_mismatch");
    assert_eq!(audit["dependencies"][1]["part"], "missing");
    assert_eq!(fs::read(&catalog).unwrap(), bytes);
}

#[test]
fn project_dependency_pack_excludes_unused_catalog_revisions() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/library/uart-wire-model.json");
    for revision in 1..=3 {
        uart_revision(&root, &catalog, revision, fixture(), Some(&model));
    }
    let path = root.path("design.etch");
    let design = engine(&path, &[&catalog]);
    design
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"use_part","part":PART,"library_revision":1},
                {"op":"use_part","part":PART,"library_revision":3},
                {"op":"add_component","id":"J1","part":PART,"library_revision":1},
                {"op":"add_component","id":"J2","part":PART,"library_revision":3}
            ]}),
        )
        .unwrap();
    let pack = root.path("deps.zip");
    let mut request = json!({"action":"export_project_pack","path":pack,"preview":true});
    assert_eq!(design.call("library", request.clone()).unwrap()["count"], 2);
    assert!(!pack.exists());
    request["preview"] = json!(false);
    let offline = engine(&path, &[]);
    assert!(
        offline
            .call("library", request.clone())
            .unwrap_err()
            .to_string()
            .contains("no matching model")
    );
    assert!(!pack.exists());
    design.call("library", request).unwrap();
    let packed = Catalog::read_pack(&pack).unwrap();
    assert_eq!(
        packed
            .parts()
            .iter()
            .map(|part| part.key.revision)
            .collect::<Vec<_>>(),
        [1, 3]
    );
    let zip = zip::ZipArchive::new(File::open(pack).unwrap()).unwrap();
    assert_eq!(
        zip.file_names()
            .filter(|name| name.starts_with("models/"))
            .count(),
        1
    );
}

#[test]
fn pack_conflict_preview_reports_all_existing_revision_collisions() {
    let root = Workspace::new(None);
    let source = root.path("source.json");
    let target = root.path("target.json");
    for revision in 1..=2 {
        uart_revision(&root, &source, revision, fixture(), None);
        let mut changed = fixture();
        changed[1]["description"] = json!("Different published bytes");
        let target_project = root.path(&format!("other-{revision}.etch"));
        let design = engine(&target_project, &[&target]);
        design
            .call("apply", json!({"revision":0,"edits":changed}))
            .unwrap();
        let mut request = publish();
        request["key"]["revision"] = json!(revision);
        design.call("library", request).unwrap();
    }
    let pack = root.path("source.zip");
    let first = publish()["key"].clone();
    let mut second = first.clone();
    second["revision"] = json!(2);
    Catalog::open(&source)
        .unwrap()
        .export_pack(
            &[
                serde_json::from_value(first.clone()).unwrap(),
                serde_json::from_value(second.clone()).unwrap(),
            ],
            &pack,
            false,
        )
        .unwrap();
    let before = fs::read(&target).unwrap();
    let design = engine(&root.path("unused.etch"), &[&target]);
    let result = design
        .call(
            "library",
            json!({"action":"import_pack","catalog":0,"path":pack,"preview":true}),
        )
        .unwrap();
    assert_eq!(result["plan"]["part_conflicts"], json!([first, second]));
    assert_eq!(result["added"], 0);
    assert_eq!(fs::read(&target).unwrap(), before);
}

#[test]
fn pack_v6_deduplicates_identical_land_geometry_and_restores_exact_parts() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    uart_revision(&root, &catalog, 1, fixture(), None);
    let mut changed = fixture();
    changed[1]["description"] = json!("Document correction");
    uart_revision(&root, &catalog, 2, changed.clone(), None);
    changed[1]["pads"]["TX"]["at"] = json!([0, 0.2]);
    uart_revision(&root, &catalog, 3, changed, None);
    let source = Catalog::open(&catalog).unwrap();
    let keys = source
        .parts()
        .iter()
        .map(|part| part.key.clone())
        .collect::<Vec<_>>();
    let path = root.path("shared.zip");
    source.export_pack(&keys, &path, false).unwrap();
    let mut zip = zip::ZipArchive::new(File::open(&path).unwrap()).unwrap();
    assert_eq!(
        zip.file_names()
            .filter(|path| path.starts_with("geometry/"))
            .count(),
        1
    );
    let manifest: Value = serde_json::from_reader(zip.by_name("manifest.json").unwrap()).unwrap();
    assert_eq!(manifest["version"], 6);
    assert_eq!(
        manifest["parts"][0]["geometry_sha256"],
        manifest["parts"][1]["geometry_sha256"]
    );
    assert!(manifest["parts"][2]["geometry_sha256"].is_null());
    let reconstructed = Catalog::read_pack(&path).unwrap();
    assert_eq!(reconstructed.parts(), source.parts());
}

#[test]
fn pack_shares_repeated_model_payloads_by_content_digest() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/library/uart-wire-model.json");
    uart_revision(&root, &catalog, 1, fixture(), Some(&model));
    let mut revised = fixture();
    revised[1]["description"] = json!("Same model bytes, updated description");
    uart_revision(&root, &catalog, 2, revised, Some(&model));

    let source = Catalog::open(&catalog).unwrap();
    let keys: Vec<_> = source.parts().iter().map(|part| part.key.clone()).collect();
    let pack = root.path("shared-models.zip");
    source.export_pack(&keys, &pack, false).unwrap();
    let mut zip = zip::ZipArchive::new(File::open(&pack).unwrap()).unwrap();
    assert_eq!(
        zip.file_names()
            .filter(|name| name.starts_with("models/"))
            .count(),
        1
    );
    let manifest: Value = serde_json::from_reader(zip.by_name("manifest.json").unwrap()).unwrap();
    assert_eq!(manifest["models"].as_array().unwrap().len(), 1);
    assert_eq!(Catalog::read_pack(&pack).unwrap().parts(), source.parts());
}

#[test]
fn unused_revision_lookup_protects_parts_used_by_retained_history() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    for revision in 1..=3 {
        uart_revision(&root, &catalog, revision, fixture(), None);
    }
    let design = engine(&root.path("design.etch"), &[&catalog]);
    design
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"use_part","part":PART,"library_revision":1},
                {"op":"use_part","part":PART,"library_revision":3},
                {"op":"add_component","id":"J1","part":PART,"library_revision":1}
            ]}),
        )
        .unwrap();
    let first = publish()["key"].clone();
    let mut second = first.clone();
    second["revision"] = json!(2);
    design
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"upgrade_part","reference":"J1","from":first,"target":second}
            ]}),
        )
        .unwrap();
    let unused = design
        .call("library", json!({"action":"unused_revisions"}))
        .unwrap();
    assert_eq!(
        unused["retained_by_history"],
        json!([{"key":first,"project_revisions":[1]}])
    );
    assert_eq!(unused["unused"].as_array().unwrap().len(), 1);
    assert_eq!(unused["unused"][0]["revision"], 3);
}

#[test]
fn reduced_catalog_copy_keeps_history_and_can_place_every_retained_revision() {
    let root = Workspace::new(None);
    let catalog = root.path("catalog.json");
    for revision in 1..=3 {
        uart_revision(&root, &catalog, revision, fixture(), None);
    }
    let design = engine(&root.path("design.etch"), &[&catalog]);
    design
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"use_part","part":PART,"library_revision":1},
                {"op":"add_component","id":"J1","part":PART,"library_revision":1}
            ]}),
        )
        .unwrap();
    let from = publish()["key"].clone();
    let mut target = from.clone();
    target["revision"] = json!(2);
    design
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"upgrade_part","reference":"J1","from":from,"target":target}
            ]}),
        )
        .unwrap();
    let copy = root.path("reduced.json");
    let original = fs::read(&catalog).unwrap();
    assert_eq!(
        design
            .call(
                "library",
                json!({"action":"write_reduced_catalog","catalog":0,"path":copy})
            )
            .unwrap()["count"],
        2
    );
    assert_eq!(fs::read(&catalog).unwrap(), original);
    assert_eq!(
        Catalog::open(&copy)
            .unwrap()
            .parts()
            .iter()
            .map(|p| p.key.revision)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    let replay_path = root.path("reopened.etch");
    let replay = engine(&replay_path, &[&copy]);
    replay.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,20]},
        {"op":"use_part","part":PART,"library_revision":1},
        {"op":"use_part","part":PART,"library_revision":2},
        {"op":"place","id":"J1","part":PART,"library_revision":1,"at":[5,5],"side":"top","rotation":0},
        {"op":"place","id":"J2","part":PART,"library_revision":2,"at":[10,5],"side":"top","rotation":0}
    ]})).unwrap();
    assert_eq!(board_at(&replay_path).components.len(), 2);
}

#[test]
fn clean_directory_replays_pinned_part_and_model_from_project_pack() {
    let workshop = Workspace::new(None);
    let catalog = workshop.path("original.json");
    let model = workshop.path("local-mesh.json");
    fs::write(
        &model,
        include_bytes!("../fixtures/library/uart-wire-model.json"),
    )
    .unwrap();
    uart_revision(&workshop, &catalog, 1, fixture(), Some(&model));
    uart_revision(&workshop, &catalog, 2, fixture(), Some(&model));
    let original = workshop.path("original.etch");
    let author = engine(&original, &[&catalog]);
    author.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[38,27]},
        {"op":"use_part","part":PART,"library_revision":2},
        {"op":"place","id":"J2","part":PART,"library_revision":2,"at":[5,8],"side":"bottom","rotation":90}
    ]})).unwrap();
    let before = author
        .call("library", json!({"action":"dependency_manifest"}))
        .unwrap();
    let transfer = Workspace::new(None);
    let pack = transfer.path("dependencies.zip");
    author
        .call(
            "library",
            json!({"action":"export_project_pack","path":pack}),
        )
        .unwrap();
    let restored = transfer.path("restored.etch");
    fs::copy(original, &restored).unwrap();
    drop(author);
    drop(workshop);

    let target = transfer.path("restored-catalog.json");
    let replay = engine(&restored, &[&target]);
    replay
        .call(
            "library",
            json!({"action":"import_pack","catalog":0,"path":pack}),
        )
        .unwrap();
    let after = replay
        .call("library", json!({"action":"dependency_manifest"}))
        .unwrap();
    assert_eq!(before["manifest"], after["manifest"]);
    let audit = replay
        .call(
            "library",
            json!({"action":"audit_dependencies","catalog":0}),
        )
        .unwrap();
    assert_eq!(audit["dependencies"][0]["part"], "match");
    assert_eq!(audit["dependencies"][0]["model"], "match");
    assert_eq!(Catalog::open(&target).unwrap().parts().len(), 1);
    let glb = replay.call("export", json!({"format":"glb"})).unwrap();
    let report = json_at(&read_reply_path(&glb, "report"));
    assert_eq!(report["exact_component_models"], json!(["J2"]));
}

#[test]
fn verified_catalog_only_board_reopens_without_its_source_parts_or_catalog() {
    use etchline::library::{Key, Metadata};
    use etchline::model::{Board, Edit, edit};

    let workshop = Workspace::new(None);
    let catalog = workshop.path("verified-kit.json");
    let ids = [
        "R-0603",
        "TPS73633DBVR",
        "B2B-PH-K-S",
        "USB4125-GF-A",
        "TPS7A4901DGNR",
    ];
    let mut warehouse = Board::default();
    let mut arrival = vec![json!({"op":"outline","min":[0,0],"max":[65,25]})];
    for (index, id) in ids.into_iter().enumerate() {
        let reference = format!("P{}", index + 1);
        edit(
            &mut warehouse,
            serde_json::from_value::<Edit>(json!({
                "op":"add_component","id":reference,"part":id,"library_revision":1,
            }))
            .unwrap(),
            etchline::parts::get,
        )
        .unwrap();
        let part = etchline::parts::get(id, 1).unwrap();
        warehouse
            .custom
            .entry(id.into())
            .or_default()
            .insert(1, part);
        let key = Key {
            namespace: "kit".into(),
            part: id.into(),
            revision: 1,
        };
        let captured =
            Catalog::capture(&warehouse, &reference, key, Metadata::default(), None).unwrap();
        Catalog::commit(&catalog, captured).unwrap();
        let qualified = format!("kit:{id}");
        arrival.push(json!({"op":"use_part","part":qualified,"library_revision":1}));
        arrival.push(
            json!({"op":"place","id":reference,"part":qualified,"library_revision":1,
            "at":[8+index*11,10],"side":"top","rotation":0}),
        );
    }
    arrival.extend([
        json!({"op":"connect","net":"VBUS","pads":["P2.1","P3.1","P4.A9","P4.B9","P5.7"]}),
        json!({"op":"connect","net":"GND","pads":["P1.2","P2.2","P3.2","P4.A12","P4.B12","P4.SH1","P4.SH2",
            "P4.SH3","P4.SH4","P5.4","P5.9"]}),
        json!({"op":"connect","net":"3V3","pads":["P1.1","P2.5"]}),
        json!({"op":"schematic_power_flag","net":"VBUS","enabled":true}),
        json!({"op":"schematic_power_flag","net":"GND","enabled":true}),
    ]);
    let machine = Workspace::new(None);
    let pack = machine.path("kit.zip");
    let first_path = workshop.path("initial-board.etch");
    let first = engine(&first_path, &[&catalog]);
    first
        .call("apply", json!({"revision":0,"edits":arrival}))
        .unwrap();
    let original = board_at(&first_path);
    let erc = |design: &Engine| {
        let inspection = design.call("inspect", json!({"view":"erc"})).unwrap();
        json_at(&read_reply_path(&inspection, "report"))["issues"].clone()
    };
    let warnings = erc(&first);
    assert_eq!(warnings, json!([]));
    first
        .call(
            "library",
            json!({"action":"export_project_pack","path":pack}),
        )
        .unwrap();
    drop(first);
    drop(workshop);

    let restored = machine.path("restored.json");
    let second_path = machine.path("rebuilt.etch");
    let second = engine(&second_path, &[&restored]);
    assert_eq!(
        second
            .call(
                "library",
                json!({"action":"import_pack","catalog":0,"path":pack})
            )
            .unwrap()["added"],
        5
    );
    second
        .call("apply", json!({"revision":0,"edits":arrival}))
        .unwrap();
    assert_eq!(erc(&second), warnings);
    let replay = board_at(&second_path);
    assert_eq!(
        (replay.components, replay.nets),
        (original.components, original.nets)
    );
}
