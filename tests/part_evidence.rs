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
