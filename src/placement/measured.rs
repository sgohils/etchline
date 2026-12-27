use crate::model::{Point, Result};
use serde::Deserialize;

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Unit {
    Mm,
    Mil,
}

impl Unit {
    fn to_mm(self, value: f64) -> f64 {
        match self {
            Self::Mm => value,
            Self::Mil => value * 127.0 / 5000.0,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Length {
    unit: Unit,
    value: f64,
}

impl Length {
    pub(super) fn size(self) -> Result<i32> {
        crate::model::size(self.unit.to_mm(self.value))
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SpecifiedPoint {
    unit: Unit,
    value: [f64; 2],
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(untagged)]
pub(super) enum PointInput {
    Millimeters([f64; 2]),
    Specified(SpecifiedPoint),
}

impl PointInput {
    pub(super) fn millimeters(self) -> [f64; 2] {
        match self {
            Self::Millimeters(value) => value,
            Self::Specified(point) => point.value.map(|value| point.unit.to_mm(value)),
        }
    }

    pub(super) fn canonical(self) -> Result<Point> {
        crate::model::point(self.millimeters())
    }
}
