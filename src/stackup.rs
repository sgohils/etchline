use crate::model::{Board, Result, size};
use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Stackup {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) fabrication_profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) fabrication_profile_version: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) fabrication_profile_layers: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) via_capability_um: Option<ViaCapability>,
    pub(crate) copper_um: BTreeMap<String, i32>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub(crate) total_tolerance_um: i32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) foil_um: BTreeMap<String, i32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) materials: BTreeMap<String, DielectricMaterial>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) dielectrics: Vec<Dielectric>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) reference_planes: Vec<ReferencePlane>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) reference_acknowledgments: Vec<ReferenceAcknowledgment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReferenceAcknowledgment {
    pub(crate) track_id: String,
    pub(crate) pour: String,
    pub(crate) fingerprint: String,
    pub(crate) reason: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcknowledgeReferenceInput {
    track_id: String,
    pour: String,
    reason: String,
}

fn is_zero(value: &i32) -> bool {
    *value == 0
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ViaCapability {
    pub(crate) drill_min_um: i32,
    pub(crate) drill_max_um: i32,
    pub(crate) pad_min_um: i32,
    pub(crate) pad_max_um: i32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CopperInput {
    layer: String,
    thickness_mm: f64,
    foil_thickness_mm: Option<f64>,
}

fn native_copper(
    layers: Vec<CopperInput>,
) -> Result<(BTreeMap<String, i32>, BTreeMap<String, i32>)> {
    let mut finished = BTreeMap::new();
    let mut foil = BTreeMap::new();
    for layer in layers {
        let amount = size(layer.thickness_mm)?;
        let foil_amount = layer.foil_thickness_mm.map(size).transpose()?;
        if foil_amount.is_some_and(|value| value > amount) {
            return Err(format!(
                "foil thickness exceeds finished copper thickness for {}",
                layer.layer
            )
            .into());
        }
        if finished.insert(layer.layer.clone(), amount).is_some() {
            return Err(format!("duplicate copper thickness for {}", layer.layer).into());
        }
        if let Some(foil_amount) = foil_amount {
            foil.insert(layer.layer, foil_amount);
        }
    }
    Ok((finished, foil))
}

pub(crate) fn set_copper(board: &mut Board, layers: Vec<CopperInput>) -> Result<()> {
    let mut next = board.physical_stackup.clone().unwrap_or(Stackup {
        fabrication_profile: None,
        fabrication_profile_version: None,
        fabrication_profile_layers: None,
        via_capability_um: None,
        copper_um: BTreeMap::new(),
        total_tolerance_um: 0,
        foil_um: BTreeMap::new(),
        materials: BTreeMap::new(),
        dielectrics: Vec::new(),
        reference_planes: Vec::new(),
        reference_acknowledgments: Vec::new(),
    });
    (next.copper_um, next.foil_um) = native_copper(layers)?;
    next.validate(board)?;
    board.physical_stackup = Some(next);
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DielectricMaterial {
    pub(crate) name: String,
    pub(crate) source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) source_revision: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) measurements: Vec<MaterialMeasurement>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MaterialMeasurement {
    pub(crate) frequency_hz: u64,
    pub(crate) relative_permittivity_milli: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) loss_tangent_ppm: Option<i32>,
}

pub(crate) fn missing_material_facts(stackup: &Stackup) -> BTreeMap<String, Vec<&'static str>> {
    stackup
        .materials
        .iter()
        .filter_map(|(id, material)| {
            let has_permittivity = !material.measurements.is_empty();
            let has_loss = material
                .measurements
                .iter()
                .any(|measurement| measurement.loss_tangent_ppm.is_some());
            let mut missing = Vec::new();
            if !has_permittivity {
                missing.push("relative_permittivity");
            }
            if !has_loss {
                missing.push("loss_tangent");
            }
            (!missing.is_empty()).then(|| (id.clone(), missing))
        })
        .collect()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialMeasurementInput {
    frequency_hz: u64,
    relative_permittivity: f64,
    loss_tangent: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DielectricMaterialInput {
    id: String,
    name: String,
    source: String,
    source_revision: Option<String>,
    #[serde(default)]
    measurements: Vec<MaterialMeasurementInput>,
}

pub(crate) fn set_material(board: &mut Board, input: DielectricMaterialInput) -> Result<()> {
    crate::model::id(&input.id)?;
    let valid_text = |value: &str, maximum: usize| {
        !value.trim().is_empty() && value.len() <= maximum && !value.chars().any(char::is_control)
    };
    if !valid_text(&input.name, 128)
        || !valid_text(&input.source, 256)
        || input
            .source_revision
            .as_deref()
            .is_some_and(|value| !valid_text(value, 64))
    {
        return Err("dielectric material name and source metadata must be printable and within their size limits".into());
    }
    let stackup = board
        .physical_stackup
        .as_mut()
        .ok_or("define copper thicknesses before dielectric materials")?;
    let mut frequencies = std::collections::BTreeSet::new();
    let measurements = input
        .measurements
        .into_iter()
        .map(|measurement| {
            if !(1..=100_000_000_000).contains(&measurement.frequency_hz)
                || !frequencies.insert(measurement.frequency_hz)
            {
                return Err("dielectric material measurement frequencies must be unique and between 1 Hz and 100 GHz".into());
            }
            Ok(MaterialMeasurement {
                frequency_hz: measurement.frequency_hz,
                relative_permittivity_milli: permittivity_milli(measurement.relative_permittivity)?,
                loss_tangent_ppm: measurement.loss_tangent.map(loss_tangent_ppm).transpose()?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    stackup.materials.insert(
        input.id,
        DielectricMaterial {
            name: input.name,
            source: input.source,
            source_revision: input.source_revision,
            measurements,
        },
    );
    Ok(())
}

pub(crate) fn remove_material(board: &mut Board, id: &str) -> Result<()> {
    crate::model::id(id)?;
    let stackup = board
        .physical_stackup
        .as_mut()
        .ok_or("there is no physical stackup")?;
    if stackup
        .dielectrics
        .iter()
        .any(|interval| interval.material_id.as_deref() == Some(id))
    {
        return Err(format!(
            "cannot remove dielectric material {id} while a dielectric interval references it"
        )
        .into());
    }
    if stackup.materials.remove(id).is_none() {
        return Err(format!("unknown dielectric material {id}").into());
    }
    Ok(())
}

impl Stackup {
    pub(crate) fn validate_total(&self, requested: i32) -> Result<()> {
        if self.dielectrics.is_empty() {
            return Ok(());
        }
        let total = self
            .copper_um
            .values()
            .map(|&value| i64::from(value))
            .chain(
                self.dielectrics
                    .iter()
                    .map(|interval| i64::from(interval.thickness_um)),
            )
            .sum::<i64>();
        if self.total_tolerance_um < 0
            || (total - i64::from(requested)).abs() > i64::from(self.total_tolerance_um)
        {
            return Err(format!("physical stackup totals {total} um against board thickness {requested} um (difference {:+} um)",
                total-i64::from(requested)).into());
        }
        Ok(())
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        let expected: Vec<_> = board.copper_layer_names().collect();
        if self.fabrication_profile.is_some()
            && self
                .fabrication_profile_layers
                .as_ref()
                .is_some_and(|layers| {
                    layers
                        .iter()
                        .map(String::as_str)
                        .ne(expected.iter().copied())
                })
        {
            return Err(
                "fabrication profile layer schema does not match the controlled project layers"
                    .into(),
            );
        }
        for layer in &expected {
            let thickness = self
                .copper_um
                .get(*layer)
                .ok_or_else(|| format!("missing copper thickness for {layer}"))?;
            if !(1..=crate::model::LIMIT).contains(thickness) {
                return Err(format!("invalid copper thickness for {layer}").into());
            }
        }
        if let Some(name) = self
            .copper_um
            .keys()
            .find(|name| !expected.contains(&name.as_str()))
        {
            return Err(format!("unknown copper thickness layer {name}").into());
        }
        for (name, thickness) in &self.foil_um {
            let finished = self
                .copper_um
                .get(name)
                .ok_or_else(|| format!("unknown copper foil layer {name}"))?;
            if !(1..=*finished).contains(thickness) {
                return Err(format!("invalid copper foil thickness for {name}").into());
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        for reference in &self.reference_planes {
            if !expected.contains(&reference.signal_layer.as_str())
                || reference.pour.is_empty()
                || reference.net.is_empty()
            {
                return Err("reference plane requires an active signal layer, a named pour and its return net".into());
            }
            if !seen.insert((&reference.signal_layer, &reference.pour)) {
                return Err("duplicate reference plane for signal layer and pour".into());
            }
            if reference
                .net_class
                .as_ref()
                .is_some_and(|class| !board.net_classes.contains_key(class))
            {
                return Err("reference plane names an unknown routed net class".into());
            }
        }
        if !self.dielectrics.is_empty() {
            validate_intervals(&expected, &self.dielectrics, &self.materials)?;
            self.validate_total(board.thickness_um())?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Dielectric {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) id: Option<String>,
    pub(crate) upper: String,
    pub(crate) lower: String,
    pub(crate) thickness_um: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) guaranteed_min_thickness_um: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) guaranteed_max_thickness_um: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) material: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) material_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) relative_permittivity_milli: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) loss_tangent_ppm: Option<i32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DielectricInput {
    id: Option<String>,
    upper: String,
    lower: String,
    thickness_mm: f64,
    guaranteed_min_thickness_mm: Option<f64>,
    guaranteed_max_thickness_mm: Option<f64>,
    material: Option<String>,
    material_id: Option<String>,
    relative_permittivity: Option<f64>,
    loss_tangent: Option<f64>,
}

fn native_intervals(intervals: Vec<DielectricInput>) -> Result<Vec<Dielectric>> {
    intervals
        .into_iter()
        .map(|input| {
            Ok(Dielectric {
                id: input.id,
                upper: input.upper,
                lower: input.lower,
                thickness_um: size(input.thickness_mm)?,
                guaranteed_min_thickness_um: input
                    .guaranteed_min_thickness_mm
                    .map(size)
                    .transpose()?,
                guaranteed_max_thickness_um: input
                    .guaranteed_max_thickness_mm
                    .map(size)
                    .transpose()?,
                material: input.material,
                material_id: input.material_id,
                relative_permittivity_milli: input
                    .relative_permittivity
                    .map(permittivity_milli)
                    .transpose()?,
                loss_tangent_ppm: input.loss_tangent.map(loss_tangent_ppm).transpose()?,
            })
        })
        .collect()
}

fn permittivity_milli(value: f64) -> Result<i32> {
    let scaled = (value * 1000.0).round();
    if !(1001.0..=128_000.0).contains(&scaled) || value > 128.0 {
        return Err(
            "dielectric relative permittivity must be representable above 1 and no more than 128"
                .into(),
        );
    }
    Ok(scaled as i32)
}

fn loss_tangent_ppm(value: f64) -> Result<i32> {
    let scaled = (value * 1_000_000.0).round();
    if !scaled.is_finite() || !(0.0..=100_000.0).contains(&scaled) {
        return Err("dielectric loss tangent must be between 0 and 0.1".into());
    }
    Ok(scaled as i32)
}

fn validate_intervals(
    layers: &[&str],
    dielectrics: &[Dielectric],
    materials: &BTreeMap<String, DielectricMaterial>,
) -> Result<()> {
    if dielectrics.len() + 1 != layers.len() {
        return Err(format!(
            "stackup needs exactly {} dielectric intervals",
            layers.len() - 1
        )
        .into());
    }
    let mut identifiers = std::collections::BTreeSet::new();
    for (adjacent, interval) in layers.windows(2).zip(dielectrics) {
        if (interval.upper.as_str(), interval.lower.as_str()) != (adjacent[0], adjacent[1]) {
            return Err(format!(
                "expected dielectric interval from {} to {}",
                adjacent[0], adjacent[1]
            )
            .into());
        }
        if let Some(id) = &interval.id {
            crate::model::id(id)?;
            if !identifiers.insert(id) {
                return Err(format!("duplicate dielectric interval id {id}").into());
            }
        }
        if let Some(id) = &interval.material_id
            && !materials.contains_key(id)
        {
            return Err(format!("unknown dielectric material {id}").into());
        }
        if let Some(material) = &interval.material
            && (material.trim().is_empty()
                || material.len() > 128
                || material.chars().any(char::is_control))
        {
            return Err("dielectric material must contain printable text up to 128 bytes".into());
        }
        if interval
            .relative_permittivity_milli
            .is_some_and(|value| !(1001..=128_000).contains(&value))
        {
            return Err("invalid dielectric relative permittivity".into());
        }
        if interval
            .loss_tangent_ppm
            .is_some_and(|value| !(0..=100_000).contains(&value))
        {
            return Err("invalid dielectric loss tangent".into());
        }
        if !(1..=crate::model::LIMIT).contains(&interval.thickness_um) {
            return Err(format!(
                "invalid dielectric thickness from {} to {}",
                interval.upper, interval.lower
            )
            .into());
        }
        if interval
            .guaranteed_min_thickness_um
            .is_some_and(|minimum| minimum < 1 || minimum > interval.thickness_um)
            || interval.guaranteed_max_thickness_um.is_some_and(|maximum| {
                maximum < interval.thickness_um || maximum > crate::model::LIMIT
            })
            || interval.guaranteed_min_thickness_um.is_some_and(|minimum| {
                interval
                    .guaranteed_max_thickness_um
                    .is_some_and(|maximum| minimum > maximum)
            })
        {
            return Err(format!(
                "invalid guaranteed thickness range for dielectric interval {} to {}",
                interval.upper, interval.lower
            )
            .into());
        }
    }
    Ok(())
}

pub(crate) fn set_dielectrics(board: &mut Board, intervals: Vec<DielectricInput>) -> Result<()> {
    let mut next = board
        .physical_stackup
        .clone()
        .ok_or("define copper thicknesses before dielectric intervals")?;
    next.dielectrics = native_intervals(intervals)?;
    let layers: Vec<_> = board.copper_layer_names().collect();
    validate_intervals(&layers, &next.dielectrics, &next.materials)?;
    next.validate(board)?;
    board.physical_stackup = Some(next);
    Ok(())
}

#[derive(Debug, Serialize)]
pub(crate) struct Conductor<'a> {
    pub(crate) layer: &'a str,
    pub(crate) thickness_um: i32,
    pub(crate) foil_thickness_um: Option<i32>,
    pub(crate) top_um: f64,
    pub(crate) bottom_um: f64,
}

impl Stackup {
    pub(crate) fn conductors<'a>(&self, board: &'a Board) -> Option<Vec<Conductor<'a>>> {
        if self.dielectrics.is_empty() {
            return None;
        }
        let mut surface = f64::from(board.thickness_um()) / 2.0;
        Some(
            board
                .copper_layer_names()
                .enumerate()
                .map(|(index, layer)| {
                    let thickness_um = self.copper_um[layer];
                    let top_um = surface;
                    let bottom_um = top_um - f64::from(thickness_um);
                    surface = bottom_um
                        - self
                            .dielectrics
                            .get(index)
                            .map_or(0.0, |interval| f64::from(interval.thickness_um));
                    Conductor {
                        layer,
                        thickness_um,
                        foil_thickness_um: self.foil_um.get(layer).copied(),
                        top_um,
                        bottom_um,
                    }
                })
                .collect(),
        )
    }
}

impl Board {
    pub(crate) fn via_barrel_depth_um(&self, span: Option<&crate::model::ViaSpan>) -> Option<i32> {
        let Some(span) = span else {
            return Some(self.thickness_um());
        };
        let (first, last) = span.indices(&self.inner_copper_layers).ok()?;
        if first == 0 && last == self.inner_copper_layers.len() + 1 {
            return Some(self.thickness_um());
        }
        let stack = self.physical_stackup.as_ref()?;
        if stack.dielectrics.is_empty() {
            return None;
        }
        let copper = self
            .copper_layer_names()
            .skip(first)
            .take(last - first + 1)
            .map(|layer| stack.copper_um[layer])
            .sum::<i32>();
        let dielectric = stack.dielectrics[first..last]
            .iter()
            .map(|interval| interval.thickness_um)
            .sum::<i32>();
        Some(copper + dielectric)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Replacement {
    inner: Vec<String>,
    copper: Vec<CopperInput>,
    dielectrics: Vec<DielectricInput>,
    #[serde(default)]
    materials: BTreeMap<String, DielectricMaterial>,
    fabrication_profile: Option<String>,
    thickness_tolerance_mm: Option<f64>,
    thickness_mm: Option<f64>,
}

impl Replacement {
    pub(crate) fn put(
        self,
        board: &mut Board,
        catalog: fn(&str, u32) -> Option<crate::model::Footprint>,
    ) -> Result<()> {
        use crate::model::{Edit, edit};
        let mut candidate = board.clone();
        candidate.physical_stackup = None;
        edit(
            &mut candidate,
            Edit::SetCopperLayers { inner: self.inner },
            catalog,
        )?;
        if let Some(thickness_mm) = self.thickness_mm {
            edit(
                &mut candidate,
                Edit::SetBoardThickness { thickness_mm },
                catalog,
            )?;
        }
        set_copper(&mut candidate, self.copper)?;
        candidate
            .physical_stackup
            .as_mut()
            .expect("set_copper creates physical stackup")
            .materials = self.materials;
        let profile_defaults = match self.fabrication_profile.as_deref() {
            None => None,
            Some("prototype") => Some((
                "prototype".to_owned(),
                1,
                5,
                vec!["top".to_owned(), "bottom".to_owned()],
            )),
            Some(name) => return Err(format!("unknown fabrication profile {name}").into()),
        };
        candidate
            .physical_stackup
            .as_mut()
            .expect("set_copper creates physical stackup")
            .fabrication_profile = profile_defaults
            .as_ref()
            .map(|(name, _, _, _)| name.clone());
        candidate
            .physical_stackup
            .as_mut()
            .expect("set_copper creates physical stackup")
            .fabrication_profile_version =
            profile_defaults.as_ref().map(|(_, version, _, _)| *version);
        candidate
            .physical_stackup
            .as_mut()
            .expect("set_copper creates physical stackup")
            .fabrication_profile_layers = profile_defaults
            .as_ref()
            .map(|(_, _, _, layers)| layers.clone());
        candidate
            .physical_stackup
            .as_mut()
            .expect("set_copper creates physical stackup")
            .via_capability_um = profile_defaults.as_ref().map(|_| ViaCapability {
            drill_min_um: 200,
            drill_max_um: 500,
            pad_min_um: 400,
            pad_max_um: 1200,
        });
        candidate
            .physical_stackup
            .as_mut()
            .expect("set_copper creates physical stackup")
            .total_tolerance_um = self
            .thickness_tolerance_mm
            .map(|value| if value == 0.0 { Ok(0) } else { size(value) })
            .transpose()?
            .or_else(|| profile_defaults.map(|(_, _, tolerance, _)| tolerance))
            .unwrap_or(0);
        set_dielectrics(&mut candidate, self.dielectrics)?;
        let stackup = candidate
            .physical_stackup
            .as_ref()
            .expect("set_copper creates physical stackup");
        stackup.validate(&candidate)?;
        stackup.validate_total(candidate.thickness_um())?;
        *board = candidate;
        Ok(())
    }
}

pub(crate) fn cross_section(board: &Board) -> Result<String> {
    use std::fmt::Write as _;
    let stack = board
        .physical_stackup
        .as_ref()
        .ok_or("a dimensioned cross-section requires a physical stackup")?;
    let conductors = stack
        .conductors(board)
        .ok_or("a dimensioned cross-section requires dielectric intervals")?;
    let rows = conductors.len() + stack.dielectrics.len();
    let height = 52 + 24 * rows;
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 680 {height}" role="img" aria-label="Physical stackup cross-section">
    <rect width="680" height="{height}" fill="white"/>
    <g font-family="sans-serif" font-size="14" fill="#171719">"##
    );
    writeln!(
        svg,
        r#"<text x="16" y="29" font-weight="bold">Total {} µm</text>"#,
        board.thickness_um()
    )?;
    for (index, conductor) in conductors.iter().enumerate() {
        let y = 46 + 48 * index;
        let layer = crate::visual::svg::escape(conductor.layer);
        let thickness_label = conductor.foil_thickness_um.map_or_else(
            || format!("finished {} µm", conductor.thickness_um),
            |foil| format!("finished {} µm · foil {foil} µm", conductor.thickness_um),
        );
        writeln!(
            svg,
            r##"<rect x="16" y="{y}" width="130" height="24" fill="#b87333"/><text x="160" y="{}">{layer} · {thickness_label}</text>"##,
            y + 17,
        )?;
        if let Some(interval) = stack.dielectrics.get(index) {
            let y = y + 24;
            let material_name = interval
                .material_id
                .as_ref()
                .and_then(|id| stack.materials.get(id))
                .map(|material| material.name.as_str())
                .or(interval.material.as_deref())
                .unwrap_or("Dielectric");
            let material = crate::visual::svg::escape(material_name);
            let material_id = interval
                .material_id
                .as_deref()
                .map(|id| format!(" · {}", crate::visual::svg::escape(id)))
                .unwrap_or_default();
            writeln!(
                svg,
                r##"<rect x="16" y="{y}" width="130" height="24" fill="#ebddbc"/><text x="160" y="{}">{material}{material_id} · {} µm</text>"##,
                y + 17,
                interval.thickness_um
            )?;
        }
    }
    svg.push_str("</g></svg>\n");
    Ok(svg)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferencePlane {
    signal_layer: String,
    pour: String,
    net: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    net_class: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    split_annotation: Option<String>,
}

fn pour_conductor(pour: &crate::pour::Pour) -> Option<&str> {
    use crate::geometry::CopperLayer;
    match pour.layer {
        CopperLayer::Top => Some("top"),
        CopperLayer::Bottom => Some("bottom"),
        CopperLayer::Inner(_) => pour.inner_layer_name.as_deref(),
    }
}

pub(crate) fn set_reference_planes(
    board: &mut Board,
    references: Vec<ReferencePlane>,
) -> Result<()> {
    let mut next = board
        .physical_stackup
        .clone()
        .ok_or("define a physical stackup before selecting reference planes")?;
    for reference in &references {
        let pour = board
            .pours
            .get(&reference.pour)
            .ok_or_else(|| format!("unknown reference plane pour {}", reference.pour))?;
        if pour.net != reference.net
            || pour_conductor(pour) == Some(reference.signal_layer.as_str())
        {
            return Err(
                "reference plane pour must be on a different layer and on the specified return net"
                    .into(),
            );
        }
        if reference
            .net_class
            .as_ref()
            .is_some_and(|class| !board.net_classes.contains_key(class))
        {
            return Err("reference plane names an unknown routed net class".into());
        }
        if reference.split_annotation.as_ref().is_some_and(|note| {
            note.trim().is_empty() || note.len() > 512 || note.chars().any(char::is_control)
        }) {
            return Err("reference split annotation must be printable text up to 512 bytes".into());
        }
    }
    next.reference_planes = references;
    next.validate(board)?;
    board.physical_stackup = Some(next);
    Ok(())
}

pub(crate) fn acknowledge_reference(
    board: &mut Board,
    input: AcknowledgeReferenceInput,
) -> Result<()> {
    if input.reason.trim().is_empty()
        || input.reason.len() > 512
        || input.reason.chars().any(char::is_control)
    {
        return Err(
            "reference acknowledgment reason must be printable text up to 512 bytes".into(),
        );
    }
    let items = crate::geometry::items(board);
    let fills = crate::pour::FillSnapshot::evaluate(board, &items);
    let review =
        reference_review(board, Some(&fills)).ok_or("reference planes are not configured")?;
    let plane = review
        .get(input.track_id.as_str())
        .into_iter()
        .flatten()
        .find(|plane| plane.pour == input.pour)
        .ok_or("track has no evidence for the selected reference pour")?;
    let fingerprint = reference_fingerprint(plane);
    let stack = board
        .physical_stackup
        .as_mut()
        .ok_or("physical stackup is not configured")?;
    stack
        .reference_acknowledgments
        .retain(|ack| ack.track_id != input.track_id || ack.pour != input.pour);
    stack
        .reference_acknowledgments
        .push(ReferenceAcknowledgment {
            track_id: input.track_id,
            pour: input.pour,
            fingerprint,
            reason: input.reason,
        });
    stack
        .reference_acknowledgments
        .sort_by(|left, right| (&left.track_id, &left.pour).cmp(&(&right.track_id, &right.pour)));
    Ok(())
}

fn reference_fingerprint(plane: &PlaneEvidence<'_>) -> String {
    let facts = serde_json::json!({"track_id":plane.track_id,"pour":plane.pour,"net":plane.net,
        "layer":plane.layer,"reference_islands":plane.reference_islands,
        "unsupported_intervals":plane.unsupported_intervals,"route_length_um":plane.route_length_um,
        "supported_length_um":plane.supported_length_um,
        "expected_reference_net":plane.expected_reference_net,
        "expected_reference_net_matches":plane.expected_reference_net_matches});
    format!(
        "{:x}",
        sha2::Sha256::digest(serde_json::to_vec(&facts).expect("reference facts serialize"))
    )
}

#[derive(Debug, Serialize)]
pub(crate) struct PlaneEvidence<'a> {
    pub(crate) track_id: &'a str,
    pub(crate) pour: &'a str,
    pub(crate) net: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) net_class: Option<&'a str>,
    pub(crate) layer: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) expected_reference_net: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) expected_reference_net_matches: Option<bool>,
    pub(crate) covered: bool,
    pub(crate) reference_islands: Vec<String>,
    pub(crate) unsupported_intervals: Vec<serde_json::Value>,
    pub(crate) route_length_um: Option<f64>,
    pub(crate) supported_length_um: Option<f64>,
    pub(crate) unsupported_length_um: Option<f64>,
    pub(crate) coverage_ppm: Option<u32>,
    pub(crate) status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) split_annotation: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) acknowledgment: Option<serde_json::Value>,
}

