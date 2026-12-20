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
