use crate::geometry::{Copper, CopperLayer};
use crate::model::{ANNULUS, LIMIT, MIN_DRILL, PadSpec, Point, Result, Side, point, size};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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

pub(crate) fn orientation(degrees: f64) -> Result<i32> {
    if !degrees.is_finite() || !(0.0..360.0).contains(&degrees) {
        return Err(
            "component rotation must be from 0 up to (but not including) 360 degrees".into(),
        );
    }
    angle(degrees)
}

pub(crate) fn rotated([x, y]: [f64; 2], rotation_mdeg: i32) -> [f64; 2] {
    // Use the same magnitudes in every quadrant so rounding to the native
    // grid commutes with quarter turns and placement mirrors.
    let angle = rotation_mdeg.rem_euclid(360_000);
    let remainder = angle % 90_000;
    let first_octant = remainder.min(90_000 - remainder);
    let (sin, cos) = if first_octant == 45_000 {
        let diagonal = std::f64::consts::FRAC_1_SQRT_2;
        (diagonal, diagonal)
    } else {
        (f64::from(first_octant) / 1000.0).to_radians().sin_cos()
    };
    let (sin, cos) = if remainder > 45_000 {
        (cos, sin)
    } else {
        (sin, cos)
    };
    let [x, y] = [x * cos - y * sin, x * sin + y * cos];
    match angle / 90_000 {
        0 => [x, y],
        1 => [-y, x],
        2 => [-x, -y],
        _ => [y, -x],
    }
}

pub(crate) fn placed_angle(angle: i32, rotation: i16, side: Side) -> i32 {
    placed_angle_mdeg(angle, i32::from(rotation) * 1000, side)
}

pub(crate) fn placed_angle_mdeg(angle: i32, rotation_mdeg: i32, side: Side) -> i32 {
    let angle = if side == Side::Bottom {
        180_000 - angle
    } else {
        angle
    };
    (angle + rotation_mdeg).rem_euclid(360_000)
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
                "slot requires a minimum width of 0.25 mm and a greater end-to-end length".into(),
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
            return Err("slot outside native coordinate or rotation range".into());
        }
        if self.ends()[0] == self.ends()[1] {
            return Err("slot endpoints must be distinct at micrometer precision".into());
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
            layers: crate::geometry::LayerSet::All,
        }
    }
}

impl PadSpec {
    pub(crate) fn validate_drill_offset(&self) -> Result<()> {
        let Some(offset) = self.drill_offset else {
            return Ok(());
        };
        if self.drill.is_none() || self.slot.is_some() {
            return Err("offset drill center requires a drilled circular pad".into());
        }
        if offset
            .into_iter()
            .any(|value| !(-LIMIT..=LIMIT).contains(&value))
            || offset.into_iter().zip(self.a).any(|(delta, anchor)| {
                anchor
                    .checked_add(delta)
                    .is_none_or(|value| !(-LIMIT..=LIMIT).contains(&value))
            })
        {
            return Err("offset drill center outside native coordinate range".into());
        }
        Ok(())
    }

    pub(crate) fn validate_slot(&self) -> Result<()> {
        if let Some(slot) = self.slot {
            slot.validate()?;
            let land = Copper {
                land: self.shape.clone(),
                a: self.a,
                b: self.b,
                radius: self
                    .shape
                    .as_ref()
                    .map_or(f64::from(self.diameter) / 2.0, |land| {
                        f64::from(land.corner_radius)
                    }),
                layers: crate::geometry::LayerSet::All,
            };
            if self.drill.is_some() || self.opposite == Some(true) || !slot_surrounded(slot, &land)
            {
                return Err(
                    "plated slot requires its own copper land with at least 0.125 mm annular ring"
                        .into(),
                );
            }
        }
        Ok(())
    }
}

impl crate::model::Pad {
    pub(crate) fn validate_drill_offset(&self) -> Result<()> {
        PadSpec {
            a: self.a,
            b: self.b,
            diameter: self.diameter,
            drill: self.drill,
            drill_offset: self.drill_offset,
            slot: self.slot,
            shape: self.shape.clone(),
            opposite: None,
            layer_overrides: Default::default(),
            apertures: Default::default(),
        }
        .validate_drill_offset()
    }
}

pub(crate) fn slot_surrounded(slot: Slot, land: &Copper) -> bool {
    slot.ends()
        .into_iter()
        .all(|p| land.signed_distance(p) + f64::from(ANNULUS) + f64::from(slot.width) / 2.0 <= 1e-7)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ComponentTransform;

    #[test]
    fn slots_keep_their_grid_endpoints_through_quarter_turns_and_mirrors() {
        let at = [3000, 8000];
        for rotation_mdeg in [0, 30_000, 45_000, 60_000, 123_456, 270_000] {
            let slot = Slot {
                center: [1, 7],
                width: 900,
                length: 2110,
                rotation_mdeg,
            };
            for side in [Side::Top, Side::Bottom] {
                for rotation in [0, 90, 180, 270] {
                    let transform = ComponentTransform::from_parts(at, rotation, side);
                    let placed = Slot {
                        center: transform.point(slot.center),
                        rotation_mdeg: transform.placed_angle(rotation_mdeg),
                        ..slot
                    };
                    let mut expected = slot.ends().map(|p| transform.point(p));
                    let mut got = placed.ends();
                    expected.sort_unstable();
                    got.sort_unstable();
                    assert_eq!(got, expected);
                }
            }
        }
    }
}

