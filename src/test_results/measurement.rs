use super::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReadingSet {
    readings: BTreeMap<String, Reading>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    comparison: Option<ReadingComparison>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    presentation: Option<PresentationRule>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Reading {
    run_id: String,
    channel_id: String,
    literal: String,
    unit: Unit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
enum Unit {
    #[serde(rename = "mV")]
    Millivolt,
    #[serde(rename = "V")]
    Volt,
    #[serde(rename = "A")]
    Ampere,
}

impl Unit {
    fn dimension(self) -> &'static str {
        match self {
            Self::Volt | Self::Millivolt => "voltage",
            Self::Ampere => "current",
        }
    }

    fn canonical_unit(self) -> &'static str {
        match self {
            Self::Volt | Self::Millivolt => "uV",
            Self::Ampere => "uA",
        }
    }

    fn decimal_places(self) -> u32 {
        match self {
            Self::Millivolt => 3,
            Self::Volt | Self::Ampere => 6,
        }
    }
}

fn micro_units(literal: &str, decimal_places: u32) -> Result<i64> {
    if literal.len() > 40 {
        return Err("measurement literal is too long".into());
    }
    let (negative, magnitude) = if let Some(digits) = literal.strip_prefix('-') {
        (true, digits)
    } else {
        (false, literal.strip_prefix('+').unwrap_or(literal))
    };
    let (whole, fraction) = magnitude
        .split_once('.')
        .map_or((magnitude, None), |(whole, fraction)| {
            (whole, Some(fraction))
        });
    if whole.is_empty()
        || !whole.bytes().all(|byte| byte.is_ascii_digit())
        || fraction.is_some_and(|digits| {
            digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit())
        })
    {
        return Err(format!("invalid decimal measurement literal {literal:?}").into());
    }
    let integer = i128::from(whole.parse::<u64>()?) * 10_i128.pow(decimal_places);
    let fraction = fraction.unwrap_or_default().trim_end_matches('0');
    let places = u32::try_from(fraction.len())?;
    if places > decimal_places {
        return Err("measurement literal is more precise than the canonical micro-unit".into());
    }
    let fraction = if fraction.is_empty() {
        0
    } else {
        i128::from(fraction.parse::<u64>()?) * 10_i128.pow(decimal_places - places)
    };
    let magnitude = integer + fraction;
    Ok(i64::try_from(if negative {
        -magnitude
    } else {
        magnitude
    })?)
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ReadingComparison {
    left: String,
    right: String,
}

impl Reading {
    fn validate(&self) -> Result<()> {
        id(&self.run_id)?;
        id(&self.channel_id)?;
        self.canonical_value()?;
        Ok(())
    }

