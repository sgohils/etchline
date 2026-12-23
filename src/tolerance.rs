//! Project-local component tolerance studies in explicit electrical units.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const PARTS_PER_MILLION: u32 = 1_000_000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ToleranceStudies {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    ranges: BTreeMap<String, ComponentRange>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    correlations: BTreeMap<String, CorrelatedVariation>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    sample_sets: BTreeMap<String, SampleSet>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    corner_plans: BTreeMap<String, CornerPlan>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    yield_studies: BTreeMap<String, YieldStudy>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ComponentRange {
    unit: ElectricalUnit,
    nominal: u64,
    tolerance_ppm: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum ElectricalUnit {
    Microohm,
    Femtofarad,
    Picohenry,
}

impl ComponentRange {
    fn value_at(&self, position_ppm: i32) -> Result<u64> {
        let ppm = i128::from(PARTS_PER_MILLION);
        let denominator = ppm * ppm;
        let factor = denominator + i128::from(position_ppm) * i128::from(self.tolerance_ppm);
        let numerator = i128::from(self.nominal) * factor;
        // Round positive values to the nearest native unit, with half steps rounded up.
        Ok(u64::try_from((numerator + denominator / 2) / denominator)?)
    }

    fn bounds(&self) -> Result<(u64, u64)> {
        let nominal = u128::from(self.nominal);
        let ppm = u128::from(PARTS_PER_MILLION);
        let tolerance = u128::from(self.tolerance_ppm);
        // The integer endpoints enclose the exact fractional interval.
        let lower = nominal * (ppm - tolerance) / ppm;
        let upper = (nominal * (ppm + tolerance)).div_ceil(ppm);
        Ok((u64::try_from(lower)?, u64::try_from(upper)?))
    }

    fn validate(&self) -> Result<()> {
        if self.nominal == 0 || self.nominal > u64::MAX / 2 {
            return Err("component nominal must be positive and at most half the u64 range".into());
        }
        if self.tolerance_ppm > PARTS_PER_MILLION {
            return Err("component tolerance_ppm cannot exceed 1000000".into());
        }
        Ok(())
    }
}