pub(crate) type ReferenceReview<'a> = BTreeMap<&'a str, Vec<PlaneEvidence<'a>>>;

pub(crate) fn reference_pair_conditions(
    board: &Board,
    review: &ReferenceReview<'_>,
) -> Vec<serde_json::Value> {
    board
        .differential_pairs
        .iter()
        .filter_map(|(pair_id, pair)| {
            let members: Vec<_> = pair
                .nets
                .iter()
                .map(|net| {
                    let evidence: Vec<_> = board
                        .tracks
                        .iter()
                        .filter(|(_, track)| &track.net == net)
                        .flat_map(|(track_id, _)| {
                            review
                                .get(track_id.as_str())
                                .into_iter()
                                .flatten()
                                .map(|plane| {
                                    serde_json::json!({
                                        "track_id": plane.track_id,
                                        "pour": plane.pour,
                                        "net": plane.net,
                                        "layer": plane.layer,
                                        "covered": plane.covered,
                                        "status": plane.status,
                                        "unsupported_intervals": plane.unsupported_intervals,
                                    })
                                })
                        })
                        .collect();
                    serde_json::json!({"net":net,"evidence":evidence})
                })
                .collect();
            let conditions: Vec<_> = members
                .iter()
                .map(|member| {
                    member["evidence"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|plane| {
                            (
                                plane["pour"].clone(),
                                plane["net"].clone(),
                                plane["layer"].clone(),
                                plane["covered"].clone(),
                                plane["status"].clone(),
                            )
                        })
                        .collect::<Vec<_>>()
                })
                .collect();
            let has_evidence = conditions.iter().any(|condition| !condition.is_empty());
            has_evidence.then(|| {
                serde_json::json!({
                    "pair_id": pair_id,
                    "status": if conditions[0] == conditions[1] { "matched_reference_conditions" } else { "mismatched_reference_conditions" },
                    "members": members,
                })
            })
        })
        .collect()
}

