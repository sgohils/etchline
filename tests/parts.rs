use etchline::{
    model::{Board, Edit, Side, edit},
    parts,
};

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
