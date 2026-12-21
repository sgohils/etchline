use crate::geometry::Issue;
use crate::model::{Board, ComponentTransform, Point, Result, Side};
use crate::profile::Segment;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Constraints {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    connectors: BTreeMap<String, Connector>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Connector {
    segment: usize,
    facing: Facing,
    maximum_setback_um: i32,
    maximum_overhang_um: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Facing {
    Top,
    Bottom,
    Left,
    Right,
}

impl Facing {
    fn vector(self) -> Point {
        match self {
            Self::Top => [0, -1000],
            Self::Bottom => [0, 1000],
            Self::Left => [-1000, 0],
            Self::Right => [1000, 0],
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectorInput {
    component: String,
    segment: usize,
    facing: Facing,
    maximum_setback_mm: f64,
    maximum_overhang_mm: f64,
}

impl ConnectorInput {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let bounds = Connector {
            segment: self.segment,
            facing: self.facing,
            maximum_setback_um: crate::model::um(self.maximum_setback_mm)?,
            maximum_overhang_um: crate::model::um(self.maximum_overhang_mm)?,
        };
        bounds.validate(board, &self.component)?;
        board
            .placement_constraints
            .connectors
            .insert(self.component, bounds);
        Ok(())
    }
}

impl Constraints {
    pub(crate) fn is_empty(&self) -> bool {
        self.connectors.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (id, connector) in &self.connectors {
            connector.validate(board, id)?;
        }
        Ok(())
    }
}

fn outline_edge(board: &Board, segment: usize) -> Option<(Point, Point, f64)> {
    let outline = board.outline?;
    if let Some(profile) = &board.profile {
        let Segment::Line { start, end } = *profile.segments().get(segment)? else {
            return None;
        };
        Some((
            start,
            end,
            crate::profile::area2(&profile.outer).signum() as f64,
        ))
    } else {
        let vertices = crate::pour::polygon::corners(outline);
        Some((*vertices.get(segment)?, vertices[(segment + 1) % 4], 1.0))
    }
}

impl Connector {
    fn validate(&self, board: &Board, id: &str) -> Result<()> {
        if !board.components.contains_key(id)
            || outline_edge(board, self.segment).is_none()
            || [self.maximum_overhang_um, self.maximum_setback_um]
                .iter()
                .any(|amount| !(0..=crate::model::LIMIT).contains(amount))
        {
            return Err("connector placement needs a placed component, straight outline segment and nonnegative bounds".into());
        }
        Ok(())
    }
}

fn placement_issue(
    code: &'static str,
    id: &str,
    constraint: String,
    side: Side,
    actual: Option<i32>,
    limit: Option<i32>,
) -> Issue {
    Issue {
        code,
        reason: None,
        net: None,
        items: vec![id.to_owned(), constraint],
        at_um: None,
        side: Some(side),
        layer: None,
        actual_um: actual.map(i64::from),
        limit_um: limit.map(i64::from),
    }
}

pub(super) fn is_hard(code: &str) -> bool {
    code.starts_with("placement_connector_")
}

pub(super) fn findings(
    board: &Board,
    outlines: &BTreeMap<&str, BTreeMap<Side, Vec<Vec<Point>>>>,
) -> Vec<Issue> {
    let mut issues = Vec::new();
    for (id, rule) in &board.placement_constraints.connectors {
        let Some(component) = board.components.get(id) else {
            continue;
        };
        let label = format!("profile/outer/{}", rule.segment);
        let mut push = |code, actual, limit| {
            issues.push(placement_issue(
                code,
                id,
                label.clone(),
                component.side,
                actual,
                limit,
            ))
        };
        let Some((start, end, orientation)) = outline_edge(board, rule.segment) else {
            push("placement_connector_edge", None, None);
            continue;
        };
        let [dx, dy] = [f64::from(end[0] - start[0]), f64::from(end[1] - start[1])];
        let length = dx.hypot(dy);
        let outward = [orientation * dy / length, -orientation * dx / length];
        let relative = |point: Point| {
            point
                .iter()
                .enumerate()
                .map(|(i, v)| f64::from(v - start[i]) * outward[i])
                .sum::<f64>()
        };
        let front = outlines
            .get(id.as_str())
            .and_then(|sides| sides.get(&component.side))
            .into_iter()
            .flatten()
            .flat_map(|contour| contour.iter().copied())
            .map(relative)
            .reduce(f64::max);
        if let Some(front) = front {
            if front > f64::from(rule.maximum_overhang_um) {
                push(
                    "placement_connector_overhang",
                    Some(front.round() as i32),
                    Some(rule.maximum_overhang_um),
                );
            } else if front < -f64::from(rule.maximum_setback_um) {
                push(
                    "placement_connector_setback",
                    Some((-front).round() as i32),
                    Some(rule.maximum_setback_um),
                );
            }
        } else {
            push("placement_connector_courtyard", None, None);
        }
        let direction = ComponentTransform::from_component(component).point(rule.facing.vector());
        let facing: (f64, f64) = (
            f64::from(direction[0] - component.at[0]),
            f64::from(direction[1] - component.at[1]),
        );
        let forward = facing.0 * outward[0] + facing.1 * outward[1];
        let along = (f64::from(component.at[0] - start[0]) * dx
            + f64::from(component.at[1] - start[1]) * dy)
            / length;
        if !(0.0..=length).contains(&along) {
            push("placement_connector_edge", None, None);
        }
        if forward < facing.0.hypot(facing.1) * std::f64::consts::FRAC_1_SQRT_2 {
            push("placement_connector_facing", None, None);
        }
    }
    issues
}