pub(crate) fn reference_review_delta(
    before: &Board,
    before_fills: Option<&crate::pour::FillSnapshot>,
    after: &Board,
    after_fills: Option<&crate::pour::FillSnapshot>,
) -> serde_json::Value {
    let before_review = reference_review(before, before_fills);
    let after_review = reference_review(after, after_fills);
    let mut changes = Vec::new();
    if let (Some(before_review), Some(after_review)) = (before_review, after_review) {
        for (track_id, after_evidence) in &after_review {
            for after_plane in after_evidence {
                let before_plane = before_review
                    .get(track_id)
                    .into_iter()
                    .flatten()
                    .find(|plane| plane.pour == after_plane.pour);
                let before_spans = before_plane.map(|plane| &plane.unsupported_intervals);
                let before_spans = before_spans.cloned().unwrap_or_default();
                let added: Vec<_> = after_plane
                    .unsupported_intervals
                    .iter()
                    .filter(|span| !before_spans.contains(span))
                    .cloned()
                    .collect();
                let cleared: Vec<_> = before_spans
                    .iter()
                    .filter(|span| !after_plane.unsupported_intervals.contains(span))
                    .cloned()
                    .collect();
                let before_islands =
                    before_plane.map_or_else(Vec::new, |plane| plane.reference_islands.clone());
                let island_topology_changed = before_islands != after_plane.reference_islands;
                if !added.is_empty() || !cleared.is_empty() || island_topology_changed {
                    changes.push(
                        serde_json::json!({"track_id":track_id,
                        "plane_assignment":{"before":before_plane.map(|plane| serde_json::json!({"pour":plane.pour,"net":plane.net,"layer":plane.layer})),
                            "after":{"pour":after_plane.pour,"net":after_plane.net,"layer":after_plane.layer}},
                        "island_topology":{"before":before_islands,"after":after_plane.reference_islands,"changed":island_topology_changed},
                        "affected_intervals":{"added_gaps":added,"cleared_gaps":cleared}}),
                    );
                }
            }
        }
    }
    serde_json::json!({"changes":changes})
}

