use etchline::{model::Board, parts};

#[test]
fn built_in_catalog_names_pin_and_land_evidence_for_each_entry() {
    let inventory = parts::find(&Board::default(), "");
    assert!(!inventory.is_empty());
    for item in inventory {
        for field in ["pin_reference", "land_reference"] {
            assert!(
                item["evidence"][field]
                    .as_str()
                    .is_some_and(|value| !value.is_empty()),
                "{} has no {field}",
                item["part"]
            );
        }
        assert!(!item["pins"].as_array().unwrap().is_empty());
        let kind = item["evidence_kind"].as_str().unwrap();
        assert!(matches!(kind, "nominal_pattern" | "sourced_revision"));
        if kind == "sourced_revision" {
            assert!(
                item["evidence"]["pin_reference"]
                    .as_str()
                    .unwrap()
                    .contains("https://")
            );
        }
    }
}

#[test]
fn reviewed_package_fixtures_fix_pin_one_and_body_origin() {
    use etchline::model::Point;
    use serde::Deserialize;
    use std::collections::BTreeMap;

    #[derive(Deserialize)]
    struct Fixture {
        part: String,
        source: String,
        body_um: [Point; 2],
        pad_centers_um: BTreeMap<String, Point>,
    }
    let fixtures: Vec<Fixture> =
        serde_json::from_str(include_str!("../fixtures/library/verified-origins.json")).unwrap();
    for item in fixtures {
        let footprint = parts::get(&item.part, 1).unwrap();
        let body = footprint.geometry.body.unwrap();
        assert_eq!(
            [body.profile.min, body.profile.max],
            item.body_um,
            "{}",
            item.source
        );
        for (pin, center) in item.pad_centers_um {
            assert_eq!(footprint.pads[&pin].a, center, "{} pin {pin}", item.source);
        }
    }
}

