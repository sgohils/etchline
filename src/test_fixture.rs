//! Board-local production test fixture inputs.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct TestFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    datum_sets: BTreeMap<String, DatumSet>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    spring_checks: BTreeMap<String, SpringCheck>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    support_posts: BTreeMap<String, SupportPost>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    force_budgets: BTreeMap<String, ForceBudget>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    drill_charts: BTreeMap<String, DrillChart>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DatumSet {
    origin_hole: String,
    x_axis_hole: String,
    orientation_hole: String,
}

impl DatumSet {
    fn hole_ids(&self) -> [&str; 3] {
        [&self.origin_hole, &self.x_axis_hole, &self.orientation_hole]
    }

    fn validate(&self, board: &Board) -> Result<()> {
        let holes = self.hole_ids();
        if holes.into_iter().collect::<BTreeSet<_>>().len() != 3 {
            return Err("a fixture datum set requires three distinct tooling holes".into());
        }
        for name in holes {
            if board.holes.get(name).is_none_or(|hole| hole.slot.is_some()) {
                return Err(format!("datum {name:?} must name a round mechanical hole").into());
            }
        }
        Ok(())
    }
}

impl TestFixture {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_datums()
            && !self.has_spring_checks()
            && !self.has_support_posts()
            && !self.has_force_budgets()
            && !self.has_drill_charts()
    }

    pub(crate) fn datum_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let datums = self
            .datum_sets
            .get(name)
            .ok_or_else(|| format!("unknown fixture datum set {name:?}"))?;
        datums.validate(board)?;
        let holes = datums.hole_ids();
        let [origin, axis, orientation] = holes.map(|name| board.holes[name].center());
        let vector = |point: crate::model::Point| -> [i64; 2] {
            std::array::from_fn(|index| i64::from(point[index]) - i64::from(origin[index]))
        };
        let x_axis = vector(axis);
        let third = vector(orientation);
        let cross = i128::from(x_axis[0]) * i128::from(third[1])
            - i128::from(x_axis[1]) * i128::from(third[0]);
        if cross == 0 {
            return Err(format!(
                "fixture datum set {name:?} has coincident or collinear hole centers"
            )
            .into());
        }
        let orientation_sign = if cross > 0 { 1 } else { -1 };
        let y_axis = [-orientation_sign * x_axis[1], orientation_sign * x_axis[0]];
        Ok(serde_json::json!({
            "revision":revision,"datum_id":name,"inputs":datums,"source_holes":holes,
            "origin_um":origin,"axis_vectors_um":{"x":x_axis,"y":y_axis},
            "orientation_hole_um":orientation,"outcome":"frame_resolved",
        }))
    }

    pub(crate) fn has_datums(&self) -> bool {
        !self.datum_sets.is_empty()
    }

    pub(crate) fn spring_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let check = self
            .spring_checks
            .get(name)
            .ok_or_else(|| format!("unknown fixture spring check {name:?}"))?;
        let compression = i64::from(check.free_height_um) - i64::from(check.working_height_um);
        let minimum_margin = compression - i64::from(check.minimum_compression_um);
        let maximum_margin = i64::from(check.maximum_compression_um) - compression;
        let outcome = if minimum_margin < 0 {
            "under_compressed"
        } else if maximum_margin < 0 {
            "over_compressed"
        } else {
            "within_limits"
        };
        Ok(serde_json::json!({
            "revision":revision,"check_id":name,"inputs":check,"compression_um":compression,
            "minimum_margin_um":minimum_margin,"maximum_margin_um":maximum_margin,"outcome":outcome,
        }))
    }

    pub(crate) fn has_spring_checks(&self) -> bool {
        !self.spring_checks.is_empty()
    }

    pub(crate) fn support_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        use crate::{
            geometry::point_distance,
            model::Side,
            profile::{contains, edges},
        };
        let post = self
            .support_posts
            .get(name)
            .ok_or_else(|| format!("unknown fixture support post {name:?}"))?;
        let radius = f64::from(post.diameter_um) / 2.0;
        let courtyards = crate::placement::courtyards(board);
        let touched: Vec<_> = courtyards
            .outlines
            .iter()
            .filter_map(|(component, faces)| {
                let contours = faces.get(&Side::Bottom)?;
                contours
                    .iter()
                    .any(|contour| {
                        contains(contour, post.at_um)
                            || edges(contour)
                                .any(|(a, b)| point_distance(post.at_um, a, b) <= radius)
                    })
                    .then_some(*component)
            })
            .collect();
        let unknown: Vec<_> = courtyards
            .missing
            .into_iter()
            .filter(|component| board.components[*component].side == Side::Bottom)
            .collect();
        let outcome = if !touched.is_empty() {
            "overlaps_bottom_courtyard"
        } else if !unknown.is_empty() {
            "incomplete_courtyard_data"
        } else {
            "clear_of_bottom_courtyards"
        };
        Ok(serde_json::json!({
            "revision":revision,"post_id":name,"inputs":post,"affected_components":touched,
            "components_missing_courtyard":unknown,"outcome":outcome,
        }))
    }

    pub(crate) fn has_support_posts(&self) -> bool {
        !self.support_posts.is_empty()
    }

    pub(crate) fn force_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let budget = self
            .force_budgets
            .get(name)
            .ok_or_else(|| format!("unknown fixture force budget {name:?}"))?;
        let total = budget
            .spring_forces_mn
            .values()
            .map(|force| u64::from(*force))
            .sum::<u64>();
        let contributions: Vec<_> = budget.spring_forces_mn.iter().map(|(spring,force)| {
            serde_json::json!({"spring_id":spring,"pad":self.spring_checks[spring].pad,"force_mn":force})
        }).collect();
        let excess = total.saturating_sub(budget.limit_mn);
        Ok(serde_json::json!({
            "revision":revision,"budget_id":name,"spring_forces":contributions,"limit_mn":budget.limit_mn,
            "total_force_mn":total,"excess_mn":excess,
            "outcome":if excess > 0 { "over_limit" } else { "within_limit" },
        }))
    }

    pub(crate) fn force_budget_ids(&self) -> impl Iterator<Item = &str> {
        self.force_budgets.keys().map(String::as_str)
    }

    pub(crate) fn has_force_budgets(&self) -> bool {
        !self.force_budgets.is_empty()
    }

    pub(crate) fn drill_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let chart = self
            .drill_charts
            .get(name)
            .ok_or_else(|| format!("unknown fixture drill chart {name:?}"))?;
        let mut centers = BTreeMap::new();
        let mut holes = Vec::with_capacity(chart.probe_diameters_um.len());
        for (index, (probe, diameter)) in chart.probe_diameters_um.iter().enumerate() {
            let pad_id = &self.spring_checks[probe].pad;
            let pad = board.pad(pad_id)?;
            let center: crate::model::Point =
                std::array::from_fn(|axis| i32::midpoint(pad.a[axis], pad.b[axis]));
            if let Some(other) = centers.insert(center, probe) {
                return Err(format!(
                    "fixture probes {other:?} and {probe:?} share one drill center"
                )
                .into());
            }
            holes.push(serde_json::json!({
                "number":index+1,"probe_id":probe,"pad":pad_id,"at_um":center,"diameter_um":diameter,
            }));
        }
        Ok(serde_json::json!({
            "revision":revision,"chart_id":name,"inputs":chart,"holes":holes,"outcome":"holes_numbered",
        }))
    }

    pub(crate) fn has_drill_charts(&self) -> bool {
        !self.drill_charts.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, datums) in &self.datum_sets {
            id(name)?;
            datums.validate(board)?;
        }
        for (name, check) in &self.spring_checks {
            id(name)?;
            check.validate(board)?;
        }
        for (name, post) in &self.support_posts {
            id(name)?;
            post.validate()?;
        }
        for (name, budget) in &self.force_budgets {
            id(name)?;
            budget.validate(self)?;
        }
        for (name, chart) in &self.drill_charts {
            id(name)?;
            chart.validate(self)?;
        }
        Ok(())
    }
}

