use crate::model::{Point, Result};
use serde::Deserialize;

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Unit {
    Mm,
    Mil,
}

impl Unit {
    fn name(self) -> &'static str {
        match self {
            Self::Mm => "mm",
            Self::Mil => "mil",
        }
    }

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
    pub(super) fn coordinate(self) -> Result<i32> {
        crate::model::um(self.unit.to_mm(self.value))
    }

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
#[serde(deny_unknown_fields)]
pub(super) struct SpecifiedOffset {
    unit: Unit,
    offset: [f64; 2],
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PadPivot {
    pub(super) anchor_pad: String,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CenteredRotation {
    rotation_center: SpecifiedPoint,
}

impl CenteredRotation {
    pub(super) fn center(self) -> Result<Point> {
        PointInput::Specified(self.rotation_center).canonical()
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub(super) enum PointInput {
    Millimeters([f64; 2]),
    Center(CenteredRotation),
    Pivot(PadPivot),
    Offset(SpecifiedOffset),
    Specified(SpecifiedPoint),
}

impl PointInput {
    pub(super) fn dimensions(&self) -> (&'static str, serde_json::Value) {
        use serde_json::json;
        match self {
            Self::Millimeters(value) => ("mm", json!({"mode":"absolute","value":value})),
            Self::Specified(point) => (
                point.unit.name(),
                json!({"mode":"absolute","value":point.value}),
            ),
            Self::Offset(offset) => (
                offset.unit.name(),
                json!({"mode":"offset","value":offset.offset}),
            ),
            Self::Center(center) => (
                center.rotation_center.unit.name(),
                json!({"mode":"rotation_center","value":center.rotation_center.value}),
            ),
            Self::Pivot(pad) => (
                "um",
                json!({"mode":"pad_anchor","anchor_pad":pad.anchor_pad}),
            ),
        }
    }

    pub(super) fn millimeters(&self) -> Result<[f64; 2]> {
        Ok(match self {
            Self::Millimeters(value) => *value,
            Self::Offset(point) => point.offset.map(|value| point.unit.to_mm(value)),
            Self::Specified(point) => point.value.map(|value| point.unit.to_mm(value)),
            Self::Center(_) => return Err("rotation center requires a placed footprint".into()),
            Self::Pivot(_) => return Err("pad anchor requires a placed footprint".into()),
        })
    }

    pub(super) fn canonical(&self) -> Result<Point> {
        crate::model::point(self.millimeters()?)
    }
}

/// Convert a datum-local assembly coordinate back to native board axes.
pub(super) fn from_assembly_datum(
    board: &crate::model::Board,
    name: &str,
    local: Point,
) -> Result<Point> {
    let origin = board
        .assembly_datums
        .get(name)
        .ok_or_else(|| format!("unknown assembly datum {name}"))?;
    let orientation = board
        .assembly_datum_x_axes_deg
        .get(name)
        .copied()
        .unwrap_or(0);
    let [x, y] = local;
    let offset = match orientation {
        0 => [x, -y],
        90 => [y, x],
        180 => [-x, y],
        270 => [-y, -x],
        _ => return Err(format!("invalid orientation for assembly datum {name}").into()),
    };
    offset_point(*origin, offset)
}

pub(super) fn offset_point(origin: Point, delta: Point) -> Result<Point> {
    let one_axis = |axis: usize| {
        origin[axis]
            .checked_add(delta[axis])
            .filter(|value| (-crate::model::LIMIT..=crate::model::LIMIT).contains(value))
            .ok_or("resolved measured coordinate is outside the board range")
    };
    Ok([one_axis(0)?, one_axis(1)?])
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SpecifiedRotation {
    degrees: f64,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(untagged)]
pub(super) enum RotationInput {
    Legacy(f64),
    Specified(SpecifiedRotation),
}

impl RotationInput {
    pub(super) fn degrees(self) -> f64 {
        match self {
            Self::Legacy(degrees) => degrees,
            Self::Specified(rotation) => rotation.degrees,
        }
    }

    pub(super) fn canonical(self) -> Result<i32> {
        match self {
            Self::Legacy(degrees) => crate::pad_geometry::orientation(degrees),
            Self::Specified(rotation) => crate::pad_geometry::angle(rotation.degrees),
        }
    }
}
