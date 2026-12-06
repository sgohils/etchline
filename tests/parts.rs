use etchline::{
    engine::Engine,
    model::{Board, Edit, Side, edit},
    parts,
};
use serde_json::json;

#[test]
fn fixtures_pin_parts_and_custom_footprint() {
    for (query, fixture) in [
        ("led", include_str!("../fixtures/led.json")),
        ("usb-uart", include_str!("../fixtures/usb-uart.json")),
    ] {
        let mut board = Board::default();
        assert_eq!(parts::find(&board, query).len(), 3);
        for change in serde_json::from_str::<Vec<Edit>>(fixture).unwrap() {
            edit(&mut board, change, parts::get).unwrap();
        }
        assert!(board.outline.is_some());
        assert!(board.components.values().all(|c| c.library_revision == 1));
        if query == "usb-uart" {
            assert_eq!(board.components["J2"].part, "UART-TEST-3");
            assert_eq!(board.pad("U1.15").unwrap().a, [19325, 17225]);
            assert_eq!(board.pad("C1.1").unwrap().a, [25000, 16050]);
        }
    }
}

#[test]
fn bottom_placement_mirrors_local_x_before_rotation() {
    let mut board = Board::default();
    let place = serde_json::from_str(
        r#"{"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,5],"rotation":90,"side":"bottom"}"#,
    ).unwrap();
    edit(&mut board, place, parts::get).unwrap();
    let pad = board.pad("R1.1").unwrap();
    assert_eq!(pad.side, Side::Bottom);
    assert_eq!(pad.a, [5000, 5950]);
}

#[test]
fn batch_search_ranks_exact_numbers_and_bounds_the_output() {
    let project = std::env::temp_dir().join(format!("etchline-parts-{}.etch", std::process::id()));
    let engine = Engine::new(&project, None);
    let footprint = |id, revision| {
        json!({"op":"footprint","id":id,"revision":revision,"description":"FT232RL adapter",
            "source":"test","pads":{"X":{"at":[0,0],"diameter":1}}})
    };
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                footprint("AAA", 1), footprint("AAA", 2), footprint("FT232RL-ADAPTER", 1)
            ]}),
        )
        .unwrap();
    let input = json!({"queries":[" ft232rl ","AAA","WP7113ID","absent"],"limit":2});
    let output = engine.call("find", input.clone()).unwrap();
    let part = |id, revision| json!({"part":id,"library_revision":revision});
    assert_eq!(
        output,
        json!({"results":[
            {"query":" ft232rl ","parts":[part("FT232RL", 1),part("FT232RL-ADAPTER", 1)]},
            {"query":"AAA","parts":[part("AAA", 2),part("AAA", 1)]},
            {"query":"WP7113ID","parts":[part("LED-5MM", 1)]},
            {"query":"absent","parts":[]}
        ]})
    );
    assert_eq!(engine.call("find", input).unwrap(), output);
    let detailed = engine
        .call("find", json!({"queries":["FT232RL"],"limit":1,"pins":true}))
        .unwrap();
    let legacy = engine.call("find", json!({"query":"FT232RL"})).unwrap();
    let first = &detailed["results"][0]["parts"][0];
    assert_eq!(first["pins"], legacy["parts"][0]["pins"]);
    assert!(first.get("source").is_none());
    let sourced = engine
        .call(
            "find",
            json!({"queries":["FT232RL"],"limit":1,"source":true}),
        )
        .unwrap();
    assert_eq!(
        sourced["results"][0]["parts"][0]["source"],
        legacy["parts"][0]["source"]
    );
    assert!(sourced["results"][0]["parts"][0].get("pins").is_none());
    for args in [
        json!({"queries":[]}),
        json!({"queries":vec![""; 9]}),
        json!({"queries":["FT232RL"],"limit":0}),
        json!({"queries":["FT232RL"],"limit":6}),
        json!({"queries":["FT232RL"],"query":"led"}),
    ] {
        assert!(engine.call("find", args).is_err());
    }
    std::fs::remove_file(project).unwrap();
}
