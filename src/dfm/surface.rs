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

pub(super) fn mask_limit_report(board: &Board) -> Option<serde_json::Value> {
    use serde_json::json;
    let expansion = board.dfm_rules.maximum_mask_expansion_um;
    let contraction = board.dfm_rules.maximum_mask_contraction_um;
    if expansion.is_none() && contraction.is_none() {
        return None;
    }
    let mut issues = Vec::new();
    for (side, _) in faces() {
        for opening in crate::apertures::mask(board, side) {
            let Ok(pad) = board.pad(&opening.id) else {
                continue;
            };
            let margin = crate::apertures::effective(pad).mask_on(side).unwrap_or(0);
            let too_wide = expansion.is_some_and(|maximum| margin > maximum);
            let too_narrow = contraction.is_some_and(|maximum| margin < -maximum);
            if too_wide || too_narrow {
                issues.push(json!({"pad":opening.id,"side":side,"margin_um":margin}));
            }
        }
    }
    Some(
        json!({"maximum_expansion_um":expansion,"maximum_contraction_um":contraction,
        "issue_count":issues.len(),"issues":issues}),
    )
}

pub(super) fn foreign_mask_copper(
    board: &Board,
    items: &[Item<'_>],
    fills: Option<&crate::pour::FillSnapshot>,
) -> serde_json::Value {
    use crate::pour::polygon::{Path, Shape, boolean};
    use i_overlay::core::overlay_rule::OverlayRule::{Difference, Intersect};
    use serde_json::json;
    fn aperture_region(shape: Path, bore: Option<Path>) -> Vec<Shape> {
        match bore {
            Some(bore) => boolean([&shape], [&bore], Difference),
            None => vec![vec![shape]],
        }
    }
    let mut issues = Vec::new();
    for (side, layer) in faces() {
        for opening in crate::apertures::mask(board, side) {
            let target = items.iter().find(|item| {
                item.id == opening.id || item.id.strip_prefix("pad/") == Some(opening.id.as_str())
            });
            let Some(target) = target else {
                continue;
            };
            let net = target.net_identity.as_deref();
            let window = aperture_region(
                opening.shape.polygon_path(),
                opening.bore.map(|bore| bore.polygon_path()),
            );
            let intersects = |region: &Shape| {
                window
                    .iter()
                    .any(|window| !boolean(window, region, Intersect).is_empty())
            };
            let mut copper = std::collections::BTreeSet::new();
            for item in items {
                if item.id == target.id || (net.is_some() && net == item.net_identity.as_deref()) {
                    continue;
                }
                let Some(land) = item.copper_on_layer(layer) else {
                    continue;
                };
                if opening.shape.near(land, 0.0)
                    && aperture_region(
                        land.polygon_path(),
                        item.bore().map(|bore| bore.polygon_path()),
                    )
                    .iter()
                    .any(intersects)
                {
                    copper.insert(item.id.clone());
                }
            }
            if let Some(snapshot) = fills {
                for (id, pour_net, fill) in snapshot.named_layer_fills(layer) {
                    if net != Some(pour_net)
                        && fill
                            .regions
                            .iter()
                            .any(|region| intersects(&region.contours_um))
                    {
                        copper.insert(id.map_or("pour".into(), |name| format!("pour/{name}")));
                    }
                }
            }
            issues.extend(
                copper.into_iter().map(
                    |foreign| json!({"opening":opening.id,"side":side,"foreign_copper":foreign}),
                ),
            );
        }
    }
    json!({"issue_count":issues.len(),"issues":issues})
}

pub(super) fn tenting_eligibility(board: &Board, maximum: i32) -> serde_json::Value {
    use serde_json::json;
    let issues: Vec<_> = board
        .vias
        .iter()
        .filter(|(_, via)| via.drill > maximum)
        .flat_map(|(id, via)| {
            faces()
                .into_iter()
                .map(|(side, _)| side)
                .filter(|&side| {
                    via.reaches(side) && crate::apertures::via_tented_on(board, via, side)
                })
                .map(|side| json!({"via":id,"side":side,"drill_um":via.drill}))
                .collect::<Vec<_>>()
        })
        .collect();
    json!({"maximum_drill_um":maximum,"issue_count":issues.len(),"issues":issues})
}

pub(super) fn silk_findings(board: &Board, issues: &mut Vec<Issue>) {
    let minimum_stroke = board.dfm_rules.minimum_silk_stroke_um;
    let setback = board
        .dfm_rules
        .minimum_silk_profile_setback_um
        .zip(board.outline);
    if minimum_stroke.is_none() && setback.is_none() {
        return;
    }
    for mark in crate::silk::artwork(board) {
        for (index, line) in mark.lines.iter().enumerate() {
            let stroke = format!("silk/{}/stroke/{index}", mark.id);
            if let Some(minimum) = minimum_stroke.filter(|&minimum| line.width < minimum) {
                issues.push(Issue {
                    code: "silk_stroke_width",
                    items: vec![stroke.clone()],
                    actual_um: line.width,
                    minimum_um: minimum,
                });
            }
            if let Some((minimum, bounds)) = setback {
                let shape = crate::silk::stroke_extent(line);
                let actual =
                    crate::geometry::edge_clearance(&shape, bounds, board.profile.as_ref());
                if actual < f64::from(minimum) {
                    issues.push(Issue {
                        code: "silk_to_profile",
                        items: vec![stroke],
                        actual_um: actual.floor() as i32,
                        minimum_um: minimum,
                    });
                }
            }
        }
    }
}
