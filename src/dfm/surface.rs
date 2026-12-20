use super::Issue;
use crate::geometry::{CopperLayer, Item};
use crate::model::{Board, Side};
use std::collections::BTreeMap;

fn faces() -> [(Side, CopperLayer); 2] {
    [
        (Side::Top, CopperLayer::Top),
        (Side::Bottom, CopperLayer::Bottom),
    ]
}

pub(super) fn evaluate(board: &Board, items: &[Item<'_>], issues: &mut Vec<Issue>) {
    let Some(minimum) = board.dfm_rules.minimum_via_to_smd_clearance_um else {
        return;
    };
    let lands: BTreeMap<_, _> = items.iter().map(|item| (item.id.as_str(), item)).collect();
    for (side, layer) in faces() {
        for aperture in crate::apertures::mask(board, side) {
            let Some(pad) = lands
                .get(aperture.id.as_str())
                .filter(|item| item.drill.is_none() && item.slot.is_none())
            else {
                continue;
            };
            let Some(land) = pad.copper_on_layer(layer) else {
                continue;
            };
            for via in items.iter().filter(|item| item.id.starts_with("via/")) {
                let Some(copper) = via.copper_on_layer(layer) else {
                    continue;
                };
                if !copper.near(land, f64::from(minimum)) {
                    continue;
                }
                let gap = copper.gap(land);
                let allowance = gap <= 0.0
                    && via.net_identity.is_some()
                    && via.net_identity == pad.net_identity
                    && board
                        .dfm_rules
                        .via_in_pad_allowances
                        .get(&via.id[4..])
                        .is_some_and(|pads| pads.contains(&aperture.id));
                if gap < f64::from(minimum) && !allowance {
                    issues.push(Issue {
                        code: "via_to_exposed_smd",
                        items: vec![via.id.clone(), format!("pad/{}", pad.id)],
                        actual_um: gap.round() as i32,
                        minimum_um: minimum,
                    });
                }
            }
        }
    }
}
