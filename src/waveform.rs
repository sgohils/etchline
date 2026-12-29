//! Project-local voltage traces and measurements.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Waveforms {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    traces: BTreeMap<String, VoltageTrace>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    crossings: BTreeMap<String, Crossing>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pulse_widths: BTreeMap<String, PulseWidth>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    settling_checks: BTreeMap<String, SettlingCheck>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    alignments: BTreeMap<String, TraceAlignment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VoltageTrace {
    pub(crate) unit: VoltageUnit,
    pub(crate) samples: Vec<VoltageSample>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) enum VoltageUnit {
    #[serde(rename = "V")]
    Volt,
    #[serde(rename = "mV")]
    Millivolt,
    #[serde(rename = "uV")]
    Microvolt,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VoltageSample {
    pub(crate) time_ns: u64,
    pub(crate) value: i64,
}

impl VoltageUnit {
    pub(crate) fn microvolts(self, value: i64) -> Result<i64> {
        let factor = match self {
            Self::Volt => 1_000_000,
            Self::Millivolt => 1_000,
            Self::Microvolt => 1,
        };
        value
            .checked_mul(factor)
            .ok_or_else(|| "waveform voltage exceeds the microvolt range".into())
    }
}

fn decimal_volts(value_uv: i64) -> String {
    let sign = if value_uv < 0 { "-" } else { "" };
    let magnitude = value_uv.unsigned_abs();
    let whole = magnitude / 1_000_000;
    let fraction = magnitude % 1_000_000;
    if fraction == 0 {
        format!("{sign}{whole}")
    } else {
        let fraction = format!("{fraction:06}");
        format!("{sign}{whole}.{}", fraction.trim_end_matches('0'))
    }
}

impl VoltageTrace {
    fn crossing_times_ps(&self, threshold_uv: i64, edge: Edge) -> Result<Vec<u64>> {
        Ok(self
            .threshold_edges(threshold_uv)?
            .into_iter()
            .filter_map(|(direction, time)| (direction == edge).then_some(time))
            .collect())
    }

    fn threshold_edges(&self, threshold_uv: i64) -> Result<Vec<(Edge, u64)>> {
        let mut times = Vec::new();
        let threshold = i128::from(threshold_uv);
        for segment in self.samples.windows(2) {
            let first = i128::from(self.unit.microvolts(segment[0].value)?);
            let second = i128::from(self.unit.microvolts(segment[1].value)?);
            let edge = match (first >= threshold, second >= threshold) {
                (false, true) => Edge::Rising,
                (true, false) => Edge::Falling,
                _ => continue,
            };
            let duration = i128::from(segment[1].time_ns - segment[0].time_ns) * 1000;
            let distance = (threshold - first).abs();
            let change = (second - first).abs();
            // Round to the nearest picosecond, choosing the later time on a tie.
            let offset = u64::try_from((duration * distance + change / 2) / change)?;
            times.push((edge, segment[0].time_ns * 1000 + offset));
        }
        Ok(times)
    }

    pub(crate) fn validate(&self) -> Result<()> {
        if self.samples.is_empty() || self.samples.len() > 100_000 {
            return Err("a waveform trace requires 1 to 100000 samples".into());
        }
        if self
            .samples
            .windows(2)
            .any(|pair| pair[0].time_ns >= pair[1].time_ns)
        {
            return Err("waveform sample times must strictly increase".into());
        }
        for sample in &self.samples {
            if sample.time_ns > 1_000_000_000_000_000 {
                return Err("waveform sample time exceeds 1000000000000000 ns".into());
            }
            self.unit.microvolts(sample.value)?;
        }
        Ok(())
    }
}

impl Waveforms {
    pub(crate) fn trace(&self, name: &str) -> Result<&VoltageTrace> {
        self.traces
            .get(name)
            .ok_or_else(|| format!("unknown voltage trace {name:?}").into())
    }

    pub(crate) fn alignment_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let alignment = self
            .alignments
            .get(name)
            .ok_or_else(|| format!("unknown waveform alignment {name:?}"))?;
        let reference = self.crossing(&alignment.reference_crossing_id)?;
        let observed = self.crossing(&alignment.observed_crossing_id)?;
        let reference_trace = self.trace(&reference.trace_id)?;
        let observed_trace = self.trace(&observed.trace_id)?;
        let first = |trace: &VoltageTrace, crossing: &Crossing| -> Result<Option<i64>> {
            trace
                .crossing_times_ps(crossing.threshold_uv, crossing.edge)?
                .into_iter()
                .next()
                .map(i64::try_from)
                .transpose()
                .map_err(Into::into)
        };
        let reference_time = first(reference_trace, reference)?;
        let observed_time = first(observed_trace, observed)?;
        let offset = reference_time
            .zip(observed_time)
            .map(|(reference, observed)| observed - reference);
        let aligned_times = offset
            .map(|offset| {
                reference_trace
                    .samples
                    .iter()
                    .map(|sample| {
                        // Trace validation bounds sample times below the signed picosecond range.
                        i64::try_from(sample.time_ns * 1000).map(|time| time + offset)
                    })
                    .collect::<std::result::Result<Vec<_>, _>>()
            })
            .transpose()?;
        Ok(serde_json::json!({
            "revision":revision,"alignment_id":name,"inputs":alignment,
            "reference_trace_id":reference.trace_id,"observed_trace_id":observed.trace_id,
            "reference_trigger_ps":reference_time,"observed_trigger_ps":observed_time,
            "offset_ps":offset,"aligned_reference_trigger_ps":offset.and(observed_time),
            "aligned_reference_sample_times_ps":aligned_times,
            "outcome":if offset.is_some() { "aligned" } else { "trigger_missing" },
        }))
    }

    pub(crate) fn settling_reports(&self, revision: u64) -> Result<Vec<serde_json::Value>> {
        self.settling_checks.iter().map(|(name,check)| {
            let trace = self.trace(&check.trace_id)?;
            let mut window_start = None;
            let mut last_excursion = None;
            for sample in &trace.samples {
                let value = trace.unit.microvolts(sample.value)?;
                if value.abs_diff(check.target_uv) <= check.tolerance_uv {
                    window_start.get_or_insert(sample.time_ns);
                } else {
                    window_start = None;
                    last_excursion = Some(sample.time_ns);
                }
            }
            let observed_until = trace.samples.last().ok_or("waveform has no samples")?.time_ns;
            let settled_at = window_start.filter(|start| observed_until - start >= check.dwell_ns);
            Ok(serde_json::json!({
                "revision":revision,"check_id":name,"inputs":check,"last_excursion_ns":last_excursion,
                "window_start_ns":window_start,"observed_until_ns":observed_until,
                "settled_at_ns":settled_at,"outcome":if settled_at.is_some() { "settled" } else { "unconfirmed" },
            }))
        }).collect()
    }

    pub(crate) fn pulse_width_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let pulse = self
            .pulse_widths
            .get(name)
            .ok_or_else(|| format!("unknown waveform pulse width {name:?}"))?;
        let trace = self.trace(&pulse.trace_id)?;
        let initially_high = trace.unit.microvolts(trace.samples[0].value)? >= pulse.threshold_uv;
        let mut start = None;
        let mut pulses = Vec::new();
        for (edge, time) in trace.threshold_edges(pulse.threshold_uv)? {
            match edge {
                Edge::Rising => start = Some(time),
                Edge::Falling => {
                    let width = start.map(|begin| time - begin);
                    pulses.push(serde_json::json!({
                        "start_ps":start.take(),"end_ps":time,"width_ps":width,
                        "outcome":if width.is_some() { "complete" } else { "started_before_trace" },
                    }));
                }
            }
        }
        if start.is_some() || (initially_high && pulses.is_empty()) {
            pulses.push(serde_json::json!({
                "start_ps":start,"end_ps":null,"width_ps":null,"outcome":"open",
            }));
        }
        Ok(serde_json::json!({
            "revision":revision,"pulse_id":name,"trace_id":pulse.trace_id,
            "threshold_uv":pulse.threshold_uv,"pulses":pulses,
        }))
    }

    fn crossing(&self, name: &str) -> Result<&Crossing> {
        self.crossings
            .get(name)
            .ok_or_else(|| format!("unknown waveform crossing {name:?}").into())
    }

    pub(crate) fn crossing_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let crossing = self.crossing(name)?;
        let trace = self.trace(&crossing.trace_id)?;
        let times = trace.crossing_times_ps(crossing.threshold_uv, crossing.edge)?;
        Ok(serde_json::json!({
            "revision":revision,"crossing_id":name,"trace_id":crossing.trace_id,
            "edge":crossing.edge,"threshold_uv":crossing.threshold_uv,"times_ps":times,
        }))
    }

    pub(crate) fn trace_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let trace = self.trace(name)?;
        let samples = trace
            .samples
            .iter()
            .map(|sample| {
                let value_uv = trace.unit.microvolts(sample.value)?;
                Ok(serde_json::json!({
                    "time_ns":sample.time_ns,"value_uv":value_uv,"volts":decimal_volts(value_uv),
                }))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(serde_json::json!({
            "revision":revision,"trace_id":name,"source_unit":trace.unit,
            "normalized_unit":"V","outcome":"normalized","samples":samples,
        }))
    }

    pub(crate) fn is_empty(&self) -> bool {
        !self.has_traces()
            && !self.has_crossings()
            && !self.has_pulse_widths()
            && !self.has_settling_checks()
            && !self.has_alignments()
    }

    pub(crate) fn has_alignments(&self) -> bool {
        !self.alignments.is_empty()
    }

    pub(crate) fn has_settling_checks(&self) -> bool {
        !self.settling_checks.is_empty()
    }

    pub(crate) fn has_pulse_widths(&self) -> bool {
        !self.pulse_widths.is_empty()
    }

    pub(crate) fn has_crossings(&self) -> bool {
        !self.crossings.is_empty()
    }

    pub(crate) fn has_traces(&self) -> bool {
        !self.traces.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, trace) in &self.traces {
            id(name)?;
            trace.validate()?;
        }
        for (name, crossing) in &self.crossings {
            id(name)?;
            self.trace(&crossing.trace_id)?;
        }
        for (name, pulse) in &self.pulse_widths {
            id(name)?;
            self.trace(&pulse.trace_id)?;
        }
        for (name, check) in &self.settling_checks {
            id(name)?;
            check.validate(self)?;
        }
        for (name, alignment) in &self.alignments {
            id(name)?;
            alignment.validate(self)?;
        }
        Ok(())
    }
}

