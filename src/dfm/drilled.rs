use super::Issue;
use crate::geometry::{self, Copper, Item};
use crate::model::Board;

struct Drill {
    id: String,
    shape: Copper,
    slot: bool,
    plated: bool,
}

fn drills(board: &Board, items: &[Item<'_>]) -> Vec<Drill> {
    let plated = items.iter().filter_map(|item| {
        Some(Drill {
            id: item.id.clone(),
            shape: item.bore()?,
            slot: item.slot.is_some(),
            plated: true,
        })
    });
    plated
        .chain(board.holes.iter().map(|(id, hole)| Drill {
            id: format!("hole/{id}"),
            shape: geometry::hole_extent(hole),
            slot: hole.slot.is_some(),
            plated: false,
        }))
        .collect()
}

pub(super) fn evaluate(board: &Board, items: &[Item<'_>], issues: &mut Vec<Issue>) {
    let rules = &board.dfm_rules;
    let check_webs = rules.minimum_hole_web_um.is_some()
        || rules.minimum_slot_to_hole_web_um.is_some()
        || rules.minimum_slot_web_um.is_some();
    let setback = rules.minimum_drill_profile_setback_um.zip(board.outline);
    if !check_webs && setback.is_none() {
        return;
    }
    let drilled = drills(board, items);
    if let Some((minimum, bounds)) = setback {
        for drill in &drilled {
            let actual = geometry::edge_clearance(&drill.shape, bounds, board.profile.as_ref());
            if actual < f64::from(minimum) {
                issues.push(Issue {
                    code: "drill_to_profile",
                    items: vec![drill.id.clone()],
                    actual_um: actual.floor() as i32,
                    minimum_um: minimum,
                });
            }
        }
    }
    if !check_webs {
        return;
    }
    for (index, first) in drilled.iter().enumerate() {
        for second in &drilled[..index] {
            let (rule, code) = match (first.slot, second.slot) {
                (false, false) => (rules.minimum_hole_web_um, "hole_web"),
                (true, true) => (rules.minimum_slot_web_um, "slot_web"),
                _ => (rules.minimum_slot_to_hole_web_um, "slot_to_hole_web"),
            };
            let Some(minimum) = rule else {
                continue;
            };
            if !first.shape.layers_overlap(&second.shape)
                || !first.shape.near(&second.shape, f64::from(minimum))
            {
                continue;
            }
            let actual = first.shape.gap(&second.shape);
            if actual < f64::from(minimum) {
                issues.push(Issue {
                    code,
                    items: super::ordered_openings(&first.id, &second.id),
                    actual_um: actual.round() as i32,
                    minimum_um: minimum,
                });
            }
        }
    }
}

pub(super) fn native_tools(input: Option<Vec<f64>>) -> crate::model::Result<Option<Vec<i32>>> {
    input
        .map(|tools| {
            let mut sizes = tools
                .into_iter()
                .map(crate::model::size)
                .collect::<crate::model::Result<Vec<_>>>()?;
            sizes.sort_unstable();
            validate_tools(&sizes)?;
            Ok(sizes)
        })
        .transpose()
}

pub(super) fn validate_tools(tools: &[i32]) -> crate::model::Result<()> {
    if tools.is_empty()
        || tools.len() > 256
        || tools
            .iter()
            .any(|diameter| !(1..=crate::model::LIMIT).contains(diameter))
        || tools.windows(2).any(|pair| pair[0] >= pair[1])
    {
        return Err("drill tool lists require 1 to 256 unique positive native diameters".into());
    }
    Ok(())
}

pub(super) fn tool_report(board: &Board, items: &[Item<'_>]) -> Option<serde_json::Value> {
    use serde_json::json;
    let plated = board.dfm_rules.plated_drill_tools_um.as_deref();
    let mechanical = board.dfm_rules.mechanical_drill_tools_um.as_deref();
    if plated.is_none() && mechanical.is_none() {
        return None;
    }
    let issues: Vec<_> = drills(board, items)
        .into_iter()
        .filter_map(|drill| {
            let tools = if drill.plated { plated? } else { mechanical? };
            let diameter = (drill.shape.radius * 2.0).round() as i32;
            tools.binary_search(&diameter).is_err().then(|| {
                json!({
                    "id":drill.id,"kind":if drill.plated {"plated"} else {"mechanical"},
                    "tool_um":diameter,"slotted":drill.slot
                })
            })
        })
        .collect();
    Some(
        json!({"plated_tools_um":plated,"mechanical_tools_um":mechanical,
        "issue_count":issues.len(),"issues":issues}),
    )
}

pub(super) fn paste_clearance(
    board: &Board,
    items: &[Item<'_>],
    minimum: i32,
) -> serde_json::Value {
    use serde_json::json;
    let stencil = match crate::apertures::Stencil::build(board, None) {
        Ok(stencil) => stencil,
        Err(error) => {
            return json!({"minimum_um":minimum,"issue_count":0,"issues":[],"diagnostic":error.to_string()});
        }
    };
    let drills = drills(board, items);
    let mut issues = Vec::new();
    for (side, openings) in stencil.layers {
        for opening in openings {
            for drill in &drills {
                if drill.shape.layers.includes_face(side)
                    && opening.shape.near(&drill.shape, f64::from(minimum))
                {
                    let gap = opening.shape.gap(&drill.shape);
                    if gap < f64::from(minimum) {
                        issues.push(json!({"pad":opening.id,"side":side,"drill":drill.id,"actual_um":gap.round() as i32}));
                    }
                }
            }
        }
    }
    json!({"minimum_um":minimum,"issue_count":issues.len(),"issues":issues})
}
