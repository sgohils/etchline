use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
struct FindingIdentity<'a> {
    contract_id: &'a str,
    kind: &'a str,
    object_path: &'a str,
    paths: BTreeMap<&'a str, &'a str>,
    ancestor_contract: Option<&'a str>,
}

fn identify<'a>(contract_id: &'a str, finding: &'a Value) -> FindingIdentity<'a> {
    let paths: BTreeMap<_, _> = finding
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(field, value)| {
            value
                .as_str()
                .filter(|_| field.ends_with("_path"))
                .map(|value| (field.as_str(), value))
        })
        .collect();
    let object_path = [
        "object_path",
        "schematic_path",
        "child_port_path",
        "port_path",
        "first_port_path",
    ]
    .iter()
    .find_map(|field| paths.get(field).copied())
    .unwrap_or_default();
    FindingIdentity {
        contract_id,
        kind: finding["kind"].as_str().unwrap_or_default(),
        object_path,
        paths,
        ancestor_contract: finding["ancestor"]["contract_id"].as_str(),
    }
}

fn findings(report: &Value) -> BTreeMap<FindingIdentity<'_>, &Value> {
    let mut indexed = BTreeMap::new();
    for contract in report["contracts"].as_array().into_iter().flatten() {
        let id = contract["id"].as_str().expect("resolved contract ID");
        for finding in contract["findings"].as_array().into_iter().flatten() {
            indexed.insert(identify(id, finding), finding);
        }
    }
    for conflict in report["conflicts"].as_array().into_iter().flatten() {
        let child = conflict["child"]["contract_id"]
            .as_str()
            .expect("conflicting child contract");
        indexed.insert(identify(child, conflict), conflict);
    }
    indexed
}

pub(super) fn export(mut report: Value) -> Value {
    let index: Vec<_> = findings(&report)
        .into_iter()
        .map(|(identity, finding)| json!({"id":identity,"finding":finding}))
        .collect();
    report["finding_index"] = json!(index);
    report["schema_version"] = json!(1);
    report
}

pub(super) fn delta(before: &Value, after: &Value) -> Value {
    let before_findings = findings(before);
    let after_findings = findings(after);
    let mut added = Vec::new();
    let mut cleared = Vec::new();
    let mut unchanged = Vec::new();
    for (identity, finding) in &after_findings {
        if let Some(previous) = before_findings.get(identity) {
            unchanged.push(json!({"identity":identity,"finding":finding,"previous":previous}));
        } else {
            added.push(json!({"identity":identity,"finding":finding}));
        }
    }
    for (identity, finding) in before_findings {
        if !after_findings.contains_key(&identity) {
            cleared.push(json!({"identity":identity,"finding":finding}));
        }
    }
    json!({
        "before_revision":before["revision"],"after_revision":after["revision"],
        "added":added,"cleared":cleared,"unchanged":unchanged
    })
}