/// Assign round mechanical holes as the origin, X axis and orientation references.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFixtureDatums {
    id: String,
    datums: DatumSet,
}

impl SetFixtureDatums {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.datums.validate(board)?;
        board.test_fixture.datum_sets.insert(self.id, self.datums);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SpringCheck {
    pad: String,
    free_height_um: u32,
    working_height_um: u32,
    minimum_compression_um: u32,
    maximum_compression_um: u32,
}

impl SpringCheck {
    fn validate(&self, board: &Board) -> Result<()> {
        board.pad(&self.pad)?;
        if self.free_height_um == 0 || self.working_height_um == 0 {
            return Err("spring free and working heights must be positive".into());
        }
        if self.minimum_compression_um > self.maximum_compression_um
            || self.maximum_compression_um > self.free_height_um
        {
            return Err(
                "spring compression bounds must be ordered and fit within the free height".into(),
            );
        }
        Ok(())
    }
}

/// Store the spring heights and allowable compression at a test pad.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFixtureSpringCheck {
    id: String,
    check: SpringCheck,
}

impl SetFixtureSpringCheck {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.check.validate(board)?;
        board.test_fixture.spring_checks.insert(self.id, self.check);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SupportPost {
    at_um: crate::model::Point,
    diameter_um: u32,
}

impl SupportPost {
    fn validate(&self) -> Result<()> {
        if self
            .at_um
            .iter()
            .any(|axis| !(-crate::model::LIMIT..=crate::model::LIMIT).contains(axis))
        {
            return Err("support post at_um is outside the board coordinate limit".into());
        }
        if !(1..=25_000).contains(&self.diameter_um) {
            return Err("support post diameter must be between 1 and 25000 micrometers".into());
        }
        Ok(())
    }
}

/// Store a circular fixture support intended to contact the underside of the board.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFixtureSupportPost {
    id: String,
    post: SupportPost,
}

