//! Persisted rail dependency plans for power sequencing review.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU64,
};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PowerSequencing {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    rail_sequences: BTreeMap<String, RailSequence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RailSequence {
    enable_dependencies: BTreeMap<String, BTreeSet<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    settling_us: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    reset_releases: BTreeMap<String, ResetRelease>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    shutdown_constraints: BTreeMap<String, ShutdownConstraint>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    brownout_cases: BTreeMap<String, BrownoutCase>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ResetRelease {
    rail: String,
    release_us: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ShutdownConstraint {
    after: BTreeSet<String>,
    reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct BrownoutCase {
    reset: String,
    dip_us: NonZeroU64,
    recovery_us: u64,
}

impl RailSequence {
    fn validate(&self) -> Result<()> {
        if self.enable_dependencies.is_empty() {
            return Err("power sequence needs at least one rail".into());
        }
        self.validate_settling_intervals(&self.settling_us)?;
        for (reset, release) in &self.reset_releases {
            self.validate_reset_release(reset, release)?;
        }
        for (rail, constraint) in &self.shutdown_constraints {
            self.validate_shutdown_constraint(rail, constraint)?;
        }
        for (id, case) in &self.brownout_cases {
            self.validate_brownout_case(id, case)?;
        }
        for (rail, prerequisites) in &self.enable_dependencies {
            id(rail)?;
            for prerequisite in prerequisites {
                if !self.enable_dependencies.contains_key(prerequisite) {
                    return Err(
                        format!("rail {rail:?} has unknown prerequisite {prerequisite:?}").into(),
                    );
                }
            }
        }
        Ok(())
    }
}

impl RailSequence {
    fn validate_shutdown_constraint(
        &self,
        rail: &str,
        constraint: &ShutdownConstraint,
    ) -> Result<()> {
        if !self.enable_dependencies.contains_key(rail) {
            return Err(format!("unknown shutdown rail {rail:?}").into());
        }
        if constraint.after.is_empty() || constraint.reason.trim().is_empty() {
            return Err("shutdown constraint requires prerequisites and a reason".into());
        }
        for prerequisite in &constraint.after {
            if !self.enable_dependencies.contains_key(prerequisite) {
                return Err(
                    format!("unknown shutdown prerequisite {prerequisite:?} for {rail:?}").into(),
                );
            }
        }
        Ok(())
    }

    fn validate_brownout_case(&self, case_id: &str, case: &BrownoutCase) -> Result<()> {
        id(case_id)?;
        let release = self
            .reset_releases
            .get(&case.reset)
            .ok_or_else(|| format!("brownout case names unknown reset {:?}", case.reset))?;
        if !self.settling_us.contains_key(&release.rail) {
            return Err(format!(
                "brownout rail {:?} requires an explicit settling interval",
                release.rail
            )
            .into());
        }
        Ok(())
    }

    fn validate_reset_release(&self, reset: &str, release: &ResetRelease) -> Result<()> {
        id(reset)?;
        if !self.enable_dependencies.contains_key(&release.rail) {
            return Err(
                format!("reset {reset:?} waits for unknown rail {:?}", release.rail).into(),
            );
        }
        Ok(())
    }

    fn validate_settling_intervals(&self, settling_us: &BTreeMap<String, u64>) -> Result<()> {
        for rail in settling_us.keys() {
            if !self.enable_dependencies.contains_key(rail) {
                return Err(format!("settling interval names unknown rail {rail:?}").into());
            }
        }
        Ok(())
    }
}

struct DependencyOrder<'a> {
    ready_order: Vec<&'a str>,
    blocked: BTreeSet<&'a str>,
    cycle: Vec<&'a str>,
}

fn dependency_order(
    dependencies: &BTreeMap<String, BTreeSet<String>>,
) -> Result<DependencyOrder<'_>> {
    let mut counts = BTreeMap::new();
    let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (rail, prerequisites) in dependencies {
        counts.insert(rail.as_str(), prerequisites.len());
        for prerequisite in prerequisites {
            dependents.entry(prerequisite).or_default().push(rail);
        }
    }
    let mut ready: BTreeSet<_> = counts
        .iter()
        .filter_map(|(&rail, &count)| (count == 0).then_some(rail))
        .collect();
    let mut ready_order = Vec::new();
    while let Some(rail) = ready.pop_first() {
        ready_order.push(rail);
        for dependent in dependents.get(rail).into_iter().flatten() {
            let count = counts
                .get_mut(dependent)
                .expect("dependent came from the graph");
            *count -= 1;
            if *count == 0 {
                ready.insert(dependent);
            }
        }
    }

    let blocked: BTreeSet<_> = counts
        .into_iter()
        .filter_map(|(rail, count)| (count != 0).then_some(rail))
        .collect();
    let mut cycle = Vec::new();
    if let Some(&start) = blocked.first() {
        let mut rail = start;
        let mut path = Vec::new();
        let mut positions = BTreeMap::new();
        loop {
            if let Some(&index) = positions.get(rail) {
                cycle.extend_from_slice(&path[index..]);
                break;
            }
            positions.insert(rail, path.len());
            path.push(rail);
            rail = dependencies[rail]
                .iter()
                .find(|prerequisite| blocked.contains(prerequisite.as_str()))
                .ok_or("blocked rail has no blocked prerequisite")?;
        }
    }
    Ok(DependencyOrder {
        ready_order,
        blocked,
        cycle,
    })
}

impl RailSequence {
    fn enable_order(&self) -> Result<DependencyOrder<'_>> {
        dependency_order(&self.enable_dependencies)
    }

    fn shutdown_dependencies(&self) -> BTreeMap<String, BTreeSet<String>> {
        let mut shutdown: BTreeMap<_, BTreeSet<_>> = self
            .enable_dependencies
            .keys()
            .map(|rail| (rail.clone(), BTreeSet::new()))
            .collect();
        for (rail, prerequisites) in &self.enable_dependencies {
            for prerequisite in prerequisites {
                shutdown
                    .get_mut(prerequisite)
                    .expect("prerequisite is a known rail")
                    .insert(rail.clone());
            }
        }
        for (rail, constraint) in &self.shutdown_constraints {
            shutdown
                .get_mut(rail)
                .expect("shutdown owner is a known rail")
                .extend(constraint.after.iter().cloned());
        }
        shutdown
    }
}

#[derive(Serialize)]
struct RailTiming<'a> {
    rail: &'a str,
    enable_us: u64,
    settling_us: u64,
    stable_us: u64,
}