/// Store ordered voltage samples and their authored voltage unit.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetVoltageTrace {
    id: String,
    trace: VoltageTrace,
}

impl SetVoltageTrace {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.trace.validate()?;
        board.waveforms.traces.insert(self.id, self.trace);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Crossing {
    trace_id: String,
    threshold_uv: i64,
    edge: Edge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Edge {
    Rising,
    Falling,
}

/// Save the trace, voltage threshold and edge direction for a crossing measurement.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetWaveformCrossing {
    id: String,
    crossing: Crossing,
}

impl SetWaveformCrossing {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        board.waveforms.trace(&self.crossing.trace_id)?;
        board.waveforms.crossings.insert(self.id, self.crossing);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PulseWidth {
    trace_id: String,
    threshold_uv: i64,
}

/// Save the trace and active-high voltage threshold for a pulse-width measurement.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetWaveformPulseWidth {
    id: String,
    pulse: PulseWidth,
}

impl SetWaveformPulseWidth {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        board.waveforms.trace(&self.pulse.trace_id)?;
        board.waveforms.pulse_widths.insert(self.id, self.pulse);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SettlingCheck {
    trace_id: String,
    target_uv: i64,
    tolerance_uv: u64,
    dwell_ns: u64,
}

impl SettlingCheck {
    fn validate(&self, waveforms: &Waveforms) -> Result<()> {
        waveforms.trace(&self.trace_id)?;
        if self.dwell_ns == 0 {
            return Err("waveform settling dwell_ns must be positive".into());
        }
        Ok(())
    }
}

/// Save a tolerance band and the required time inside it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetWaveformSettlingCheck {
    id: String,
    check: SettlingCheck,
}

impl SetWaveformSettlingCheck {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.check.validate(&board.waveforms)?;
        board.waveforms.settling_checks.insert(self.id, self.check);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TraceAlignment {
    reference_crossing_id: String,
    observed_crossing_id: String,
}

impl TraceAlignment {
    fn validate(&self, waveforms: &Waveforms) -> Result<()> {
        waveforms.crossing(&self.reference_crossing_id)?;
        waveforms.crossing(&self.observed_crossing_id)?;
        Ok(())
    }
}

/// Save reference and observed triggers for aligning two traces.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetWaveformAlignment {
    id: String,
    alignment: TraceAlignment,
}

impl SetWaveformAlignment {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.alignment.validate(&board.waveforms)?;
        board.waveforms.alignments.insert(self.id, self.alignment);
        Ok(())
    }
}