#[test]
fn generic_0603_passives_share_pitch_and_keep_distinct_symbols() {
    use serde_json::json;
    let path = std::env::temp_dir().join(format!("etchline-0603-{}.etch", std::process::id()));
    let engine = etchline::engine::Engine::new(&path, None);
    let mut edits = Vec::new();
    for (reference, part) in [("R1", "R-0603"), ("C1", "C-0603")] {
        let footprint = parts::get(part, 1).unwrap();
        assert_eq!(footprint.pads["1"].a, [-800, 0]);
        assert_eq!(footprint.pads["2"].a, [800, 0]);
        edits.push(json!({"op":"add_component","id":reference,"part":part,"library_revision":1}));
    }
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let inspection = engine.call("inspect", json!({"view":"schematic"})).unwrap();
    let report: serde_json::Value = serde_json::from_reader(
        std::fs::File::open(inspection["report"].as_str().unwrap()).unwrap(),
    )
    .unwrap();
    std::fs::remove_file(path).unwrap();
    let artwork = report["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .map(|symbol| {
            (
                symbol["reference"].as_str().unwrap(),
                symbol["definition"]["artwork"].as_str().unwrap(),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(artwork["R1"], "resistor");
    assert_eq!(artwork["C1"], "capacitor");
}

#[test]
fn generic_0402_paste_web_accounts_for_per_edge_expansion() {
    use etchline::model::{Edit, edit};
    use serde_json::json;
    let mut board = Board::default();
    let apply = |board: &mut Board, change| {
        edit(
            board,
            serde_json::from_value::<Edit>(change).unwrap(),
            parts::get,
        )
        .unwrap()
    };
    for (reference, part, x) in [("R1", "R-0402", 3), ("C1", "C-0402", 7)] {
        apply(
            &mut board,
            json!({"op":"place","id":reference,"part":part,"library_revision":1,
            "at":[x,5],"side":"top","rotation":0}),
        );
    }
    apply(
        &mut board,
        json!({"op":"dfm_rules","rules":{"minimum_paste_web_mm":0.35}}),
    );
    let report = |board: &Board| etchline::dfm::Preset::Etchline.report(0, board);
    assert_eq!(report(&board)["paste_aperture_web"]["issue_count"], 0);
    for pad in ["R1.1", "R1.2"] {
        apply(
            &mut board,
            json!({"op":"pad_apertures","pad":pad,"settings":{"paste_expansion":0.05}}),
        );
    }
    let checked = report(&board);
    assert_eq!(checked["paste_aperture_web"]["issues"][0]["actual_um"], 300);
    assert_eq!(
        checked["paste_aperture_web"]["issues"][0]["items"],
        json!(["R1.1", "R1.2"])
    );
}

#[test]
fn generic_1206_courtyards_enclose_wider_body_and_land_span_than_0805() {
    for (larger, smaller) in [("R-1206", "R-0805"), ("C-1206", "C-0805")] {
        let larger = parts::get(larger, 1).unwrap();
        let smaller = parts::get(smaller, 1).unwrap();
        let courtyard = larger.geometry.courtyard.unwrap();
        let body = smaller.geometry.body.unwrap().profile;
        assert!(courtyard.min[0] < body.min[0]);
        assert!(courtyard.max[1] > body.max[1]);
        for pad in larger.pads.values() {
            assert!(pad.a[0] - pad.diameter / 2 > courtyard.min[0]);
            assert!(pad.a[0] + pad.diameter / 2 < courtyard.max[0]);
        }
    }
}

#[test]
fn tantalum_anode_mark_follows_pad_one_on_both_faces() {
    use etchline::model::{Edit, Side, edit};
    use serde_json::json;
    let mut board = Board::default();
    for (reference, side, x) in [("C1", Side::Top, 7.0), ("C2", Side::Bottom, 16.0)] {
        edit(
            &mut board,
            serde_json::from_value::<Edit>(json!({"op":"place","id":reference,
                "part":"T491B106M025AT","library_revision":1,"at":[x,5],"side":side,"rotation":0
            }))
            .unwrap(),
            parts::get,
        )
        .unwrap();
        let component = &board.components[reference];
        let anode = &component.pads["1"];
        let cathode = &component.pads["2"];
        for mark in board
            .silk
            .iter()
            .filter(|(id, _)| id.starts_with(reference))
            .map(|(_, mark)| mark)
        {
            assert_eq!(mark.side, side);
            assert!((mark.a[0] - anode.a[0]).abs() < (mark.a[0] - cathode.a[0]).abs());
        }
    }
    assert_eq!(board.silk.len(), 4);
    let found = parts::find(&board, "T491B106M025AT");
    assert_eq!(found[0]["pins"], json!(["1:+", "2:−"]));
}

#[test]
fn sod123_cathode_pad_agrees_with_package_band() {
    use serde_json::json;
    let part = parts::get("MBR0520LT1G", 1).unwrap();
    let mark = &part.geometry.silk[0];
    assert!(part.pads["1"].a[0] < mark.a[0] && mark.a[0] < 0);
    assert!(part.pads["2"].a[0] > 0);
    let result = parts::find(&Board::default(), "MBR0520LT1G");
    assert_eq!(result[0]["pins"], json!(["1:K", "2:A"]));
}

#[test]
fn bidirectional_tvs_accepts_either_pin_on_the_protected_net() {
    use serde_json::json;
    let path = std::env::temp_dir().join(format!("etchline-tvs-{}.etch", std::process::id()));
    let engine = etchline::engine::Engine::new(&path, None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"add_component","id":"D1","part":"PESD5V0S1BA","library_revision":1},
                {"op":"add_component","id":"D2","part":"PESD5V0S1BA","library_revision":1},
                {"op":"connect_pins","net":"SIGNAL","pins":["D1.1","D2.2"]},
                {"op":"connect_pins","net":"GND","pins":["D1.2","D2.1"]}
            ]}),
        )
        .unwrap();
    let erc = engine.call("inspect", json!({"view":"erc"})).unwrap();
    assert_eq!(erc["issue_count"], 0);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn usb_protection_array_preserves_pair_order_and_outer_ground_contacts() {
    use serde_json::json;
    let footprint = parts::get("TPD4EUSB30", 1).unwrap();
    assert_eq!(footprint.pads.len(), 10);
    assert_eq!(footprint.pads["1"].a, [-418, -1000]);
    assert_eq!(footprint.pads["10"].a, [418, -1000]);
    assert_eq!(footprint.pads["3"].shape.as_ref().unwrap().size, [565, 400]);
    assert_eq!(footprint.pads["8"].shape.as_ref().unwrap().size, [565, 400]);
    let report = parts::find(&Board::default(), "TPD4EUSB30");
    assert_eq!(
        report[0]["pins"],
        json!([
            "1:D1+", "2:D1−", "3:GND", "4:D2+", "5:D2−", "6:NC", "7:NC", "8:GND", "9:NC", "10:NC"
        ])
    );
}