impl RailSequence {
    fn settling_schedule(&self) -> Result<Vec<RailTiming<'_>>> {
        let order = self.enable_order()?;
        if !order.cycle.is_empty() {
            return Err(format!(
                "cannot schedule rails in enable cycle: {}",
                order.cycle.join(", ")
            )
            .into());
        }
        let mut stable_times = BTreeMap::new();
        let mut rails = Vec::new();
        for rail in order.ready_order {
            let enable_us = self.enable_dependencies[rail]
                .iter()
                .map(|prerequisite| stable_times[prerequisite.as_str()])
                .max()
                .unwrap_or(0u64);
            let settling_us = self.settling_us.get(rail).copied().unwrap_or(0);
            let stable_us = enable_us
                .checked_add(settling_us)
                .ok_or_else(|| format!("settling time overflows for rail {rail:?}"))?;
            stable_times.insert(rail, stable_us);
            rails.push(RailTiming {
                rail,
                enable_us,
                settling_us,
                stable_us,
            });
        }
        Ok(rails)
    }
}

impl PowerSequencing {
    fn sequence(&self, id: &str) -> Result<&RailSequence> {
        self.rail_sequences
            .get(id)
            .ok_or_else(|| format!("unknown rail sequence {id:?}").into())
    }

    pub(crate) fn enable_dependency_report(
        &self,
        revision: u64,
        id: &str,
    ) -> Result<serde_json::Value> {
        let sequence = self.sequence(id)?;
        let order = sequence.enable_order()?;
        Ok(serde_json::json!({
            "revision":revision,"sequence_id":id,"enable_dependencies":sequence.enable_dependencies,
            "outcome":if order.cycle.is_empty() {"ordered"} else {"enable_cycle"},
            "enable_order":order.ready_order,"blocked_rails":order.blocked,"cycle_rails":order.cycle,
        }))
    }

