//! Authored power budget inputs and deterministic estimates.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::{NonZeroU32, NonZeroU64},
};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PowerBudgets {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    operating_modes: BTreeMap<String, BTreeMap<String, OperatingMode>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    duty_profiles: BTreeMap<String, BTreeMap<String, DutyProfile>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    converter_stages: BTreeMap<String, BTreeMap<String, ConverterStage>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    load_groups: BTreeMap<String, BTreeMap<String, LoadGroup>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    supply_limits: BTreeMap<String, BTreeMap<String, SupplyLimit>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct OperatingMode {
    currents_ua: BTreeMap<String, u64>,
}

impl OperatingMode {
    fn total_ua(&self) -> Result<u64> {
        self.currents_ua.values().try_fold(0u64, |total, &load| {
            total
                .checked_add(load)
                .ok_or_else(|| "operating mode current arithmetic overflow".into())
        })
    }

    fn validate(&self) -> Result<()> {
        for load in self.currents_ua.keys() {
            id(load)?;
        }
        Ok(())
    }
}

const FULL_DUTY_PPM: u64 = 1_000_000;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DutyProfile {
    mode_ppm: BTreeMap<String, u32>,
}

impl DutyProfile {
    fn validate(&self, operating_modes: &BTreeMap<String, OperatingMode>) -> Result<u64> {
        let mut used = 0;
        for (mode_id, &fraction) in &self.mode_ppm {
            if !operating_modes.contains_key(mode_id) {
                return Err(format!("duty profile names unknown mode {mode_id:?}").into());
            }
            used += u64::from(fraction);
            if used > FULL_DUTY_PPM {
                return Err("duty fractions exceed 100 percent".into());
            }
        }
        Ok(used)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ConverterStage {
    mode_id: String,
    output_mv: NonZeroU32,
    efficiency_ppm: NonZeroU32,
}

impl ConverterStage {
    fn validate(&self, modes: &BTreeMap<String, OperatingMode>) -> Result<()> {
        if !modes.contains_key(&self.mode_id) {
            return Err(format!("converter names unknown mode {:?}", self.mode_id).into());
        }
        if u64::from(self.efficiency_ppm.get()) > FULL_DUTY_PPM {
            return Err("converter efficiency exceeds 100 percent".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct LoadGroup {
    simultaneous_modes: BTreeSet<String>,
    exclusive_modes: BTreeSet<String>,
}

#[derive(Serialize)]
struct ModePeak<'a> {
    mode_id: &'a str,
    current_ua: u64,
}

#[derive(Serialize)]
struct LoadGroupPeak<'a> {
    simultaneous: Vec<ModePeak<'a>>,
    exclusive: Vec<ModePeak<'a>>,
    selected_exclusive_mode: Option<&'a str>,
    peak_ua: u64,
}

impl LoadGroup {
    fn validate(&self, modes: &BTreeMap<String, OperatingMode>) -> Result<()> {
        if self.simultaneous_modes.is_empty() && self.exclusive_modes.is_empty() {
            return Err("power load group needs at least one mode".into());
        }
        if let Some(duplicate) = self
            .simultaneous_modes
            .intersection(&self.exclusive_modes)
            .next()
        {
            return Err(format!("mode {duplicate:?} is both simultaneous and exclusive").into());
        }
        for mode_id in self.simultaneous_modes.union(&self.exclusive_modes) {
            if !modes.contains_key(mode_id) {
                return Err(format!("power load group names unknown mode {mode_id:?}").into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SupplyLimit {
    group_id: String,
    limit_ua: NonZeroU64,
}

impl PowerBudgets {
    fn modes(&self, budget_id: &str) -> Result<&BTreeMap<String, OperatingMode>> {
        self.operating_modes
            .get(budget_id)
            .ok_or_else(|| format!("unknown power budget {budget_id:?}").into())
    }

    pub(crate) fn operating_mode_report(
        &self,
        revision: u64,
        budget_id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;
        let modes = self.modes(budget_id)?.iter().map(|(mode_id, mode)| {
            Ok(json!({"mode_id":mode_id,"currents_ua":mode.currents_ua,"total_ua":mode.total_ua()?}))
        }).collect::<Result<Vec<_>>>()?;
        Ok(json!({"revision":revision,"budget_id":budget_id,"outcome":"calculated","modes":modes}))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.operating_modes.is_empty()
    }

    pub(crate) fn duty_profile_report(
        &self,
        revision: u64,
        budget: &str,
        profile_id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;

        let modes = self.modes(budget)?;
        let profile = self
            .duty_profiles
            .get(budget)
            .and_then(|profiles| profiles.get(profile_id))
            .ok_or_else(|| format!("unknown duty profile {profile_id:?} for budget {budget:?}"))?;
        let used = profile.validate(modes)?;
        let mut total = 0u128;
        let mut contributions = Vec::new();
        for (mode, &fraction) in &profile.mode_ppm {
            let current = modes[mode].total_ua()?;
            total += u128::from(current) * u128::from(fraction);
            contributions.push(json!({"mode_id":mode,"duty_ppm":fraction,"current_ua":current}));
        }
        let average_ua = u64::try_from(total.div_ceil(u128::from(FULL_DUTY_PPM)))?;
        Ok(json!({
            "revision":revision,"budget_id":budget,"profile_id":profile_id,
            "average_ua":average_ua,"unused_duty_ppm":FULL_DUTY_PPM-used,
            "contributions":contributions,
        }))
    }

    pub(crate) fn has_duty_profiles(&self) -> bool {
        !self.duty_profiles.is_empty()
    }

    pub(crate) fn converter_stage_report(
        &self,
        revision: u64,
        budget: &str,
        stage_id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;

        let modes = self.modes(budget)?;
        let stage = self
            .converter_stages
            .get(budget)
            .and_then(|stages| stages.get(stage_id))
            .ok_or_else(|| format!("unknown converter stage {stage_id:?} for budget {budget:?}"))?;
        stage.validate(modes)?;
        let current_ua = modes[&stage.mode_id].total_ua()?;
        let output_nw = current_ua
            .checked_mul(u64::from(stage.output_mv.get()))
            .ok_or("converter output power arithmetic overflow")?;
        let numerator = u128::from(output_nw) * u128::from(FULL_DUTY_PPM);
        let input_nw = u64::try_from(numerator.div_ceil(u128::from(stage.efficiency_ppm.get())))?;
        Ok(json!({
            "revision":revision,"budget_id":budget,"stage_id":stage_id,"stage":stage,
            "output_current_ua":current_ua,"output_nw":output_nw,"input_nw":input_nw,"loss_nw":input_nw-output_nw,
        }))
    }

    pub(crate) fn has_converter_stages(&self) -> bool {
        !self.converter_stages.is_empty()
    }

    fn load_group_peak(&self, budget: &str, group_id: &str) -> Result<LoadGroupPeak<'_>> {
        let modes = self.modes(budget)?;
        let group = self.require_load_group(budget, group_id)?;
        group.validate(modes)?;
        let mode_peaks = |ids: &BTreeSet<String>| {
            ids.iter()
                .map(|id| {
                    let (mode_id, mode) = modes
                        .get_key_value(id)
                        .ok_or_else(|| format!("unknown mode {id:?}"))?;
                    Ok(ModePeak {
                        mode_id,
                        current_ua: mode.total_ua()?,
                    })
                })
                .collect::<Result<Vec<_>>>()
        };
        let simultaneous = mode_peaks(&group.simultaneous_modes)?;
        let exclusive = mode_peaks(&group.exclusive_modes)?;
        let peak = exclusive.iter().rev().max_by_key(|peak| peak.current_ua);
        let selected_exclusive_mode = peak.map(|peak| peak.mode_id);
        let peak_ua = simultaneous.iter().try_fold(
            peak.map(|peak| peak.current_ua).unwrap_or(0),
            |total, mode| {
                total
                    .checked_add(mode.current_ua)
                    .ok_or("load group peak arithmetic overflow")
            },
        )?;
        Ok(LoadGroupPeak {
            simultaneous,
            exclusive,
            selected_exclusive_mode,
            peak_ua,
        })
    }

    pub(crate) fn load_group_report(
        &self,
        revision: u64,
        budget: &str,
        group_id: &str,
    ) -> Result<serde_json::Value> {
        let peak = self.load_group_peak(budget, group_id)?;
        Ok(serde_json::json!({
            "revision":revision,"budget_id":budget,"group_id":group_id,"peak":peak,
        }))
    }

    pub(crate) fn load_group_review(
        &self,
        revision: u64,
        budget: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;
        let definitions = self
            .load_groups
            .get(budget)
            .ok_or_else(|| format!("budget {budget:?} has no load groups"))?;
        let mut groups = Vec::new();
        let mut findings = Vec::new();
        for (id, definition) in definitions {
            let peak = self.load_group_peak(budget, id)?;
            if definition.exclusive_modes.len() > 1 {
                findings.push(json!({
                    "group_id":id,"code":"exclusive_loads_use_maximum",
                    "selected_mode":peak.selected_exclusive_mode,
                    "explanation":"Only the largest mutually exclusive load contributes to the simultaneous peak.",
                }));
            }
            groups.push(json!({"group_id":id,"group":definition,"peak":peak}));
        }
        Ok(json!({"revision":revision,"budget_id":budget,"groups":groups,"findings":findings}))
    }

    pub(crate) fn has_load_groups(&self) -> bool {
        !self.load_groups.is_empty()
    }

    pub(crate) fn supply_headroom_report(
        &self,
        revision: u64,
        budget: &str,
        source_id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;
        let source = self
            .supply_limits
            .get(budget)
            .and_then(|limits| limits.get(source_id))
            .ok_or_else(|| format!("unknown supply {source_id:?} for budget {budget:?}"))?;
        let peak = self.load_group_peak(budget, &source.group_id)?;
        let limit_ua = source.limit_ua.get();
        let shortfall_ua = peak.peak_ua.saturating_sub(limit_ua);
        let headroom_ua = limit_ua.saturating_sub(peak.peak_ua);
        Ok(json!({
            "revision":revision,"budget_id":budget,"source_id":source_id,"supply":source,
            "peak_ua":peak.peak_ua,"shortfall_ua":shortfall_ua,"headroom_ua":headroom_ua,
            "outcome":if shortfall_ua == 0 {"within_rating"} else {"exceeds_rating"},
        }))
    }

    pub(crate) fn has_supply_limits(&self) -> bool {
        !self.supply_limits.is_empty()
    }

    fn require_load_group(&self, budget: &str, group_id: &str) -> Result<&LoadGroup> {
        self.load_groups
            .get(budget)
            .and_then(|groups| groups.get(group_id))
            .ok_or_else(|| format!("unknown load group {group_id:?} for budget {budget:?}").into())
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (budget, modes) in &self.operating_modes {
            id(budget)?;
            for (mode_id, mode) in modes {
                id(mode_id)?;
                mode.validate()?;
            }
        }
        for (budget, profiles) in &self.duty_profiles {
            let modes = self.modes(budget)?;
            for (profile_id, profile) in profiles {
                id(profile_id)?;
                profile.validate(modes)?;
            }
        }
        for (budget, stages) in &self.converter_stages {
            let modes = self.modes(budget)?;
            for (stage_id, stage) in stages {
                id(stage_id)?;
                stage.validate(modes)?;
            }
        }
        for (budget, groups) in &self.load_groups {
            let modes = self.modes(budget)?;
            for (group_id, group) in groups {
                id(group_id)?;
                group.validate(modes)?;
            }
        }
        for (budget, limits) in &self.supply_limits {
            for (source_id, limit) in limits {
                id(source_id)?;
                self.require_load_group(budget, &limit.group_id)?;
            }
        }
        Ok(())
    }
}

/// Record component current draws in microamps for one operating mode.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPowerOperatingMode {
    budget_id: String,
    mode_id: String,
    mode: OperatingMode,
}

impl SetPowerOperatingMode {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.budget_id)?;
        id(&self.mode_id)?;
        self.mode.validate()?;
        board
            .power_budgets
            .operating_modes
            .entry(self.budget_id)
            .or_default()
            .insert(self.mode_id, self.mode);
        Ok(())
    }
}

/// Record mutually exclusive operating-mode fractions in parts per million.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPowerDutyProfile {
    budget_id: String,
    id: String,
    profile: DutyProfile,
}

impl SetPowerDutyProfile {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let budgets = &mut board.power_budgets;
        let modes = budgets.modes(&self.budget_id)?;
        self.profile.validate(modes)?;
        budgets
            .duty_profiles
            .entry(self.budget_id)
            .or_default()
            .insert(self.id, self.profile);
        Ok(())
    }
}

/// Record the operating mode, output voltage and efficiency of a converter.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPowerConverterStage {
    budget_id: String,
    id: String,
    stage: ConverterStage,
}

impl SetPowerConverterStage {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let budgets = &mut board.power_budgets;
        self.stage.validate(budgets.modes(&self.budget_id)?)?;
        budgets
            .converter_stages
            .entry(self.budget_id)
            .or_default()
            .insert(self.id, self.stage);
        Ok(())
    }
}

/// Group simultaneous loads with a set from which at most one mode can be active.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPowerLoadGroup {
    budget_id: String,
    id: String,
    group: LoadGroup,
}

impl SetPowerLoadGroup {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let budgets = &mut board.power_budgets;
        self.group.validate(budgets.modes(&self.budget_id)?)?;
        budgets
            .load_groups
            .entry(self.budget_id)
            .or_default()
            .insert(self.id, self.group);
        Ok(())
    }
}

/// Record a supply rating against one simultaneous load group.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPowerSupplyLimit {
    budget_id: String,
    id: String,
    supply: SupplyLimit,
}

impl SetPowerSupplyLimit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let budgets = &mut board.power_budgets;
        budgets.require_load_group(&self.budget_id, &self.supply.group_id)?;
        budgets
            .supply_limits
            .entry(self.budget_id)
            .or_default()
            .insert(self.id, self.supply);
        Ok(())
    }
}