impl ToleranceStudies {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_ranges()
            && !self.has_correlations()
            && !self.has_sample_sets()
            && !self.has_corner_plans()
            && !self.has_yield_studies()
    }

    fn range(&self, name: &str) -> Result<&ComponentRange> {
        self.ranges
            .get(name)
            .ok_or_else(|| format!("unknown component tolerance {name:?}").into())
    }

    pub(crate) fn yield_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let study = self
            .yield_studies
            .get(name)
            .ok_or_else(|| format!("unknown tolerance yield study {name:?}"))?;
        let total = u64::try_from(study.cases.len())?;
        let passes = u64::try_from(
            study
                .cases
                .values()
                .filter(|outcome| **outcome == CaseOutcome::Pass)
                .count(),
        )?;
        let failures = total - passes;
        let yield_ppm = passes * u64::from(PARTS_PER_MILLION) / total;
        Ok(serde_json::json!({
            "revision":revision,"study_id":name,"cases":study.cases,
            "total":total,"passes":passes,"failures":failures,"yield_ppm":yield_ppm,
        }))
    }

    pub(crate) fn corner_plan_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let plan = self
            .corner_plans
            .get(name)
            .ok_or_else(|| format!("unknown tolerance corner plan {name:?}"))?;
        let mut assignments = BTreeMap::<&BTreeMap<String, u64>, Vec<&str>>::new();
        for (corner, values) in &plan.corners {
            assignments.entry(values).or_default().push(corner.as_str());
        }
        let runs: Vec<_> = assignments
            .into_iter()
            .map(|(values, source_ids)| {
                serde_json::json!({
                    "values":values,"source_corner_ids":source_ids,
                })
            })
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"plan_id":name,"source_corner_count":plan.corners.len(),
            "run_count":runs.len(),"runs":runs,
        }))
    }

    pub(crate) fn sample_set_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let samples = self
            .sample_sets
            .get(name)
            .ok_or_else(|| format!("unknown tolerance sample set {name:?}"))?;
        let variation = self.correlation(&samples.variation_id)?;
        let mut state = samples.seed;
        let mut draws = Vec::with_capacity(usize::from(samples.sample_count));
        for index in 0..samples.sample_count {
            let position = samples.algorithm.next_position(&mut state)?;
            let values = variation
                .members
                .iter()
                .map(|member| {
                    let range = self.range(member)?;
                    Ok((member, range.value_at(position)?))
                })
                .collect::<Result<BTreeMap<_, _>>>()?;
            draws.push(serde_json::json!({"index":index,"position_ppm":position,"values":values}));
        }
        Ok(serde_json::json!({
            "revision":revision,"sample_set_id":name,"inputs":samples,"draws":draws,
        }))
    }

    fn correlation(&self, name: &str) -> Result<&CorrelatedVariation> {
        self.correlations
            .get(name)
            .ok_or_else(|| format!("unknown correlated tolerance {name:?}").into())
    }

    pub(crate) fn correlation_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let variation = self.correlation(name)?;
        let members = variation
            .members
            .iter()
            .map(|name| {
                let range = self.range(name)?;
                Ok(serde_json::json!({
                    "component":name,"unit":range.unit,"nominal":range.nominal,
                    "value":range.value_at(variation.position_ppm)?,
                }))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(serde_json::json!({
            "revision":revision,"variation_id":name,"position_ppm":variation.position_ppm,"members":members,
        }))
    }

    pub(crate) fn component_range_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let range = self.range(name)?;
        let (lower, upper) = range.bounds()?;
        Ok(serde_json::json!({
            "revision":revision,"component":name,"inputs":range,
            "unit":range.unit,"lower":lower,"upper":upper,"outcome":"bounded",
        }))
    }

    pub(crate) fn has_yield_studies(&self) -> bool {
        !self.yield_studies.is_empty()
    }

    pub(crate) fn has_corner_plans(&self) -> bool {
        !self.corner_plans.is_empty()
    }

    pub(crate) fn has_sample_sets(&self) -> bool {
        !self.sample_sets.is_empty()
    }

    pub(crate) fn has_correlations(&self) -> bool {
        !self.correlations.is_empty()
    }

    pub(crate) fn has_ranges(&self) -> bool {
        !self.ranges.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (component, range) in &self.ranges {
            id(component)?;
            range.validate()?;
        }
        for (name, correlation) in &self.correlations {
            id(name)?;
            correlation.validate(self)?;
        }
        for (name, samples) in &self.sample_sets {
            id(name)?;
            samples.validate(self)?;
        }
        for (name, plan) in &self.corner_plans {
            id(name)?;
            plan.validate(self)?;
        }
        for (name, study) in &self.yield_studies {
            id(name)?;
            study.validate()?;
        }
        Ok(())
    }
}

/// Store a nominal electrical value and a symmetric tolerance in parts per million.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetComponentTolerance {
    component: String,
    range: ComponentRange,
}

impl SetComponentTolerance {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.component)?;
        self.range.validate()?;
        board
            .tolerance_studies
            .ranges
            .insert(self.component, self.range);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CorrelatedVariation {
    members: BTreeSet<String>,
    position_ppm: i32,
}

impl CorrelatedVariation {
    fn validate(&self, studies: &ToleranceStudies) -> Result<()> {
        if !(2..=1000).contains(&self.members.len()) {
            return Err("a correlated tolerance variation needs 2 to 1000 component ranges".into());
        }
        if self.position_ppm.unsigned_abs() > PARTS_PER_MILLION {
            return Err(
                "correlated tolerance position_ppm must be from -1000000 to 1000000".into(),
            );
        }
        for member in &self.members {
            studies.range(member)?;
        }
        Ok(())
    }
}