    pub(crate) fn rail_settling_report(
        &self,
        revision: u64,
        id: &str,
    ) -> Result<serde_json::Value> {
        let rails = self.sequence(id)?.settling_schedule()?;
        Ok(serde_json::json!({"revision":revision,"sequence_id":id,"rails":rails}))
    }

    pub(crate) fn reset_release_report(
        &self,
        revision: u64,
        id: &str,
        reset: &str,
    ) -> Result<serde_json::Value> {
        let sequence = self.sequence(id)?;
        let release = sequence
            .reset_releases
            .get(reset)
            .ok_or_else(|| format!("unknown reset {reset:?} in sequence {id:?}"))?;
        let schedule = sequence.settling_schedule()?;
        let stable_us = schedule
            .iter()
            .find(|timing| timing.rail == release.rail)
            .ok_or_else(|| format!("rail {:?} has no stable time", release.rail))?
            .stable_us;
        let early_by_us = stable_us.saturating_sub(release.release_us);
        Ok(serde_json::json!({
            "revision":revision,"sequence_id":id,"reset":reset,"release":release,
            "earliest_release_us":stable_us,"early_by_us":early_by_us,
            "outcome":if early_by_us == 0 {"within_window"} else {"released_before_power_stable"},
        }))
    }

    pub(crate) fn has_reset_releases(&self) -> bool {
        self.rail_sequences
            .values()
            .any(|sequence| !sequence.reset_releases.is_empty())
    }

    pub(crate) fn shutdown_report(&self, revision: u64, id: &str) -> Result<serde_json::Value> {
        let sequence = self.sequence(id)?;
        let dependencies = sequence.shutdown_dependencies();
        let order = dependency_order(&dependencies)?;
        let findings: Vec<_> = sequence
            .shutdown_constraints
            .iter()
            .map(|(rail, constraint)| {
                serde_json::json!({
                    "code":"shutdown_dependency","rail":rail,"after":constraint.after,
                    "explanation":constraint.reason,
                })
            })
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"sequence_id":id,"constraints":sequence.shutdown_constraints,
            "outcome":if order.cycle.is_empty() {"ordered"} else {"shutdown_cycle"},
            "shutdown_order":order.ready_order,"blocked_rails":order.blocked,"cycle_rails":order.cycle,
            "findings":findings,
        }))
    }

    pub(crate) fn brownout_report(
        &self,
        revision: u64,
        id: &str,
        case_id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;

        let sequence = self.sequence(id)?;
        let case = sequence
            .brownout_cases
            .get(case_id)
            .ok_or_else(|| format!("unknown brownout case {case_id:?} in sequence {id:?}"))?;
        sequence.validate_brownout_case(case_id, case)?;
        let rail = &sequence.reset_releases[&case.reset].rail;
        let required_recovery_us = sequence.settling_us[rail];
        let remaining_us = required_recovery_us.saturating_sub(case.recovery_us);
        let mut transitions = vec![json!({"time_us":0,"reset":"asserted"})];
        if remaining_us == 0 {
            let released_at = case
                .dip_us
                .get()
                .checked_add(required_recovery_us)
                .ok_or("brownout release timestamp overflows")?;
            transitions.push(json!({"time_us":released_at,"reset":"released"}));
        }
        Ok(json!({
            "revision":revision,"sequence_id":id,"case_id":case_id,"case":case,
            "rail":rail,"required_recovery_us":required_recovery_us,"remaining_us":remaining_us,
            "outcome":if remaining_us == 0 {"reset_released"} else {"reset_asserted"},
            "transitions":transitions,
        }))
    }

    pub(crate) fn has_brownout_cases(&self) -> bool {
        self.rail_sequences
            .values()
            .any(|sequence| !sequence.brownout_cases.is_empty())
    }

    pub(crate) fn has_shutdown_constraints(&self) -> bool {
        self.rail_sequences
            .values()
            .any(|sequence| !sequence.shutdown_constraints.is_empty())
    }

    pub(crate) fn has_settling_intervals(&self) -> bool {
        self.rail_sequences
            .values()
            .any(|sequence| !sequence.settling_us.is_empty())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.rail_sequences.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, sequence) in &self.rail_sequences {
            id(name)?;
            sequence.validate()?;
        }
        Ok(())
    }
}

