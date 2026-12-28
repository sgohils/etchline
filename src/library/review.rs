use crate::model::{Board, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Profile {
    require_courtyard: bool,
    require_pin_names: bool,
}

pub(crate) fn footprints(board: &Board, revision: u64, profile: &Profile) -> Result<Value> {
    let mut results = BTreeMap::new();
    let mut failures = 0;
    for (reference, component) in &board.components {
        let footprint = board.footprint(
            &component.part,
            component.library_revision,
            crate::parts::get,
        )?;
        let courtyard = footprint.geometry.courtyard.is_some()
            || footprint
                .geometry
                .courtyards
                .values()
                .any(|contours| !contours.is_empty());
        let labels = crate::schematic::authored_pad_names(board, reference, component);
        let missing: Vec<_> = component
            .pads
            .keys()
            .filter(|id| !labels.contains_key(id.as_str()))
            .collect();
        let mut findings = Vec::new();
        if profile.require_courtyard && !courtyard {
            findings.push(
                json!({"code":"missing_courtyard","rule":"require_courtyard",
                "path":format!("footprints/{reference}/courtyard")}),
            );
        }
        if profile.require_pin_names && !missing.is_empty() {
            findings.push(
                json!({"code":"missing_pin_names","rule":"require_pin_names","pads":missing,
                "path":format!("footprints/{reference}/pin_names")}),
            );
        }
        failures += findings.len();
        let sizes: BTreeMap<_, _> = component
            .pads
            .iter()
            .map(|(pad, geometry)| (pad, geometry.diameter))
            .collect();
        results.insert(
            reference,
            json!({"part":component.part,"library_revision":component.library_revision,
                "source":{"document":footprint.source,"project_revision":revision},
                "measurements":{"pad_diameters_um":sizes,
                    "courtyard":{"present":courtyard,"bounds_um":footprint.geometry.courtyard},
                    "pin_names":labels},
                "passes":findings.is_empty(),"findings":findings}),
        );
    }
    Ok(json!({"revision":revision,"profile":profile,
        "passes":failures == 0,"finding_count":failures,"footprints":results}))
}
