use crate::geometry::{self, Item};
use crate::model::{Board, Result, size};
use i_overlay::i_float::int::point::IntPoint;
use i_overlay::mesh::int::{outline::offset::IntOutlineOffset, style::IntOutlineStyle};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

mod coverage;
mod drilled;
mod profile_rules;
mod surface;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    #[default]
    Etchline,
    JlcpcbStandard,
    PcbwayStandard,
    OshparkTwoLayer,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Rules {
    pub minimum_trace_width_um: i32,
    pub minimum_trace_spacing_um: i32,
    pub minimum_drill_um: i32,
    pub minimum_annular_ring_um: i32,
    pub minimum_copper_edge_clearance_um: Option<i32>,
    pub minimum_mask_web_um: Option<i32>,
    pub minimum_copper_web_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_connected_pour_area_um2: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_thermal_spokes: Option<u8>,
    pub minimum_paste_web_um: Option<i32>,
    pub stencil_thickness_um: Option<i32>,
    pub minimum_paste_area_ratio_milli: Option<i32>,
    pub trace_current_copper_thickness_um: Option<i32>,
    pub trace_current_temperature_rise_milli_c: Option<i32>,
    pub microstrip_reference_plane_distance_um: Option<i32>,
    pub microstrip_relative_permittivity_milli: Option<i32>,
    pub stripline_plane_separation_um: Option<i32>,
    pub stripline_relative_permittivity_milli: Option<i32>,
    pub maximum_drill_aspect_ratio_milli: Option<i32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct RuleOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_trace_width_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_trace_spacing_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_drill_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_annular_ring_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_copper_edge_clearance_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_mask_web_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_copper_web_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_connected_pour_area_um2: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_thermal_spokes: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_paste_web_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stencil_thickness_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_paste_area_ratio_milli: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace_current_copper_thickness_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace_current_temperature_rise_milli_c: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub microstrip_reference_plane_distance_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub microstrip_relative_permittivity_milli: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stripline_plane_separation_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stripline_relative_permittivity_milli: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum_drill_aspect_ratio_milli: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_hole_web_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_slot_to_hole_web_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_slot_web_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_drill_profile_setback_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plated_drill_tools_um: Option<Vec<i32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mechanical_drill_tools_um: Option<Vec<i32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_inside_route_radius_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_board_ligament_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) panel_limit: Option<profile_rules::PanelLimit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum_drill_hits_per_tool: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_via_to_smd_clearance_um: Option<i32>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub via_in_pad_allowances:
        std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum_mask_expansion_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum_mask_contraction_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check_foreign_mask_copper: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum_tented_via_drill_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_silk_stroke_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_silk_profile_setback_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report_copper_balance: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) copper_density_windows: Option<coverage::WindowSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum_copper_density_gradient_ppm: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_paste_aperture_width_um: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_paste_hole_clearance_um: Option<i32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RuleOverridesInput {
    minimum_trace_width_mm: Option<f64>,
    minimum_trace_spacing_mm: Option<f64>,
    minimum_drill_mm: Option<f64>,
    minimum_annular_ring_mm: Option<f64>,
    minimum_copper_edge_clearance_mm: Option<f64>,
    minimum_mask_web_mm: Option<f64>,
    minimum_copper_web_mm: Option<f64>,
    minimum_connected_pour_area_um2: Option<u64>,
    minimum_thermal_spokes: Option<u8>,
    minimum_paste_web_mm: Option<f64>,
    stencil_thickness_mm: Option<f64>,
    minimum_paste_area_ratio: Option<f64>,
    trace_current_copper_thickness_mm: Option<f64>,
    trace_current_temperature_rise_c: Option<f64>,
    microstrip_reference_plane_distance_mm: Option<f64>,
    microstrip_relative_permittivity: Option<f64>,
    stripline_plane_separation_mm: Option<f64>,
    stripline_relative_permittivity: Option<f64>,
    maximum_drill_aspect_ratio: Option<f64>,
    minimum_hole_web_mm: Option<f64>,
    minimum_slot_to_hole_web_mm: Option<f64>,
    minimum_slot_web_mm: Option<f64>,
    minimum_drill_profile_setback_mm: Option<f64>,
    plated_drill_tools_mm: Option<Vec<f64>>,
    mechanical_drill_tools_mm: Option<Vec<f64>>,
    minimum_inside_route_radius_mm: Option<f64>,
    minimum_board_ligament_mm: Option<f64>,
    panel_limit: Option<profile_rules::PanelLimitInput>,
    maximum_drill_hits_per_tool: Option<usize>,
    minimum_via_to_smd_clearance_mm: Option<f64>,
    via_in_pad_allowances: std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
    maximum_mask_expansion_mm: Option<f64>,
    maximum_mask_contraction_mm: Option<f64>,
    check_foreign_mask_copper: Option<bool>,
    maximum_tented_via_drill_mm: Option<f64>,
    minimum_silk_stroke_mm: Option<f64>,
    minimum_silk_profile_setback_mm: Option<f64>,
    report_copper_balance: Option<bool>,
    copper_density_windows: Option<coverage::WindowInput>,
    maximum_copper_density_gradient: Option<f64>,
    minimum_paste_aperture_width_mm: Option<f64>,
    minimum_paste_hole_clearance_mm: Option<f64>,
}

impl RuleOverridesInput {
    pub(crate) fn native(self) -> Result<RuleOverrides> {
        let rules = RuleOverrides {
            minimum_trace_width_um: self.minimum_trace_width_mm.map(size).transpose()?,
            minimum_trace_spacing_um: self.minimum_trace_spacing_mm.map(size).transpose()?,
            minimum_drill_um: self.minimum_drill_mm.map(size).transpose()?,
            minimum_annular_ring_um: self.minimum_annular_ring_mm.map(size).transpose()?,
            minimum_copper_edge_clearance_um: self
                .minimum_copper_edge_clearance_mm
                .map(size)
                .transpose()?,
            minimum_mask_web_um: self.minimum_mask_web_mm.map(size).transpose()?,
            minimum_copper_web_um: self.minimum_copper_web_mm.map(size).transpose()?,
            minimum_connected_pour_area_um2: self.minimum_connected_pour_area_um2,
            minimum_thermal_spokes: self.minimum_thermal_spokes,
            minimum_paste_web_um: self.minimum_paste_web_mm.map(size).transpose()?,
            stencil_thickness_um: self.stencil_thickness_mm.map(size).transpose()?,
            minimum_paste_area_ratio_milli: self
                .minimum_paste_area_ratio
                .map(area_ratio_milli)
                .transpose()?,
            trace_current_copper_thickness_um: self
                .trace_current_copper_thickness_mm
                .map(size)
                .transpose()?,
            trace_current_temperature_rise_milli_c: self
                .trace_current_temperature_rise_c
                .map(temperature_rise_milli_c)
                .transpose()?,
            microstrip_reference_plane_distance_um: self
                .microstrip_reference_plane_distance_mm
                .map(size)
                .transpose()?,
            microstrip_relative_permittivity_milli: self
                .microstrip_relative_permittivity
                .map(relative_permittivity_milli)
                .transpose()?,
            stripline_plane_separation_um: self
                .stripline_plane_separation_mm
                .map(size)
                .transpose()?,
            stripline_relative_permittivity_milli: self
                .stripline_relative_permittivity
                .map(relative_permittivity_milli)
                .transpose()?,
            maximum_drill_aspect_ratio_milli: self
                .maximum_drill_aspect_ratio
                .map(aspect_ratio_milli)
                .transpose()?,
            minimum_hole_web_um: self.minimum_hole_web_mm.map(size).transpose()?,
            minimum_slot_to_hole_web_um: self.minimum_slot_to_hole_web_mm.map(size).transpose()?,
            minimum_slot_web_um: self.minimum_slot_web_mm.map(size).transpose()?,
            minimum_drill_profile_setback_um: self
                .minimum_drill_profile_setback_mm
                .map(size)
                .transpose()?,
            plated_drill_tools_um: drilled::native_tools(self.plated_drill_tools_mm)?,
            mechanical_drill_tools_um: drilled::native_tools(self.mechanical_drill_tools_mm)?,
            minimum_inside_route_radius_um: self
                .minimum_inside_route_radius_mm
                .map(size)
                .transpose()?,
            minimum_board_ligament_um: self.minimum_board_ligament_mm.map(size).transpose()?,
            panel_limit: self
                .panel_limit
                .map(profile_rules::PanelLimitInput::native)
                .transpose()?,
            maximum_drill_hits_per_tool: self.maximum_drill_hits_per_tool,
            minimum_via_to_smd_clearance_um: self
                .minimum_via_to_smd_clearance_mm
                .map(size)
                .transpose()?,
            via_in_pad_allowances: self.via_in_pad_allowances,
            maximum_mask_expansion_um: self.maximum_mask_expansion_mm.map(size).transpose()?,
            maximum_mask_contraction_um: self.maximum_mask_contraction_mm.map(size).transpose()?,
            check_foreign_mask_copper: self.check_foreign_mask_copper,
            maximum_tented_via_drill_um: self.maximum_tented_via_drill_mm.map(size).transpose()?,
            minimum_silk_stroke_um: self.minimum_silk_stroke_mm.map(size).transpose()?,
            minimum_silk_profile_setback_um: self
                .minimum_silk_profile_setback_mm
                .map(size)
                .transpose()?,
            report_copper_balance: self.report_copper_balance,
            copper_density_windows: self
                .copper_density_windows
                .map(coverage::WindowInput::native)
                .transpose()?,
            maximum_copper_density_gradient_ppm: self
                .maximum_copper_density_gradient
                .map(coverage::gradient_threshold)
                .transpose()?,
            minimum_paste_aperture_width_um: self
                .minimum_paste_aperture_width_mm
                .map(size)
                .transpose()?,
            minimum_paste_hole_clearance_um: self
                .minimum_paste_hole_clearance_mm
                .map(size)
                .transpose()?,
        };
        rules.validate()?;
        Ok(rules)
    }
}

