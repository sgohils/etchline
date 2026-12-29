//! Project-local inputs for reproducible simulation experiments.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Experiments {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    dc_sweeps: BTreeMap<String, DcSweep>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    ac_decades: BTreeMap<String, AcDecades>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    transient_samples: BTreeMap<String, TransientSampling>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    parameter_plans: BTreeMap<String, ParameterPlan>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    runs: BTreeMap<String, ExperimentRun>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) adapters: BTreeMap<String, SimulatorAdapter>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) simulator_captures: BTreeMap<String, SimulatorCapture>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DcSweep {
    source: String,
    start_uv: i64,
    stop_uv: i64,
    step_uv: i64,
}

impl DcSweep {
    fn validate(&self) -> Result<()> {
        id(&self.source)?;
        if self.step_uv == 0 {
            return Err("DC sweep step_uv must be nonzero".into());
        }
        Ok(())
    }
}

impl Experiments {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_dc_sweeps()
            && !self.has_ac_decades()
            && !self.has_transient_samples()
            && !self.has_parameter_plans()
            && !self.has_runs()
            && self.adapters.is_empty()
            && self.simulator_captures.is_empty()
    }

    pub(crate) fn run_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let run = self
            .runs
            .get(name)
            .ok_or_else(|| format!("unknown experiment run {name:?}"))?;
        let cancelled = run.cancellation_reason.is_some();
        let jobs = run.plan.jobs();
        let outcome = if cancelled {
            "cancelled"
        } else if run.completed_jobs.len() == jobs.len() {
            "completed"
        } else {
            "pending"
        };
        let jobs: Vec<_> = jobs
            .into_iter()
            .map(|job| {
                let status = if run.completed_jobs.contains(&job.id) {
                    "completed"
                } else if cancelled {
                    "cancelled"
                } else {
                    "pending"
                };
                serde_json::json!({"job":job,"status":status})
            })
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"run_id":name,"plan_id":run.plan_id,
            "outcome":outcome,"cancellation_reason":run.cancellation_reason,"jobs":jobs,
        }))
    }

    pub(crate) fn parameter_plan_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let plan = self
            .parameter_plans
            .get(name)
            .ok_or_else(|| format!("unknown experiment parameter plan {name:?}"))?;
        let jobs = plan.jobs();
        Ok(serde_json::json!({
            "revision":revision,"plan_id":name,"inputs":plan,
            "job_count":jobs.len(),"jobs":jobs,
        }))
    }

    pub(crate) fn transient_sampling_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let sampling = self
            .transient_samples
            .get(name)
            .ok_or_else(|| format!("unknown transient sampling grid {name:?}"))?;
        if sampling.stop_ns < sampling.step_ns {
            return Err("transient stop_ns cannot be shorter than step_ns".into());
        }
        if sampling.stop_ns.div_ceil(sampling.step_ns) > 10_000 {
            return Err("transient sampling is limited to 10001 points".into());
        }
        let steps = sampling.stop_ns / sampling.step_ns;
        let mut points: Vec<_> = (0..=steps).map(|index| index * sampling.step_ns).collect();
        if points.last() != Some(&sampling.stop_ns) {
            points.push(sampling.stop_ns);
        }
        Ok(serde_json::json!({
            "revision":revision,"sampling_id":name,"inputs":sampling,
            "outcome":"resolved","points_ns":points,
        }))
    }

    pub(crate) fn ac_decades_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let sweep = self
            .ac_decades
            .get(name)
            .ok_or_else(|| format!("unknown AC decade grid {name:?}"))?;
        let mut points = vec![sweep.start_mhz];
        for index in 1..=10_000 {
            let scale = 10_f64.powf(f64::from(index) / f64::from(sweep.points_per_decade));
            let candidate = (sweep.start_mhz as f64 * scale).round() as u64;
            if candidate >= sweep.stop_mhz {
                points.push(sweep.stop_mhz);
                return Ok(serde_json::json!({
                    "revision":revision,"sweep_id":name,"inputs":sweep,
                    "outcome":"resolved","points_mhz":points,
                }));
            }
            if points.last().is_some_and(|last| *last < candidate) {
                points.push(candidate);
            }
        }
        Err("AC decade grid is limited to 10000 logarithmic intervals".into())
    }

    pub(crate) fn dc_sweep_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let sweep = self
            .dc_sweeps
            .get(name)
            .ok_or_else(|| format!("unknown DC sweep {name:?}"))?;
        let start = i128::from(sweep.start_uv);
        let span = i128::from(sweep.stop_uv) - start;
        let step = i128::from(sweep.step_uv);
        if span != 0 && span.signum() != step.signum() {
            return Err("DC sweep step_uv must point toward stop_uv".into());
        }
        if span % step != 0 {
            return Err("DC sweep stop_uv must align with step_uv".into());
        }
        let steps = span / step;
        if steps >= 10_001 {
            return Err("DC sweep is limited to 10001 points".into());
        }
        let points = (0..=steps)
            .map(|index| i64::try_from(start + index * step))
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(serde_json::json!({
            "revision":revision,"sweep_id":name,"source":sweep.source,
            "inputs":sweep,"outcome":"resolved","points_uv":points,
        }))
    }

    pub(crate) fn has_runs(&self) -> bool {
        !self.runs.is_empty()
    }

    pub(crate) fn has_parameter_plans(&self) -> bool {
        !self.parameter_plans.is_empty()
    }

    pub(crate) fn has_transient_samples(&self) -> bool {
        !self.transient_samples.is_empty()
    }

    pub(crate) fn has_ac_decades(&self) -> bool {
        !self.ac_decades.is_empty()
    }

    pub(crate) fn has_dc_sweeps(&self) -> bool {
        !self.dc_sweeps.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, grid) in &self.dc_sweeps {
            id(name)?;
            grid.validate()?;
        }
        for (name, grid) in &self.ac_decades {
            id(name)?;
            grid.validate()?;
        }
        for (name, sampling) in &self.transient_samples {
            id(name)?;
            sampling.validate()?;
        }
        for (name, plan) in &self.parameter_plans {
            id(name)?;
            plan.validate()?;
        }
        if self.simulator_captures.len() > 128 {
            return Err("a project supports at most 128 simulator captures".into());
        }
        for (name, capture) in &self.simulator_captures {
            id(name)?;
            capture.validate(self)?;
        }
        if self.adapters.len() > 32 {
            return Err("a project supports at most 32 simulator adapters".into());
        }
        for (name, adapter) in &self.adapters {
            id(name)?;
            adapter.validate()?;
        }
        for (name, run) in &self.runs {
            id(name)?;
            run.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Analysis {
    Dc,
    Transient,
    Ac,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SimulatorAdapter {
    pub(crate) analyses: BTreeSet<Analysis>,
    pub(crate) timeout_ms: u64,
    pub(crate) output_bytes: usize,
}

impl SimulatorAdapter {
    fn validate(&self) -> Result<()> {
        if self.analyses.is_empty()
            || !(1..=30_000).contains(&self.timeout_ms)
            || !(1..=262_144).contains(&self.output_bytes)
        {
            return Err(
                "a simulator adapter requires capabilities and bounded time and output limits"
                    .into(),
            );
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSimulatorAdapter {
    id: String,
    adapter: SimulatorAdapter,
}

impl SetSimulatorAdapter {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.adapter.validate()?;
        if board.experiments.adapters.len() == 32
            && !board.experiments.adapters.contains_key(&self.id)
        {
            return Err("a project supports at most 32 simulator adapters".into());
        }
        board.experiments.adapters.insert(self.id, self.adapter);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SimulatorCapture {
    pub(crate) adapter: String,
    pub(crate) analysis: Analysis,
    pub(crate) experiment: String,
    pub(crate) exit_status: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) timeout_ms: Option<u64>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

impl SimulatorCapture {
    fn validate(&self, experiments: &Experiments) -> Result<()> {
        if !experiments.adapters.contains_key(&self.adapter) {
            return Err(format!("unknown simulator adapter {:?}", self.adapter).into());
        }
        let experiment_exists = match self.analysis {
            Analysis::Dc => experiments.dc_sweeps.contains_key(&self.experiment),
            Analysis::Transient => experiments.transient_samples.contains_key(&self.experiment),
            Analysis::Ac => experiments.ac_decades.contains_key(&self.experiment),
        };
        if !experiment_exists {
            return Err(
                format!("unknown simulator capture experiment {:?}", self.experiment).into(),
            );
        }
        if self
            .timeout_ms
            .is_some_and(|limit| self.exit_status.is_some() || !(1..=30_000).contains(&limit))
        {
            return Err("a timed-out capture requires a finite timeout and no exit status".into());
        }
        if self.stdout.len().saturating_add(self.stderr.len()) > 262_144 {
            return Err("simulator capture exceeds 262144 bytes".into());
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSimulatorCapture {
    id: String,
    capture: SimulatorCapture,
}

impl SetSimulatorCapture {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let experiments = &mut board.experiments;
        self.capture.validate(experiments)?;
        if experiments.simulator_captures.len() == 128
            && !experiments.simulator_captures.contains_key(&self.id)
        {
            return Err("a project supports at most 128 simulator captures".into());
        }
        experiments.simulator_captures.insert(self.id, self.capture);
        Ok(())
    }
}

/// Save a uniform voltage sweep in integer microvolts.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDcSweep {
    id: String,
    sweep: DcSweep,
}

impl SetDcSweep {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.sweep.validate()?;
        board.experiments.dc_sweeps.insert(self.id, self.sweep);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct AcDecades {
    start_mhz: u64,
    stop_mhz: u64,
    points_per_decade: u16,
}

impl AcDecades {
    fn validate(&self) -> Result<()> {
        if self.start_mhz == 0
            || self.stop_mhz <= self.start_mhz
            || self.stop_mhz > 1_000_000_000_000_000
        {
            return Err(
                "AC decade grid requires 0 < start_mhz < stop_mhz <= 1000000000000000".into(),
            );
        }
        if !(1..=1000).contains(&self.points_per_decade) {
            return Err("AC points_per_decade must be from 1 to 1000".into());
        }
        Ok(())
    }
}

/// Save a logarithmic frequency grid with endpoints in millihertz.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetAcDecades {
    id: String,
    sweep: AcDecades,
}

impl SetAcDecades {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.sweep.validate()?;
        board.experiments.ac_decades.insert(self.id, self.sweep);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TransientSampling {
    stop_ns: u64,
    step_ns: u64,
}

impl TransientSampling {
    fn validate(&self) -> Result<()> {
        if self.stop_ns == 0 || self.step_ns == 0 {
            return Err("transient stop_ns and step_ns must be positive".into());
        }
        Ok(())
    }
}

/// Save the requested transient sampling interval and stop time in nanoseconds.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetTransientSampling {
    id: String,
    sampling: TransientSampling,
}

impl SetTransientSampling {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.sampling.validate()?;
        board
            .experiments
            .transient_samples
            .insert(self.id, self.sampling);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ParameterPlan {
    parameter_values: BTreeMap<String, BTreeSet<i64>>,
    corners: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ExperimentJob {
    id: String,
    corner: String,
    parameters: BTreeMap<String, i64>,
}

impl ParameterPlan {
    fn jobs(&self) -> Vec<ExperimentJob> {
        let mut assignments = vec![BTreeMap::new()];
        for (parameter, values) in &self.parameter_values {
            let mut expanded = Vec::with_capacity(assignments.len() * values.len());
            for previous in &assignments {
                for value in values {
                    let mut next = previous.clone();
                    next.insert(parameter.clone(), *value);
                    expanded.push(next);
                }
            }
            assignments = expanded;
        }
        let mut jobs = Vec::with_capacity(assignments.len() * self.corners.len());
        for corner in &self.corners {
            for parameters in &assignments {
                let mut id = corner.clone();
                for (parameter, value) in parameters {
                    use std::fmt::Write;
                    write!(&mut id, "/{parameter}={value}")
                        .expect("writing into a String cannot fail");
                }
                jobs.push(ExperimentJob {
                    id,
                    corner: corner.clone(),
                    parameters: parameters.clone(),
                });
            }
        }
        jobs
    }

    fn validate(&self) -> Result<()> {
        if self.parameter_values.is_empty()
            || self.parameter_values.len() > 32
            || self.corners.is_empty()
        {
            return Err(
                "experiment parameter plan needs 1 to 32 parameters and at least one corner".into(),
            );
        }
        for corner in &self.corners {
            id(corner)?;
        }
        let mut jobs = self.corners.len();
        for (parameter, values) in &self.parameter_values {
            id(parameter)?;
            if values.is_empty() {
                return Err(
                    format!("experiment parameter {parameter:?} needs at least one value").into(),
                );
            }
            jobs = jobs.saturating_mul(values.len());
            if jobs > 10_000 {
                return Err("experiment parameter plan is limited to 10000 combinations".into());
            }
        }
        Ok(())
    }
}

/// Store named, exact parameter values and the corners to evaluate.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetExperimentParameterPlan {
    id: String,
    plan: ParameterPlan,
}

impl SetExperimentParameterPlan {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.plan.validate()?;
        board.experiments.parameter_plans.insert(self.id, self.plan);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ExperimentRun {
    plan_id: String,
    plan: ParameterPlan,
    completed_jobs: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cancellation_reason: Option<String>,
}

impl ExperimentRun {
    fn validate(&self) -> Result<()> {
        id(&self.plan_id)?;
        self.plan.validate()?;
        if self
            .cancellation_reason
            .as_ref()
            .is_some_and(|reason| reason.trim().is_empty())
        {
            return Err("experiment cancellation requires a reason".into());
        }
        if !self.completed_jobs.is_empty() {
            let job_ids: BTreeSet<_> = self.plan.jobs().into_iter().map(|job| job.id).collect();
            if let Some(unknown) = self.completed_jobs.difference(&job_ids).next() {
                return Err(format!("unknown completed experiment job {unknown:?}").into());
            }
        }
        Ok(())
    }
}

/// Record an experiment run and its known completed jobs against a frozen plan.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordExperimentRun {
    id: String,
    plan_id: String,
    completed_jobs: BTreeSet<String>,
}

impl RecordExperimentRun {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let experiments = &mut board.experiments;
        if experiments.runs.contains_key(&self.id) {
            return Err(format!("experiment run {:?} already exists", self.id).into());
        }
        let plan = experiments
            .parameter_plans
            .get(&self.plan_id)
            .ok_or_else(|| format!("unknown experiment parameter plan {:?}", self.plan_id))?;
        let run = ExperimentRun {
            plan_id: self.plan_id,
            plan: plan.clone(),
            completed_jobs: self.completed_jobs,
            cancellation_reason: None,
        };
        run.validate()?;
        experiments.runs.insert(self.id, run);
        Ok(())
    }
}

/// Cancel unfinished work in an experiment run and preserve recorded completions.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CancelExperimentRun {
    id: String,
    reason: String,
}

impl CancelExperimentRun {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        if self.reason.trim().is_empty() {
            return Err("experiment cancellation requires a reason".into());
        }
        let run = board
            .experiments
            .runs
            .get_mut(&self.id)
            .ok_or_else(|| format!("unknown experiment run {:?}", self.id))?;
        if let Some(recorded) = &run.cancellation_reason {
            if recorded == &self.reason {
                return Ok(());
            }
            return Err(format!("experiment run {:?} is already cancelled", self.id).into());
        }
        if run.completed_jobs.len() == run.plan.jobs().len() {
            return Err("a completed experiment run cannot be cancelled".into());
        }
        run.cancellation_reason = Some(self.reason);
        Ok(())
    }
}
