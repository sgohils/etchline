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
            id(&reading.run_id)?;
            id(&reading.channel_id)?;
            reading
                .canonical_value()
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