#[test]
fn sot23_npn_maps_base_emitter_and_collector_by_documented_pin_number() {
    let result = parts::find(&Board::default(), "MMBT3904LT1G");
    assert_eq!(result[0]["pins"], serde_json::json!(["1:B", "2:E", "3:C"]));
    let part = parts::get("MMBT3904LT1G", 1).unwrap();
    assert_eq!(part.pads["1"].a[0], part.pads["2"].a[0]);
    assert_eq!(part.pads["2"].a[1] - part.pads["1"].a[1], 1900);
    assert_eq!(part.pads["3"].a[0], -part.pads["1"].a[0]);
}

#[test]
fn logic_mosfet_has_gate_source_drain_mapping_at_the_package_pins() {
    let result = parts::find(&Board::default(), "BSS138N");
    assert_eq!(result[0]["pins"], serde_json::json!(["1:G", "2:S", "3:D"]));
    let footprint = parts::get("BSS138N", 1).unwrap();
    assert_eq!(footprint.pads["1"].a, [-1050, -950]);
    assert_eq!(footprint.pads["2"].a, [-1050, 950]);
    assert_eq!(footprint.pads["3"].a, [1050, 0]);
}

fn sourced_symbol(id: &str) -> serde_json::Value {
    use serde_json::json;
    let path = std::env::temp_dir().join(format!("etchline-sym-{id}-{}.etch", std::process::id()));
    let engine = etchline::engine::Engine::new(&path, None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"add_component","id":"U1","part":id,"library_revision":1}
            ]}),
        )
        .unwrap();
    let reply = engine.call("inspect", json!({"view":"schematic"})).unwrap();
    let report: serde_json::Value =
        serde_json::from_reader(std::fs::File::open(reply["report"].as_str().unwrap()).unwrap())
            .unwrap();
    std::fs::remove_file(path).unwrap();
    report["symbols"][0]["definition"].clone()
}

#[test]
fn fixed_regulator_has_active_high_enable_and_passive_noise_bypass() {
    let definition = sourced_symbol("TPS73633DBVR");
    assert_eq!(definition["pins"][2]["label"], "EN");
    assert_eq!(definition["pins"][2]["kind"], "input");
    assert_eq!(definition["pins"][3]["label"], "NR");
    assert_eq!(definition["pins"][3]["kind"], "passive");
    assert_eq!(definition["pins"][4]["kind"], "power_out");
    assert!(
        parts::get("TPS73633DBVR", 1)
            .unwrap()
            .description
            .contains("active-high")
    );
}

#[test]
fn regulator_exposed_pad_is_ground_with_reduced_paste_aperture() {
    let footprint = parts::get("TPS7A4901DGNR", 1).unwrap();
    let thermal = &footprint.pads["9"];
    assert_eq!(thermal.a, [0, 0]);
    assert_eq!(thermal.shape.as_ref().unwrap().size, [1500, 2000]);
    assert_eq!(
        serde_json::to_value(thermal.apertures).unwrap()["paste_expansion"],
        -200
    );
    let symbol = sourced_symbol("TPS7A4901DGNR");
    assert_eq!(symbol["pins"][8]["label"], "EP/GND");
    assert_eq!(symbol["pins"][8]["pad"], "9");
    assert_eq!(symbol["pins"][8]["kind"], "power_in");
}

