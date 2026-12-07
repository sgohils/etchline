use super::*;

const POWER: &[&str] = &["track/feed", "track/return", "via/feed"];

#[test]
fn locks_persist_in_clear_reroute_and_historical_revisions() {
    let demo = Demo::new("locks", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([{"op":"lock_copper","objects":POWER}]),
    );
    let clear = apply(&mut session, 2, json!([{"op":"clear_route","net":"POWER"}]));
    assert_eq!(clear["cleared_routes"][0]["retained"], json!(POWER));
    let reroute = session
        .tool(
            "apply",
            json!({"revision":3,"route":"reroute SIGNAL POWER SIGNAL"}),
        )
        .0;
    assert_eq!(reroute["unresolved"], json!([]));
    assert_eq!(reroute["cleared_routes"][0]["retained"], json!(POWER));
    let project = demo.read();
    let original = project.board(1).unwrap();
    for revision in 2..=4 {
        let board = project.board(revision).unwrap();
        assert!(
            POWER
                .iter()
                .all(|&object| board.locked_copper.contains(object))
        );
        assert_eq!(board.tracks["feed"], original.tracks["feed"]);
        assert_eq!(board.tracks["return"], original.tracks["return"]);
        assert_eq!(board.vias["feed"], original.vias["feed"]);
    }
    let routed = project.board(4).unwrap();
    assert!(
        routed
            .tracks
            .values()
            .any(|track| track.net == "SIGNAL" && track.width == 320)
    );
    assert!(
        routed
            .vias
            .values()
            .any(|via| via.net == "SIGNAL" && via.diameter == 800 && via.drill == 400)
    );
    assert_eq!(routed.pour, original.pour);
    let historic = session
        .tool(
            "inspect",
            json!({"revision":1,"view":"copper","net":"POWER"}),
        )
        .0;
    assert_eq!(historic["locked_count"], 0);
    assert_eq!(historic["object_count"], 3);
    let current = session
        .tool(
            "inspect",
            json!({"revision":4,"view":"copper","net":"POWER"}),
        )
        .0;
    assert_eq!(current["locked_count"], 3);
    assert_eq!(current["object_count"], 3);

    let rejection = fail(
        &mut session,
        4,
        json!([{"op":"delete_copper","id":"via/feed"}]),
    );
    assert!(rejection["message"].as_str().unwrap().contains("unlock"));
    apply(
        &mut session,
        4,
        json!([
            {"op":"unlock_copper","objects":["via/feed"]},{"op":"delete_copper","id":"via/feed"}
        ]),
    );
    assert!(!demo.read().board(5).unwrap().vias.contains_key("feed"));
    session.tool("tx", json!({"action":"undo","revision":5}));
    assert_eq!(demo.read().board(6).unwrap(), project.board(4).unwrap());
    session.close();
}

#[test]
fn a_move_that_detaches_locked_copper_rejects_the_entire_batch() {
    let demo = Demo::new("locked-move", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([{"op":"lock_copper","objects":POWER}]),
    );
    let before = demo.bytes();
    let probe = movement("P1", [5., 4.], 0, "bottom");
    let preview = session
        .tool("inspect", json!({"view":"placement","movement":probe}))
        .0;
    assert_eq!(preview["lock_conflicts"], 1);
    let report = report::read(preview);
    let error = fail(
        &mut session,
        2,
        json!([
            {"op":"clear_route","net":"SIGNAL"},
            move_edit(probe.clone())
        ]),
    );
    assert_eq!(error["edit_index"], 1);
    assert_eq!(
        error["details"]["locked_pad_conflicts"],
        report["locked_pad_conflicts"]
    );
    assert_eq!(
        report["locked_pad_conflicts"],
        json!([{
            "component":"P1","pad":"P1.P","net":"POWER","locked_objects":POWER
        }])
    );
    assert_eq!(demo.bytes(), before);
    apply(
        &mut session,
        2,
        json!([
            {"op":"unlock_copper","objects":POWER},move_edit(probe)
        ]),
    );
    assert!(demo.read().board(3).unwrap().stale_routes.contains("POWER"));
    session.close();
}

#[test]
fn clear_discards_only_unlocked_copper_on_the_selected_net() {
    let demo = Demo::new("partial-clear", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([
            {"op":"lock_copper","objects":["track/feed","via/feed"]},
            {"op":"track","id":"signal-seed","net":"SIGNAL","side":"top","from":[6,9],"to":[9,9],"width":0.32}
        ]),
    );
    let clear = apply(&mut session, 2, json!([{"op":"clear_route","net":"POWER"}]));
    assert_eq!(
        clear["cleared_routes"][0]["retained"],
        json!(["track/feed", "via/feed"])
    );
    let project = demo.read();
    let board = project.board(3).unwrap();
    assert!(!board.tracks.contains_key("return"));
    assert_eq!(
        board.tracks["signal-seed"],
        project.board(2).unwrap().tracks["signal-seed"]
    );
    let reply = session
        .tool("apply", json!({"revision":3,"route":"reroute POWER"}))
        .0;
    assert_eq!(reply["unresolved"], json!([]));
    let routed = demo.read();
    let next = routed.board(4).unwrap();
    assert_eq!(next.tracks["feed"], board.tracks["feed"]);
    assert_eq!(next.vias, board.vias);
    assert_eq!(next.tracks["signal-seed"], board.tracks["signal-seed"]);
    session.close();
}

#[test]
fn invalid_copper_selection_and_locked_replacement_are_atomic() {
    let demo = Demo::new("lock-failure", None);
    let mut session = demo.fixture();
    let original = demo.bytes();
    let error = fail(
        &mut session,
        1,
        json!([
            {"op":"lock_copper","objects":["track/feed","via/unknown"]}
        ]),
    );
    assert_eq!(error["edit_index"], 0);
    assert_eq!(demo.bytes(), original);
    apply(
        &mut session,
        1,
        json!([{"op":"lock_copper","objects":["track/feed"]}]),
    );
    let locked = demo.bytes();
    let error = fail(
        &mut session,
        2,
        json!([
            {"op":"track","id":"feed","net":"POWER","side":"top","from":[4,4],"to":[14,4],"width":0.5}
        ]),
    );
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("unlock track/feed")
    );
    assert_eq!(demo.bytes(), locked);
    session.close();
}

#[test]
fn a_pad_sliding_along_locked_copper_stays_attached() {
    let demo = Demo::new("slide", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([{"op":"lock_copper","objects":POWER}]),
    );
    let slide = movement("P1", [5., 4.], 180, "top");
    let preview = session
        .tool("inspect", json!({"view":"placement","movement":slide}))
        .0;
    assert_eq!(preview["lock_conflicts"], 0);
    assert_eq!(
        apply(&mut session, 2, json!([move_edit(slide)]))["revision"],
        3
    );
    let power = session
        .tool("inspect", json!({"view":"ratsnest","net":"POWER"}))
        .0;
    assert_eq!(power["connections"], 0);
    session.close();
}