/// A copper land definition used as the resolved geometry for one named board layer.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LayerLand {
    pub a: crate::model::Point,
    pub b: crate::model::Point,
    pub diameter: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<crate::land::Land>,
}

impl LayerLand {
    /// Place a footprint-local land in board coordinates.
    pub fn placed(mut self, at: Point, rotation_mdeg: i32, side: Side) -> Result<Self> {
        let transform = crate::model::ComponentTransform::from_mdeg(at, rotation_mdeg, side);
        self.a = transform.checked_point(self.a)?;
        self.b = transform.checked_point(self.b)?;
        if self
            .a
            .into_iter()
            .chain(self.b)
            .any(|value| !(-LIMIT..=LIMIT).contains(&value))
        {
            return Err("placed layer land outside native coordinate range".into());
        }
        if let Some(shape) = &mut self.shape {
            let mut angle = transform.placed_angle(shape.rotation_mdeg);
            if side == Side::Bottom {
                shape.mirror_x();
                // The reflected contour already accounts for the change in handedness.
                angle = (angle - 180_000).rem_euclid(360_000);
            }
            shape.rotation_mdeg = angle;
        }
        Ok(self)
    }
}

pub(crate) fn deserialize_named_overrides<'de, D>(
    deserializer: D,
) -> std::result::Result<BTreeMap<String, LayerLandOverride>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct UniqueLayers;
    impl<'de> serde::de::Visitor<'de> for UniqueLayers {
        type Value = BTreeMap<String, LayerLandOverride>;

        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str("pad land overrides keyed by distinct copper layer names")
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut input: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut overrides = BTreeMap::new();
            while let Some((layer, land)) = input.next_entry::<String, LayerLandOverride>()? {
                match overrides.entry(layer) {
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        entry.insert(land);
                    }
                    std::collections::btree_map::Entry::Occupied(entry) => {
                        return Err(serde::de::Error::custom(format!(
                            "duplicate pad override for copper layer {}",
                            entry.key()
                        )));
                    }
                }
            }
            Ok(overrides)
        }
    }
    deserializer.deserialize_map(UniqueLayers)
}

pub(crate) fn validate_saved_overrides(
    board: &crate::model::Board,
    pad: &crate::model::Pad,
    id: &str,
) -> Result<()> {
    if pad.layer_overrides.is_empty() {
        return crate::apertures::validate_override_apertures(
            pad,
            pad.aperture_overrides.over(pad.aperture_defaults),
            id,
        );
    }
    let entries: Vec<_> = pad
        .layer_overrides
        .iter()
        .map(|(layer, land)| PadLayerOverride {
            layer: layer.clone(),
            land: land.clone(),
        })
        .collect();
    PadLayerOverride::validate_all(&entries, board)?;
    for layer in pad.layer_overrides.keys() {
        resolve_pad_layer(board, pad, layer, &pad.layer_overrides)?;
    }
    validate_pad_layer_rings(board, pad, &pad.layer_overrides)?;
    crate::apertures::validate_override_apertures(
        pad,
        pad.aperture_overrides.over(pad.aperture_defaults),
        id,
    )
}

pub(crate) fn validate_footprint_stack(
    footprint: &crate::model::Footprint,
    board: Option<&crate::model::Board>,
) -> Result<()> {
    if footprint
        .pads
        .values()
        .all(|pad| pad.layer_overrides.is_empty())
    {
        return Ok(());
    }
    // Catalog templates have names but no stackup. Validate their local geometry
    // with those names, and check actual layer membership when embedding a part.
    let template_board;
    let board = if let Some(board) = board {
        board
    } else {
        let inner: std::collections::BTreeSet<_> = footprint
            .pads
            .values()
            .flat_map(|pad| pad.layer_overrides.keys())
            .filter(|layer| !matches!(layer.as_str(), "top" | "bottom"))
            .cloned()
            .collect();
        template_board = crate::model::Board {
            inner_copper_layers: inner.into_iter().collect(),
            ..Default::default()
        };
        crate::model::Board::validate_copper_layers(&template_board.inner_copper_layers)?;
        &template_board
    };
    for (pin, spec) in &footprint.pads {
        if spec.layer_overrides.is_empty() {
            continue;
        }
        let pad = crate::model::Pad {
            a: spec.a,
            b: spec.b,
            diameter: spec.diameter,
            drill: spec.drill,
            drill_offset: spec.drill_offset,
            slot: spec.slot,
            shape: spec.shape.clone(),
            side: if spec.opposite == Some(true) {
                Side::Bottom
            } else {
                Side::Top
            },
            aperture_defaults: spec.apertures,
            aperture_overrides: Default::default(),
            layer_overrides: spec.layer_overrides.clone(),
        };
        validate_saved_overrides(board, &pad, &format!("{}.{pin}", footprint.id))?;
    }
    Ok(())
}