impl SetFixtureSupportPost {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.post.validate()?;
        board.test_fixture.support_posts.insert(self.id, self.post);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ForceBudget {
    limit_mn: u64,
    spring_forces_mn: BTreeMap<String, u32>,
}

impl ForceBudget {
    fn validate(&self, fixture: &TestFixture) -> Result<()> {
        if !(1..=1000).contains(&self.spring_forces_mn.len()) {
            return Err("fixture force budget requires 1 to 1000 spring forces".into());
        }
        for spring in self.spring_forces_mn.keys() {
            if !fixture.spring_checks.contains_key(spring) {
                return Err(format!("unknown fixture spring {spring:?}").into());
            }
        }
        Ok(())
    }
}

/// Store the force limit and each nominated spring's force at operating travel.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFixtureForceBudget {
    id: String,
    budget: ForceBudget,
}

impl SetFixtureForceBudget {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.budget.validate(&board.test_fixture)?;
        board
            .test_fixture
            .force_budgets
            .insert(self.id, self.budget);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DrillChart {
    probe_diameters_um: BTreeMap<String, u32>,
}

impl DrillChart {
    fn validate(&self, fixture: &TestFixture) -> Result<()> {
        if !(1..=1000).contains(&self.probe_diameters_um.len()) {
            return Err("a fixture drill chart requires 1 to 1000 nominated probes".into());
        }
        for (probe, diameter) in &self.probe_diameters_um {
            if !fixture.spring_checks.contains_key(probe) {
                return Err(format!("unknown fixture probe {probe:?}").into());
            }
            if !(1..=25_000).contains(diameter) {
                return Err(format!(
                    "fixture drill diameter for {probe:?} must be 1 to 25000 micrometers"
                )
                .into());
            }
        }
        Ok(())
    }
}

/// Store the selected fixture probes and their plate-drill diameters.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFixtureDrillChart {
    id: String,
    chart: DrillChart,
}

impl SetFixtureDrillChart {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.chart.validate(&board.test_fixture)?;
        board.test_fixture.drill_charts.insert(self.id, self.chart);
        Ok(())
    }
}