/// Save an authored enable dependency graph, including cycles for review.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetRailEnableDependencies {
    id: String,
    enable_dependencies: BTreeMap<String, BTreeSet<String>>,
}

impl SetRailEnableDependencies {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let mut sequence = board
            .power_sequencing
            .rail_sequences
            .get(&self.id)
            .cloned()
            .unwrap_or_else(|| RailSequence {
                enable_dependencies: BTreeMap::new(),
                settling_us: BTreeMap::new(),
                reset_releases: BTreeMap::new(),
                shutdown_constraints: BTreeMap::new(),
                brownout_cases: BTreeMap::new(),
            });
        sequence.enable_dependencies = self.enable_dependencies;
        sequence.validate()?;
        board
            .power_sequencing
            .rail_sequences
            .insert(self.id, sequence);
        Ok(())
    }
}

/// Replace a sequence's authored rail settling intervals in microseconds.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetRailSettlingIntervals {
    id: String,
    settling_us: BTreeMap<String, u64>,
}

impl SetRailSettlingIntervals {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let sequence = board
            .power_sequencing
            .rail_sequences
            .get_mut(&self.id)
            .ok_or_else(|| format!("unknown rail sequence {:?}", self.id))?;
        sequence.validate_settling_intervals(&self.settling_us)?;
        sequence.settling_us = self.settling_us;
        Ok(())
    }
}

/// Save when reset is proposed to release and which rail must be stable.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetResetRelease {
    sequence_id: String,
    reset: String,
    release: ResetRelease,
}

impl SetResetRelease {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let sequence = board
            .power_sequencing
            .rail_sequences
            .get_mut(&self.sequence_id)
            .ok_or_else(|| format!("unknown rail sequence {:?}", self.sequence_id))?;
        sequence.validate_reset_release(&self.reset, &self.release)?;
        sequence.reset_releases.insert(self.reset, self.release);
        Ok(())
    }
}

/// Record why one rail must power down after specified peers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetRailShutdownConstraint {
    sequence_id: String,
    rail: String,
    constraint: ShutdownConstraint,
}

impl SetRailShutdownConstraint {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let sequence = board
            .power_sequencing
            .rail_sequences
            .get_mut(&self.sequence_id)
            .ok_or_else(|| format!("unknown rail sequence {:?}", self.sequence_id))?;
        sequence.validate_shutdown_constraint(&self.rail, &self.constraint)?;
        sequence
            .shutdown_constraints
            .insert(self.rail, self.constraint);
        Ok(())
    }
}

/// Record a below-threshold dip and the observed duration of recovery.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBrownoutCase {
    sequence_id: String,
    id: String,
    case: BrownoutCase,
}

impl SetBrownoutCase {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let sequence = board
            .power_sequencing
            .rail_sequences
            .get_mut(&self.sequence_id)
            .ok_or_else(|| format!("unknown rail sequence {:?}", self.sequence_id))?;
        sequence.validate_brownout_case(&self.id, &self.case)?;
        sequence.brownout_cases.insert(self.id, self.case);
        Ok(())
    }
}
