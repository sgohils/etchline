use super::Model;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ImportedModels {
    attachments: BTreeMap<String, Vec<Attachment>>,
    assets: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) omissions: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Attachment {
    model: Model,
    #[serde(default, skip_serializing_if = "ModelTransform::is_identity")]
    transform: ModelTransform,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ModelTransform {
    pub(crate) offset_um: [i32; 3],
    pub(crate) rotation_mdeg: [i32; 3],
    pub(crate) scale_ppm: [u32; 3],
}

impl Default for ModelTransform {
    fn default() -> Self {
        Self {
            offset_um: [0; 3],
            rotation_mdeg: [0; 3],
            scale_ppm: [1_000_000; 3],
        }
    }
}

impl ModelTransform {
    pub(crate) fn footprint_point(self, point: [i32; 3]) -> [f64; 3] {
        let [mut x, mut y, mut z] = std::array::from_fn(|axis| {
            f64::from(point[axis]) * f64::from(self.scale_ppm[axis]) / 1_000_000.0
        });
        y = -y;
        let radians = |index: usize| (-f64::from(self.rotation_mdeg[index]) / 1000.0).to_radians();
        [y, z] = rotate([y, z], radians(0));
        [z, x] = rotate([z, x], radians(1));
        [x, y] = rotate([x, y], radians(2));
        let local = [x, -y, z];
        std::array::from_fn(|axis| local[axis] + f64::from(self.offset_um[axis]))
    }

    pub(crate) fn board_point(
        self,
        point: [i32; 3],
        at: crate::model::Point,
        rotation_mdeg: i32,
        side: crate::model::Side,
        thickness_um: i32,
    ) -> [f64; 3] {
        let [x, y, z] = self.footprint_point(point);
        // KiCad model projection applies a half-turn about footprint-local X
        // before its planar board rotation for flipped footprints.
        // https://docs.kicad.org/doxygen/board__adapter_8cpp_source.html#l01182
        let face = if side == crate::model::Side::Bottom {
            -1.0
        } else {
            1.0
        };
        let [x, y] = crate::pad_geometry::rotated([x, face * y], rotation_mdeg);
        [
            f64::from(at[0]) + x,
            f64::from(at[1]) + y,
            face * (f64::from(thickness_um) * 0.5 + z),
        ]
    }

    fn is_identity(&self) -> bool {
        *self == Self::default()
    }
}

fn rotate([a, b]: [f64; 2], radians: f64) -> [f64; 2] {
    let (sin, cos) = radians.sin_cos();
    [a * cos - b * sin, a * sin + b * cos]
}

impl ImportedModels {
    pub(crate) fn asset_ids(&self) -> impl Iterator<Item = &str> {
        self.assets.keys().map(String::as_str)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.attachments.is_empty() && self.assets.is_empty() && self.omissions.is_empty()
    }

    pub(crate) fn omit(&mut self, reference: &str, status: &str) {
        self.omissions
            .entry(reference.into())
            .or_default()
            .push(status.into());
    }

    pub(crate) fn attach(
        &mut self,
        reference: &str,
        model: Model,
        text: String,
        transform: ModelTransform,
    ) {
        self.assets.entry(model.sha256.clone()).or_insert(text);
        self.attachments
            .entry(reference.into())
            .or_default()
            .push(Attachment { model, transform });
    }
}

impl ImportedModels {
    pub(crate) fn validate(&self, board: &crate::model::Board) -> crate::model::Result<()> {
        if self.assets.len() > 128
            || self
                .assets
                .values()
                .try_fold(0usize, |sum, text| {
                    sum.checked_add(text.len())
                        .filter(|total| *total <= 16 * 1024 * 1024)
                })
                .is_none()
        {
            return Err("saved imported models exceed the project model asset budget".into());
        }
        for (reference, reasons) in &self.omissions {
            if !board.components.contains_key(reference)
                || reasons.is_empty()
                || reasons
                    .iter()
                    .any(|reason| !matches!(reason.as_str(), "missing" | "unsupported" | "invalid"))
            {
                return Err(format!("invalid imported model omission for {reference}").into());
            }
        }
        let mut verified = BTreeMap::new();
        for (reference, attachments) in &self.attachments {
            if !board.components.contains_key(reference) || attachments.is_empty() {
                return Err(format!("invalid imported model component {reference}").into());
            }
            for attachment in attachments {
                let transform = attachment.transform;
                if transform
                    .offset_um
                    .into_iter()
                    .any(|value| !(-crate::model::LIMIT..=crate::model::LIMIT).contains(&value))
                    || transform
                        .rotation_mdeg
                        .into_iter()
                        .any(|value| !(-360_000..=360_000).contains(&value))
                    || transform
                        .scale_ppm
                        .into_iter()
                        .any(|value| !(1..=1_000_000_000).contains(&value))
                {
                    return Err(
                        format!("invalid saved imported model transform for {reference}").into(),
                    );
                }
                let model = &attachment.model;
                if let Some(previous) = verified.get(&model.sha256) {
                    if previous != &model {
                        return Err(
                            format!("conflicting imported model metadata on {reference}").into(),
                        );
                    }
                    continue;
                }
                model.validate()?;
                let text = self.assets.get(&model.sha256).ok_or_else(|| {
                    format!(
                        "missing imported model bytes for {reference}: {}",
                        model.sha256
                    )
                })?;
                model.decode(text).map_err(|error| {
                    format!("invalid imported model bytes for {reference}: {error}")
                })?;
                verified.insert(&model.sha256, model);
            }
        }
        if verified.len() != self.assets.len() {
            return Err("saved imported model data contains an unreferenced asset".into());
        }
        Ok(())
    }
}

impl ImportedModels {
    pub(crate) fn single_asset(&self, reference: &str) -> crate::model::Result<Option<&str>> {
        match self.attachments.get(reference).map(Vec::as_slice) {
            None => Ok(None),
            Some([attachment]) if !attachment.transform.is_identity() => {
                Err(format!("component {reference} has a transformed model; specify a footprint-local model when publishing").into())
            }
            Some([attachment]) => Ok(Some(self.assets.get(&attachment.model.sha256)
                .ok_or_else(||format!("missing imported model bytes for {reference}"))?)),
            Some(_) => Err(format!("component {reference} has several model attachments; specify a model when publishing").into()),
        }
    }
}

impl ImportedModels {
    pub(crate) fn for_component(
        &self,
        reference: &str,
    ) -> impl Iterator<Item = (&Model, ModelTransform, &str)> {
        self.attachments
            .get(reference)
            .into_iter()
            .flatten()
            .filter_map(|attachment| {
                let text = self.assets.get(&attachment.model.sha256)?;
                Some((&attachment.model, attachment.transform, text.as_str()))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kicad_rotates_in_negative_xyz_order_in_its_y_up_frame() {
        // KiCad projects a model point through Rx, Ry, then Rz, before
        // applying model translation. Etchline uses a y-down board frame.
        // https://docs.kicad.org/doxygen/3d__math_8cpp_source.html#l00034
        let transform = ModelTransform {
            offset_um: [125, -50, 1000],
            rotation_mdeg: [90000, 0, 90000],
            ..ModelTransform::default()
        };
        assert_eq!(
            transform
                .footprint_point([100, 200, 300])
                .map(|value| value.round() as i32),
            [425, 50, 1200]
        );
    }
}

#[cfg(test)]
mod placement_tests {
    use super::*;
    use crate::model::Side;

    #[test]
    fn kicad_bottom_side_composes_footprint_rotation_and_flips_model_height() {
        let transform = ModelTransform {
            offset_um: [100, 200, 300],
            ..ModelTransform::default()
        };
        let center = [5000, 7000];
        let native = [11, 27, 45];
        let coordinates = |side| {
            transform
                .board_point(native, center, 90_000, side, 1600)
                .map(|value| value.round() as i32)
        };
        assert_eq!(coordinates(Side::Top), [4773, 7111, 1145]);
        assert_eq!(coordinates(Side::Bottom), [5227, 7111, -1145]);
    }
}