/// An explicit override of the land on a layer. An absent entry inherits the pad land.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum LayerLandOverride {
    Replace { geometry: LayerLand },
    Suppress,
}

/// Resolved copper land and the independent bore of a plated pad.
pub struct LayerPadGeometry {
    pub land: Option<LayerLand>,
    pub bore: Option<Copper>,
    layer: CopperLayer,
    plated: bool,
}

impl LayerPadGeometry {
    pub fn for_mechanical_hole(hole: &crate::model::MechanicalHole, layer: CopperLayer) -> Self {
        Self {
            land: None,
            bore: Some(crate::geometry::hole_extent(hole)),
            layer,
            plated: false,
        }
    }

    /// A plated wall still provides a contact on a layer with no land.
    pub fn plated_barrel(&self) -> Option<&Copper> {
        self.bore.as_ref().filter(|_| self.plated)
    }

    /// Geometric contact with the plated wall on this layer. Callers still check net identity.
    pub fn touches_barrel(&self, copper: &Copper) -> bool {
        self.plated_barrel().is_some_and(|bore| {
            copper.layers.includes(self.layer) && copper_touches_wall(bore, copper)
        })
    }
}

pub(crate) fn copper_touches_wall(bore: &Copper, copper: &Copper) -> bool {
    const TOUCH: f64 = 1e-7;
    bore.gap(copper) <= TOUCH
        && copper.core().into_iter().any(|point| {
            crate::land::point_gap(point, bore.a.map(f64::from), bore.b.map(f64::from))
                + copper.radius
                + TOUCH
                >= bore.radius
        })
}

/// Editable list deliberately preserves duplicate names until validation.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PadLayerOverride {
    pub layer: String,
    pub land: LayerLandOverride,
}

impl PadLayerOverride {
    /// Validate against the board's exact layer names and return stable ordered lookup data.
    pub fn validate_all(
        entries: &[Self],
        board: &crate::model::Board,
    ) -> crate::model::Result<BTreeMap<String, LayerLandOverride>> {
        let mut resolved = BTreeMap::new();
        for entry in entries {
            if !board.copper_layer_names().any(|name| name == entry.layer) {
                return Err(format!("unknown copper layer {} in pad override", entry.layer).into());
            }
            if resolved.contains_key(&entry.layer) {
                return Err(
                    format!("duplicate pad override for copper layer {}", entry.layer).into(),
                );
            }
            match &entry.land {
                LayerLandOverride::Replace { geometry } => {
                    if !(1..=LIMIT).contains(&geometry.diameter)
                        || geometry
                            .a
                            .into_iter()
                            .chain(geometry.b)
                            .any(|coordinate| !(-LIMIT..=LIMIT).contains(&coordinate))
                    {
                        return Err(format!(
                            "pad override geometry out of range on {}",
                            entry.layer
                        )
                        .into());
                    }
                    if let Some(shape) = &geometry.shape {
                        shape.validate()?;
                    }
                }
                LayerLandOverride::Suppress if matches!(entry.layer.as_str(), "top" | "bottom") => {
                    return Err(
                        format!("cannot suppress an outer pad land on {}", entry.layer).into(),
                    );
                }
                LayerLandOverride::Suppress => {}
            }
            resolved.insert(entry.layer.clone(), entry.land.clone());
        }
        Ok(resolved)
    }
}

fn pad_inherits_land(pad: &crate::model::Pad, layer: &str) -> bool {
    pad.drill.is_some()
        || pad.slot.is_some()
        || matches!(
            (pad.side, layer),
            (Side::Top, "top") | (Side::Bottom, "bottom")
        )
}

impl From<&crate::model::Pad> for LayerLand {
    fn from(pad: &crate::model::Pad) -> Self {
        Self {
            a: pad.a,
            b: pad.b,
            diameter: pad.diameter,
            shape: pad.shape.clone(),
        }
    }
}

/// Remove explicit replacements that match inherited land geometry on a configured layer.
pub fn normalize_pad_layer_overrides(
    board: &crate::model::Board,
    pad: &crate::model::Pad,
    overrides: &mut BTreeMap<String, LayerLandOverride>,
) {
    let inherited = LayerLand::from(pad);
    overrides.retain(|layer, entry| {
        !matches!(entry, LayerLandOverride::Replace { geometry } if geometry == &inherited
            && board.copper_layer_names().any(|name| name == layer)
            && pad_inherits_land(pad, layer))
    });
}