/// Save a common position within the tolerance interval for matched parts.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetCorrelatedTolerance {
    id: String,
    variation: CorrelatedVariation,
}

impl SetCorrelatedTolerance {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.variation.validate(&board.tolerance_studies)?;
        board
            .tolerance_studies
            .correlations
            .insert(self.id, self.variation);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SampleSet {
    variation_id: String,
    seed: u64,
    sample_count: u16,
    algorithm: SampleAlgorithm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum SampleAlgorithm {
    Splitmix64V1,
}

impl SampleAlgorithm {
    fn next_position(self, state: &mut u64) -> Result<i32> {
        let bits = match self {
            Self::Splitmix64V1 => {
                *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
                let mut mixed = *state;
                mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                mixed ^ (mixed >> 31)
            }
        };
        // Multiply high maps the simulation draw to both endpoints of the ppm interval.
        let width = u128::from(2 * PARTS_PER_MILLION + 1);
        let index = i32::try_from((u128::from(bits) * width) >> 64)?;
        Ok(index - i32::try_from(PARTS_PER_MILLION)?)
    }
}

impl SampleSet {
    fn validate(&self, studies: &ToleranceStudies) -> Result<()> {
        let variation = studies.correlation(&self.variation_id)?;
        if self.sample_count == 0
            || usize::from(self.sample_count) * variation.members.len() > 10_000
        {
            return Err("a tolerance sample set requires at least one draw and at most 10000 component values".into());
        }
        Ok(())
    }
}

/// Save reproducible sampled positions for a named correlation group.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetToleranceSampleSet {
    id: String,
    samples: SampleSet,
}

impl SetToleranceSampleSet {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.samples.validate(&board.tolerance_studies)?;
        board
            .tolerance_studies
            .sample_sets
            .insert(self.id, self.samples);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CornerPlan {
    corners: BTreeMap<String, BTreeMap<String, u64>>,
}

impl CornerPlan {
    fn validate(&self, studies: &ToleranceStudies) -> Result<()> {
        let components = self
            .corners
            .values()
            .next()
            .ok_or("tolerance corner plan needs a corner")?;
        if components.is_empty() || components.len() > 32 || self.corners.len() > 1000 {
            return Err(
                "tolerance corner plan supports 1 to 32 components and at most 1000 corners".into(),
            );
        }
        for (name, values) in &self.corners {
            id(name)?;
            if !components.keys().eq(values.keys()) {
                return Err(
                    format!("tolerance corner {name:?} must assign the same components").into(),
                );
            }
            for (component, value) in values {
                let (lower, upper) = studies.range(component)?.bounds()?;
                if *value != lower && *value != upper {
                    return Err(format!(
                        "tolerance corner {name:?} must assign an endpoint to {component:?}"
                    )
                    .into());
                }
            }
        }
        Ok(())
    }
}

/// Store named endpoint assignments for a tolerance corner study.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetToleranceCornerPlan {
    id: String,
    plan: CornerPlan,
}

impl SetToleranceCornerPlan {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.plan.validate(&board.tolerance_studies)?;
        board
            .tolerance_studies
            .corner_plans
            .insert(self.id, self.plan);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct YieldStudy {
    cases: BTreeMap<String, CaseOutcome>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum CaseOutcome {
    Pass,
    Fail,
}

impl YieldStudy {
    fn validate(&self) -> Result<()> {
        if !(1..=10_000).contains(&self.cases.len()) {
            return Err("a tolerance yield study requires 1 to 10000 measured cases".into());
        }
        for name in self.cases.keys() {
            id(name)?;
        }
        Ok(())
    }
}

/// Store case-level measured pass or fail results for a yield study.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetToleranceYieldStudy {
    id: String,
    study: YieldStudy,
}

impl SetToleranceYieldStudy {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.study.validate()?;
        board
            .tolerance_studies
            .yield_studies
            .insert(self.id, self.study);
        Ok(())
    }
}
