//! Authored power budget inputs and deterministic estimates.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, num::NonZeroU32};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PowerBudgets {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    operating_modes: BTreeMap<String, BTreeMap<String, OperatingMode>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    duty_profiles: BTreeMap<String, BTreeMap<String, DutyProfile>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    converter_stages: BTreeMap<String, BTreeMap<String, ConverterStage>>,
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