pub(crate) fn microstrip_interval(
    board: &Board,
    track: &crate::model::Track,
    planes: &[PlaneEvidence<'_>],
) -> Option<(i32, i32)> {
    let stack = board.physical_stackup.as_ref()?;
    if track.taper_end_width_um.is_some() {
        return None;
    }
    let signal = track.layer.conductor_name();
    let interval = match signal {
        "top" => stack.dielectrics.first()?,
        "bottom" => stack.dielectrics.last()?,
        _ => return None,
    };
    let adjacent = if signal == "top" {
        interval.lower.as_str()
    } else {
        interval.upper.as_str()
    };
    let mut candidates = planes
        .iter()
        .filter(|plane| plane.covered && plane.layer == Some(adjacent));
    candidates.next()?;
    if candidates.next().is_some() {
        return None;
    }
    Some((interval.thickness_um, interval.relative_permittivity_milli?))
}

pub(crate) fn stripline_intervals(
    board: &Board,
    track: &crate::model::Track,
    planes: &[PlaneEvidence<'_>],
) -> std::result::Result<(i32, i32), &'static str> {
    let stack = board
        .physical_stackup
        .as_ref()
        .ok_or("missing physical stackup")?;
    let signal = track.layer.conductor_name();
    let above = stack
        .dielectrics
        .iter()
        .find(|interval| interval.lower == signal);
    let below = stack
        .dielectrics
        .iter()
        .find(|interval| interval.upper == signal);
    let (above, below) = above
        .zip(below)
        .ok_or("missing adjacent dielectric intervals for stripline")?;
    if track.taper_end_width_um.is_some() {
        return Err("stripline requires a uniform track width");
    }
    let has_one = |layer: &str| {
        planes
            .iter()
            .filter(|plane| plane.covered && plane.layer == Some(layer))
            .count()
            == 1
    };
    if !has_one(&above.upper) || !has_one(&below.lower) {
        return Err("stripline requires one covered adjacent return plane above and below");
    }
    let epsilon = above
        .relative_permittivity_milli
        .ok_or("stripline requires dielectric permittivity on both sides")?;
    let below_epsilon = below
        .relative_permittivity_milli
        .ok_or("stripline requires dielectric permittivity on both sides")?;
    if above.thickness_um != below.thickness_um || epsilon != below_epsilon {
        return Err("asymmetric stripline dielectric thickness or permittivity is unsupported");
    }
    Ok((
        above.thickness_um + stack.copper_um[signal] + below.thickness_um,
        epsilon,
    ))
}

pub(crate) fn reference_review<'a>(
    board: &'a Board,
    fills: Option<&crate::pour::FillSnapshot>,
) -> Option<ReferenceReview<'a>> {
    let stack = board
        .physical_stackup
        .as_ref()
        .filter(|stack| !stack.reference_planes.is_empty())?;
    let resolved_net_names = board.resolved_net_names();
    Some(
        board
            .tracks
            .iter()
            .map(|(id, track)| {
                let expected_reference_net = board
                    .net_rules(&track.net)
                    .trace_profile
                    .and_then(|profile| crate::rules::expected_return_net(board, profile));
                let evidence = stack
                    .reference_planes
                    .iter()
                    .filter(|reference| {
                        reference.signal_layer == track.layer.conductor_name()
                            && reference
                                .net_class
                                .as_deref()
                                .is_none_or(|class| board.class_name(&track.net) == class)
                    })
                    .map(|reference| {
                        let layer = board
                            .pours
                            .get(&reference.pour)
                            .filter(|pour| pour.net == reference.net)
                            .and_then(pour_conductor)
                            .filter(|&layer| layer != track.layer.conductor_name());
                        let (reference_islands, unsupported_intervals) = if layer.is_some() {
                            fills.map_or_else(
                                || (Vec::new(), Vec::new()),
                                |fill| fill.named_plane_route_support(&reference.pour, track),
                            )
                        } else {
                            (Vec::new(), Vec::new())
                        };
                        let support_available = layer.is_some() && fills.is_some();
                        let selected_net = resolved_net_names
                            .get(&reference.net)
                            .map_or(reference.net.as_str(), String::as_str);
                        let expected_reference_net_matches = expected_reference_net
                            .as_ref()
                            .map(|expected| expected == selected_net);
                        let route_length_um =
                            support_available.then(|| track.centerline_length_um());
                        let unsupported_length_um = route_length_um.map(|_| {
                            unsupported_intervals
                                .iter()
                                .map(|interval| {
                                    interval["end_distance_um"].as_f64().unwrap_or(0.0)
                                        - interval["start_distance_um"].as_f64().unwrap_or(0.0)
                                })
                                .sum::<f64>()
                        });
                        let supported_length_um = route_length_um
                            .zip(unsupported_length_um)
                            .map(|(route, unsupported)| (route - unsupported).max(0.0));
                        let coverage_ppm =
                            route_length_um
                                .zip(supported_length_um)
                                .map(|(route, supported)| {
                                    (supported / route * 1_000_000.0)
                                        .round()
                                        .clamp(0.0, 1_000_000.0)
                                        as u32
                                });
                        let mut plane = PlaneEvidence {
                            track_id: id,
                            pour: &reference.pour,
                            net: &reference.net,
                            net_class: reference.net_class.as_deref(),
                            layer,
                            expected_reference_net: expected_reference_net.clone(),
                            expected_reference_net_matches,
                            covered: support_available
                                && unsupported_intervals.is_empty()
                                && expected_reference_net_matches != Some(false),
                            status: if expected_reference_net_matches == Some(false) {
                                "unexpected_reference_net"
                            } else if support_available && unsupported_intervals.is_empty() {
                                "covered"
                            } else if reference.split_annotation.is_some() {
                                "intentional_split"
                            } else {
                                "missing_reference_copper"
                            },
                            split_annotation: reference.split_annotation.as_deref(),
                            acknowledgment: None,
                            reference_islands,
                            unsupported_intervals,
                            route_length_um,
                            supported_length_um,
                            unsupported_length_um,
                            coverage_ppm,
                        };
                        if let Some(ack) = stack
                            .reference_acknowledgments
                            .iter()
                            .find(|ack| ack.track_id == *id && ack.pour == reference.pour)
                        {
                            let current = ack.fingerprint == reference_fingerprint(&plane);
                            plane.acknowledgment = Some(serde_json::json!({
                                "state": if current { "current" } else { "stale" },
                                "reason": ack.reason,
                            }));
                        }
                        plane
                    })
                    .collect();
                (id.as_str(), evidence)
            })
            .collect(),
    )
}