    fn canonical_value(&self) -> Result<i64> {
        micro_units(&self.literal, self.unit.decimal_places())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PresentationRule {
    reading_id: String,
    increment_literal: String,
    rounding_mode: RoundingMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum RoundingMode {
    HalfUp,
    HalfEven,
}

impl PresentationRule {
    fn report(&self, reading: &Reading) -> Result<serde_json::Value> {
        let canonical = i128::from(reading.canonical_value()?);
        let magnitude = canonical.abs();
        let increment = i128::from(self.increment(reading.unit)?);
        let whole_steps = magnitude / increment;
        let remainder = magnitude % increment;
        let round_away = remainder * 2 > increment
            || (remainder * 2 == increment
                && (self.rounding_mode == RoundingMode::HalfUp || whole_steps % 2 != 0));
        let rounded = (whole_steps + i128::from(round_away)) * increment;
        let display_places = self
            .increment_literal
            .split_once('.')
            .map_or(0, |(_, digits)| digits.len());
        let decimal_places = reading.unit.decimal_places();
        let scale = 10_i128.pow(decimal_places);
        let whole = rounded / scale;
        let sign = if canonical < 0 && rounded != 0 {
            "-"
        } else {
            ""
        };
        let display = if display_places == 0 {
            format!("{sign}{whole}")
        } else {
            let fraction = rounded % scale;
            let mut fraction = format!("{fraction:0width$}", width = decimal_places as usize);
            fraction.truncate(display_places);
            fraction.extend(std::iter::repeat_n('0', display_places - fraction.len()));
            format!("{sign}{whole}.{fraction}")
        };
        Ok(serde_json::json!({
            "reading_id":self.reading_id,"display_literal":display,"unit":reading.unit,
            "display_decimal_places":display_places,
            "input_source":reading,"increment_literal":self.increment_literal,
            "increment_canonical":increment,"rounding_mode":self.rounding_mode,
        }))
    }

    fn increment(&self, unit: Unit) -> Result<i64> {
        let increment = micro_units(&self.increment_literal, unit.decimal_places())?;
        if increment <= 0 {
            return Err("measurement presentation requires a positive increment".into());
        }
        Ok(increment)
    }
}

impl ReadingSet {
    pub(super) fn has_presentation(&self) -> bool {
        self.presentation.is_some()
    }

    fn presentation_reading(&self, rule: &PresentationRule) -> Result<&Reading> {
        self.readings
            .get(&rule.reading_id)
            .ok_or_else(|| format!("unknown presentation reading {:?}", rule.reading_id).into())
    }

    fn compare(&self, selection: &ReadingComparison) -> Result<serde_json::Value> {
        let left = self
            .readings
            .get(&selection.left)
            .ok_or("unknown left measurement reading")?;
        let right = self
            .readings
            .get(&selection.right)
            .ok_or("unknown right measurement reading")?;
        let mut comparison = serde_json::json!({"left":selection.left,"right":selection.right,
            "input_source":{"left":left,"right":right},
            "left_dimension":left.unit.dimension(),"right_dimension":right.unit.dimension()});
        if left.unit.dimension() != right.unit.dimension() {
            comparison["outcome"] = serde_json::json!("different_dimensions");
            return Ok(comparison);
        }
        let difference = right
            .canonical_value()?
            .checked_sub(left.canonical_value()?);
        comparison["difference"] = serde_json::json!(difference);
        comparison["canonical_unit"] = serde_json::json!(left.unit.canonical_unit());
        comparison["outcome"] = serde_json::json!(match difference {
            Some(0) => "equal",
            Some(_) => "different",
            None => "difference_out_of_range",
        });
        Ok(comparison)
    }

    pub(super) fn has_unit_conversions(&self) -> bool {
        self.comparison.is_some()
            || self
                .readings
                .values()
                .any(|reading| reading.unit != Unit::Millivolt)
    }

    pub(super) fn report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let mut by_run: BTreeMap<&str, BTreeMap<&str, Vec<&str>>> = BTreeMap::new();
        let mut readings = BTreeMap::new();
        for (id, reading) in &self.readings {
            by_run
                .entry(&reading.run_id)
                .or_default()
                .entry(&reading.channel_id)
                .or_default()
                .push(id);
            let value = reading.canonical_value()?;
            readings.insert(
                id,
                serde_json::json!({"input_source":reading,
                    "canonical_value":value,"canonical_unit":reading.unit.canonical_unit(),
                "dimension":reading.unit.dimension()}),
            );
        }
        let mut report = serde_json::json!({"record_id":name,"revision":revision,"by_run":by_run,"readings":readings});
        if let Some(comparison) = &self.comparison {
            report["comparison"] = self.compare(comparison)?;
        }
        if let Some(rule) = &self.presentation {
            report["presentation"] = rule.report(self.presentation_reading(rule)?)?;
        }
        Ok(report)
    }

    pub(super) fn validate(&self) -> Result<()> {
        if !(1..=128).contains(&self.readings.len()) {
            return Err("a measurement set requires 1 to 128 readings".into());
        }
        if let Some(comparison) = &self.comparison
            && (comparison.left == comparison.right
                || !self.readings.contains_key(&comparison.left)
                || !self.readings.contains_key(&comparison.right))
        {
            return Err(
                "measurement comparison requires two distinct reading IDs in the same set".into(),
            );
        }
        if let Some(rule) = &self.presentation {
            rule.increment(self.presentation_reading(rule)?.unit)?;
        }
        for (name, reading) in &self.readings {
            id(name)?;
            reading
                .validate()
                .map_err(|error| format!("measurement reading {name:?}: {error}"))?;
        }
        Ok(())
    }
}

/// Record original production readings without changing their source literals.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetMeasurementReadings {
    id: String,
    record: ReadingSet,
}

impl SetMeasurementReadings {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .test_results
            .measurement_readings
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MeasurementKeys {
    aliases: BTreeMap<String, MeasurementKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct MeasurementKey {
    run_id: String,
    canonical_endpoint: String,
}

impl MeasurementKeys {
    pub(super) fn report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let mut by_endpoint: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        let mut keys = BTreeMap::new();
        for (alias, key) in &self.aliases {
            by_endpoint
                .entry(&key.canonical_endpoint)
                .or_default()
                .push(alias);
            keys.insert(
                alias,
                serde_json::json!({"input_name":alias,"run_id":key.run_id,
                "canonical_endpoint":key.canonical_endpoint}),
            );
        }
        Ok(serde_json::json!({"revision":revision,"record_id":name,
            "keys":keys,"by_endpoint":by_endpoint}))
    }

    pub(super) fn validate(&self, board: &Board) -> Result<()> {
        if !(1..=128).contains(&self.aliases.len()) {
            return Err("a measurement key set requires 1 to 128 source names".into());
        }
        for (alias, source) in &self.aliases {
            id(alias)?;
            id(&source.run_id)?;
            board.pad(&source.canonical_endpoint)?;
        }
        Ok(())
    }
}

/// Record source-specific keys and their canonical board endpoint identities.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetMeasurementKeys {
    id: String,
    record: MeasurementKeys,
}

impl SetMeasurementKeys {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate(board)?;
        board
            .test_results
            .measurement_keys
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MeasurementBatch {
    batch_id: String,
    samples: BTreeMap<String, BatchSample>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct BatchSample {
    sample_time_us: u64,
    reading: Reading,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
struct BatchKey<'a> {
    run_id: &'a str,
    channel_id: &'a str,
    sample_time_us: u64,
}

struct ComparedSample<'a> {
    id: &'a str,
    canonical_value: i64,
    canonical_unit: &'static str,
}

impl MeasurementBatch {
    pub(super) fn report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let mut by_key: BTreeMap<BatchKey<'_>, Vec<ComparedSample<'_>>> = BTreeMap::new();
        for (id, sample) in &self.samples {
            let reading = &sample.reading;
            let key = BatchKey {
                run_id: &reading.run_id,
                channel_id: &reading.channel_id,
                sample_time_us: sample.sample_time_us,
            };
            by_key.entry(key).or_default().push(ComparedSample {
                id,
                canonical_value: reading.canonical_value()?,
                canonical_unit: reading.unit.canonical_unit(),
            });
        }
        let mut findings = Vec::new();
        for (key, samples) in by_key {
            let Some((first, others)) = samples.split_first() else {
                continue;
            };
            if others.iter().any(|sample| {
                sample.canonical_value != first.canonical_value
                    || sample.canonical_unit != first.canonical_unit
            }) {
                findings.push(serde_json::json!({"kind":"conflicting_key","key":key,
                    "sample_ids":samples.iter().map(|sample|sample.id).collect::<Vec<_>>(),
                    "source_samples":samples.iter().map(|sample|serde_json::json!({
                        "sample_id":sample.id,"canonical_value":sample.canonical_value,
                        "canonical_unit":sample.canonical_unit})).collect::<Vec<_>>()}));
            }
        }
        Ok(
            serde_json::json!({"revision":revision,"record_id":name,"batch_id":self.batch_id,
            "samples":self.samples,"findings":findings}),
        )
    }

    pub(super) fn validate(&self) -> Result<()> {
        id(&self.batch_id)?;
        if !(1..=1024).contains(&self.samples.len()) {
            return Err("a measurement batch requires 1 to 1024 samples".into());
        }
        for (sample_id, sample) in &self.samples {
            id(sample_id)?;
            sample
                .reading
                .validate()
                .map_err(|error| format!("measurement sample {sample_id:?}: {error}"))?;
        }
        Ok(())
    }
}

/// Record a batch of production samples and their original timestamps.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetMeasurementBatch {
    id: String,
    record: MeasurementBatch,
}

impl SetMeasurementBatch {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .test_results
            .measurement_batches
            .insert(self.id, self.record);
        Ok(())
    }
}