#[test]
fn i2c_translator_keeps_voltage_domains_and_enable_distinct() {
    let symbol = sourced_symbol("PCA9306DCTR");
    let pins = symbol["pins"].as_array().unwrap();
    for (index, label, kind) in [
        (1, "VREF1", "power_in"),
        (6, "VREF2", "power_in"),
        (7, "EN", "input"),
        (2, "SCL1", "bidirectional"),
        (5, "SCL2", "bidirectional"),
        (3, "SDA1", "bidirectional"),
        (4, "SDA2", "bidirectional"),
    ] {
        assert_eq!(pins[index]["label"], label);
        assert_eq!(pins[index]["kind"], kind);
    }
}

#[test]
fn rs485_assigns_bus_polarity_and_both_enable_pins() {
    let symbol = sourced_symbol("SN65HVD3082EDR");
    let pins = symbol["pins"].as_array().unwrap();
    assert_eq!(pins[1]["label"], "/RE");
    assert_eq!(pins[2]["label"], "DE");
    assert_eq!(pins[2]["kind"], "input");
    assert_eq!(pins[5]["label"], "A");
    assert_eq!(pins[6]["label"], "B");
    assert_eq!(pins[6]["kind"], "bidirectional");
}

#[test]
fn keyed_jst_ph_header_keeps_pin_one_and_two_millimeter_plated_hole_pitch() {
    let part = parts::get("B2B-PH-K-S", 1).unwrap();
    assert_eq!(part.pads["1"].drill, Some(700));
    assert_eq!(part.pads["2"].drill, Some(700));
    assert_eq!(part.pads["2"].a[0] - part.pads["1"].a[0], 2000);
    assert!(
        part.geometry
            .silk
            .iter()
            .all(|mark| mark.a[0] < 0 && mark.b[0] < 0)
    );
}

#[test]
fn cortex_debug_header_keeps_odd_even_mating_view_numbering_and_key() {
    let part = parts::get("CORTEX-SWD-10", 1).unwrap();
    for row in [0, 1, 2, 4] {
        let odd = part.pads[&(2 * row + 1).to_string()].a;
        let even = part.pads[&(2 * row + 2).to_string()].a;
        assert_eq!(odd, [-635, -2540 + 1270 * row]);
        assert_eq!(even, [635, odd[1]]);
    }
    assert!(!part.pads.contains_key("7"));
    let symbol = sourced_symbol("CORTEX-SWD-10");
    assert_eq!(symbol["pins"][6]["kind"], "no_connect");
    assert!(symbol["pins"][6]["pad"].is_null());
}

#[test]
fn usb_charge_receptacle_keeps_duplicate_supply_contacts_and_four_plated_stakes() {
    let fp = parts::get("USB4125-GF-A", 1).unwrap();
    assert_eq!(fp.pads.len(), 10);
    assert_eq!(fp.pads["A9"].a, [1520, -3080]);
    assert_eq!(fp.pads["B9"].a, [-1520, -3080]);
    for stake in ["SH1", "SH2", "SH3", "SH4"] {
        let p = &fp.pads[stake];
        let slot = p.slot.unwrap();
        assert_eq!((slot.width, slot.length), (600, 1200));
        assert_eq!(p.drill, Some(600));
    }
    let pins = sourced_symbol("USB4125-GF-A")["pins"]
        .as_array()
        .unwrap()
        .clone();
    for pin in ["A9", "B9"] {
        assert!(
            pins.iter()
                .any(|p| p["number"] == pin && p["label"] == "VBUS")
        );
    }
    for pin in ["A12", "B12"] {
        assert!(
            pins.iter()
                .any(|p| p["number"] == pin && p["label"] == "GND")
        );
    }
}