pub(crate) fn reference_transitions(
    board: &Board,
    fills: Option<&crate::pour::FillSnapshot>,
) -> Vec<serde_json::Value> {
    let Some(stack) = board
        .physical_stackup
        .as_ref()
        .filter(|stack| !stack.reference_planes.is_empty())
    else {
        return Vec::new();
    };
    let selected: BTreeMap<_, _> = stack
        .reference_planes
        .iter()
        .map(|reference| (reference.signal_layer.as_str(), reference))
        .collect();
    let names = board.resolved_net_names();
    let layer_index = |name: &str| match name {
        "top" => Some(0),
        "bottom" => Some(board.inner_copper_layers.len() + 1),
        _ => board
            .inner_copper_layers
            .iter()
            .position(|layer| layer == name)
            .map(|i| i + 1),
    };
    let mut result = Vec::new();
    for (signal_id, signal_via) in &board.vias {
        let (from, to) = signal_via.span.as_ref().map_or_else(
            || ("top", "bottom"),
            |span| (span.from.as_str(), span.to.as_str()),
        );
        let (Some(from_reference), Some(to_reference)) = (selected.get(from), selected.get(to))
        else {
            continue;
        };
        let from_pour = board.pours.get(&from_reference.pour);
        let to_pour = board.pours.get(&to_reference.pour);
        let from_plane_layer = from_pour.and_then(|pour| pour_conductor(pour));
        let to_plane_layer = to_pour.and_then(|pour| pour_conductor(pour));
        let from_index = from_plane_layer.and_then(layer_index);
        let to_index = to_plane_layer.and_then(layer_index);
        let from_islands = fills.map_or_else(Vec::new, |snapshot| {
            snapshot.named_plane_near_regions(&from_reference.pour, signal_via.at, 1_500.0)
        });
        let to_islands = fills.map_or_else(Vec::new, |snapshot| {
            snapshot.named_plane_near_regions(&to_reference.pour, signal_via.at, 1_500.0)
        });
        let from_net = names
            .get(&from_reference.net)
            .map_or(from_reference.net.as_str(), String::as_str);
        let to_net = names
            .get(&to_reference.net)
            .map_or(to_reference.net.as_str(), String::as_str);
        let mut contacts = Vec::new();
        let status = if from_islands.is_empty() || to_islands.is_empty() {
            "missing_reference_continuity"
        } else if from_net != to_net {
            "different_reference_nets"
        } else if from_index.is_some() && from_index == to_index {
            "same_reference_layer"
        } else if let (Some(first_plane), Some(last_plane)) = (from_index, to_index) {
            let low = first_plane.min(last_plane);
            let high = first_plane.max(last_plane);
            for (candidate_id, candidate) in &board.vias {
                if candidate_id == signal_id
                    || names
                        .get(&candidate.net)
                        .map_or(candidate.net.as_str(), String::as_str)
                        != from_net
                {
                    continue;
                }
                let (via_from, via_to) = candidate
                    .span
                    .as_ref()
                    .and_then(|span| span.indices(&board.inner_copper_layers).ok())
                    .unwrap_or((0, board.inner_copper_layers.len() + 1));
                if via_from > low || via_to < high {
                    continue;
                }
                let contact_id = format!("via/{candidate_id}");
                let from_contacts = fills.map_or_else(Vec::new, |snapshot| {
                    snapshot.named_plane_contact_regions(&from_reference.pour, &contact_id)
                });
                let to_contacts = fills.map_or_else(Vec::new, |snapshot| {
                    snapshot.named_plane_contact_regions(&to_reference.pour, &contact_id)
                });
                if from_contacts.is_empty() || to_contacts.is_empty() {
                    continue;
                }
                let distance = f64::from(candidate.at[0] - signal_via.at[0])
                    .hypot(f64::from(candidate.at[1] - signal_via.at[1]));
                if distance <= 3_000.0 {
                    contacts.push(serde_json::json!({"via_id":candidate_id,"net":candidate.net,
                        "distance_um":distance,"from":candidate.span.as_ref().map_or("top",|span|span.from.as_str()),
                        "to":candidate.span.as_ref().map_or("bottom",|span|span.to.as_str()),
                        "from_reference_islands":from_contacts,"to_reference_islands":to_contacts}));
                }
            }
            if contacts.is_empty() {
                "missing_stitching_contact"
            } else {
                "matched_stitching_contact"
            }
        } else {
            "invalid_reference_layer"
        };
        result.push(serde_json::json!({"signal_via_id":signal_id,"signal_net":signal_via.net,
            "signal_span":{"from":from,"to":to},"status":status,"stitching_contacts":contacts,
            "from_reference_islands":from_islands,"to_reference_islands":to_islands,
            "from_reference":{"pour":from_reference.pour,"net":from_reference.net,"layer":from_plane_layer},
            "to_reference":{"pour":to_reference.pour,"net":to_reference.net,"layer":to_plane_layer}}));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Edit, ViaSpan, edit};
    use serde_json::json;

    fn apply(board: &mut Board, input: serde_json::Value) {
        edit(
            board,
            serde_json::from_value::<Edit>(input).unwrap(),
            crate::parts::get,
        )
        .unwrap();
    }

    #[test]
    fn barrels_include_both_lands_and_crossed_dielectrics() {
        let mut board = Board::default();
        apply(
            &mut board,
            json!({"op":"set_copper_layers","inner":["ground","power"]}),
        );
        let span = |from: &str, to: &str| {
            Some(ViaSpan {
                from: from.into(),
                to: to.into(),
            })
        };
        let blind = span("top", "ground");
        let buried = span("ground", "power");
        let through = span("top", "bottom");
        assert_eq!(board.via_barrel_depth_um(blind.as_ref()), None);
        assert_eq!(board.via_barrel_depth_um(through.as_ref()), Some(1600));
        apply(
            &mut board,
            json!({"op":"set_copper_thicknesses","layers":[
                {"layer":"top","thickness_mm":0.035},{"layer":"ground","thickness_mm":0.018},
                {"layer":"power","thickness_mm":0.018},{"layer":"bottom","thickness_mm":0.035}
            ]}),
        );
        apply(
            &mut board,
            json!({"op":"set_dielectrics","intervals":[
                {"upper":"top","lower":"ground","thickness_mm":0.12},
                {"upper":"ground","lower":"power","thickness_mm":1.154},
                {"upper":"power","lower":"bottom","thickness_mm":0.22}
            ]}),
        );
        assert_eq!(board.via_barrel_depth_um(blind.as_ref()), Some(173));
        assert_eq!(board.via_barrel_depth_um(buried.as_ref()), Some(1190));
        assert_eq!(board.via_barrel_depth_um(through.as_ref()), Some(1600));
        assert_eq!(board.via_barrel_depth_um(None), Some(1600));
    }
}
