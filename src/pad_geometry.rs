use crate::geometry::Copper;
use crate::model::{ANNULUS, LIMIT, MIN_DRILL, PadSpec, Point, Result, Side, point, size};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    pub center: Point,
    pub width: i32,
    pub length: i32,
    pub rotation_mdeg: i32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlotInput {
    pub center: [f64; 2],
    pub width: f64,
    pub length: f64,
    #[serde(default)]
    pub rotation: f64,
}

pub(crate) fn angle(degrees: f64) -> Result<i32> {
    if !degrees.is_finite() {
        return Err("pad geometry rotation must be finite".into());
    }
    let scaled = degrees.rem_euclid(360.0) * 1000.0;
    if (scaled - scaled.round()).abs() > 1e-6 {
        return Err("pad geometry rotation requires millidegree precision".into());
    }
    Ok((scaled.round() as i32).rem_euclid(360_000))
}

pub(crate) fn rotated([x, y]: [f64; 2], rotation_mdeg: i32) -> [f64; 2] {
    let (sin, cos) = (f64::from(rotation_mdeg) / 1000.0).to_radians().sin_cos();
    [x * cos - y * sin, x * sin + y * cos]
}

pub(crate) fn placed_angle(angle: i32, rotation: i16, side: Side) -> i32 {
    let angle = if side == Side::Bottom {
        180_000 - angle
    } else {
        angle
    };
    (angle + i32::from(rotation) * 1000).rem_euclid(360_000)
}

pub(crate) fn moved_angle(angle: i32, old: i16, old_side: Side, new: i16, new_side: Side) -> i32 {
    let local = placed_angle(
        (angle - i32::from(old) * 1000).rem_euclid(360_000),
        0,
        old_side,
    );
    placed_angle(local, new, new_side)
}

impl SlotInput {
    pub(crate) fn resolve(self) -> Result<Slot> {
        let slot = Slot {
            center: point(self.center)?,
            width: size(self.width)?,
            length: size(self.length)?,
            rotation_mdeg: angle(self.rotation)?,
        };
        slot.validate()?;
        Ok(slot)
    }
}

impl Slot {
    pub(crate) fn validate(self) -> Result<()> {
        if self.width < MIN_DRILL || self.length <= self.width || self.length > LIMIT {
            return Err(
                "plated slot requires a minimum width of 0.25 mm and a greater end-to-end length"
                    .into(),
            );
        }
        if !self
            .center
            .into_iter()
            .all(|v| (-LIMIT..=LIMIT).contains(&v))
            || !(0..360_000).contains(&self.rotation_mdeg)
            || self
                .ends()
                .into_iter()
                .flatten()
                .any(|v| !(-LIMIT..=LIMIT).contains(&v))
        {
            return Err("plated slot outside footprint coordinate or rotation range".into());
        }
        if self.ends()[0] == self.ends()[1] {
            return Err("plated slot endpoints must be distinct at micrometer precision".into());
        }
        Ok(())
    }

    pub fn ends(self) -> [Point; 2] {
        let half = (f64::from(self.length) - f64::from(self.width)) / 2.0;
        let delta = rotated([half, 0.0], self.rotation_mdeg).map(|v| v.round() as i32);
        [
            std::array::from_fn(|i| self.center[i] - delta[i]),
            std::array::from_fn(|i| self.center[i] + delta[i]),
        ]
    }

    pub(crate) fn bore(self) -> Copper {
        let [a, b] = self.ends();
        Copper {
            land: None,
            a,
            b,
            radius: f64::from(self.width) / 2.0,
            side: None,
        }
    }
}

impl PadSpec {
    pub(crate) fn validate_slot(&self) -> Result<()> {
        if let Some(slot) = self.slot {
            slot.validate()?;
            let land = Copper {
                land: self.shape,
                a: self.a,
                b: self.b,
                radius: self.shape.map_or(f64::from(self.diameter) / 2.0, |land| {
                    f64::from(land.corner_radius)
                }),
                side: None,
            };
            if self.drill.is_some() || self.opposite == Some(true) || !slot_surrounded(slot, land) {
                return Err(
                    "plated slot requires its own copper land with at least 0.125 mm annular ring"
                        .into(),
                );
            }
        }
        Ok(())
    }
}

pub(crate) fn slot_surrounded(slot: Slot, land: Copper) -> bool {
    slot.ends()
        .into_iter()
        .all(|p| land.signed_distance(p) + f64::from(ANNULUS) + f64::from(slot.width) / 2.0 <= 1e-7)
}
