use super::*;

#[test]
fn ratsnest_agrees_with_drc_including_vias_and_pours() {
    let demo = Demo::new("ratsnest", None);
    let mut session = demo.fixture();
    let before = demo.bytes();
    let summary = session.tool("inspect", json!({"view":"ratsnest"})).0;
    assert_eq!(summary["connections"], 2);
    assert_eq!(summary["affected_nets"], json!(["SIGNAL"]));
    let detail = report::read(summary);
    let drc = report::read(session.tool("inspect", json!({})).0);
    for (id, net) in detail["nets"].as_object().unwrap() {
        let count = drc["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|issue| issue["code"] == "unconnected" && issue["net"] == id.as_str())
            .map_or(0, |issue| issue["items"].as_array().unwrap().len() - 1);
        assert_eq!(net["links"].as_array().unwrap().len(), count, "{id}");
    }
    assert_eq!(detail["nets"]["POWER"]["groups"], json!([["P1.P", "P2.P"]]));
    assert_eq!(detail["nets"]["GND"]["groups"], json!([["G1.P", "G2.P"]]));
    let ground = report::read(
        session
            .tool("inspect", json!({"view":"ratsnest","net":"GND"}))
            .0,
    );
    assert_eq!(ground["nets"].as_object().unwrap().len(), 1);
    assert_eq!(ground["nets"]["GND"], detail["nets"]["GND"]);
    assert_eq!(demo.bytes(), before);

    session.tool(
        "apply",
        json!({"revision":1,"edits":[{"op":"delete_copper_pour"}]}),
    );
    let ground = session
        .tool("inspect", json!({"view":"ratsnest","net":"GND"}))
        .0;
    assert_eq!(ground["connections"], 1);
    session.close();
}