impl RuleOverrides {
    pub(crate) fn has_fabrication_rules(&self) -> bool {
        self.minimum_hole_web_um.is_some()
            || self.minimum_slot_to_hole_web_um.is_some()
            || self.minimum_slot_web_um.is_some()
            || self.minimum_drill_profile_setback_um.is_some()
            || self.plated_drill_tools_um.is_some()
            || self.mechanical_drill_tools_um.is_some()
            || self.minimum_inside_route_radius_um.is_some()
            || self.minimum_board_ligament_um.is_some()
            || self.panel_limit.is_some()
            || self.maximum_drill_hits_per_tool.is_some()
            || self.minimum_via_to_smd_clearance_um.is_some()
            || !self.via_in_pad_allowances.is_empty()
            || self.maximum_mask_expansion_um.is_some()
            || self.maximum_mask_contraction_um.is_some()
            || self.check_foreign_mask_copper.is_some()
            || self.maximum_tented_via_drill_um.is_some()
            || self.minimum_silk_stroke_um.is_some()
            || self.minimum_silk_profile_setback_um.is_some()
            || self.report_copper_balance.is_some()
            || self.copper_density_windows.is_some()
            || self.maximum_copper_density_gradient_ppm.is_some()
            || self.minimum_paste_aperture_width_um.is_some()
            || self.minimum_paste_hole_clearance_um.is_some()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.minimum_trace_width_um.is_none()
            && self.minimum_trace_spacing_um.is_none()
            && self.minimum_drill_um.is_none()
            && self.minimum_annular_ring_um.is_none()
            && self.minimum_copper_edge_clearance_um.is_none()
            && self.minimum_mask_web_um.is_none()
            && self.minimum_copper_web_um.is_none()
            && self.minimum_connected_pour_area_um2.is_none()
            && self.minimum_thermal_spokes.is_none()
            && self.minimum_paste_web_um.is_none()
            && self.stencil_thickness_um.is_none()
            && self.minimum_paste_area_ratio_milli.is_none()
            && self.trace_current_copper_thickness_um.is_none()
            && self.trace_current_temperature_rise_milli_c.is_none()
            && self.microstrip_reference_plane_distance_um.is_none()
            && self.microstrip_relative_permittivity_milli.is_none()
            && self.stripline_plane_separation_um.is_none()
            && self.stripline_relative_permittivity_milli.is_none()
            && self.maximum_drill_aspect_ratio_milli.is_none()
            && self.minimum_hole_web_um.is_none()
            && self.minimum_slot_to_hole_web_um.is_none()
            && self.minimum_slot_web_um.is_none()
            && self.minimum_drill_profile_setback_um.is_none()
            && self.plated_drill_tools_um.is_none()
            && self.mechanical_drill_tools_um.is_none()
            && self.minimum_inside_route_radius_um.is_none()
            && self.minimum_board_ligament_um.is_none()
            && self.panel_limit.is_none()
            && self.maximum_drill_hits_per_tool.is_none()
            && self.minimum_via_to_smd_clearance_um.is_none()
            && self.via_in_pad_allowances.is_empty()
            && self.maximum_mask_expansion_um.is_none()
            && self.maximum_mask_contraction_um.is_none()
            && self.check_foreign_mask_copper.is_none()
            && self.maximum_tented_via_drill_um.is_none()
            && self.minimum_silk_stroke_um.is_none()
            && self.minimum_silk_profile_setback_um.is_none()
            && self.report_copper_balance.is_none()
            && self.copper_density_windows.is_none()
            && self.maximum_copper_density_gradient_ppm.is_none()
            && self.minimum_paste_aperture_width_um.is_none()
            && self.minimum_paste_hole_clearance_um.is_none()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for tools in [&self.plated_drill_tools_um, &self.mechanical_drill_tools_um]
            .into_iter()
            .flatten()
        {
            drilled::validate_tools(tools)?;
        }
        if let Some(limit) = &self.panel_limit {
            limit.validate()?;
        }
        for (via, pads) in &self.via_in_pad_allowances {
            crate::model::id(via)?;
            if pads.is_empty() {
                return Err("via-in-pad allowance needs a pad reference".into());
            }
            for pad in pads {
                let (component, pin) = pad
                    .rsplit_once('.')
                    .ok_or("expected COMPONENT.PAD in via-in-pad allowance")?;
                crate::model::id(component)?;
                crate::model::id(pin)?;
            }
        }
        if let Some(settings) = &self.copper_density_windows {
            settings.validate()?;
        }
        if let Some(gradient) = self.maximum_copper_density_gradient_ppm
            && (!(0..=1_000_000).contains(&gradient) || self.copper_density_windows.is_none())
        {
            return Err(
                "copper density gradient requires windows and a fraction between 0 and 1".into(),
            );
        }
        if self.maximum_drill_hits_per_tool == Some(0) {
            return Err("maximum drill hits per tool must be positive".into());
        }
        if self
            .minimum_thermal_spokes
            .is_some_and(|minimum| !(1..=8).contains(&minimum))
        {
            return Err("minimum thermal spokes must be between one and eight".into());
        }
        if self.minimum_connected_pour_area_um2 == Some(0) {
            return Err("minimum connected pour area must be positive".into());
        }
        if [
            self.minimum_trace_width_um,
            self.minimum_trace_spacing_um,
            self.minimum_drill_um,
            self.minimum_annular_ring_um,
            self.minimum_copper_edge_clearance_um,
            self.minimum_mask_web_um,
            self.minimum_copper_web_um,
            self.minimum_paste_web_um,
            self.stencil_thickness_um,
            self.minimum_paste_area_ratio_milli,
            self.trace_current_copper_thickness_um,
            self.trace_current_temperature_rise_milli_c,
            self.microstrip_reference_plane_distance_um,
            self.microstrip_relative_permittivity_milli,
            self.stripline_plane_separation_um,
            self.stripline_relative_permittivity_milli,
            self.maximum_drill_aspect_ratio_milli,
            self.minimum_hole_web_um,
            self.minimum_slot_to_hole_web_um,
            self.minimum_slot_web_um,
            self.minimum_drill_profile_setback_um,
            self.minimum_inside_route_radius_um,
            self.minimum_board_ligament_um,
            self.minimum_via_to_smd_clearance_um,
            self.maximum_mask_expansion_um,
            self.maximum_mask_contraction_um,
            self.maximum_tented_via_drill_um,
            self.minimum_silk_stroke_um,
            self.minimum_silk_profile_setback_um,
            self.minimum_paste_aperture_width_um,
            self.minimum_paste_hole_clearance_um,
        ]
        .into_iter()
        .flatten()
        .any(|value| value <= 0)
        {
            return Err("DFM minimum dimensions must be positive".into());
        }
        if self.minimum_paste_area_ratio_milli.is_some() != self.stencil_thickness_um.is_some() {
            return Err(
                "stencil thickness and minimum paste area ratio must be configured together".into(),
            );
        }
        if self.trace_current_copper_thickness_um.is_some()
            && self.trace_current_temperature_rise_milli_c.is_none()
        {
            return Err(
                "trace-current copper thickness requires an explicit temperature rise".into(),
            );
        }
        if self.microstrip_reference_plane_distance_um.is_some()
            != self.microstrip_relative_permittivity_milli.is_some()
        {
            return Err(
                "microstrip plane distance and relative permittivity must be configured together"
                    .into(),
            );
        }
        if self
            .microstrip_relative_permittivity_milli
            .is_some_and(|value| value <= 1000 || value > 128_000)
        {
            return Err(
                "microstrip relative permittivity must be greater than 1 and no more than 128"
                    .into(),
            );
        }
        if self.stripline_plane_separation_um.is_some()
            != self.stripline_relative_permittivity_milli.is_some()
        {
            return Err(
                "stripline plane separation and relative permittivity must be configured together"
                    .into(),
            );
        }
        if self
            .stripline_relative_permittivity_milli
            .is_some_and(|value| value <= 1000 || value > 128_000)
        {
            return Err(
                "stripline relative permittivity must be greater than 1 and no more than 128"
                    .into(),
            );
        }
        Ok(())
    }

    fn apply(&self, mut rules: Rules) -> Rules {
        rules.minimum_trace_width_um = self
            .minimum_trace_width_um
            .unwrap_or(rules.minimum_trace_width_um);
        rules.minimum_trace_spacing_um = self
            .minimum_trace_spacing_um
            .unwrap_or(rules.minimum_trace_spacing_um);
        rules.minimum_drill_um = self.minimum_drill_um.unwrap_or(rules.minimum_drill_um);
        rules.minimum_annular_ring_um = self
            .minimum_annular_ring_um
            .unwrap_or(rules.minimum_annular_ring_um);
        if let Some(clearance) = self.minimum_copper_edge_clearance_um {
            rules.minimum_copper_edge_clearance_um = Some(clearance);
        }
        if let Some(web) = self.minimum_mask_web_um {
            rules.minimum_mask_web_um = Some(web);
        }
        if let Some(minimum) = self.minimum_thermal_spokes {
            rules.minimum_thermal_spokes = Some(minimum);
        }
        if let Some(area) = self.minimum_connected_pour_area_um2 {
            rules.minimum_connected_pour_area_um2 = Some(area);
        }
        if let Some(web) = self.minimum_copper_web_um {
            rules.minimum_copper_web_um = Some(web);
        }
        if let Some(web) = self.minimum_paste_web_um {
            rules.minimum_paste_web_um = Some(web);
        }
        if let Some(thickness) = self.stencil_thickness_um {
            rules.stencil_thickness_um = Some(thickness);
        }
        if let Some(ratio) = self.minimum_paste_area_ratio_milli {
            rules.minimum_paste_area_ratio_milli = Some(ratio);
        }
        if let Some(thickness) = self.trace_current_copper_thickness_um {
            rules.trace_current_copper_thickness_um = Some(thickness);
        }
        if let Some(rise) = self.trace_current_temperature_rise_milli_c {
            rules.trace_current_temperature_rise_milli_c = Some(rise);
        }
        if let Some(distance) = self.microstrip_reference_plane_distance_um {
            rules.microstrip_reference_plane_distance_um = Some(distance);
        }
        if let Some(permittivity) = self.microstrip_relative_permittivity_milli {
            rules.microstrip_relative_permittivity_milli = Some(permittivity);
        }
        if let Some(separation) = self.stripline_plane_separation_um {
            rules.stripline_plane_separation_um = Some(separation);
        }
        if let Some(permittivity) = self.stripline_relative_permittivity_milli {
            rules.stripline_relative_permittivity_milli = Some(permittivity);
        }
        if let Some(ratio) = self.maximum_drill_aspect_ratio_milli {
            rules.maximum_drill_aspect_ratio_milli = Some(ratio);
        }
        rules
    }
}

fn area_ratio_milli(ratio: f64) -> Result<i32> {
    if !ratio.is_finite() || ratio <= 0.0 {
        return Err("minimum paste area ratio must be greater than zero".into());
    }
    let scaled = (ratio * 1000.0).round();
    if scaled > f64::from(i32::MAX) {
        return Err("minimum paste area ratio is out of range".into());
    }
    Ok(scaled as i32)
}

fn temperature_rise_milli_c(rise: f64) -> Result<i32> {
    if !rise.is_finite() || rise <= 0.0 {
        return Err("trace-current temperature rise must be greater than zero".into());
    }
    let scaled = (rise * 1000.0).round();
    if scaled > f64::from(i32::MAX) {
        return Err("trace-current temperature rise is out of range".into());
    }
    Ok(scaled as i32)
}

fn relative_permittivity_milli(value: f64) -> Result<i32> {
    if !value.is_finite() || value <= 1.0 || value > 128.0 {
        return Err(
            "microstrip relative permittivity must be greater than 1 and no more than 128".into(),
        );
    }
    Ok((value * 1000.0).round() as i32)
}

