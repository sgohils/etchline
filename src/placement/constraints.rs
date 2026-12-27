use crate::geometry::Issue;
use crate::model::{Board, ComponentTransform, Point, Result, Side};
use crate::profile::Segment;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Constraints {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    connectors: BTreeMap<String, Connector>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    distances: BTreeMap<String, PadDistance>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    corridors: BTreeMap<String, Corridor>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    decoupling: BTreeMap<String, PadDistance>,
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
            && self.distances.is_empty()
            && self.corridors.is_empty()
            && self.decoupling.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (id, connector) in &self.connectors {
            connector.validate(board, id)?;
        }
        for (id, rule) in &self.distances {
            crate::model::id(id)?;
            rule.validate(board)?;
        }
        for (id, rule) in &self.corridors {
            crate::model::id(id)?;
            rule.validate(board)?;
        }
        for (id, rule) in &self.decoupling {
            crate::model::id(id)?;
            validate_decoupling(board, rule)?;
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
        || matches!(code, "placement_pad_distance" | "placement_corridor")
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
    for (id, rule) in &board.placement_constraints.distances {
        let [a, b] = &rule.pads;
        let Ok((first, second)) = board.pad(a).and_then(|first| Ok((first, board.pad(b)?))) else {
            continue;
        };
        let distance = separation(first.a, second.a);
        if distance > f64::from(rule.maximum_um) {
            let mut issue = placement_issue(
                "placement_pad_distance",
                component(a),
                format!("distance/{id}"),
                first.side,
                Some(distance.round() as i32),
                Some(rule.maximum_um),
            );
            issue.items.insert(1, component(b).to_owned());
            issues.push(issue);
        }
    }
    for (id, corridor) in &board.placement_constraints.corridors {
        use crate::pour::polygon::{boolean, corners};
        use i_overlay::core::overlay_rule::OverlayRule::Intersect;
        let boundary = corners(corridor.bounds).to_vec();
        for (reference, faces) in outlines {
            if corridor.allow.contains(*reference) {
                continue;
            }
            for (side, contours) in faces {
                if contours
                    .iter()
                    .any(|contour| !boolean([contour], [&boundary], Intersect).is_empty())
                {
                    let mut issue = placement_issue(
                        "placement_corridor",
                        reference,
                        format!("corridor/{id}"),
                        *side,
                        None,
                        None,
                    );
                    issue.net = Some(corridor.net.clone());
                    issues.push(issue);
                }
            }
        }
    }
    issues
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PadDistance {
    pads: [String; 2],
    maximum_um: i32,
}

fn component(endpoint: &str) -> &str {
    endpoint
        .split_once('.')
        .map_or(endpoint, |(reference, _)| reference)
}

fn separation(a: Point, b: Point) -> f64 {
    f64::from(a[0] - b[0]).hypot(f64::from(a[1] - b[1]))
}

impl PadDistance {
    fn validate(&self, board: &Board) -> Result<()> {
        if component(&self.pads[0]) == component(&self.pads[1])
            || !(1..=crate::model::LIMIT).contains(&self.maximum_um)
        {
            return Err(
                "placement distance requires pads on different components and a positive distance"
                    .into(),
            );
        }
        board.pad(&self.pads[0])?;
        board.pad(&self.pads[1])?;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DistanceInput {
    id: String,
    pads: [String; 2],
    maximum_mm: Option<f64>,
    maximum: Option<super::measured::Length>,
}

impl DistanceInput {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        crate::model::id(&self.id)?;
        let maximum_um = match (self.maximum_mm, self.maximum) {
            (Some(mm), None) => crate::model::size(mm)?,
            (None, Some(length)) => length.size()?,
            _ => return Err("supply exactly one of maximum_mm or maximum".into()),
        };
        let distance = PadDistance {
            pads: self.pads,
            maximum_um,
        };
        distance.validate(board)?;
        board
            .placement_constraints
            .distances
            .insert(self.id, distance);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Corridor {
    net: String,
    bounds: crate::model::Rect,
    allow: BTreeSet<String>,
}

impl Corridor {
    fn validate(&self, board: &Board) -> Result<()> {
        board.require_net(&self.net)?;
        let endpoints = &board.nets[&self.net];
        for allowed in &self.allow {
            if !endpoints
                .iter()
                .any(|endpoint| component(endpoint) == allowed)
            {
                return Err(format!(
                    "corridor allows {allowed}, which is not an endpoint of {}",
                    self.net
                )
                .into());
            }
        }
        if (0..2).any(|i| {
            self.bounds.min[i] >= self.bounds.max[i]
                || self.bounds.min[i] < -crate::model::LIMIT
                || self.bounds.max[i] > crate::model::LIMIT
        }) {
            return Err("invalid placement corridor bounds".into());
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorridorInput {
    id: String,
    net: String,
    min: [f64; 2],
    max: [f64; 2],
    allow: BTreeSet<String>,
}

impl CorridorInput {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        crate::model::id(&self.id)?;
        let rule = Corridor {
            net: self.net,
            bounds: crate::model::Rect::from_mm(self.min, self.max)?,
            allow: self.allow,
        };
        rule.validate(board)?;
        board.placement_constraints.corridors.insert(self.id, rule);
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecouplingInput {
    id: String,
    supply_pad: String,
    capacitor_pad: String,
    target_mm: f64,
}

fn validate_decoupling(board: &Board, rule: &PadDistance) -> Result<()> {
    rule.validate(board)?;
    let resolved = board.resolved_net_names();
    let assigned = |pad: &str| {
        board
            .nets
            .iter()
            .find_map(|(net, pads)| pads.contains(pad).then(|| resolved.get(net)).flatten())
    };
    let first = assigned(&rule.pads[0]);
    if first.is_none() || first != assigned(&rule.pads[1]) {
        return Err("selected decoupling pads must share a resolved supply net".into());
    }
    Ok(())
}

impl DecouplingInput {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        crate::model::id(&self.id)?;
        let rule = PadDistance {
            pads: [self.supply_pad, self.capacitor_pad],
            maximum_um: crate::model::size(self.target_mm)?,
        };
        validate_decoupling(board, &rule)?;
        board.placement_constraints.decoupling.insert(self.id, rule);
        Ok(())
    }
}

fn decoupling_rows(board: &Board) -> impl Iterator<Item = (&str, &PadDistance, i64)> {
    board
        .placement_constraints
        .decoupling
        .iter()
        .filter_map(|(id, rule)| {
            let [a, b] = &rule.pads;
            let distance = separation(board.pad(a).ok()?.a, board.pad(b).ok()?.a).round() as i64;
            Some((id.as_str(), rule, distance))
        })
}

pub(super) fn decoupling_penalty(board: &Board, reference: Option<&str>) -> u64 {
    decoupling_rows(board)
        .filter(|(_, rule, _)| {
            reference
                .is_none_or(|reference| rule.pads.iter().any(|pad| component(pad) == reference))
        })
        .map(|(_, rule, distance)| (distance - i64::from(rule.maximum_um)).max(0) as u64)
        .sum()
}

pub(crate) fn decoupling_cost(board: &Board) -> serde_json::Value {
    let results:BTreeMap<_,_>=decoupling_rows(board).map(|(id,rule,distance)|(id,serde_json::json!({
        "pads":rule.pads,"actual_um":distance,"target_um":rule.maximum_um,"penalty_um":(distance-i64::from(rule.maximum_um)).max(0)
    }))).collect();
    serde_json::json!({"penalty_um":decoupling_penalty(board,None),"pairs":results})
}

pub(crate) fn conflicts(issues: &[Issue]) -> serde_json::Value {
    report_conflicts(issues.iter())
}

pub(crate) fn conflicts_for_component(issues: &[Issue], component: &str) -> serde_json::Value {
    report_conflicts(issues.iter().filter(|issue| {
        let objects = issue.items.len().saturating_sub(1);
        issue.items[..objects].iter().any(|item| item == component)
    }))
}

fn report_conflicts<'a>(issues: impl Iterator<Item = &'a Issue>) -> serde_json::Value {
    use serde_json::json;
    let mut violations: Vec<_> = issues
        .filter(|issue| is_hard(issue.code))
        .map(|issue| {
            let excess = issue
                .actual_um
                .zip(issue.limit_um)
                .map(|(actual, limit)| actual - limit);
            (excess, issue)
        })
        .collect();
    violations.sort_by(|a, b| {
        a.0.unwrap_or(i64::MAX)
            .cmp(&b.0.unwrap_or(i64::MAX))
            .then_with(|| a.1.items.cmp(&b.1.items))
            .then_with(|| a.1.code.cmp(b.1.code))
    });
    let first=violations.first().map(|(excess,issue)|json!({"constraint":issue.items.last(),
        "code":issue.code,"measured_um":issue.actual_um,"limit_um":issue.limit_um,"excess_um":excess}));
    let all: Vec<_> = violations
        .into_iter()
        .map(|(excess, issue)| {
            json!({"constraint":issue.items.last(),
        "code":issue.code,"objects":issue.items,"excess_um":excess})
        })
        .collect();
    json!({"smallest_conflict":first,"conflicts":all})
}
