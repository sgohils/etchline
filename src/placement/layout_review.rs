use super::{Courtyards, courtyard_board_profile, courtyards, layout_limits::board_edge_gap};
use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Disposition {
    reviewer_note: String,
    geometry_sha256: String,
}

type Dispositions = BTreeMap<String, BTreeMap<String, Disposition>>;

pub(crate) fn validate(dispositions: &Dispositions) -> Result<()> {
    for (component, edges) in dispositions {
        id(component)?;
        for (edge, disposition) in edges {
            if edge.trim().is_empty()
                || edge.len() > 256
                || disposition.reviewer_note.trim().is_empty()
                || disposition.reviewer_note.len() > 1024
                || disposition.geometry_sha256.len() != 64
                || !disposition
                    .geometry_sha256
                    .bytes()
                    .all(|digit| digit.is_ascii_hexdigit())
            {
                return Err("invalid measured clearance disposition".into());
            }
        }
    }
    Ok(())
}

struct Finding {
    value: Value,
    geometry_sha256: String,
}

fn findings(
    board: &Board,
    geometry: &Courtyards<'_>,
) -> Result<BTreeMap<(String, String), Finding>> {
    let mut findings = BTreeMap::new();
    let Some(profile) = courtyard_board_profile(board) else {
        return Ok(findings);
    };
    for (&component, contours) in &geometry.outlines {
        let (inside, gap, edge) = board_edge_gap(&profile, contours)?;
        let minimum = profile.with_tessellation_margin(crate::model::EDGE);
        if !inside || gap < minimum {
            let footprint = &board.components[component];
            let evidence = (
                &profile,
                contours,
                footprint.at,
                footprint.pose_rotation_mdeg(),
                footprint.side,
            );
            let geometry_sha256 = format!("{:x}", Sha256::digest(serde_json::to_vec(&evidence)?));
            let value = json!({"component":component,"edge":edge,
                "clearance_um":if inside { gap } else { -gap },"minimum_um":minimum,
                "geometry_sha256":geometry_sha256});
            findings.insert(
                (component.to_owned(), edge),
                Finding {
                    value,
                    geometry_sha256,
                },
            );
        }
    }
    Ok(findings)
}

pub(crate) fn record(
    board: &mut Board,
    component: String,
    edge: String,
    reviewer_note: String,
) -> Result<()> {
    let finding = findings(board, &courtyards(board))?
        .remove(&(component.clone(), edge.clone()))
        .ok_or("no active clearance finding for the selected component and edge")?;
    let disposition = Disposition {
        reviewer_note,
        geometry_sha256: finding.geometry_sha256,
    };
    let added = BTreeMap::from([(
        component.clone(),
        BTreeMap::from([(edge.clone(), disposition.clone())]),
    )]);
    validate(&added)?;
    board
        .measured_clearance_dispositions
        .entry(component)
        .or_default()
        .insert(edge, disposition);
    Ok(())
}

pub(crate) fn report(board: &Board, geometry: &Courtyards<'_>) -> Result<Value> {
    let mut active = Vec::new();
    let mut suppressed = Vec::new();
    for ((component, edge), finding) in findings(board, geometry)? {
        let mut value = finding.value;
        if let Some(disposition) = board
            .measured_clearance_dispositions
            .get(&component)
            .and_then(|edges| edges.get(&edge))
        {
            value["disposition"] = json!(disposition);
            if finding.geometry_sha256 == disposition.geometry_sha256 {
                value["disposition_status"] = json!("applied");
                suppressed.push(value);
                continue;
            }
            value["disposition_status"] = json!("stale");
        }
        active.push(value);
    }
    Ok(json!({"active":active,"suppressed":suppressed}))
}