fn aspect_ratio_milli(ratio: f64) -> Result<i32> {
    if !ratio.is_finite() || ratio <= 0.0 {
        return Err("maximum drill aspect ratio must be greater than zero".into());
    }
    let scaled = (ratio * 1000.0).round();
    if scaled > f64::from(i32::MAX) {
        return Err("maximum drill aspect ratio is out of range".into());
    }
    Ok(scaled as i32)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Issue {
    pub code: &'static str,
    pub items: Vec<String>,
    pub actual_um: i32,
    pub minimum_um: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GeometricWitness {
    pub item: String,
    pub from_um: crate::model::Point,
    pub to_um: crate::model::Point,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MeasuredIssue {
    pub finding: Issue,
    pub witnesses: Vec<GeometricWitness>,
}

/// Render a standalone SVG of measurement witnesses, with each distance label
/// tied to the finding and source item that produced it.
pub fn measured_issue_overlay_svg(issues: &[MeasuredIssue]) -> Result<String> {
    use std::fmt::Write as _;
    let points = issues
        .iter()
        .flat_map(|issue| &issue.witnesses)
        .flat_map(|witness| [witness.from_um, witness.to_um])
        .collect::<Vec<_>>();
    if points.is_empty() {
        return Err("inspection overlay requires at least one geometric witness".into());
    }
    let min_x = points.iter().map(|point| point[0]).min().unwrap();
    let min_y = points.iter().map(|point| point[1]).min().unwrap();
    let max_x = points.iter().map(|point| point[0]).max().unwrap();
    let max_y = points.iter().map(|point| point[1]).max().unwrap();
    let width = (max_x - min_x).max(1000);
    let height = (max_y - min_y).max(1000);
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{} {} {} {}"><title>Manufacturing measurement inspection</title>"#,
        min_x, min_y, width, height
    );
    for issue in issues {
        for witness in &issue.witnesses {
            let item = witness
                .item
                .replace('&', "&amp;")
                .replace('"', "&quot;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            writeln!(
                svg,
                r##"<g data-finding="{}" data-item="{}"><line x1="{}" y1="{}" x2="{}" y2="{}" stroke="#d22" stroke-width="80"/><text x="{}" y="{}">{}: {} um (minimum {} um)</text></g>"##,
                issue.finding.code,
                item,
                witness.from_um[0],
                witness.from_um[1],
                witness.to_um[0],
                witness.to_um[1],
                witness.from_um[0],
                witness.from_um[1],
                issue.finding.code,
                issue.finding.actual_um,
                issue.finding.minimum_um
            )?;
        }
    }
    svg.push_str("</svg>\n");
    Ok(svg)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleScope {
    Board,
    LocalProfile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SelectedMinimum {
    pub value_um: i32,
    pub scope: RuleScope,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeverityOverride {
    pub code: String,
    pub items: Vec<String>,
    pub severity: Severity,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClassifiedIssue {
    pub issue: Issue,
    pub severity: Severity,
    pub overridden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalEdgeRequirement {
    pub region_id: String,
    pub boundary_um: [crate::model::Point; 2],
    pub minimum_um: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MaskOpeningRelationship {
    Separate,
    SharedConnectedPads,
    AccidentalMerge,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MaskCornerFinding {
    pub opening: String,
    pub side: crate::model::Side,
    pub shortest_edge_um: i32,
    pub minimum_um: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TestPointAccess {
    Covered,
    Accessible,
    BlockedApproach,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OppositeSideStencilOverlap {
    pub pad: String,
    pub paste_side: crate::model::Side,
    pub component: String,
    pub body_side: crate::model::Side,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AssemblyMarkingVisibility {
    Visible,
    HiddenOrientationMark,
    AllowedUnderBody,
    DisallowedUnderBody,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LegendStrokeFinding {
    pub source_id: String,
    pub side: crate::model::Side,
    pub witnesses_um: [crate::model::Point; 4],
    pub reason: String,
    pub actual_width_um: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DispositionStatus {
    Acknowledged,
    Resolved,
    Deferred,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewDisposition {
    pub code: String,
    pub items: Vec<String>,
    pub status: DispositionStatus,
    pub selected_revision: u64,
    pub reviewer_note: String,
    #[serde(default)]
    pub profile_fingerprint: String,
}

impl ReviewDisposition {
    pub fn identity(&self) -> String {
        format!("{}:{}", self.code, self.items.join("|"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DispositionReportEntry {
    pub identity: String,
    pub disposition: ReviewDisposition,
    pub finding: Option<Issue>,
    pub profile_stale: bool,
}

/// Build a deterministic report of recorded review decisions and the current
/// measured finding, if it still exists, for each exact identity.
pub fn disposition_report(board: &Board, preset: Preset) -> Result<Vec<DispositionReportEntry>> {
    let findings = evaluate(board, preset)
        .into_iter()
        .map(|issue| (format!("{}:{}", issue.code, issue.items.join("|")), issue))
        .collect::<std::collections::BTreeMap<_, _>>();
    let fingerprint = process_profile_fingerprint(board)?;
    Ok(board
        .dfm_dispositions
        .iter()
        .map(|(identity, disposition)| DispositionReportEntry {
            identity: identity.clone(),
            disposition: disposition.clone(),
            finding: findings.get(identity).cloned(),
            profile_stale: disposition.profile_fingerprint != fingerprint,
        })
        .collect())
}

pub(crate) fn set_disposition(board: &mut Board, disposition: ReviewDisposition) -> Result<()> {
    if disposition.code.trim().is_empty()
        || disposition.items.is_empty()
        || disposition.items.iter().any(|item| item.trim().is_empty())
        || disposition.reviewer_note.trim().is_empty()
        || disposition.selected_revision == 0
    {
        return Err(
            "finding dispositions require an identity, selected revision, and reviewer note".into(),
        );
    }
    let mut disposition = disposition;
    if disposition.profile_fingerprint.is_empty() {
        disposition.profile_fingerprint = process_profile_fingerprint(board)?;
    }
    board
        .dfm_dispositions
        .insert(disposition.identity(), disposition);
    Ok(())
}

pub fn process_profile_fingerprint(board: &Board) -> Result<String> {
    Ok(serde_json::to_string(&(
        &board.dfm_preset,
        &board.dfm_rules,
    ))?)
}

pub fn stale_dispositions(board: &Board) -> Result<Vec<String>> {
    let current = process_profile_fingerprint(board)?;
    Ok(board
        .dfm_dispositions
        .iter()
        .filter(|(_, disposition)| disposition.profile_fingerprint != current)
        .map(|(identity, _)| identity.clone())
        .collect())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DispositionScopePreview {
    pub selected_identity: String,
    pub matched_findings: Vec<String>,
    pub unaffected_findings: Vec<String>,
}

pub fn preview_disposition_scope(
    findings: &[Issue],
    disposition: &ReviewDisposition,
) -> Result<DispositionScopePreview> {
    if disposition.code.trim().is_empty() || disposition.items.is_empty() {
        return Err("disposition preview requires a complete finding identity".into());
    }
    let mut matched_findings = Vec::new();
    let mut unaffected_findings = Vec::new();
    for finding in findings {
        let identity = format!("{}:{}", finding.code, finding.items.join("|"));
        if finding.code == disposition.code && finding.items == disposition.items {
            matched_findings.push(identity);
        } else {
            unaffected_findings.push(identity);
        }
    }
    Ok(DispositionScopePreview {
        selected_identity: disposition.identity(),
        matched_findings,
        unaffected_findings,
    })
}

pub fn legend_stroke_findings(
    board: &Board,
    minimum_width_um: i32,
) -> Result<Vec<LegendStrokeFinding>> {
    if minimum_width_um < 0 {
        return Err("legend minimum stroke width must be nonnegative".into());
    }
    let mut findings = Vec::new();
    for marking in crate::silk::artwork(board) {
        for (index, line) in marking.lines.iter().enumerate() {
            let source_id = format!("silk/{}/stroke/{index}", marking.id);
            if line.width < minimum_width_um {
                findings.push(LegendStrokeFinding {
                    source_id: source_id.clone(),
                    side: line.side,
                    witnesses_um: [line.a, line.b, line.a, line.b],
                    reason: "thin_stroke".into(),
                    actual_width_um: line.width,
                });
            }
            for other in &marking.lines[..index] {
                if line.side == other.side
                    && crate::geometry::segment_distance(line.a, line.b, other.a, other.b) <= 1e-7
                {
                    findings.push(LegendStrokeFinding {
                        source_id: source_id.clone(),
                        side: line.side,
                        witnesses_um: [line.a, line.b, other.a, other.b],
                        reason: "intersecting_strokes".into(),
                        actual_width_um: line.width.min(other.width),
                    });
                }
            }
        }
    }
    Ok(findings)
}

pub fn classify_assembly_marking(
    covered_by_component: bool,
    orientation_mark: bool,
    allow_nonorientation_under_body: bool,
) -> AssemblyMarkingVisibility {
    if !covered_by_component {
        AssemblyMarkingVisibility::Visible
    } else if orientation_mark {
        AssemblyMarkingVisibility::HiddenOrientationMark
    } else if allow_nonorientation_under_body {
        AssemblyMarkingVisibility::AllowedUnderBody
    } else {
        AssemblyMarkingVisibility::DisallowedUnderBody
    }
}

fn rects_overlap(a: crate::model::Rect, b: crate::model::Rect) -> bool {
    a.min[0] <= b.max[0] && b.min[0] <= a.max[0] && a.min[1] <= b.max[1] && b.min[1] <= a.max[1]
}

pub fn opposite_side_stencil_overlaps(board: &Board) -> Result<Vec<OppositeSideStencilOverlap>> {
    let stencil = crate::apertures::Stencil::build(board, None)?;
    let bodies = crate::placement::courtyards(board);
    let mut overlaps = Vec::new();
    for (paste_side, openings) in stencil.layers {
        for opening in openings {
            let points = opening.shape.polygon_path();
            let Some((min, max)) = points.iter().fold(None, |bounds, point| {
                Some(bounds.map_or(
                    (*point, *point),
                    |(mut min, mut max): (crate::model::Point, crate::model::Point)| {
                        for axis in 0..2 {
                            min[axis] = min[axis].min(point[axis]);
                            max[axis] = max[axis].max(point[axis]);
                        }
                        (min, max)
                    },
                ))
            }) else {
                continue;
            };
            let paste_bounds = crate::model::Rect { min, max };
            for (component, placed) in &board.components {
                if placed.side != paste_side.other()
                    && bodies
                        .bounds
                        .get(component.as_str())
                        .is_some_and(|body| rects_overlap(paste_bounds, *body))
                {
                    overlaps.push(OppositeSideStencilOverlap {
                        pad: opening.id.clone(),
                        paste_side,
                        component: component.clone(),
                        body_side: placed.side,
                    });
                }
            }
        }
    }
    overlaps.sort_by(|a, b| {
        (&a.paste_side, &a.pad, &a.component).cmp(&(&b.paste_side, &b.pad, &b.component))
    });
    overlaps.dedup();
    Ok(overlaps)
}

pub fn classify_test_point_access(exposed_copper: bool, approach_clear: bool) -> TestPointAccess {
    if !exposed_copper {
        TestPointAccess::Covered
    } else if approach_clear {
        TestPointAccess::Accessible
    } else {
        TestPointAccess::BlockedApproach
    }
}

fn shortest_contour_edge_um(contour: &[[i32; 2]]) -> Option<i32> {
    if contour.len() < 3 {
        return None;
    }
    contour
        .iter()
        .zip(contour.iter().cycle().skip(1))
        .take(contour.len())
        .map(|(a, b)| (f64::from(b[0] - a[0]).hypot(f64::from(b[1] - a[1]))).round() as i32)
        .min()
}

pub fn mask_corner_findings(
    board: &Board,
    side: crate::model::Side,
    minimum_um: i32,
) -> Result<Vec<MaskCornerFinding>> {
    if minimum_um < 0 {
        return Err("minimum mask corner detail must be nonnegative".into());
    }
    Ok(crate::apertures::mask(board, side)
        .filter_map(|opening| {
            let contour = opening.shape.polygon_path();
            shortest_contour_edge_um(&contour)
                .filter(|length| *length < minimum_um)
                .map(|shortest_edge_um| MaskCornerFinding {
                    opening: opening.id,
                    side,
                    shortest_edge_um,
                    minimum_um,
                })
        })
        .collect())
}

pub fn classify_mask_openings(overlap: bool, same_resolved_net: bool) -> MaskOpeningRelationship {
    match (overlap, same_resolved_net) {
        (false, _) => MaskOpeningRelationship::Separate,
        (true, true) => MaskOpeningRelationship::SharedConnectedPads,
        (true, false) => MaskOpeningRelationship::AccidentalMerge,
    }
}

pub fn evaluate_local_copper_edge(
    board: &Board,
    item_id: &str,
    rule: &LocalEdgeRequirement,
) -> Result<Option<Issue>> {
    if rule.region_id.trim().is_empty()
        || rule.minimum_um < 0
        || rule.boundary_um[0] == rule.boundary_um[1]
    {
        return Err(
            "local edge requirements need an ID, nonnegative clearance, and nonzero boundary"
                .into(),
        );
    }
    let item = geometry::items(board)
        .into_iter()
        .find(|item| item.id == item_id)
        .ok_or_else(|| format!("unknown local edge item {item_id}"))?;
    let actual_um = (geometry::segment_distance(
        item.copper.a,
        item.copper.b,
        rule.boundary_um[0],
        rule.boundary_um[1],
    ) - item.copper.radius)
        .round() as i32;
    Ok((actual_um < rule.minimum_um).then(|| Issue {
        code: "local_copper_to_edge",
        items: vec![item_id.into(), format!("edge/{}", rule.region_id)],
        actual_um,
        minimum_um: rule.minimum_um,
    }))
}

pub fn classify_issue(
    issue: &Issue,
    default: Severity,
    override_rule: Option<&SeverityOverride>,
) -> Result<ClassifiedIssue> {
    let severity = if let Some(rule) = override_rule {
        if rule.code != issue.code || rule.items != issue.items || rule.reason.trim().is_empty() {
            return Err(
                "severity override must match the exact finding identity and include a reason"
                    .into(),
            );
        }
        rule.severity
    } else {
        default
    };
    Ok(ClassifiedIssue {
        issue: issue.clone(),
        severity,
        overridden: override_rule.is_some(),
    })
}

pub fn stricter_minimum(board_um: i32, local_profile_um: Option<i32>) -> Result<SelectedMinimum> {
    if board_um < 0 || local_profile_um.is_some_and(|value| value < 0) {
        return Err("manufacturing minimums must be nonnegative".into());
    }
    Ok(match local_profile_um {
        Some(local) if local > board_um => SelectedMinimum {
            value_um: local,
            scope: RuleScope::LocalProfile,
        },
        _ => SelectedMinimum {
            value_um: board_um,
            scope: RuleScope::Board,
        },
    })
}

pub fn evaluate_with_witnesses(board: &Board, preset: Preset) -> Vec<MeasuredIssue> {
    let items = geometry::items(board);
    evaluate(board, preset)
        .into_iter()
        .map(|finding| {
            let witnesses = finding
                .items
                .iter()
                .filter_map(|id| {
                    items
                        .iter()
                        .find(|item| item.id == *id)
                        .map(|item| GeometricWitness {
                            item: item.id.clone(),
                            from_um: item.copper.a,
                            to_um: item.copper.b,
                        })
                })
                .collect();
            MeasuredIssue { finding, witnesses }
        })
        .collect()
}

pub fn evaluate(board: &Board, preset: Preset) -> Vec<Issue> {
    let rules = board.dfm_rules.apply(preset.rules());
    let items = geometry::items(board);
    let fills = rules
        .minimum_copper_web_um
        .map(|_| crate::pour::FillSnapshot::evaluate(board, &items));
    evaluate_snapshot(board, rules, &items, fills.as_ref())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProfileFindingDelta {
    pub identity: String,
    pub reference: Option<Issue>,
    pub comparison: Option<Issue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProfileComparison {
    pub reference_preset: Preset,
    pub comparison_preset: Preset,
    pub geometry_unchanged: bool,
    pub reference_rule_values: Value,
    pub comparison_rule_values: Value,
    pub findings: Vec<ProfileFindingDelta>,
}

/// Compare two manufacturing rule profiles against the same board snapshot.
/// Because both evaluations consume the same board, all finding differences
/// are attributable to rule thresholds rather than geometry changes.
pub fn compare_profiles(
    board: &Board,
    reference_preset: Preset,
    comparison_preset: Preset,
) -> ProfileComparison {
    use std::collections::BTreeMap;
    let items = geometry::items(board);
    let fills = board
        .dfm_rules
        .minimum_copper_web_um
        .map(|_| crate::pour::FillSnapshot::evaluate(board, &items));
    let evaluate_profile = |preset: Preset| {
        let rules = board.dfm_rules.apply(preset.rules());
        (
            rules,
            evaluate_snapshot(board, rules, &items, fills.as_ref()),
        )
    };
    let (reference_rules, reference) = evaluate_profile(reference_preset);
    let (comparison_rules, comparison) = evaluate_profile(comparison_preset);
    let by_identity = |issues: Vec<Issue>| -> BTreeMap<String, Issue> {
        issues
            .into_iter()
            .map(|issue| {
                let identity = format!("{}:{}", issue.code, issue.items.join("|"));
                (identity, issue)
            })
            .collect()
    };
    let reference = by_identity(reference);
    let comparison = by_identity(comparison);
    let findings = reference
        .keys()
        .chain(comparison.keys())
        .cloned()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .filter_map(|identity| {
            let left = reference.get(&identity).cloned();
            let right = comparison.get(&identity).cloned();
            (left != right).then_some(ProfileFindingDelta {
                identity,
                reference: left,
                comparison: right,
            })
        })
        .collect();
    ProfileComparison {
        reference_preset,
        comparison_preset,
        geometry_unchanged: true,
        reference_rule_values: serde_json::to_value(reference_rules).expect("DFM rules serialize"),
        comparison_rule_values: serde_json::to_value(comparison_rules)
            .expect("DFM rules serialize"),
        findings,
    }
}

pub(crate) fn compare_presets(revision: u64, board: &Board) -> Value {
    use std::collections::BTreeSet;
    let items = geometry::items(board);
    let fills = board
        .dfm_rules
        .minimum_copper_web_um
        .map(|_| crate::pour::FillSnapshot::evaluate(board, &items));
    let evaluate = |preset: Preset| {
        let rules = board.dfm_rules.apply(preset.rules());
        (
            rules,
            evaluate_snapshot(board, rules, &items, fills.as_ref()),
        )
    };
    let (reference_rules, reference_issues) = evaluate(board.dfm_preset);
    let reference = serde_json::to_value(reference_rules).expect("DFM rules serialize");
    let identity = |issues: &[Issue]| {
        issues
            .iter()
            .map(|issue| (issue.code, issue.items.clone()))
            .collect::<BTreeSet<_>>()
    };
    let reference_ids = identity(&reference_issues);
    let results:Vec<_>=[Preset::Etchline,Preset::JlcpcbStandard,Preset::PcbwayStandard,Preset::OshparkTwoLayer]
        .into_iter().map(|preset| {
            let (rules,issues)=evaluate(preset);
            let ids=identity(&issues);
            let rules=serde_json::to_value(rules).expect("DFM rules serialize");
            let thresholds=rules.as_object().expect("object rules").iter()
                .filter(|(name,value)|reference[*name]!=**value)
                .map(|(name,value)|(name.clone(),json!({"selected":reference[name],"comparison":value})))
                .collect::<serde_json::Map<_,_>>();
            json!({"preset":preset,"issue_count":issues.len(),"issues":issues,"threshold_changes":thresholds,
                "added_findings":ids.difference(&reference_ids).collect::<Vec<_>>(),
                "removed_findings":reference_ids.difference(&ids).collect::<Vec<_>>()})
        }).collect();
    json!({"revision":revision,"selected_preset":board.dfm_preset,
        "geometry":{"components":board.components.len(),"tracks":board.tracks.len(),"vias":board.vias.len(),"holes":board.holes.len()},
        "presets":results})
}

fn evaluate_snapshot(
    board: &Board,
    rules: Rules,
    items: &[Item<'_>],
    fills: Option<&crate::pour::FillSnapshot>,
) -> Vec<Issue> {
    let mut issues = Vec::new();
    for (id, track) in &board.tracks {
        if track.minimum_width() < rules.minimum_trace_width_um {
            issues.push(Issue {
                code: "trace_width",
                items: vec![format!("track/{id}")],
                actual_um: track.minimum_width(),
                minimum_um: rules.minimum_trace_width_um,
            });
        }
    }
    for (index, first) in items.iter().enumerate() {
        for second in &items[..index] {
            if !first.copper.layers_overlap(&second.copper)
                || (first.net.is_some() && first.net == second.net)
            {
                continue;
            }
            let actual = first.copper.gap(&second.copper).round() as i32;
            if actual < rules.minimum_trace_spacing_um {
                issues.push(Issue {
                    code: "trace_spacing",
                    items: ordered_items(first, second),
                    actual_um: actual,
                    minimum_um: rules.minimum_trace_spacing_um,
                });
            }
        }
        if let Some(drill) = first.drill {
            if drill < rules.minimum_drill_um {
                issues.push(Issue {
                    code: "drill_size",
                    items: vec![first.id.clone()],
                    actual_um: drill,
                    minimum_um: rules.minimum_drill_um,
                });
            }
            let annular = ((-first.copper.signed_distance(first.copper.a) * 2.0 - f64::from(drill))
                / 2.0)
                .round() as i32;
            if annular < rules.minimum_annular_ring_um {
                issues.push(Issue {
                    code: "annular_ring",
                    items: vec![first.id.clone()],
                    actual_um: annular,
                    minimum_um: rules.minimum_annular_ring_um,
                });
            }
        }
        if let (Some(clearance), Some(bounds)) =
            (rules.minimum_copper_edge_clearance_um, board.outline)
        {
            let actual = geometry::edge_clearance(&first.copper, bounds, board.profile.as_ref())
                .round() as i32;
            if actual < clearance {
                issues.push(Issue {
                    code: "copper_to_edge",
                    items: vec![first.id.clone()],
                    actual_um: actual,
                    minimum_um: clearance,
                });
            }
        }
    }
    for (id, hole) in &board.holes {
        if hole.diameter < rules.minimum_drill_um {
            issues.push(Issue {
                code: "drill_size",
                items: vec![format!("hole/{id}")],
                actual_um: hole.diameter,
                minimum_um: rules.minimum_drill_um,
            });
        }
    }
    if let Some(minimum) = rules.minimum_mask_web_um {
        for side in [crate::model::Side::Top, crate::model::Side::Bottom] {
            let openings: Vec<_> = crate::apertures::mask(board, side).collect();
            for (index, opening) in openings.iter().enumerate() {
                for other in &openings[..index] {
                    if !opening.shape.near(&other.shape, f64::from(minimum)) {
                        continue;
                    }
                    let actual = opening.shape.gap(&other.shape).round() as i32;
                    if actual < minimum {
                        issues.push(Issue {
                            code: "mask_web",
                            items: ordered_openings(&opening.id, &other.id),
                            actual_um: actual,
                            minimum_um: minimum,
                        });
                    }
                }
            }
        }
    }
    if let (Some(minimum), Some(snapshot)) = (rules.minimum_copper_web_um, fills) {
        let fills: Vec<_> = if board.pours.is_empty() {
            snapshot
                .primary()
                .into_iter()
                .map(|fill| ("pour".to_owned(), fill))
                .collect()
        } else {
            snapshot.named_fills().into_iter().collect()
        };
        for (id, fill) in fills {
            if fill.failure.is_some() {
                continue;
            }
            for (index, region) in fill.regions.iter().enumerate() {
                if let Some(actual) = minimum_region_web_um(&region.contours_um, minimum) {
                    issues.push(Issue {
                        code: "copper_web",
                        items: vec![format!("pour/{id}/region/{index}")],
                        actual_um: actual,
                        minimum_um: minimum,
                    });
                }
            }
        }
    }
    drilled::evaluate(board, items, &mut issues);
    profile_rules::evaluate(board, &mut issues);
    surface::evaluate(board, items, &mut issues);
    surface::silk_findings(board, &mut issues);
    issues.sort_by(|left, right| (&left.code, &left.items).cmp(&(&right.code, &right.items)));
    issues.dedup();
    issues
}

fn ordered_items(first: &Item<'_>, second: &Item<'_>) -> Vec<String> {
    let mut items = [first.id.clone(), second.id.clone()];
    items.sort();
    items.into()
}

fn ordered_openings(first: &str, second: &str) -> Vec<String> {
    let mut items = [first.to_owned(), second.to_owned()];
    items.sort();
    items.into()
}

fn minimum_region_web_um(contours: &[Vec<[i32; 2]>], minimum: i32) -> Option<i32> {
    // Use quarter-micrometer steps so exact equality and a neck one
    // micrometer below the threshold have different erosion results.
    let paths: Vec<Vec<IntPoint<i32>>> = contours
        .iter()
        .map(|path| {
            path.iter()
                .map(|&[x, y]| IntPoint::new(4 * x, 4 * y))
                .collect()
        })
        .collect();
    let component_count = |quarters: i32| {
        paths
            .outline(&IntOutlineStyle::new(-quarters))
            .map_or(0, |shapes| shapes.len())
    };
    let mut high = minimum.min(2 * crate::model::LIMIT + 1) * 2 - 1;
    if component_count(high) == 1 {
        return None;
    }
    let mut low = 0;
    while low + 1 < high {
        let middle = low + (high - low) / 2;
        if component_count(middle) == 1 {
            low = middle;
        } else {
            high = middle;
        }
    }
    Some(high / 2)
}

impl Preset {
    pub fn sources(self) -> &'static [&'static str] {
        match self {
            Self::Etchline => &[],
            Self::JlcpcbStandard => &["https://jlcpcb.com/capabilities/pcb-ca-"],
            Self::PcbwayStandard => &["https://www.pcbway.com/capabilities.html"],
            Self::OshparkTwoLayer => &[
                "https://docs.oshpark.com/services/two-layer/",
                "https://docs.oshpark.com/submitting-orders/drill-specs/",
            ],
        }
    }

    pub fn rules(self) -> Rules {
        match self {
            Self::Etchline => Rules {
                minimum_trace_width_um: 150,
                minimum_trace_spacing_um: 250,
                minimum_drill_um: 250,
                minimum_annular_ring_um: 125,
                minimum_copper_edge_clearance_um: Some(250),
                minimum_mask_web_um: None,
                minimum_copper_web_um: None,
                minimum_connected_pour_area_um2: None,
                minimum_thermal_spokes: None,
                minimum_paste_web_um: None,
                stencil_thickness_um: None,
                minimum_paste_area_ratio_milli: None,
                trace_current_copper_thickness_um: None,
                trace_current_temperature_rise_milli_c: None,
                microstrip_reference_plane_distance_um: None,
                microstrip_relative_permittivity_milli: None,
                stripline_plane_separation_um: None,
                stripline_relative_permittivity_milli: None,
                maximum_drill_aspect_ratio_milli: None,
            },
            Self::JlcpcbStandard => Rules {
                minimum_trace_width_um: 127,
                minimum_trace_spacing_um: 127,
                minimum_drill_um: 150,
                minimum_annular_ring_um: 180,
                minimum_copper_edge_clearance_um: Some(200),
                minimum_mask_web_um: None,
                minimum_copper_web_um: None,
                minimum_connected_pour_area_um2: None,
                minimum_thermal_spokes: None,
                minimum_paste_web_um: None,
                stencil_thickness_um: None,
                minimum_paste_area_ratio_milli: None,
                trace_current_copper_thickness_um: None,
                trace_current_temperature_rise_milli_c: None,
                microstrip_reference_plane_distance_um: None,
                microstrip_relative_permittivity_milli: None,
                stripline_plane_separation_um: None,
                stripline_relative_permittivity_milli: None,
                maximum_drill_aspect_ratio_milli: None,
            },
            Self::PcbwayStandard => Rules {
                minimum_trace_width_um: 100,
                minimum_trace_spacing_um: 100,
                minimum_drill_um: 150,
                minimum_annular_ring_um: 150,
                minimum_copper_edge_clearance_um: None,
                minimum_mask_web_um: None,
                minimum_copper_web_um: None,
                minimum_connected_pour_area_um2: None,
                minimum_thermal_spokes: None,
                minimum_paste_web_um: None,
                stencil_thickness_um: None,
                minimum_paste_area_ratio_milli: None,
                trace_current_copper_thickness_um: None,
                trace_current_temperature_rise_milli_c: None,
                microstrip_reference_plane_distance_um: None,
                microstrip_relative_permittivity_milli: None,
                stripline_plane_separation_um: None,
                stripline_relative_permittivity_milli: None,
                maximum_drill_aspect_ratio_milli: None,
            },
            Self::OshparkTwoLayer => Rules {
                minimum_trace_width_um: 153,
                minimum_trace_spacing_um: 153,
                minimum_drill_um: 254,
                minimum_annular_ring_um: 127,
                minimum_copper_edge_clearance_um: Some(381),
                minimum_mask_web_um: None,
                minimum_copper_web_um: None,
                minimum_connected_pour_area_um2: None,
                minimum_thermal_spokes: None,
                minimum_paste_web_um: None,
                stencil_thickness_um: None,
                minimum_paste_area_ratio_milli: None,
                trace_current_copper_thickness_um: None,
                trace_current_temperature_rise_milli_c: None,
                microstrip_reference_plane_distance_um: None,
                microstrip_relative_permittivity_milli: None,
                stripline_plane_separation_um: None,
                stripline_relative_permittivity_milli: None,
                maximum_drill_aspect_ratio_milli: None,
            },
        }
    }

    pub fn report(self, revision: u64, board: &Board) -> Value {
        let items = geometry::items(board);
        let rules = board.dfm_rules.apply(self.rules());
        let fills = (rules.minimum_copper_web_um.is_some()
            || rules.minimum_connected_pour_area_um2.is_some()
            || rules.minimum_thermal_spokes.is_some()
            || board.dfm_rules.report_copper_balance == Some(true)
            || board.dfm_rules.copper_density_windows.is_some()
            || board.dfm_rules.check_foreign_mask_copper == Some(true)
            || board
                .physical_stackup
                .as_ref()
                .is_some_and(|stack| !stack.reference_planes.is_empty()))
        .then(|| crate::pour::FillSnapshot::evaluate(board, &items));
        self.report_with_fill(revision, board, &items, fills.as_ref())
    }

    pub(crate) fn report_with_fill(
        self,
        revision: u64,
        board: &Board,
        items: &[Item<'_>],
        fills: Option<&crate::pour::FillSnapshot>,
    ) -> Value {
        let rules = board.dfm_rules.apply(self.rules());
        let issues = evaluate_snapshot(board, rules, items, fills);
        let dispositions = disposition_report(board, self).unwrap_or_default();
        let disposition_rules = dispositions
            .iter()
            .map(|entry| entry.disposition.code.clone())
            .collect::<std::collections::BTreeSet<_>>();
        let disposition_states = dispositions
            .iter()
            .map(|entry| format!("{:?}", entry.disposition.status).to_lowercase())
            .collect::<std::collections::BTreeSet<_>>();
        let mut report = json!({
            "revision":revision,
            "preset":self,
            "informational":true,
            "rules_um":rules,
            "overrides_um":board.dfm_rules,
            "sources":self.sources(),
            "issue_count":issues.len(),
            "issues":issues,
            "dispositions":dispositions,
            "disposition_filters":{"rules":disposition_rules,"review_states":disposition_states,
                "severities":["info","warning","error"]},
            "limitations":[
                "Preset values cover only listed dimensions.",
                "Check selected vendor process, stackup, board thickness, and order options before fabrication.",
                "This report does not certify manufacturability."
            ]
        });
        if let Some(snapshot) = fills {
            if let Some(minimum) = rules.minimum_connected_pour_area_um2 {
                let findings = crate::pour::small_regions(items, snapshot.primary(), minimum);
                report["connected_pour_region_area"] = json!({
                    "minimum_um2":minimum,
                    "issue_count":findings.len(),
                    "undersized_regions":findings
                });
            }
            if let Some(minimum) = rules.minimum_thermal_spokes {
                let findings = snapshot.thermal_spoke_findings(minimum);
                report["thermal_spokes"] = json!({
                    "minimum":minimum, "issue_count":findings.len(), "issues":findings
                });
            }
        }
        if let (Some(thickness_um), Some(minimum_ratio_milli)) = (
            rules.stencil_thickness_um,
            rules.minimum_paste_area_ratio_milli,
        ) {
            report["stencil_area_ratio"] =
                stencil_area_ratio_report(board, thickness_um, minimum_ratio_milli);
        }
        if let Some(minimum_web_um) = rules.minimum_paste_web_um {
            report["paste_aperture_web"] = paste_aperture_web_report(board, minimum_web_um, None);
            report["paste_aperture_web_variants"] = json!(
                board
                    .assembly_variants
                    .iter()
                    .map(|(name, variant)| {
                        (
                            name.clone(),
                            paste_aperture_web_report(board, minimum_web_um, Some(variant)),
                        )
                    })
                    .collect::<serde_json::Map<_, _>>()
            );
        }
        if let Some(temperature_rise_milli_c) = rules.trace_current_temperature_rise_milli_c {
            report["trace_current_estimates"] = trace_current_estimates(
                board,
                rules.trace_current_copper_thickness_um,
                temperature_rise_milli_c,
            );
        }
        let references = crate::stackup::reference_review(board, fills);
        let microstrip = rules
            .microstrip_reference_plane_distance_um
            .zip(rules.microstrip_relative_permittivity_milli);
        if microstrip.is_some() || references.is_some() {
            report["microstrip_impedance_estimates"] =
                microstrip_estimates(board, revision, microstrip, references.as_ref());
        }
        let stripline = rules
            .stripline_plane_separation_um
            .zip(rules.stripline_relative_permittivity_milli);
        if stripline.is_some() || references.is_some() {
            report["stripline_impedance_estimates"] =
                stripline_estimates(board, stripline, references.as_ref());
        }
        if let Some(review) = references {
            report["reference_planes"] = json!(review);
            report["reference_transitions"] =
                json!(crate::stackup::reference_transitions(board, fills));
            report["reference_pair_conditions"] =
                json!(crate::stackup::reference_pair_conditions(board, &review));
        }
        if let Some(tools) = drilled::tool_report(board, items) {
            report["drill_tools"] = tools;
        }
        if let Some(limit) = &board.dfm_rules.panel_limit {
            report["panel_fit"] = limit.report(board);
        }
        if let Some(maximum) = board.dfm_rules.maximum_drill_hits_per_tool {
            let drills = crate::fab::drill::Drills::from_board(board);
            report["drill_hits_per_tool"] =
                drills.tool_hit_report(maximum, board.inner_copper_layers.len() + 2);
        }
        if let Some(expansions) = surface::mask_limit_report(board) {
            report["mask_expansions"] = expansions;
        }
        if board.dfm_rules.check_foreign_mask_copper == Some(true) {
            report["foreign_mask_copper"] = surface::foreign_mask_copper(board, items, fills);
        }
        if let Some(maximum) = board.dfm_rules.maximum_tented_via_drill_um {
            report["via_tenting_eligibility"] = surface::tenting_eligibility(board, maximum);
        }
        let balance = board.dfm_rules.report_copper_balance == Some(true);
        let windows = &board.dfm_rules.copper_density_windows;
        if balance || windows.is_some() {
            match coverage::coverage(board, items, fills) {
                Some(coverage) => {
                    if balance {
                        report["copper_balance"] = coverage.balance();
                    }
                    if let (Some(settings), Some(outline)) = (windows, board.outline) {
                        report["copper_density"] = coverage.density(
                            outline,
                            settings,
                            board.dfm_rules.maximum_copper_density_gradient_ppm,
                        );
                    }
                }
                None => {
                    let diagnostic =
                        json!({"diagnostic":"copper coverage requires a board outline"});
                    if balance {
                        report["copper_balance"] = diagnostic.clone();
                    }
                    if windows.is_some() {
                        report["copper_density"] = diagnostic;
                    }
                }
            }
        }
        if let Some(minimum) = board.dfm_rules.minimum_paste_aperture_width_um {
            report["paste_aperture_width"] = paste_aperture_width_report(board, minimum);
        }
        if let Some(minimum) = board.dfm_rules.minimum_paste_hole_clearance_um {
            report["paste_hole_clearance"] = drilled::paste_clearance(board, items, minimum);
        }
        if let Some(maximum_ratio_milli) = rules.maximum_drill_aspect_ratio_milli {
            report["drill_aspect_ratio"] = drill_aspect_ratio_report(board, maximum_ratio_milli);
        }
        report
    }
}

fn paste_aperture_web_report(
    board: &Board,
    minimum_web_um: i32,
    variant: Option<&crate::fab::assembly::Variant>,
) -> Value {
    match crate::apertures::Stencil::build(board, variant) {
        Ok(stencil) => {
            let mut issues = Vec::new();
            for (side, openings) in &stencil.layers {
                for i in 0..openings.len() {
                    for j in i + 1..openings.len() {
                        let gap = openings[i].shape.gap(&openings[j].shape).round() as i32;
                        if gap < minimum_web_um {
                            issues.push(json!({"code":"paste_aperture_web",
                                "items":[openings[i].id,openings[j].id],"side":side,
                                "actual_um":gap,"minimum_um":minimum_web_um}));
                        }
                    }
                }
            }
            json!({"minimum_um":minimum_web_um,"issue_count":issues.len(),"issues":issues})
        }
        Err(error) => json!({"minimum_um":minimum_web_um,"diagnostic":error.to_string(),
            "issue_count":0,"issues":[]}),
    }
}

fn paste_aperture_width_report(board: &Board, minimum: i32) -> Value {
    let stencil = match crate::apertures::Stencil::build(board, None) {
        Ok(stencil) => stencil,
        Err(error) => {
            return json!({"minimum_um":minimum,"issue_count":0,"issues":[],"diagnostic":error.to_string()});
        }
    };
    let issues: Vec<_> =
        stencil
            .layers
            .iter()
            .flat_map(|(side, openings)| {
                openings.iter().flat_map(move |opening| {
                    opening.paste_regions().into_iter().enumerate().filter_map(
                        move |(index, shape)| {
                            minimum_region_web_um(&shape,minimum).map(|actual|
                json!({"pad":opening.id,"side":side,"aperture":index+1,"actual_um":actual}))
                        },
                    )
                })
            })
            .collect();
    json!({"minimum_um":minimum,"issue_count":issues.len(),"issues":issues})
}

fn paste_area_ratio_milli(shape: &crate::geometry::Copper, thickness_um: i32) -> i32 {
    let (area, perimeter) = if let Some(land) = &shape.land {
        if land.trapezoid_delta.is_some() || land.polygon.is_some() {
            let contour = land.contour(shape.a);
            let mut area = 0_i64;
            let mut perimeter = 0.0;
            for (&[x1, y1], &[x2, y2]) in contour
                .iter()
                .zip(contour.iter().cycle().skip(1))
                .take(contour.len())
            {
                area += i64::from(x1) * i64::from(y2) - i64::from(x2) * i64::from(y1);
                perimeter += f64::from(x2 - x1).hypot(f64::from(y2 - y1));
            }
            (area.unsigned_abs() as f64 / 2.0, perimeter)
        } else {
            let [width, height] = land.size.map(f64::from);
            let radius = f64::from(land.corner_radius);
            (
                width * height - (4.0 - std::f64::consts::PI) * radius * radius,
                2.0 * (width + height - 4.0 * radius) + 2.0 * std::f64::consts::PI * radius,
            )
        }
    } else {
        let dx = f64::from(shape.b[0] - shape.a[0]);
        let dy = f64::from(shape.b[1] - shape.a[1]);
        let length = dx.hypot(dy);
        let radius = shape.radius;
        (
            2.0 * radius * length + std::f64::consts::PI * radius * radius,
            2.0 * length + 2.0 * std::f64::consts::PI * radius,
        )
    };
    (1000.0 * area / (perimeter * f64::from(thickness_um))).round() as i32
}

fn stencil_area_ratio_report(board: &Board, thickness_um: i32, minimum_ratio_milli: i32) -> Value {
    match crate::apertures::Stencil::build(board, None) {
        Ok(stencil) => {
            let findings: Vec<_> = stencil
                .layers
                .iter()
                .flat_map(|(side, openings)| {
                    openings.iter().flat_map(move |opening| {
                        let ratio=|area:f64,perimeter:f64|(1000.0*area/(perimeter*f64::from(thickness_um))).round() as i32;
                        if let Some(regions)=&opening.window_regions {
                            regions.iter().enumerate().filter_map(|(index,region)|{
                                let (area,perimeter)=crate::apertures::paste_region_metrics(region);
                                let actual=ratio(area,perimeter);
                                (actual<minimum_ratio_milli).then(||json!({"code":"paste_area_ratio","items":[opening.id],
                                    "side":side,"aperture":index+1,"actual_ratio_milli":actual,"minimum_ratio_milli":minimum_ratio_milli}))
                            }).collect::<Vec<_>>()
                        } else {
                            let actual=paste_area_ratio_milli(&opening.shape,thickness_um);
                            (actual<minimum_ratio_milli).then(||json!({"code":"paste_area_ratio","items":[opening.id],
                                "side":side,"actual_ratio_milli":actual,"minimum_ratio_milli":minimum_ratio_milli})).into_iter().collect()
                        }
                    })
                })
                .collect();
            json!({"thickness_um":thickness_um,"minimum_ratio_milli":minimum_ratio_milli,
                "formula":"aperture_area / (aperture_perimeter * stencil_thickness)",
                "issue_count":findings.len(),"issues":findings})
        }
        Err(error) => json!({"thickness_um":thickness_um,"minimum_ratio_milli":minimum_ratio_milli,
            "diagnostic":error.to_string(),"issue_count":0,"issues":[]}),
    }
}

fn trace_current_estimates(
    board: &Board,
    copper_override_um: Option<i32>,
    temperature_rise_milli_c: i32,
) -> Value {
    let temperature_rise_c = f64::from(temperature_rise_milli_c) / 1000.0;
    let mut diagnostics = Vec::new();
    let estimates: Vec<_> = board
        .tracks
        .iter()
        .filter_map(|(id, track)| {
            let (layer, coefficient) = match &track.layer {
                crate::model::TrackLayer::Outer { side } => (
                    match side {
                        crate::model::Side::Top => "outer_top".to_owned(),
                        crate::model::Side::Bottom => "outer_bottom".to_owned(),
                    },
                    0.048,
                ),
                crate::model::TrackLayer::Inner { layer } => (format!("inner/{layer}"), 0.024),
            };
            let thickness=copper_override_um.or_else(|| {
                board.physical_stackup.as_ref()?.copper_um.get(track.layer.conductor_name()).copied()
            });
            let Some(copper_thickness_um)=thickness else {
                diagnostics.push(json!({"track":id,"reason":"configure physical layer copper thickness or a trace-current override"}));
                return None;
            };
            let width_mil = f64::from(track.width) / 25.4;
            let thickness_mil = f64::from(copper_thickness_um) / 25.4;
            let area_mil2 = width_mil * thickness_mil;
            let current_a = coefficient * temperature_rise_c.powf(0.44) * area_mil2.powf(0.725);
            Some(json!({"track":id,"layer":layer,"width_um":track.width,
                "copper_thickness_um":copper_thickness_um,
                "cross_section_mil2_milli":(area_mil2 * 1000.0).round() as i64,
                "estimated_current_a_milli":(current_a * 1000.0).round() as i64}))
        })
        .collect();
    json!({
        "model":"IPC-2221A empirical curve fit",
        "formula":"I = k * temperature_rise_C^0.44 * cross_section_mil2^0.725",
        "copper_thickness_um":copper_override_um,
        "copper_source":if copper_override_um.is_some() {"manual"} else {"physical_stackup"},
        "temperature_rise_milli_c":temperature_rise_milli_c,
        "units":{"current":"mA","cross_section":"mil^2"},
        "coefficients":{"outer":0.048,"inner":0.024},
        "reference":"https://www-eng.lbl.gov/~shuman/NEXT/CURRENT_DESIGN/TP/MATERIALS/IPC-2221A%28L%29.pdf#page=50",
        "limitations":["Historical empirical estimate, not a current rating or certification.",
            "A manual copper thickness overrides every physical layer.",
            "Does not model cooling, nearby copper, vias, board materials, current waveform, or temperature-dependent resistance."],
        "track_count":estimates.len(),
        "tracks":estimates,"diagnostics":diagnostics
    })
}

fn hammerstad_microstrip(width_um: i32, height_um: i32, epsilon_r: f64) -> Option<(f64, f64)> {
    let u = f64::from(width_um) / f64::from(height_um);
    if !(0.01..=100.0).contains(&u) || !(1.0..=128.0).contains(&epsilon_r) {
        return None;
    }
    let u2 = u * u;
    let u4 = u2 * u2;
    let a = 1.0
        + ((u4 + (u / 52.0).powi(2)) / (u4 + 0.432)).ln() / 49.0
        + (1.0 + (u / 18.1).powi(3)).ln() / 18.7;
    let b = 0.564 * ((epsilon_r - 0.9) / (epsilon_r + 3.0)).powf(0.053);
    let effective_epsilon =
        (epsilon_r + 1.0) / 2.0 + (epsilon_r - 1.0) / 2.0 * (1.0 + 10.0 / u).powf(-a * b);
    let f1 = 6.0 + (2.0 * std::f64::consts::PI - 6.0) * (-(30.666 / u).powf(0.7528)).exp();
    let impedance_air = 60.0 * (f1 / u + (1.0 + (2.0 / u).powi(2)).sqrt()).ln();
    Some((impedance_air / effective_epsilon.sqrt(), effective_epsilon))
}

fn microstrip_estimates(
    board: &Board,
    revision: u64,
    manual: Option<(i32, i32)>,
    references: Option<&crate::stackup::ReferenceReview<'_>>,
) -> Value {
    let mut tracks = Vec::new();
    let mut diagnostics = Vec::new();
    for (id, track) in &board.tracks {
        if track.layer.face().is_none() {
            diagnostics.push(json!({"track":id,"reason":"microstrip estimate applies to outer-surface tracks only"}));
            continue;
        }
        let derived =
            || crate::stackup::microstrip_interval(board, track, references?.get(id.as_str())?);
        let physical_interval =
            board
                .physical_stackup
                .as_ref()
                .and_then(|stack| match track.layer.conductor_name() {
                    "top" => stack.dielectrics.first(),
                    "bottom" => stack.dielectrics.last(),
                    _ => None,
                });
        let adjacent_layer =
            physical_interval.and_then(|interval| match track.layer.conductor_name() {
                "top" => Some(interval.lower.as_str()),
                "bottom" => Some(interval.upper.as_str()),
                _ => None,
            });
        let selected_reference = adjacent_layer.and_then(|layer| {
            references
                .and_then(|review| review.get(id.as_str()))
                .and_then(|planes| {
                    planes
                        .iter()
                        .find(|plane| plane.covered && plane.layer == Some(layer))
                })
        });
        let Some((plane_distance_um, epsilon_r_milli)) = manual.or_else(derived) else {
            diagnostics.push(json!({"track":id,"reason":"a uniform trace needs one covered, adjacent reference plane and a dielectric permittivity"}));
            continue;
        };
        if let Some((impedance, effective_epsilon)) = hammerstad_microstrip(
            track.width,
            plane_distance_um,
            f64::from(epsilon_r_milli) / 1000.0,
        ) {
            let mut row = json!({"track":id,"width_um":track.width,
                "width_to_plane_distance_milli":(1000.0*f64::from(track.width)/f64::from(plane_distance_um)).round() as i64,
                "characteristic_impedance_milli_ohm":(impedance*1000.0).round() as i64,
                "effective_relative_permittivity_milli":(effective_epsilon*1000.0).round() as i64});
            if manual.is_none() {
                row["reference_plane_distance_um"] = json!(plane_distance_um);
                row["relative_permittivity_milli"] = json!(epsilon_r_milli);
                if let (Some(stack), Some(interval), Some(reference)) = (
                    board.physical_stackup.as_ref(),
                    physical_interval,
                    selected_reference,
                ) {
                    row["reference_geometry"] = json!({
                        "source":"physical_stackup",
                        "stackup_revision":revision,
                        "fabrication_profile":stack.fabrication_profile,
                        "fabrication_profile_version":stack.fabrication_profile_version,
                        "signal_layer":track.layer.conductor_name(),
                        "reference_pour":reference.pour,
                        "reference_net":reference.net,
                        "reference_layer":reference.layer,
                        "dielectric_interval_id":interval.id,
                        "measured_dielectric_thickness_um":plane_distance_um,
                        "relative_permittivity_milli":epsilon_r_milli,
                    });
                }
            } else {
                row["reference_geometry"] = json!({
                    "source":"manual",
                    "reference_plane_distance_um":plane_distance_um,
                    "relative_permittivity_milli":epsilon_r_milli,
                });
            }
            tracks.push(row);
        } else {
            diagnostics.push(json!({"track":id,"reason":"track width to reference-plane distance must be between 0.01 and 100"}));
        }
    }
    json!({"model":"Hammerstad zero-thickness microstrip approximation",
        "reference_plane_distance_um":manual.map(|parameters|parameters.0),
        "relative_permittivity_milli":manual.map(|parameters|parameters.1),
        "geometry_source":if manual.is_some() {"manual"} else {"physical_stackup"},
        "assumptions":["single homogeneous dielectric","continuous reference plane directly beneath the trace",
            "zero conductor thickness and quasi-static fields"],
        "limitations":["does not include copper thickness, solder mask, frequency dispersion, roughness, loss, nearby traces or discontinuities",
            "not an impedance guarantee; verify controlled-impedance geometry with the fabricator or a field solver"],
        "reference":"https://eng.libretexts.org/Bookshelves/Electrical_Engineering/Electronics/Fundamentals_of_Microwave_and_RF_Design_(Steer)/04:_Planar_Transmission_Lines/4.04:_Microstrip_Transmission_Lines",
        "track_count":tracks.len(),"tracks":tracks,"diagnostics":diagnostics})
}

fn stripline_impedance(width_um: i32, plane_separation_um: i32, epsilon_r: f64) -> f64 {
    let ratio = f64::from(width_um) / f64::from(plane_separation_um);
    let effective_ratio = if ratio < 0.35 {
        ratio - (0.35 - ratio).powi(2)
    } else {
        ratio
    };
    30.0 * std::f64::consts::PI / (epsilon_r.sqrt() * (effective_ratio + 0.441))
}

fn stripline_estimates(
    board: &Board,
    manual: Option<(i32, i32)>,
    references: Option<&crate::stackup::ReferenceReview<'_>>,
) -> Value {
    let mut tracks = Vec::new();
    let mut diagnostics = Vec::new();
    for (id, track) in &board.tracks {
        let crate::model::TrackLayer::Inner { layer } = &track.layer else {
            diagnostics.push(json!({"track":id,"reason":"stripline estimate applies to inner-layer tracks only"}));
            continue;
        };
        let parameters = manual.ok_or("missing stripline geometry").or_else(|_| {
            crate::stackup::stripline_intervals(
                board,
                track,
                references
                    .and_then(|review| review.get(id.as_str()))
                    .map_or(&[], Vec::as_slice),
            )
        });
        let (plane_separation_um, epsilon_r_milli) = match parameters {
            Ok(result) => result,
            Err(reason) => {
                diagnostics.push(json!({"track":id,"reason":reason}));
                continue;
            }
        };
        let impedance = stripline_impedance(
            track.width,
            plane_separation_um,
            f64::from(epsilon_r_milli) / 1000.0,
        );
        let mut row = json!({"track":id,"layer":layer,"width_um":track.width,
            "width_to_plane_separation_milli":(1000.0*f64::from(track.width)/f64::from(plane_separation_um)).round() as i64,
            "characteristic_impedance_milli_ohm":(impedance*1000.0).round() as i64});
        if manual.is_none() {
            row["plane_separation_um"] = json!(plane_separation_um);
            row["relative_permittivity_milli"] = json!(epsilon_r_milli);
        }
        tracks.push(row);
    }
    json!({"model":"symmetric zero-thickness stripline approximation",
        "plane_separation_um":manual.map(|parameters|parameters.0),
        "relative_permittivity_milli":manual.map(|parameters|parameters.1),
        "geometry_source":if manual.is_some() {"manual"} else {"physical_stackup"},
        "formula":"Z0 = 30*pi / (sqrt(epsilon_r) * (W_eff/b + 0.441)); W_eff/b = W/b when W/b >= 0.35, else W/b - (0.35 - W/b)^2",
        "assumptions":["trace centered between two continuous parallel reference planes",
            "homogeneous dielectric between planes","zero conductor thickness"],
        "limitations":["does not model off-center traces, copper thickness, dielectric asymmetry, loss, dispersion, roughness, vias or discontinuities",
            "not an impedance guarantee; verify controlled-impedance geometry with the fabricator or a field solver"],
        "reference":"https://www.electronics.org/system/files/technical_resource/E6%26S21_04.pdf#page=15",
        "track_count":tracks.len(),"tracks":tracks,"diagnostics":diagnostics})
}

fn drill_aspect_ratio_report(board: &Board, maximum_ratio_milli: i32) -> Value {
    let depth_um = board.thickness_um();
    let mut issues = Vec::new();
    let mut diagnostics = Vec::new();
    let mut record = |id: String, depth_um: i32, drill_um: i32, kind: &'static str| {
        let ratio_milli = (1000.0 * f64::from(depth_um) / f64::from(drill_um)).round() as i32;
        if ratio_milli > maximum_ratio_milli {
            issues.push(
                json!({"id":id,"kind":kind,"depth_um":depth_um,"drill_um":drill_um,
                "actual_ratio_milli":ratio_milli,"maximum_ratio_milli":maximum_ratio_milli}),
            );
        }
    };
    for (id, via) in &board.vias {
        if let Some(depth) = board.via_barrel_depth_um(via.span.as_ref()) {
            record(format!("via/{id}"), depth, via.drill, "plated_via");
        } else {
            diagnostics.push(json!({"id":format!("via/{id}"),
                "reason":"partial via depth cannot be derived from total board thickness"}));
        }
    }
    for (reference, component) in &board.components {
        for (pin, pad) in &component.pads {
            if let Some(drill_um) = pad.drill.or_else(|| pad.slot.map(|slot| slot.width)) {
                record(
                    format!("pad/{reference}.{pin}"),
                    depth_um,
                    drill_um,
                    "plated_component_hole",
                );
            }
        }
    }
    for (id, hole) in &board.holes {
        let drill_um = hole.slot.map_or(hole.diameter, |slot| slot.width);
        record(format!("hole/{id}"), depth_um, drill_um, "non_plated_hole");
    }
    json!({"board_thickness_um":depth_um,"maximum_ratio_milli":maximum_ratio_milli,
        "formula":"drill_depth / drill_diameter",
        "assumptions":["through vias, plated component holes and mechanical holes span the full board thickness"],
        "limitations":["blind and buried vias require a complete physical stackup",
            "aspect ratio is informational and does not validate a drilling or plating process"],
        "issue_count":issues.len(),"issues":issues,"diagnostics":diagnostics})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MechanicalHole, Rect, Side, Track, TrackLayer, Via, ViaSpan};
    use std::collections::BTreeMap;

    #[test]
    fn profile_comparison_attributes_deltas_to_rules_on_one_geometry_snapshot() {
        let mut board = Board::default();
        board.tracks.insert(
            "narrow".into(),
            Track {
                a: [0, 0],
                b: [10_000, 0],
                arc: None,
                taper_end_width_um: None,
                layer: TrackLayer::Outer { side: Side::Top },
                width: 100,
                net: "N".into(),
            },
        );
        let comparison = compare_profiles(&board, Preset::Etchline, Preset::JlcpcbStandard);
        assert!(comparison.geometry_unchanged);
        assert_ne!(
            comparison.reference_rule_values,
            comparison.comparison_rule_values
        );
        assert!(
            comparison
                .findings
                .iter()
                .any(|delta| delta.identity.starts_with("trace_width:"))
        );
        assert!(
            comparison
                .findings
                .iter()
                .all(|delta| delta.reference != delta.comparison)
        );
    }

    #[test]
    fn drill_aspect_ratio_uses_only_known_restricted_depths() {
        let mut board = Board::default();
        let apply = |board: &mut Board, change: Value| {
            crate::model::edit(
                board,
                serde_json::from_value(change).unwrap(),
                crate::parts::get,
            )
            .unwrap()
        };
        apply(
            &mut board,
            json!({"op":"set_copper_layers","inner":["mid"]}),
        );
        board.vias.insert(
            "blind".into(),
            Via {
                at: [0, 0],
                diameter: 300,
                drill: 100,
                net: "signal".into(),
                span: Some(ViaSpan {
                    from: "top".into(),
                    to: "mid".into(),
                }),
                tenting: Default::default(),
            },
        );
        assert_eq!(
            drill_aspect_ratio_report(&board, 1500)["diagnostics"][0]["id"],
            "via/blind"
        );
        apply(
            &mut board,
            json!({"op":"set_physical_stackup","inner":["mid"],
                "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"mid","thickness_mm":0.018},{"layer":"bottom","thickness_mm":0.035}],
                "dielectrics":[{"upper":"top","lower":"mid","thickness_mm":0.12},{"upper":"mid","lower":"bottom","thickness_mm":1.392}]
            }),
        );
        let report = drill_aspect_ratio_report(&board, 1500);
        assert_eq!(report["issues"][0]["depth_um"], 173);
        assert_eq!(report["issues"][0]["actual_ratio_milli"], 1730);
        assert_eq!(report["diagnostics"], json!([]));
    }

    #[test]
    fn fabrication_shares_one_fill_evaluation_across_copper_drc_and_dfm() {
        let batch: Vec<crate::model::Edit> = serde_json::from_value(json!([
            {"op":"outline","min":[0,0],"max":[24,16]},
            {"op":"place","id":"J1","part":"POWER-2","library_revision":1,"at":[9,8],"rotation":0,"side":"top"},
            {"op":"connect","net":"GND","pads":["J1.POS"]},
            {"op":"copper_pour","id":"ground","net":"GND","layer":"top","min":[2,2],"max":[22,14],
             "connection":"thermal","thermal_gap":0.4,"spoke_width":0.25},
            {"op":"dfm_rules","rules":{"minimum_copper_web_mm":0.3,
                "minimum_connected_pour_area_um2":300_000_000,"minimum_thermal_spokes":4}}
        ])).unwrap();
        let mut board = Board::default();
        for change in batch {
            crate::model::edit(&mut board, change, crate::parts::get).unwrap();
        }
        let before = crate::pour::evaluation_count();
        let bundle = crate::fab::Bundle::build(crate::fab::Snapshot {
            revision: 1,
            board: &board,
        })
        .unwrap();
        assert_eq!(crate::pour::evaluation_count() - before, 1);
        let manifest: Value = serde_json::from_str(&bundle.files()["manifest.json"]).unwrap();
        assert_eq!(manifest["copper_pour"]["connected_pads"], 1);
        assert_eq!(
            manifest["dfm"]["connected_pour_region_area"]["issue_count"],
            1
        );
        assert_eq!(manifest["dfm"]["thermal_spokes"]["issue_count"], 0);
        assert_eq!(manifest["checks"]["status"], "pass");
    }

    #[test]
    fn integer_erosion_estimates_a_narrow_pour_bridge() {
        let dumbbell = vec![vec![
            [0, 0],
            [4000, 0],
            [4000, 1500],
            [6000, 1500],
            [6000, 0],
            [10000, 0],
            [10000, 4000],
            [6000, 4000],
            [6000, 2500],
            [4000, 2500],
            [4000, 4000],
            [0, 4000],
        ]];
        assert_eq!(minimum_region_web_um(&dumbbell, 800), None);
        let estimated = minimum_region_web_um(&dumbbell, 1200).unwrap();
        assert!(estimated > 0 && estimated < 1200, "{estimated}");
    }

    #[test]
    fn pour_neck_width_threshold_distinguishes_adjacent_micrometers() {
        let minimum = 400;
        for (width, narrow) in [(399, true), (400, false), (401, false)] {
            let near = 1500;
            let far = near + width;
            let region = vec![vec![
                [0, 0],
                [4000, 0],
                [4000, near],
                [6000, near],
                [6000, 0],
                [10000, 0],
                [10000, 4000],
                [6000, 4000],
                [6000, far],
                [4000, far],
                [4000, 4000],
                [0, 4000],
            ]];
            let result = minimum_region_web_um(&region, minimum);
            assert_eq!(result.is_some(), narrow, "{width} µm: {result:?}");
        }
    }

    #[test]
    fn paste_area_ratio_uses_supplied_thickness_and_exact_shape_dimensions() {
        let circle = crate::geometry::Copper {
            land: None,
            a: [0, 0],
            b: [0, 0],
            radius: 500.0,
            layers: crate::geometry::LayerSet::All,
        };
        assert_eq!(paste_area_ratio_milli(&circle, 1000), 250);
        let round_rect = crate::geometry::Copper {
            land: Some(crate::land::Land {
                size: [1000, 1000],
                corner_radius: 0,
                rotation_mdeg: 0,
                trapezoid_delta: None,
                polygon: None,
            }),
            ..circle
        };
        assert_eq!(paste_area_ratio_milli(&round_rect, 1000), 250);
    }

    #[test]
    fn trapezoid_paste_ratio_uses_its_polygon_perimeter() {
        let pad = crate::geometry::Copper {
            land: Some(crate::land::Land {
                size: [2000, 1000],
                corner_radius: 0,
                rotation_mdeg: 0,
                trapezoid_delta: Some([400, 0]),
                polygon: None,
            }),
            a: [0, 0],
            b: [0, 0],
            radius: 0.0,
            layers: crate::geometry::LayerSet::All,
        };
        assert_eq!(paste_area_ratio_milli(&pad, 1000), 317);
    }

    #[test]
    fn polygon_paste_ratio_uses_the_normalized_contour_area() {
        let land = crate::land::LandInput {
            size: None,
            corner_radius: 0.0,
            rotation: 0.0,
            trapezoid_delta: None,
            polygon: Some(vec![[0.0, 0.0], [2.0, 0.0], [2.0, 1.0], [0.0, 1.0]]),
        }
        .resolve()
        .unwrap();
        let pad = crate::geometry::Copper {
            land: Some(land),
            a: [0, 0],
            b: [0, 0],
            radius: 0.0,
            layers: crate::geometry::LayerSet::All,
        };
        assert_eq!(paste_area_ratio_milli(&pad, 1000), 333);
    }

    #[test]
    fn hammerstad_microstrip_matches_published_example_and_rejects_extrapolation() {
        let (impedance, effective_epsilon) = hammerstad_microstrip(600, 635, 4.1).unwrap();
        assert!((impedance - 75.4).abs() < 0.2, "{impedance}");
        assert!(
            (effective_epsilon - 2.967).abs() < 0.001,
            "{effective_epsilon}"
        );
        assert!(hammerstad_microstrip(1, 1000, 4.1).is_none());
    }

    #[test]
    fn stripline_estimate_matches_symmetric_reference_geometry() {
        let mut board = Board::default();
        board.tracks.insert(
            "inner-test".into(),
            Track {
                taper_end_width_um: None,
                a: [0, 0],
                b: [1000, 0],
                arc: None,
                layer: TrackLayer::Inner { layer: "L2".into() },
                width: 500,
                net: "N".into(),
            },
        );
        let report = stripline_estimates(&board, Some((1000, 5600)), None);
        assert_eq!(report["track_count"], 1);
        assert_eq!(report["tracks"][0]["track"], "inner-test");
        assert_eq!(
            report["tracks"][0]["characteristic_impedance_milli_ohm"],
            42324
        );
    }

    #[test]
    fn partial_via_drill_depth_is_diagnosed_instead_of_assumed() {
        let mut board = Board {
            inner_copper_layers: vec!["L2".into()],
            ..Board::default()
        };
        board.vias.insert(
            "blind".into(),
            Via {
                at: [0, 0],
                diameter: 800,
                drill: 300,
                net: "N".into(),
                span: Some(ViaSpan {
                    from: "top".into(),
                    to: "L2".into(),
                }),
                tenting: crate::apertures::ViaTentingOverride::default(),
            },
        );
        let report = drill_aspect_ratio_report(&board, 8000);
        assert_eq!(report["issue_count"], 0);
        assert_eq!(report["diagnostics"][0]["id"], "via/blind");
        assert!(
            report["diagnostics"][0]["reason"]
                .as_str()
                .unwrap()
                .contains("partial via")
        );
    }

    #[test]
    fn custom_rule_overrides_use_positive_micrometer_values_and_can_be_cleared() {
        let rules = serde_json::from_value::<RuleOverridesInput>(json!({
            "minimum_trace_width_mm":0.201,
            "minimum_copper_edge_clearance_mm":0.3,
            "stencil_thickness_mm":0.15,
            "minimum_paste_area_ratio":0.66,
            "trace_current_copper_thickness_mm":0.035,
            "trace_current_temperature_rise_c":10,
            "microstrip_reference_plane_distance_mm":0.18,
            "microstrip_relative_permittivity":4.2,
            "stripline_plane_separation_mm":0.8,
            "stripline_relative_permittivity":4.2,
            "maximum_drill_aspect_ratio":8.0
        }))
        .unwrap()
        .native()
        .unwrap();
        assert_eq!(rules.minimum_trace_width_um, Some(201));
        assert_eq!(rules.minimum_copper_edge_clearance_um, Some(300));
        assert_eq!(rules.stencil_thickness_um, Some(150));
        assert_eq!(rules.minimum_paste_area_ratio_milli, Some(660));
        assert_eq!(rules.trace_current_copper_thickness_um, Some(35));
        assert_eq!(rules.trace_current_temperature_rise_milli_c, Some(10000));
        assert_eq!(rules.microstrip_reference_plane_distance_um, Some(180));
        assert_eq!(rules.microstrip_relative_permittivity_milli, Some(4200));
        assert_eq!(rules.stripline_plane_separation_um, Some(800));
        assert_eq!(rules.stripline_relative_permittivity_milli, Some(4200));
        assert_eq!(rules.maximum_drill_aspect_ratio_milli, Some(8000));
        assert!(
            serde_json::from_value::<RuleOverridesInput>(json!({"minimum_drill_mm":0.0}))
                .unwrap()
                .native()
                .is_err()
        );
        assert!(serde_json::from_value::<RuleOverridesInput>(json!({"unknown":0.2})).is_err());
        assert!(
            serde_json::from_value::<RuleOverridesInput>(json!({"minimum_paste_area_ratio":0.66}))
                .unwrap()
                .native()
                .is_err()
        );
        assert!(
            serde_json::from_value::<RuleOverridesInput>(
                json!({"trace_current_copper_thickness_mm":0.035})
            )
            .unwrap()
            .native()
            .is_err()
        );
        assert!(
            serde_json::from_value::<RuleOverridesInput>(
                json!({"microstrip_relative_permittivity":4.2})
            )
            .unwrap()
            .native()
            .is_err()
        );
        assert!(
            serde_json::from_value::<RuleOverridesInput>(
                json!({"stripline_plane_separation_mm":0.8})
            )
            .unwrap()
            .native()
            .is_err()
        );
        assert!(
            serde_json::from_value::<RuleOverridesInput>(json!({}))
                .unwrap()
                .native()
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn presets_report_only_published_dimensions_and_sources() {
        let report = Preset::JlcpcbStandard.report(4, &crate::model::Board::default());
        assert_eq!(report["revision"], 4);
        assert_eq!(report["informational"], true);
        assert_eq!(report["rules_um"]["minimum_trace_width_um"], 127);
        assert_eq!(report["rules_um"]["minimum_drill_um"], 150);
        assert_eq!(report["rules_um"]["minimum_annular_ring_um"], 180);
        assert_eq!(report["sources"].as_array().unwrap().len(), 1);
        assert_eq!(
            Preset::PcbwayStandard
                .rules()
                .minimum_copper_edge_clearance_um,
            None
        );
        assert_eq!(
            Preset::OshparkTwoLayer.rules().minimum_trace_spacing_um,
            153
        );
    }

    #[test]
    fn default_profile_remains_absent_from_legacy_board_serialization() {
        let board = crate::model::Board::default();
        let value = serde_json::to_value(&board).unwrap();
        assert!(value.get("dfm_preset").is_none());
        assert_eq!(
            serde_json::from_value::<crate::model::Board>(value).unwrap(),
            board
        );
    }

    #[test]
    fn selected_profile_checks_trace_spacing_drill_ring_and_board_edge() {
        let mut board = crate::model::Board {
            outline: Some(Rect {
                min: [0, 0],
                max: [10_000, 10_000],
            }),
            ..crate::model::Board::default()
        };
        let track = |a: [i32; 2], b: [i32; 2], net: &str| Track {
            taper_end_width_um: None,
            a,
            b,
            arc: None,
            layer: TrackLayer::Outer { side: Side::Top },
            width: 100,
            net: net.into(),
        };
        board.tracks = BTreeMap::from([
            ("first".into(), track([1000, 1000], [9000, 1000], "A")),
            ("second".into(), track([1000, 1100], [9000, 1100], "B")),
            ("edge".into(), track([1000, 200], [9000, 200], "C")),
        ]);
        board.vias.insert(
            "small-ring".into(),
            Via {
                at: [5000, 5000],
                diameter: 300,
                drill: 150,
                net: "A".into(),
                span: None,
                tenting: crate::apertures::ViaTentingOverride::default(),
            },
        );
        board.holes.insert(
            "small-drill".into(),
            MechanicalHole {
                at: [7000, 7000],
                diameter: 100,
                drill_offset: None,
                slot: None,
            },
        );
        let issues = evaluate(&board, Preset::JlcpcbStandard);
        let counts = issues.iter().fold(BTreeMap::new(), |mut counts, issue| {
            *counts.entry(issue.code).or_insert(0) += 1;
            counts
        });
        assert_eq!(
            counts,
            BTreeMap::from([
                ("annular_ring", 1),
                ("copper_to_edge", 1),
                ("drill_size", 1),
                ("trace_spacing", 1),
                ("trace_width", 3),
            ])
        );
        assert!(issues.iter().any(|issue| {
            issue.code == "trace_spacing" && issue.actual_um == 0 && issue.minimum_um == 127
        }));
        let measured = evaluate_with_witnesses(&board, Preset::JlcpcbStandard);
        let spacing = measured
            .iter()
            .find(|entry| entry.finding.code == "trace_spacing")
            .unwrap();
        assert_eq!(spacing.witnesses.len(), 2);
        assert_eq!(spacing.witnesses[0].item, "track/first");
        assert_eq!(spacing.witnesses[1].item, "track/second");
        assert_eq!(spacing.witnesses[0].from_um, [1000, 1000]);
        assert_eq!(spacing.witnesses[1].from_um, [1000, 1100]);
    }

    #[test]
    fn stricter_local_minimum_reports_the_rule_scope_that_won() {
        assert_eq!(
            stricter_minimum(127, Some(180)).unwrap(),
            SelectedMinimum {
                value_um: 180,
                scope: RuleScope::LocalProfile
            }
        );
        assert_eq!(
            stricter_minimum(180, Some(127)).unwrap(),
            SelectedMinimum {
                value_um: 180,
                scope: RuleScope::Board
            }
        );
    }

    #[test]
    fn severity_override_keeps_measurement_and_requires_exact_identity() {
        let issue = Issue {
            code: "trace_width",
            items: vec!["track/T1".into()],
            actual_um: 100,
            minimum_um: 127,
        };
        let override_rule = SeverityOverride {
            code: "trace_width".into(),
            items: vec!["track/T1".into()],
            severity: Severity::Info,
            reason: "synthetic profile fixture".into(),
        };
        let classified = classify_issue(&issue, Severity::Error, Some(&override_rule)).unwrap();
        assert_eq!(classified.severity, Severity::Info);
        assert_eq!(classified.issue.actual_um, 100);
        assert_eq!(classified.issue.minimum_um, 127);
        let mut stale = override_rule;
        stale.items = vec!["track/T2".into()];
        assert!(classify_issue(&issue, Severity::Error, Some(&stale)).is_err());
    }

    #[test]
    fn local_copper_edge_rule_measures_its_named_outline_segment() {
        let mut board = Board::default();
        board.tracks.insert(
            "local".into(),
            Track {
                taper_end_width_um: None,
                a: [1000, 1000],
                b: [4000, 1000],
                arc: None,
                layer: TrackLayer::Outer { side: Side::Top },
                width: 200,
                net: "N".into(),
            },
        );
        let rule = LocalEdgeRequirement {
            region_id: "connector-cutout".into(),
            boundary_um: [[0, 0], [5000, 0]],
            minimum_um: 1200,
        };
        let issue = evaluate_local_copper_edge(&board, "track/local", &rule)
            .unwrap()
            .unwrap();
        assert_eq!(issue.items, ["track/local", "edge/connector-cutout"]);
        assert_eq!(issue.actual_um, 900);
    }

    #[test]
    fn mask_opening_classification_uses_resolved_pad_connectivity() {
        assert_eq!(
            classify_mask_openings(true, true),
            MaskOpeningRelationship::SharedConnectedPads
        );
        assert_eq!(
            classify_mask_openings(true, false),
            MaskOpeningRelationship::AccidentalMerge
        );
        assert_eq!(
            classify_mask_openings(false, false),
            MaskOpeningRelationship::Separate
        );
    }

    #[test]
    fn mask_corner_detail_uses_the_resolved_contour_edges() {
        let contour = [[0, 0], [1000, 0], [1000, 1000], [950, 950], [0, 1000]];
        assert_eq!(shortest_contour_edge_um(&contour), Some(71));
    }

    #[test]
    fn test_point_access_distinguishes_cover_from_probe_obstruction() {
        assert_eq!(
            classify_test_point_access(false, true),
            TestPointAccess::Covered
        );
        assert_eq!(
            classify_test_point_access(true, false),
            TestPointAccess::BlockedApproach
        );
        assert_eq!(
            classify_test_point_access(true, true),
            TestPointAccess::Accessible
        );
    }

    #[test]
    fn opposite_side_stencil_overlap_uses_face_specific_body_bounds() {
        let paste = Rect {
            min: [100, 100],
            max: [200, 200],
        };
        assert!(rects_overlap(
            paste,
            Rect {
                min: [150, 150],
                max: [300, 300]
            }
        ));
        assert!(!rects_overlap(
            paste,
            Rect {
                min: [201, 201],
                max: [300, 300]
            }
        ));
    }

    #[test]
    fn assembly_marking_policy_distinguishes_hidden_orientation_marks() {
        assert_eq!(
            classify_assembly_marking(true, true, true),
            AssemblyMarkingVisibility::HiddenOrientationMark
        );
        assert_eq!(
            classify_assembly_marking(true, false, true),
            AssemblyMarkingVisibility::AllowedUnderBody
        );
        assert_eq!(
            classify_assembly_marking(true, false, false),
            AssemblyMarkingVisibility::DisallowedUnderBody
        );
    }

    #[test]
    fn legend_readability_finding_keeps_source_id_side_and_output_points() {
        let mut board = Board::default();
        board.silk.insert(
            "legend-a".into(),
            crate::model::SilkLine {
                a: [1000, 2000],
                b: [3000, 2000],
                width: 80,
                side: Side::Top,
            },
        );
        let findings = legend_stroke_findings(&board, 100).unwrap();
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].source_id, "silk/legend-a/stroke/0");
        assert_eq!(findings[0].side, Side::Top);
        assert_eq!(
            findings[0].witnesses_um,
            [[1000, 2000], [3000, 2000], [1000, 2000], [3000, 2000]]
        );
    }

    #[test]
    fn review_disposition_persists_status_and_selected_revision_by_identity() {
        let mut board = Board::default();
        crate::model::edit(
            &mut board,
            crate::model::Edit::DfmDisposition {
                disposition: ReviewDisposition {
                    code: "trace_width".into(),
                    items: vec!["track/T1".into()],
                    status: DispositionStatus::Acknowledged,
                    selected_revision: 4,
                    reviewer_note: "known prototype exception".into(),
                    profile_fingerprint: String::new(),
                },
            },
            crate::parts::get,
        )
        .unwrap();
        let copy: Board = serde_json::from_value(serde_json::to_value(&board).unwrap()).unwrap();
        let stored = &copy.dfm_dispositions["trace_width:track/T1"];
        assert_eq!(stored.status, DispositionStatus::Acknowledged);
        assert_eq!(stored.selected_revision, 4);
        assert_eq!(stored.reviewer_note, "known prototype exception");
        assert!(stale_dispositions(&copy).unwrap().is_empty());
        let mut changed = copy;
        changed.dfm_preset = Preset::JlcpcbStandard;
        assert_eq!(
            stale_dispositions(&changed).unwrap(),
            ["trace_width:track/T1"]
        );
    }

    #[test]
    fn disposition_report_preserves_note_and_marks_changed_profile() {
        let mut board = Board::default();
        crate::model::edit(
            &mut board,
            crate::model::Edit::DfmDisposition {
                disposition: ReviewDisposition {
                    code: "trace_width".into(),
                    items: vec!["track/T1".into()],
                    status: DispositionStatus::Acknowledged,
                    selected_revision: 2,
                    reviewer_note: "approved sample exception".into(),
                    profile_fingerprint: String::new(),
                },
            },
            crate::parts::get,
        )
        .unwrap();
        board.dfm_preset = Preset::JlcpcbStandard;
        let report = disposition_report(&board, board.dfm_preset).unwrap();
        assert_eq!(report.len(), 1);
        assert_eq!(
            report[0].disposition.reviewer_note,
            "approved sample exception"
        );
        assert!(report[0].profile_stale);
        assert_eq!(report[0].identity, "trace_width:track/T1");
    }

    #[test]
    fn inspection_overlay_labels_the_exact_measurement_witness() {
        let issue = MeasuredIssue {
            finding: Issue {
                code: "edge_clearance",
                items: vec!["track/T1".into()],
                actual_um: 420,
                minimum_um: 500,
            },
            witnesses: vec![GeometricWitness {
                item: "track/T1".into(),
                from_um: [100, 200],
                to_um: [520, 200],
            }],
        };
        let svg = measured_issue_overlay_svg(&[issue]).unwrap();
        let parsed = roxmltree::Document::parse(&svg).unwrap();
        let group = parsed
            .descendants()
            .find(|node| node.has_tag_name("g"))
            .unwrap();
        assert_eq!(group.attribute("data-item"), Some("track/T1"));
        assert!(svg.contains("420 um (minimum 500 um)"));
    }

    #[test]
    fn dfm_report_exposes_common_disposition_filter_facets() {
        let mut board = Board::default();
        crate::model::edit(
            &mut board,
            crate::model::Edit::DfmDisposition {
                disposition: ReviewDisposition {
                    code: "trace_width".into(),
                    items: vec!["track/T1".into()],
                    status: DispositionStatus::Deferred,
                    selected_revision: 3,
                    reviewer_note: "awaiting supplier feedback".into(),
                    profile_fingerprint: String::new(),
                },
            },
            crate::parts::get,
        )
        .unwrap();
        let report = board.dfm_preset.report(3, &board);
        assert_eq!(report["disposition_filters"]["rules"][0], "trace_width");
        assert_eq!(
            report["disposition_filters"]["review_states"][0],
            "deferred"
        );
        assert_eq!(
            report["dispositions"][0]["disposition"]["reviewer_note"],
            "awaiting supplier feedback"
        );
    }

    #[test]
    fn two_sided_fixture_disposes_only_the_approved_finding() {
        let mut board = Board::default();
        for (id, side) in [("top", Side::Top), ("bottom", Side::Bottom)] {
            board.tracks.insert(
                id.into(),
                Track {
                    a: [0, 0],
                    b: [10_000, 0],
                    arc: None,
                    taper_end_width_um: None,
                    layer: TrackLayer::Outer { side },
                    width: 100,
                    net: id.into(),
                },
            );
        }
        let identity = "trace_width:track/top";
        crate::model::edit(
            &mut board,
            crate::model::Edit::DfmDisposition {
                disposition: ReviewDisposition {
                    code: "trace_width".into(),
                    items: vec!["track/top".into()],
                    status: DispositionStatus::Acknowledged,
                    selected_revision: 5,
                    reviewer_note: "top-side exception reviewed".into(),
                    profile_fingerprint: String::new(),
                },
            },
            crate::parts::get,
        )
        .unwrap();
        let findings = evaluate(&board, board.dfm_preset);
        let preview =
            preview_disposition_scope(&findings, &board.dfm_dispositions[identity]).unwrap();
        assert_eq!(preview.matched_findings, [identity]);
        assert!(
            preview
                .unaffected_findings
                .iter()
                .any(|item| item == "trace_width:track/bottom")
        );
    }

    #[test]
    fn disposition_identity_survives_project_location_changes() {
        let mut board = Board::default();
        let disposition = ReviewDisposition {
            code: "trace_width".into(),
            items: vec!["track/T1".into()],
            status: DispositionStatus::Resolved,
            selected_revision: 8,
            reviewer_note: "trace widened and rechecked".into(),
            profile_fingerprint: String::new(),
        };
        let identity = disposition.identity();
        crate::model::edit(
            &mut board,
            crate::model::Edit::DfmDisposition { disposition },
            crate::parts::get,
        )
        .unwrap();
        let package_bytes = serde_json::to_vec(&board).unwrap();
        let relocated_project: Board = serde_json::from_slice(&package_bytes).unwrap();
        assert_eq!(
            relocated_project.dfm_dispositions.keys().next().unwrap(),
            &identity
        );
        assert_eq!(
            relocated_project.dfm_dispositions[&identity].items,
            ["track/T1"]
        );
    }
}