/// Resolve one named layer without changing the pad's physical plating span.
pub fn resolve_pad_layer(
    board: &crate::model::Board,
    pad: &crate::model::Pad,
    layer: &str,
    overrides: &BTreeMap<String, LayerLandOverride>,
) -> Result<LayerPadGeometry> {
    let layer_index = board
        .copper_layer_names()
        .position(|name| name == layer)
        .ok_or_else(|| format!("unknown copper layer {layer}"))?;
    let resolved_layer = CopperLayer::at(layer_index, board.inner_copper_layers.len() + 2);
    let plated = pad.drill.is_some() || pad.slot.is_some();
    let inherits_land = pad_inherits_land(pad, layer);
    let land = match overrides.get(layer) {
        Some(_) if !inherits_land => {
            return Err(format!("surface mount pad has no land on {layer}").into());
        }
        Some(LayerLandOverride::Suppress) if plated && !matches!(layer, "top" | "bottom") => None,
        Some(LayerLandOverride::Suppress) => {
            return Err("only a plated inner land can be suppressed".into());
        }
        Some(LayerLandOverride::Replace { geometry }) => Some(geometry.clone()),
        None if inherits_land => Some(LayerLand::from(pad)),
        None => None,
    };
    let bore = plated_bore(pad);
    Ok(LayerPadGeometry {
        land,
        bore,
        layer: resolved_layer,
        plated,
    })
}

pub(crate) fn plated_bore(pad: &crate::model::Pad) -> Option<Copper> {
    pad.slot.map(Slot::bore).or_else(|| {
        pad.drill.map(|width| {
            let offset = pad.drill_offset.unwrap_or_default();
            let center = [pad.a[0] + offset[0], pad.a[1] + offset[1]];
            Copper {
                land: None,
                a: center,
                b: center,
                radius: f64::from(width) / 2.0,
                layers: crate::geometry::LayerSet::All,
            }
        })
    })
}

/// Check the physical annular ring in each resolved land without requiring rings where
/// an inner land is explicitly suppressed.
pub fn validate_pad_layer_rings(
    board: &crate::model::Board,
    pad: &crate::model::Pad,
    overrides: &BTreeMap<String, LayerLandOverride>,
) -> Result<()> {
    let Some(bore) = plated_bore(pad) else {
        return Ok(());
    };
    let margin = bore.radius + f64::from(ANNULUS);
    for layer in board.copper_layer_names() {
        let Some(geometry) = resolve_pad_layer(board, pad, layer, overrides)?.land else {
            continue;
        };
        let land = Copper {
            radius: geometry
                .shape
                .as_ref()
                .map_or(f64::from(geometry.diameter) / 2.0, |shape| {
                    f64::from(shape.corner_radius)
                }),
            land: geometry.shape,
            a: geometry.a,
            b: geometry.b,
            layers: crate::geometry::LayerSet::All,
        };
        let endpoints_clear = [bore.a, bore.b]
            .into_iter()
            .all(|end| -land.signed_distance(end) + 1e-7 >= margin);
        let slot_clear = bore.a == bore.b
            || land
                .land
                .as_ref()
                .filter(|shape| shape.polygon.is_some())
                .is_none_or(|shape| {
                    let polygon = shape.core(land.a);
                    let centerline = [bore.a.map(f64::from), bore.b.map(f64::from)];
                    polygon
                        .iter()
                        .zip(polygon.iter().cycle().skip(1))
                        .all(|(&a, &b)| {
                            crate::land::core_gap(&centerline, &[a, b]) + 1e-7 >= margin
                        })
                });
        if !endpoints_clear || !slot_clear {
            return Err(
                format!("pad annular ring below {ANNULUS} µm on copper layer {layer}").into(),
            );
        }
    }
    Ok(())
}

/// Check that a stackup edit preserves every layer named by a pad override.
pub fn validate_inner_layer_replacement<'a>(
    new_inner: &[String],
    overrides: impl IntoIterator<Item = &'a BTreeMap<String, LayerLandOverride>>,
) -> Result<()> {
    crate::model::Board::validate_copper_layers(new_inner)?;
    for overrides in overrides {
        for name in overrides.keys() {
            if !matches!(name.as_str(), "top" | "bottom") && !new_inner.contains(name) {
                return Err(format!(
                    "cannot remove copper layer {name} referenced by pad geometry"
                )
                .into());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod layer_override_tests {
    use super::*;

    fn entry(layer: &str) -> PadLayerOverride {
        PadLayerOverride {
            layer: layer.into(),
            land: LayerLandOverride::Replace {
                geometry: LayerLand {
                    a: [0, 0],
                    b: [0, 0],
                    diameter: 1000,
                    shape: None,
                },
            },
        }
    }

    #[test]
    fn only_plated_bores_contact_copper_at_the_wall() {
        use crate::geometry::LayerSet;
        let board = crate::model::Board {
            inner_copper_layers: vec!["in1".into()],
            ..Default::default()
        };
        let pad: crate::model::Pad = serde_json::from_value(serde_json::json!({
            "a":[1000,1000], "b":[1000,1000], "diameter":1500, "drill":800, "side":"top"
        }))
        .unwrap();
        let overrides = BTreeMap::from([("in1".into(), LayerLandOverride::Suppress)]);
        let plated = resolve_pad_layer(&board, &pad, "in1", &overrides).unwrap();
        let hole = crate::model::MechanicalHole {
            at: [1000, 1000],
            diameter: 800,
            drill_offset: None,
            slot: None,
        };
        let nonplated = LayerPadGeometry::for_mechanical_hole(&hole, CopperLayer::Inner(0));
        let trace = Copper {
            a: [1450, 1000],
            b: [2000, 1000],
            radius: 50.0,
            land: None,
            layers: LayerSet::Single(CopperLayer::Inner(0)),
        };
        assert!(plated.land.is_none());
        assert!(plated.touches_barrel(&trace));
        assert!(nonplated.bore.is_some());
        assert!(!nonplated.touches_barrel(&trace));
        let inside_void = Copper {
            a: pad.a,
            b: pad.a,
            ..trace.clone()
        };
        assert!(!plated.touches_barrel(&inside_void));
        let other_layer = Copper {
            layers: LayerSet::Single(CopperLayer::Top),
            ..trace
        };
        assert!(!plated.touches_barrel(&other_layer));
    }

    #[test]
    fn named_pad_overrides_follow_reordered_layers_and_block_removal() {
        let mut board = crate::model::Board {
            inner_copper_layers: vec!["power".into(), "ground".into()],
            ..Default::default()
        };
        let pad: crate::model::Pad = serde_json::from_value(serde_json::json!({
            "a":[0,0],"b":[0,0],"diameter":1600,"drill":600,"side":"top"
        }))
        .unwrap();
        let overrides = PadLayerOverride::validate_all(
            &[
                PadLayerOverride {
                    layer: "ground".into(),
                    land: LayerLandOverride::Replace {
                        geometry: LayerLand {
                            diameter: 2200,
                            ..LayerLand::from(&pad)
                        },
                    },
                },
                PadLayerOverride {
                    layer: "power".into(),
                    land: LayerLandOverride::Suppress,
                },
            ],
            &board,
        )
        .unwrap();
        let reordered = vec!["ground".into(), "power".into()];
        validate_inner_layer_replacement(&reordered, [&overrides]).unwrap();
        board.inner_copper_layers = reordered;
        assert_eq!(
            resolve_pad_layer(&board, &pad, "ground", &overrides)
                .unwrap()
                .land
                .unwrap()
                .diameter,
            2200
        );
        assert!(
            resolve_pad_layer(&board, &pad, "power", &overrides)
                .unwrap()
                .land
                .is_none()
        );
        assert!(
            validate_inner_layer_replacement(&["power".into()], [&overrides])
                .unwrap_err()
                .to_string()
                .contains("ground")
        );
        assert!(
            validate_inner_layer_replacement(&["power".into(), "POWER".into()], [&overrides])
                .is_err()
        );
    }

    #[test]
    fn pad_ring_reports_undersized_land_at_offset_drill() {
        let board = crate::model::Board {
            inner_copper_layers: vec!["in1".into(), "in2".into()],
            ..Default::default()
        };
        let pad: crate::model::Pad = serde_json::from_value(serde_json::json!({
            "a":[0,0], "b":[0,0], "diameter":1600, "drill":600, "drill_offset":[350,0], "side":"top"
        }))
        .unwrap();
        let mut overrides = BTreeMap::from([
            ("in1".into(), LayerLandOverride::Suppress),
            ("in2".into(), LayerLandOverride::Suppress),
        ]);
        validate_pad_layer_rings(&board, &pad, &overrides).unwrap();
        let geometry = LayerLand {
            diameter: 900,
            ..LayerLand::from(&pad)
        };
        overrides.insert("in1".into(), LayerLandOverride::Replace { geometry });
        assert!(
            validate_pad_layer_rings(&board, &pad, &overrides)
                .unwrap_err()
                .to_string()
                .contains("layer in1")
        );
    }

    #[test]
    fn pad_ring_detects_concave_notch_between_slot_ends() {
        let board = crate::model::Board {
            inner_copper_layers: vec!["in1".into()],
            ..Default::default()
        };
        let pad: crate::model::Pad = serde_json::from_value(serde_json::json!({
            "a":[0,0], "b":[0,0], "diameter":5000, "drill":null, "side":"top",
            "slot":{"center":[0,0],"width":400,"length":2400,"rotation_mdeg":0}
        }))
        .unwrap();
        let contour = crate::profile::validate(vec![
            [-2000, -1000],
            [2000, -1000],
            [2000, 1000],
            [30, 1000],
            [30, -400],
            [-30, -400],
            [-30, 1000],
            [-2000, 1000],
            [-2000, -1000],
        ])
        .unwrap();
        let geometry = LayerLand {
            shape: Some(crate::land::Land {
                size: [4000, 2000],
                corner_radius: 0,
                rotation_mdeg: 0,
                trapezoid_delta: None,
                polygon: Some(contour),
            }),
            ..LayerLand::from(&pad)
        };
        let overrides = BTreeMap::from([("in1".into(), LayerLandOverride::Replace { geometry })]);
        assert!(
            validate_pad_layer_rings(&board, &pad, &overrides)
                .unwrap_err()
                .to_string()
                .contains("layer in1")
        );
    }

    #[test]
    fn bottom_layer_land_preserves_an_asymmetric_polygon_and_bore_offset() {
        use crate::model::ComponentTransform;
        use std::collections::BTreeSet;
        let origin = [12_000, 9_000];
        let transform = ComponentTransform::from_parts(origin, 90, Side::Bottom);
        let local = crate::profile::validate(vec![
            [-900, -400],
            [700, -300],
            [400, 800],
            [-500, 500],
            [-900, -400],
        ])
        .unwrap();
        let shape = crate::land::Land {
            size: [1600, 1200],
            corner_radius: 0,
            rotation_mdeg: 90_000,
            trapezoid_delta: None,
            polygon: Some(local),
        };
        shape.validate().unwrap();
        let center = [100, 200];
        let expected: BTreeSet<_> = shape
            .contour(center)
            .into_iter()
            .map(|p| transform.point(p))
            .collect();
        let land = LayerLand {
            a: center,
            b: center,
            diameter: 2000,
            shape: Some(shape),
        }
        .placed(origin, 90_000, Side::Bottom)
        .unwrap();
        let actual: BTreeSet<_> = land
            .shape
            .as_ref()
            .unwrap()
            .contour(land.a)
            .into_iter()
            .collect();
        assert_eq!(actual, expected);
        let offset = transform.checked_offset([250, -100]).unwrap();
        let pad: crate::model::Pad = serde_json::from_value(serde_json::json!({
            "a":land.a, "b":land.b, "diameter":land.diameter, "drill":600,
            "drill_offset":offset, "side":"bottom"
        }))
        .unwrap();
        let board = crate::model::Board {
            inner_copper_layers: vec!["in1".into()],
            ..Default::default()
        };
        let resolved = resolve_pad_layer(
            &board,
            &pad,
            "in1",
            &BTreeMap::from([(
                "in1".into(),
                LayerLandOverride::Replace {
                    geometry: land.clone(),
                },
            )]),
        )
        .unwrap();
        assert_eq!(resolved.land, Some(land));
        assert_eq!(resolved.bore.unwrap().a, transform.point([350, 100]));
    }

    #[test]
    fn suppressed_inner_land_keeps_the_plated_bore() {
        let board = crate::model::Board {
            inner_copper_layers: vec!["in1".into(), "in2".into()],
            ..Default::default()
        };
        let mut pad: crate::model::Pad = serde_json::from_value(serde_json::json!({
            "a":[1000,2000], "b":[1000,2000], "diameter":1600,
            "drill":800, "drill_offset":[50,0], "side":"top"
        }))
        .unwrap();
        let overrides = PadLayerOverride::validate_all(
            &[PadLayerOverride {
                layer: "in1".into(),
                land: LayerLandOverride::Suppress,
            }],
            &board,
        )
        .unwrap();
        for layer in board.copper_layer_names() {
            let resolved = resolve_pad_layer(&board, &pad, layer, &overrides).unwrap();
            assert_eq!(resolved.land.is_none(), layer == "in1");
            let bore = resolved.bore.unwrap();
            assert_eq!(bore.a, [1050, 2000]);
            assert_eq!(bore.radius, 400.0);
            assert_eq!(bore.layers, crate::geometry::LayerSet::All);
        }
        pad.drill = None;
        pad.drill_offset = None;
        assert!(resolve_pad_layer(&board, &pad, "in1", &overrides).is_err());
        assert!(
            resolve_pad_layer(&board, &pad, "bottom", &BTreeMap::new())
                .unwrap()
                .land
                .is_none()
        );

        pad.slot = Some(Slot {
            center: [1050, 2000],
            width: 800,
            length: 1800,
            rotation_mdeg: 0,
        });
        let slotted = resolve_pad_layer(&board, &pad, "in1", &overrides).unwrap();
        assert!(slotted.land.is_none());
        let bore = slotted.bore.unwrap();
        assert_ne!(bore.a, bore.b);
        assert_eq!(bore.layers, crate::geometry::LayerSet::All);
    }

    #[test]
    fn pad_layer_override_requires_unique_known_exact_names_and_returns_sorted_map() {
        let board = crate::model::Board {
            inner_copper_layers: vec!["inner_a".into(), "inner_b".into()],
            ..crate::model::Board::default()
        };
        let valid = PadLayerOverride::validate_all(
            &[entry("bottom"), entry("inner_b"), entry("top")],
            &board,
        )
        .unwrap();
        assert_eq!(
            valid.keys().map(String::as_str).collect::<Vec<_>>(),
            vec!["bottom", "inner_b", "top"]
        );
        assert!(
            PadLayerOverride::validate_all(&[entry("inner_a"), entry("inner_a")], &board).is_err()
        );
        assert!(PadLayerOverride::validate_all(&[entry("TOP")], &board).is_err());
        assert!(PadLayerOverride::validate_all(&[entry("inner_c")], &board).is_err());
    }
}

#[cfg(test)]
mod normalize_layer_override_tests {
    use super::*;

    #[test]
    fn removes_redundant_outer_replacement_but_keeps_suppressed_inner_and_changed_outer() {
        let board = crate::model::Board {
            inner_copper_layers: vec!["in1".into()],
            ..Default::default()
        };
        let pad: crate::model::Pad = serde_json::from_value(serde_json::json!({
            "a":[1000,2000], "b":[1000,2000], "diameter":1600,
            "drill":800, "side":"top"
        }))
        .unwrap();
        let inherited = LayerLand {
            a: pad.a,
            b: pad.b,
            diameter: pad.diameter,
            shape: pad.shape.clone(),
        };
        let changed = LayerLand {
            diameter: 1800,
            ..inherited.clone()
        };
        let mut overrides = BTreeMap::from([
            (
                "top".into(),
                LayerLandOverride::Replace {
                    geometry: inherited,
                },
            ),
            ("in1".into(), LayerLandOverride::Suppress),
            (
                "bottom".into(),
                LayerLandOverride::Replace {
                    geometry: changed.clone(),
                },
            ),
        ]);
        normalize_pad_layer_overrides(&board, &pad, &mut overrides);
        assert!(!overrides.contains_key("top"));
        assert_eq!(overrides.get("in1"), Some(&LayerLandOverride::Suppress));
        assert_eq!(
            overrides.get("bottom"),
            Some(&LayerLandOverride::Replace { geometry: changed })
        );
        assert!(
            resolve_pad_layer(&board, &pad, "in1", &overrides)
                .unwrap()
                .land
                .is_none()
        );
        assert!(
            resolve_pad_layer(&board, &pad, "bottom", &overrides)
                .unwrap()
                .land
                .is_some()
        );
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPadStackInput {
    pad: String,
    overrides: Vec<PadLayerOverrideInput>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PadLayerOverrideInput {
    pub layer: String,
    pub land: PadLayerLandInput,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum PadLayerLandInput {
    Replace { geometry: LayerLandInput },
    Suppress,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LayerLandInput {
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub diameter: f64,
    #[serde(default)]
    pub shape: Option<crate::land::LandInput>,
}

impl LayerLandInput {
    fn resolve(self) -> crate::model::Result<LayerLand> {
        let a = crate::model::point(self.a)?;
        let b = crate::model::point(self.b)?;
        let diameter = crate::model::size(self.diameter)?;
        let shape = self
            .shape
            .map(crate::land::LandInput::resolve)
            .transpose()?;
        if let Some(shape) = &shape {
            if a != b {
                return Err("shaped pad layer land must use one center for a and b".into());
            }
            if shape.width() != diameter {
                return Err("pad layer land diameter must match shape width".into());
            }
        }
        Ok(LayerLand {
            a,
            b,
            diameter,
            shape,
        })
    }
}

impl SetPadStackInput {
    pub(crate) fn resolve(self) -> crate::model::Result<(String, Vec<PadLayerOverride>)> {
        let mut overrides = Vec::with_capacity(self.overrides.len());
        for entry in self.overrides {
            let land = match entry.land {
                PadLayerLandInput::Replace { geometry } => LayerLandOverride::Replace {
                    geometry: geometry.resolve()?,
                },
                PadLayerLandInput::Suppress => LayerLandOverride::Suppress,
            };
            overrides.push(PadLayerOverride {
                layer: entry.layer,
                land,
            });
        }
        Ok((self.pad, overrides))
    }
}

#[cfg(test)]
mod set_pad_stack_input_tests {
    use super::*;

    #[test]
    fn resolves_millimeter_geometry_and_preserves_suppression_mode() {
        let input: SetPadStackInput = serde_json::from_value(serde_json::json!({
            "pad":"J1.1",
            "overrides":[
                {"layer":"plane","land":{"mode":"replace","geometry":{
                    "a":[5.0,6.0],"b":[5.0,6.0],"diameter":1.0,
                    "shape":{"polygon":[[-1.0,-0.5],[1.0,-0.5],[0.5,0.5],[-1.0,0.5]]}
                }}},
                {"layer":"signal","land":{"mode":"suppress"}}
            ]
        }))
        .unwrap();
        let (pad, entries) = input.resolve().unwrap();
        assert_eq!(pad, "J1.1");
        let resolved = PadLayerOverride::validate_all(
            &entries,
            &crate::model::Board {
                inner_copper_layers: vec!["plane".into(), "signal".into()],
                ..Default::default()
            },
        )
        .unwrap();
        assert!(
            matches!(&resolved["plane"], LayerLandOverride::Replace { geometry } if geometry.a == [5000, 6000] && geometry.diameter == 1000)
        );
        assert!(matches!(resolved["signal"], LayerLandOverride::Suppress));
    }

    #[test]
    fn rejects_shape_center_and_diameter_mismatch() {
        let input: SetPadStackInput = serde_json::from_value(serde_json::json!({
            "pad":"J1.1","overrides":[{"layer":"plane","land":{"mode":"replace","geometry":{
                "a":[1.0,1.0],"b":[1.1,1.0],"diameter":2.0,
                "shape":{"size":[2.0,1.0]}
            }}}]
        }))
        .unwrap();
        assert!(
            input
                .resolve()
                .unwrap_err()
                .to_string()
                .contains("one center")
        );
    }
}

fn stack_layer_name(name: &str, side: Side) -> String {
    match (side, name) {
        (Side::Bottom, "top") => "bottom".into(),
        (Side::Bottom, "bottom") => "top".into(),
        _ => name.into(),
    }
}

pub(crate) fn place_layer_overrides(
    map: &BTreeMap<String, LayerLandOverride>,
    at: Point,
    rotation_mdeg: i32,
    side: Side,
) -> Result<BTreeMap<String, LayerLandOverride>> {
    map.iter()
        .map(|(name, entry)| {
            let placed = match entry {
                LayerLandOverride::Replace { geometry } => LayerLandOverride::Replace {
                    geometry: geometry.clone().placed(at, rotation_mdeg, side)?,
                },
                LayerLandOverride::Suppress => LayerLandOverride::Suppress,
            };
            Ok((stack_layer_name(name, side), placed))
        })
        .collect()
}

pub(crate) fn local_layer_overrides(
    map: &BTreeMap<String, LayerLandOverride>,
    transform: crate::model::ComponentTransform,
    side: Side,
) -> Result<BTreeMap<String, LayerLandOverride>> {
    map.iter()
        .map(|(name, entry)| {
            let local = match entry {
                LayerLandOverride::Suppress => LayerLandOverride::Suppress,
                LayerLandOverride::Replace { geometry } => {
                    let mut local = geometry.clone();
                    local.a = transform.local_point(local.a)?;
                    local.b = transform.local_point(local.b)?;
                    if let Some(shape) = &mut local.shape {
                        let mut angle = shape.rotation_mdeg;
                        if side == Side::Bottom {
                            shape.mirror_x();
                            angle = (angle + 180_000).rem_euclid(360_000);
                        }
                        shape.rotation_mdeg = transform.local_angle(angle);
                    }
                    LayerLandOverride::Replace { geometry: local }
                }
            };
            Ok((stack_layer_name(name, side), local))
        })
        .collect()
}

pub(crate) fn set_pad_stack(
    board: &mut crate::model::Board,
    input: SetPadStackInput,
) -> Result<()> {
    let (id, entries) = input.resolve()?;
    let (reference, pin) = id.split_once('.').ok_or("use COMPONENT.PAD")?;
    let component = board
        .components
        .get(reference)
        .ok_or_else(|| format!("unknown component {reference}"))?;
    let mut proposed = board.pad(&id)?.clone();
    let mut overrides = PadLayerOverride::validate_all(&entries, board)?;
    normalize_pad_layer_overrides(board, &proposed, &mut overrides);
    if overrides == proposed.layer_overrides {
        return Ok(());
    }
    proposed.layer_overrides = overrides;
    validate_saved_overrides(board, &proposed, &id)?;
    let local_map = if component.local_geometry.is_some() {
        Some(local_layer_overrides(
            &proposed.layer_overrides,
            crate::model::ComponentTransform::from_component(component),
            component.side,
        )?)
    } else {
        None
    };
    let net = board
        .nets
        .iter()
        .find(|(_, pads)| pads.contains(&id))
        .map(|(net, _)| net.clone());
    board.drc_waivers.replace_pad(&id)?;
    let component = board
        .components
        .get_mut(reference)
        .expect("known component");
    component.pads.insert(pin.into(), proposed);
    if let (Some(local), Some(map)) = (&mut component.local_geometry, local_map) {
        local
            .pads
            .get_mut(pin)
            .expect("known local pad")
            .layer_overrides = map;
    }
    if let Some(net) = net {
        board.mark_route_stale(&net);
    }
    Ok(())
}
