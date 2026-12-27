use crate::model::{ANNULUS, Board, CLEARANCE, MIN_DRILL, Result, TRACK, VIA, id, size};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Digest;
use std::collections::BTreeMap;
use std::path::Path;

pub(crate) mod dependencies;
pub(crate) mod gate;
pub(crate) mod waivers;

pub const DEFAULT: &str = "default";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RuleRegion {
    pub polygon: Vec<crate::model::Point>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub layers: std::collections::BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net_class: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum_via_diameter_um: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum_via_drill_um: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum_trace_width_um: Option<i32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub forbid_via_capture: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adjacent_vias_only: bool,
    #[serde(default)]
    pub precedence: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearance_authored_mm: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearance_um: Option<i32>,
}

impl RuleRegion {
    pub(crate) fn validate(&self) -> Result<()> {
        let mut closed = self.polygon.clone();
        if closed.first() != closed.last()
            && let Some(first) = closed.first().copied()
        {
            closed.push(first);
        }
        let validated = crate::profile::validate(closed)?;
        if validated != self.polygon {
            return Err("rule region polygon must use canonical non-repeated vertices".into());
        }
        for layer in &self.layers {
            id(layer)?;
        }
        if let Some(class) = &self.net_class {
            id(class)?;
        }
        if self.minimum_via_drill_um.is_some_and(|drill| {
            self.minimum_via_diameter_um
                .is_none_or(|diameter| drill >= diameter)
        }) {
            return Err("regional via drill minimum must be below its diameter minimum".into());
        }
        if self
            .minimum_trace_width_um
            .is_some_and(|width| width < TRACK)
        {
            return Err("regional trace width minimum is below the supported track width".into());
        }
        if let Some(authored) = &self.clearance_authored_mm {
            let mm = authored
                .parse::<f64>()
                .map_err(|_| "invalid authored regional clearance")?;
            if self.clearance_um != Some(quantized_regional_clearance(mm)?) {
                return Err(
                    "authored regional clearance does not match the stored integer value".into(),
                );
            }
        }
        if let Some(net) = &self.net {
            id(net)?;
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionEdit {
    id: String,
    polygon: Vec<[f64; 2]>,
    #[serde(default)]
    layers: std::collections::BTreeSet<String>,
    net_class: Option<String>,
    net: Option<String>,
    minimum_via_diameter_mm: Option<f64>,
    minimum_via_drill_mm: Option<f64>,
    minimum_trace_width_mm: Option<f64>,
    #[serde(default)]
    forbid_via_capture: bool,
    #[serde(default)]
    adjacent_vias_only: bool,
    #[serde(default)]
    precedence: i32,
    clearance_mm: Option<f64>,
}

fn quantized_regional_clearance(mm: f64) -> Result<i32> {
    let scaled = mm * 1000.0;
    if !scaled.is_finite() || scaled.abs() > f64::from(crate::model::LIMIT) {
        return Err("regional clearance is outside the native geometry range".into());
    }
    let rounded = scaled.round();
    if rounded < 1.0 {
        return Err("regional clearance must be positive after quantization".into());
    }
    Ok(rounded as i32)
}

impl RegionEdit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let polygon = self
            .polygon
            .into_iter()
            .map(crate::model::point)
            .collect::<Result<Vec<_>>>()?;
        let clearance_um = self
            .clearance_mm
            .map(quantized_regional_clearance)
            .transpose()?;
        let clearance_authored_mm = self
            .clearance_mm
            .zip(clearance_um)
            .filter(|(mm, um)| (*mm * 1000.0 - f64::from(*um)).abs() > 1e-9)
            .map(|(mm, _)| mm.to_string());
        let region = RuleRegion {
            polygon,
            layers: self.layers,
            net_class: self.net_class,
            net: self.net,
            minimum_via_diameter_um: self.minimum_via_diameter_mm.map(size).transpose()?,
            minimum_via_drill_um: self.minimum_via_drill_mm.map(size).transpose()?,
            minimum_trace_width_um: self.minimum_trace_width_mm.map(size).transpose()?,
            adjacent_vias_only: self.adjacent_vias_only,
            forbid_via_capture: self.forbid_via_capture,
            precedence: self.precedence,
            clearance_um,
            clearance_authored_mm,
        };
        region.validate()?;
        if region.minimum_via_drill_um.is_some_and(|drill| {
            region
                .minimum_via_diameter_um
                .is_none_or(|diameter| drill >= diameter)
        }) {
            return Err("regional via drill minimum must be below its diameter minimum".into());
        }
        if region
            .minimum_trace_width_um
            .is_some_and(|width| width < TRACK)
        {
            return Err("regional trace width minimum is below the supported track width".into());
        }
        if region.layers.iter().any(|layer| {
            layer != "top" && layer != "bottom" && !board.inner_copper_layers.contains(layer)
        }) {
            return Err("rule region names an unknown copper layer".into());
        }
        if region
            .net_class
            .as_ref()
            .is_some_and(|class| class != DEFAULT && !board.net_classes.contains_key(class))
        {
            return Err("rule region names an unknown net class".into());
        }
        board.rule_regions.insert(self.id, region);
        Ok(())
    }
}

pub(crate) fn route_trace_width(board: &Board, net: &str) -> i32 {
    let rules = board.net_rules(net);
    let width = rules.trace_profile.map_or(rules.trace_width, |profile| {
        rules.trace_width.max(profile.trace_width_um)
    });
    let class = board.class_name(net);
    board
        .rule_regions
        .values()
        .filter(|region| {
            region.minimum_trace_width_um.is_some()
                && region
                    .net_class
                    .as_deref()
                    .is_none_or(|required| required == class)
                && region.net.as_deref().is_none_or(|required| required == net)
        })
        .filter_map(|region| region.minimum_trace_width_um)
        .fold(width, i32::max)
}

pub(crate) fn route_trace_width_on_layer(
    board: &Board,
    net: &str,
    layer: crate::geometry::CopperLayer,
) -> i32 {
    let rules = board.net_rules(net);
    let mut width = rules.trace_width;
    if let Some(profile) = rules.trace_profile
        && profile.layer == layer
        && trace_profile_allows(profile, layer, board.inner_copper_layers.len())
    {
        width = width.max(profile.trace_width_um);
    }
    let layer_name = match layer {
        crate::geometry::CopperLayer::Top => "top",
        crate::geometry::CopperLayer::Bottom => "bottom",
        crate::geometry::CopperLayer::Inner(index) => board.inner_copper_layers[index].as_str(),
    };
    let class = board.class_name(net);
    board
        .rule_regions
        .values()
        .filter(|region| {
            region.minimum_trace_width_um.is_some()
                && (region.layers.is_empty() || region.layers.contains(layer_name))
                && region
                    .net_class
                    .as_deref()
                    .is_none_or(|required| required == class)
                && region.net.as_deref().is_none_or(|required| required == net)
        })
        .filter_map(|region| region.minimum_trace_width_um)
        .fold(width, i32::max)
}

pub(crate) fn trace_profile_measurements(board: &Board) -> Value {
    let measurements: Vec<_> = board
        .tracks
        .iter()
        .filter_map(|(id, track)| {
            let profile = board.net_rules(&track.net).trace_profile?;
            let layer = match &track.layer {
                crate::model::TrackLayer::Outer { side: crate::model::Side::Top } => {
                    crate::geometry::CopperLayer::Top
                }
                crate::model::TrackLayer::Outer { side: crate::model::Side::Bottom } => {
                    crate::geometry::CopperLayer::Bottom
                }
                crate::model::TrackLayer::Inner { layer } => {
                    crate::geometry::CopperLayer::Inner(
                        board.inner_copper_layers.iter().position(|name| name == layer)?,
                    )
                }
            };
            if layer != profile.layer {
                return None;
            }
            let endpoint_widths = [track.width, track.taper_end_width_um.unwrap_or(track.width)];
            let within_tolerance = endpoint_widths.iter().all(|width| {
                (*width - profile.trace_width_um).abs() <= profile.tolerance_um
            });
            Some(json!({
                "track_id":id,
                "net":track.net,
                "class":board.class_name(&track.net),
                "profile_revision":profile.revision,
                "layer":match layer { crate::geometry::CopperLayer::Top => "top", crate::geometry::CopperLayer::Bottom => "bottom", crate::geometry::CopperLayer::Inner(index) => board.inner_copper_layers[index].as_str() },
                "from_um":track.a,
                "mid_um":track.arc.as_ref().map(|arc| arc.mid),
                "to_um":track.b,
                "target_width_um":profile.trace_width_um,
                "tolerance_um":profile.tolerance_um,
                "endpoint_widths_um":endpoint_widths,
                "within_tolerance":within_tolerance,
            }))
        })
        .collect();
    json!(measurements)
}

fn trace_profile_exceptions(board: &Board, revision: u64) -> Vec<Value> {
    board.trace_profile_escapes.iter().map(|(id, escape)| {
        let track = board.tracks.get(&escape.track_id);
        let fingerprint = track.and_then(|track| serde_json::to_vec(track).ok())
            .map(|bytes| format!("{:x}", sha2::Sha256::digest(bytes)));
        let expired = escape.expires_revision.is_some_and(|expiry| revision > expiry);
        let geometry_matches = fingerprint.as_deref() == Some(escape.track_fingerprint.as_str());
        let profile = track.and_then(|track| board.net_rules(&track.net).trace_profile);
        let expiration_reason = if track.is_none() { Some("referenced_track_removed") }
            else if expired { Some("expiry_revision_reached") }
            else if !geometry_matches { Some("referenced_trace_changed") }
            else { None };
        json!({"id":id,"track_id":escape.track_id,"reason":escape.reason,
            "source_revision":escape.source_revision,"expires_revision":escape.expires_revision,
            "measured_interval_um":track.map(|track| json!([track.a,track.b])),
            "actual_width_um":track.map(|track| [track.width,track.taper_end_width_um.unwrap_or(track.width)]),
            "target_width_um":profile.map(|profile| profile.trace_width_um),
            "tolerance_um":profile.map(|profile| profile.tolerance_um),
            "status":if expiration_reason.is_some() {"expired"} else {"active"},
            "expiration_reason":expiration_reason})
    }).collect()
}

pub(crate) fn validate_regional_clearances(
    board: &Board,
    previous: Option<&std::collections::BTreeMap<String, crate::model::Track>>,
) -> Result<()> {
    if let Some(violation) = regional_clearance_violations(board)
        .into_iter()
        .find(|violation| {
            previous.is_none_or(|old| {
                old.get(violation["track"].as_str().unwrap_or_default())
                    .is_some_and(|track| {
                        board
                            .tracks
                            .get(violation["track"].as_str().unwrap_or_default())
                            != Some(track)
                    })
            })
        })
    {
        return Err(format!(
            "track {} violates regional clearance to {} in region {}",
            violation["track"], violation["other"], violation["source_region"]
        )
        .into());
    }
    Ok(())
}

fn regional_clearance_violations(board: &Board) -> Vec<Value> {
    if board
        .rule_regions
        .values()
        .all(|region| region.clearance_um.is_none())
    {
        return Vec::new();
    }
    let items = crate::geometry::items(board);
    let mut violations = Vec::new();
    for (track_id, track) in &board.tracks {
        let key = format!("track/{track_id}");
        let Some(subject) = items.iter().find(|item| item.id == key) else {
            continue;
        };
        let layer = track.layer.conductor_name();
        let class = board.class_name(&track.net);
        for interval in trace_intervals(board, track).expect("validated trace geometry") {
            let regional = regional_clearance(
                board,
                interval.midpoint,
                Some(layer),
                Some(class),
                Some(&track.net),
            );
            let Some(required) = regional.clearance_um else {
                continue;
            };
            let fragments = track_clearance_fragments(track, &interval, &subject.copper);
            for other in &items {
                if other.id == key
                    || subject.net.is_some() && subject.net == other.net
                    || subject.net_identity.is_some() && subject.net_identity == other.net_identity
                    || !subject.copper.layers_overlap(&other.copper)
                {
                    continue;
                }
                let gap = fragments
                    .iter()
                    .filter(|piece| piece.near(&other.copper, f64::from(required)))
                    .map(|piece| piece.gap(&other.copper))
                    .reduce(f64::min);
                if let Some(gap) = gap.filter(|gap| gap + 1e-7 < f64::from(required)) {
                    let rule = regional
                        .selected_region
                        .as_ref()
                        .map(|id| &board.rule_regions[id]);
                    violations.push(json!({"track":track_id,"other":other.id,
                        "provenance":{"units":"um","layer":layer,"class":class,"net":track.net,
                            "selection":regional.source,"precedence":rule.map(|region| region.precedence),
                            "region":regional.selected_region,"net_selector":rule.and_then(|region| region.net.as_deref())},
                        "rule_id":regional.selected_region,"source_region":regional.selected_region,
                        "overridden_rules":if board.net_clearance_overrides.contains_key(&track.net) {
                            vec!["net.override_clearance"]
                        } else if class == DEFAULT {
                            vec!["board.default_clearance"]
                        } else { vec!["net_class.clearance"] },
                        "at_um":interval.midpoint,"fragment_um":[interval.from,interval.to],
                        "effective_clearance_um":required,"actual_gap_um":gap.round() as i32}));
                }
            }
        }
    }
    violations.sort_by_key(|value| {
        (
            value["track"].to_string(),
            value["other"].to_string(),
            value["fragment_um"].to_string(),
        )
    });
    violations.dedup();
    violations
}

fn track_clearance_fragments(
    track: &crate::model::Track,
    interval: &TraceInterval,
    source: &crate::geometry::Copper,
) -> Vec<crate::geometry::Copper> {
    let mut fragment = source.clone();
    fragment.a = interval.from;
    fragment.b = interval.to;
    if let Some(final_width) = track.taper_end_width_um {
        let width_at = |fraction: f64| {
            (f64::from(track.width) + fraction * f64::from(final_width - track.width)).round()
                as i32
        };
        let mut taper = track.clone();
        taper.a = interval.from;
        taper.b = interval.to;
        taper.width = width_at(interval.start);
        taper.taper_end_width_um = Some(width_at(interval.end));
        fragment.land = taper.taper_land().ok().flatten();
        if fragment.land.is_none() {
            fragment.radius = f64::from(taper.width.max(width_at(interval.end))) / 2.0;
        }
        return vec![fragment];
    }
    if track.arc.is_some() {
        let chords = crate::profile::tessellate_arc(interval.from, interval.midpoint, interval.to)
            .unwrap_or_else(|_| vec![interval.from, interval.to]);
        return chords
            .windows(2)
            .map(|pair| crate::geometry::Copper {
                a: pair[0],
                b: pair[1],
                ..fragment.clone()
            })
            .collect();
    }
    vec![fragment]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RegionalClearance {
    pub selected_region: Option<String>,
    pub clearance_um: Option<i32>,
    pub source: String,
    pub tied_regions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RegionalViaConstraint {
    pub via_id: String,
    pub span_layers: Vec<String>,
    pub selected_region: Option<String>,
    pub minimum_diameter_um: Option<i32>,
    pub minimum_drill_um: Option<i32>,
    pub diameter_ok: bool,
    pub drill_ok: bool,
    pub tied_regions: Vec<String>,
    pub capture_ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub span_policy: Option<RegionalSpanReview>,
    pub capture_region: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RegionalSpanReview {
    pub actual_steps: usize,
    pub maximum_steps: usize,
    pub region_ids: Vec<String>,
    pub passed: bool,
}

pub(crate) fn region_intersects_via_capture(region: &RuleRegion, via: &crate::model::Via) -> bool {
    let center = [f64::from(via.at[0]), f64::from(via.at[1])];
    let radius = f64::from(via.diameter) / 2.0;
    if crate::profile::contains(&region.polygon, via.at) {
        return true;
    }
    (0..region.polygon.len()).any(|index| {
        let a = region.polygon[index];
        let b = region.polygon[(index + 1) % region.polygon.len()];
        let start = [f64::from(a[0]), f64::from(a[1])];
        let delta = [f64::from(b[0] - a[0]), f64::from(b[1] - a[1])];
        let length_squared = delta[0] * delta[0] + delta[1] * delta[1];
        let t = if length_squared == 0.0 {
            0.0
        } else {
            (((center[0] - start[0]) * delta[0] + (center[1] - start[1]) * delta[1])
                / length_squared)
                .clamp(0.0, 1.0)
        };
        let closest = [start[0] + t * delta[0], start[1] + t * delta[1]];
        (center[0] - closest[0]).hypot(center[1] - closest[1]) <= radius
    })
}

pub(crate) fn validate_via_capture_regions(board: &Board) -> Result<()> {
    let stack = std::iter::once("top")
        .chain(board.inner_copper_layers.iter().map(String::as_str))
        .chain(std::iter::once("bottom"))
        .collect::<Vec<_>>();
    for (via_id, via) in &board.vias {
        let (first, last) = via
            .span
            .as_ref()
            .map(|span| span.indices(&board.inner_copper_layers))
            .transpose()?
            .unwrap_or((0, stack.len() - 1));
        if let Some((region_id, _)) = board.rule_regions.iter().find(|(_, region)| {
            region.forbid_via_capture
                && (region.layers.is_empty()
                    || stack[first..=last]
                        .iter()
                        .any(|layer| region.layers.contains(*layer)))
                && region_intersects_via_capture(region, via)
        }) {
            return Err(format!(
                "via {via_id} capture land intersects restricted region {region_id}"
            )
            .into());
        }
    }
    Ok(())
}

#[derive(Debug, Serialize)]
pub(crate) struct AdjacentViaPolicy {
    pub(crate) steps: usize,
    pub(crate) regions: Vec<String>,
}

pub(crate) fn adjacent_via_policy(
    board: &Board,
    via: &crate::model::Via,
) -> Result<AdjacentViaPolicy> {
    let layers = board.copper_layer_names().collect::<Vec<_>>();
    let (first, last) = via
        .span
        .as_ref()
        .map(|span| span.indices(&board.inner_copper_layers))
        .transpose()?
        .unwrap_or((0, layers.len() - 1));
    let class = board.class_name(&via.net);
    let regions = board
        .rule_regions
        .iter()
        .filter(|(_, region)| {
            region.adjacent_vias_only
                && region.net.as_deref().is_none_or(|net| net == via.net)
                && region.net_class.as_deref().is_none_or(|name| name == class)
                && (region.layers.is_empty()
                    || layers[first..=last]
                        .iter()
                        .any(|layer| region.layers.contains(*layer)))
                && crate::profile::contains(&region.polygon, via.at)
        })
        .map(|(id, _)| id.clone())
        .collect();
    Ok(AdjacentViaPolicy {
        steps: last - first,
        regions,
    })
}

pub fn regional_via_constraint(board: &Board, id: &str) -> Result<RegionalViaConstraint> {
    let via = board
        .vias
        .get(id)
        .ok_or_else(|| format!("unknown via {id}"))?;
    let stack = std::iter::once("top")
        .chain(board.inner_copper_layers.iter().map(String::as_str))
        .chain(std::iter::once("bottom"))
        .collect::<Vec<_>>();
    let (first, last) = via
        .span
        .as_ref()
        .map(|span| span.indices(&board.inner_copper_layers))
        .transpose()?
        .unwrap_or((0, stack.len() - 1));
    let span_layers: Vec<_> = stack[first..=last]
        .iter()
        .map(|layer| (*layer).to_owned())
        .collect();
    let mut matches: Vec<_> = board
        .rule_regions
        .iter()
        .filter(|(_, region)| {
            (region.minimum_via_diameter_um.is_some() || region.minimum_via_drill_um.is_some())
                && (region.layers.is_empty()
                    || span_layers
                        .iter()
                        .any(|layer| region.layers.contains(layer)))
                && crate::profile::contains(&region.polygon, via.at)
        })
        .collect();
    let precedence = matches.iter().map(|(_, region)| region.precedence).max();
    if let Some(precedence) = precedence {
        matches.retain(|(_, region)| region.precedence == precedence);
    }
    let tied_regions = if matches.len() > 1 {
        matches.iter().map(|(name, _)| (*name).clone()).collect()
    } else {
        Vec::new()
    };
    let selected = (matches.len() == 1).then(|| matches[0]);
    let (selected_region, minimum_diameter_um, minimum_drill_um) =
        selected.map_or((None, None, None), |(name, region)| {
            (
                Some(name.clone()),
                region.minimum_via_diameter_um,
                region.minimum_via_drill_um,
            )
        });
    let mut capture_regions: Vec<_> = board
        .rule_regions
        .iter()
        .filter(|(_, region)| {
            region.forbid_via_capture
                && (region.layers.is_empty()
                    || span_layers
                        .iter()
                        .any(|layer| region.layers.contains(layer)))
                && region_intersects_via_capture(region, via)
        })
        .collect();
    let capture_precedence = capture_regions
        .iter()
        .map(|(_, region)| region.precedence)
        .max();
    if let Some(precedence) = capture_precedence {
        capture_regions.retain(|(_, region)| region.precedence == precedence);
    }
    let capture_region = (capture_regions.len() == 1).then(|| capture_regions[0].0.clone());
    let policy = adjacent_via_policy(board, via)?;
    let span_policy = (!policy.regions.is_empty()).then_some(RegionalSpanReview {
        actual_steps: policy.steps,
        maximum_steps: 1,
        region_ids: policy.regions,
        passed: policy.steps <= 1,
    });
    Ok(RegionalViaConstraint {
        span_policy,
        via_id: id.into(),
        span_layers,
        selected_region,
        minimum_diameter_um,
        minimum_drill_um,
        diameter_ok: minimum_diameter_um.is_none_or(|minimum| via.diameter >= minimum),
        drill_ok: minimum_drill_um.is_none_or(|minimum| via.drill >= minimum),
        tied_regions,
        capture_ok: capture_regions.is_empty(),
        capture_region,
    })
}

pub fn regional_clearance(
    board: &Board,
    point: crate::model::Point,
    layer: Option<&str>,
    class: Option<&str>,
    net: Option<&str>,
) -> RegionalClearance {
    let mut matches: Vec<_> = board
        .rule_regions
        .iter()
        .filter(|(_, region)| {
            region.clearance_um.is_some()
                && (region.layers.is_empty()
                    || layer.is_some_and(|layer| region.layers.contains(layer)))
                && region
                    .net_class
                    .as_deref()
                    .is_none_or(|required| Some(required) == class)
                && region
                    .net
                    .as_deref()
                    .is_none_or(|required| Some(required) == net)
                && crate::profile::contains(&region.polygon, point)
        })
        .collect();
    let Some(precedence) = matches.iter().map(|(_, region)| region.precedence).max() else {
        return RegionalClearance {
            selected_region: None,
            clearance_um: None,
            source: if class
                .is_some_and(|class| class != DEFAULT && board.net_classes.contains_key(class))
            {
                "net_class".into()
            } else {
                "board_default".into()
            },
            tied_regions: Vec::new(),
        };
    };
    matches.retain(|(_, region)| region.precedence == precedence);
    if matches.len() != 1 {
        return RegionalClearance {
            selected_region: None,
            clearance_um: None,
            source: "tied_precedence".into(),
            tied_regions: matches.into_iter().map(|(name, _)| name.clone()).collect(),
        };
    }
    let (name, region) = matches[0];
    RegionalClearance {
        selected_region: Some(name.clone()),
        clearance_um: region.clearance_um,
        source: if region.net.is_some() {
            "net_override".into()
        } else if region.net_class.is_some() {
            "net_class_region".into()
        } else if !region.layers.is_empty() {
            "layer_region".into()
        } else {
            "region".into()
        },
        tied_regions: Vec::new(),
    }
}

struct TraceInterval {
    start: f64,
    end: f64,
    from: crate::model::Point,
    to: crate::model::Point,
    midpoint: crate::model::Point,
}

fn trace_intervals(board: &Board, track: &crate::model::Track) -> Result<Vec<TraceInterval>> {
    let a = track.a;
    let b = track.b;
    let delta = [f64::from(b[0] - a[0]), f64::from(b[1] - a[1])];
    let arc = track
        .arc
        .as_ref()
        .map(|arc| crate::profile::circular_arc(a, arc.mid, b))
        .transpose()?;
    let cross = |first: [f64; 2], second: [f64; 2]| first[0] * second[1] - first[1] * second[0];
    let mut cuts = vec![0.0, 1.0];
    for region in board.rule_regions.values() {
        for index in 0..region.polygon.len() {
            let start = region.polygon[index];
            let end = region.polygon[(index + 1) % region.polygon.len()];
            let start = [f64::from(start[0]), f64::from(start[1])];
            let edge = [
                f64::from(end[0] - region.polygon[index][0]),
                f64::from(end[1] - region.polygon[index][1]),
            ];
            if let Some(arc) = &arc {
                let center = arc.center();
                let relative = [start[0] - center[0], start[1] - center[1]];
                let aa = edge[0] * edge[0] + edge[1] * edge[1];
                if aa == 0.0 {
                    continue;
                }
                let bb = 2.0 * (relative[0] * edge[0] + relative[1] * edge[1]);
                let cc =
                    relative[0] * relative[0] + relative[1] * relative[1] - arc.radius * arc.radius;
                let discriminant = bb * bb - 4.0 * aa * cc;
                if discriminant < 0.0 {
                    continue;
                }
                let root = discriminant.sqrt();
                for u in [(-bb - root) / (2.0 * aa), (-bb + root) / (2.0 * aa)] {
                    if (0.0..=1.0).contains(&u) {
                        let crossing = [start[0] + edge[0] * u, start[1] + edge[1] * u];
                        if let Ok((_, fraction)) = arc.project(crossing) {
                            cuts.push(fraction);
                        }
                    }
                }
            } else {
                let offset = [start[0] - f64::from(a[0]), start[1] - f64::from(a[1])];
                let denominator = cross(delta, edge);
                if denominator.abs() < f64::EPSILON {
                    continue;
                }
                let t = cross(offset, edge) / denominator;
                let u = cross(offset, delta) / denominator;
                if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
                    cuts.push(t);
                }
            }
        }
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|left, right| (*left - *right).abs() < 1e-10);
    let point = |t: f64| {
        arc.as_ref().map_or_else(
            || {
                [
                    (f64::from(a[0]) + delta[0] * t).round() as i32,
                    (f64::from(a[1]) + delta[1] * t).round() as i32,
                ]
            },
            |arc| arc.sample(t).map(|value| value.round() as i32),
        )
    };
    Ok(cuts
        .windows(2)
        .filter(|pair| pair[1] - pair[0] > 1e-10)
        .filter_map(|pair| {
            let (start, end) = (pair[0], pair[1]);
            let (from, to) = (point(start), point(end));
            (from != to).then(|| TraceInterval {
                start,
                end,
                from,
                to,
                midpoint: point((start + end) / 2.0),
            })
        })
        .collect())
}

fn trace_regional_segments(board: &Board, id: &str) -> Result<Value> {
    let track = board
        .tracks
        .get(id)
        .ok_or_else(|| format!("unknown track {id}"))?;
    let layer = track.layer.conductor_name();
    let class = board.class_name(&track.net);
    let segments: Vec<_> = trace_intervals(board,track)?.into_iter().map(|interval| {
            let midpoint = interval.midpoint;
            let rule =
                regional_clearance(board, midpoint, Some(layer), Some(class), Some(&track.net));
            let minimum_trace_width_um = rule
                .selected_region
                .as_ref()
                .and_then(|name| board.rule_regions.get(name))
                .and_then(|region| region.minimum_trace_width_um);
            let profile = board.net_rules(&track.net).trace_profile.filter(|profile| {
                let track_layer = match &track.layer {
                    crate::model::TrackLayer::Outer {
                        side: crate::model::Side::Top,
                    } => Some(crate::geometry::CopperLayer::Top),
                    crate::model::TrackLayer::Outer {
                        side: crate::model::Side::Bottom,
                    } => Some(crate::geometry::CopperLayer::Bottom),
                    crate::model::TrackLayer::Inner { layer } => board
                        .inner_copper_layers
                        .iter()
                        .position(|name| name == layer)
                        .map(crate::geometry::CopperLayer::Inner),
                };
                track_layer == Some(profile.layer)
            });
            let profile_width_within_tolerance = profile.map(|profile| {
                [track.width, track.taper_end_width_um.unwrap_or(track.width)]
                    .iter()
                    .all(|width| (*width - profile.trace_width_um).abs() <= profile.tolerance_um)
            });
            let escape_id = board.trace_profile_escapes.iter()
                .find(|(_, escape)| escape.track_id == *id)
                .map(|(escape_id, _)| escape_id.as_str());
            json!({"track_id":id,"from_um":interval.from,"to_um":interval.to,
                "actual_trace_width_um":track.width,
                "region":rule.selected_region,"clearance_um":rule.clearance_um,
                "minimum_trace_width_um":minimum_trace_width_um,"source":rule.source,
                "profile_target_width_um":profile.map(|profile| profile.trace_width_um),
                "profile_tolerance_um":profile.map(|profile| profile.tolerance_um),
                "profile_width_within_tolerance":profile_width_within_tolerance,
                "policy_sources":{
                    "profile":profile.map(|profile| json!({"kind":"net_class","class":class,
                        "revision":profile.revision,"layer":match profile.layer {
                            crate::geometry::CopperLayer::Top => "top",
                            crate::geometry::CopperLayer::Bottom => "bottom",
                            crate::geometry::CopperLayer::Inner(index) => board.inner_copper_layers[index].as_str()
                        }})),
                    "regional_minimum_width":minimum_trace_width_um.map(|_| json!({"kind":"rule_region","id":rule.selected_region})),
                    "clearance":{"kind":rule.source,"region":rule.selected_region},
                    "exception_id":escape_id
                }})
        })
        .collect();
    Ok(json!(segments))
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct NetClass {
    pub revision: u32,
    pub trace_width: i32,
    pub clearance: i32,
    pub via_land: i32,
    pub via_drill: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_impedance_mohm: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace_profile: Option<TraceProfile>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TraceProfile {
    pub revision: u32,
    pub layer: crate::geometry::CopperLayer,
    pub trace_width_um: i32,
    #[serde(default)]
    pub tolerance_um: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_return_net_fingerprint: Option<u64>,
    #[serde(default, with = "trace_profile_layers")]
    pub permissible_layers: u64,
}

mod trace_profile_layers {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Mask(u64),
        Layers(Vec<crate::geometry::CopperLayer>),
    }

    pub(super) fn serialize<S>(mask: &u64, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let layers = std::iter::once(crate::geometry::CopperLayer::Top)
            .chain((0..62).map(crate::geometry::CopperLayer::Inner))
            .chain(std::iter::once(crate::geometry::CopperLayer::Bottom))
            .enumerate()
            .filter_map(|(index, layer)| (*mask & (1u64 << index) != 0).then_some(layer))
            .collect::<Vec<_>>();
        layers.serialize(serializer)
    }

    pub(super) fn deserialize<'de, D>(deserializer: D) -> Result<u64, D::Error>
    where
        D: Deserializer<'de>,
    {
        match Stored::deserialize(deserializer)? {
            Stored::Mask(mask) => Ok(mask),
            Stored::Layers(layers) => {
                let mut mask = 0u64;
                for layer in layers {
                    let bit = match layer {
                        crate::geometry::CopperLayer::Top => 0,
                        crate::geometry::CopperLayer::Inner(index) if index < 62 => index + 1,
                        crate::geometry::CopperLayer::Bottom => 63,
                        _ => {
                            return Err(serde::de::Error::custom(
                                "trace profile layer index exceeds supported range",
                            ));
                        }
                    };
                    if mask & (1u64 << bit) != 0 {
                        return Err(serde::de::Error::custom("duplicate trace profile layer"));
                    }
                    mask |= 1u64 << bit;
                }
                Ok(mask)
            }
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraceProfileEdit {
    revision: u32,
    layer: String,
    trace_width_mm: f64,
    #[serde(default)]
    tolerance_mm: f64,
    #[serde(default)]
    permissible_layers: Vec<String>,
    expected_return_net: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TraceProfileEscape {
    pub track_id: String,
    pub reason: String,
    pub source_revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_revision: Option<u64>,
    pub track_fingerprint: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraceProfileEscapeEdit {
    id: String,
    track: String,
    reason: String,
    revision: u64,
    expires_revision: Option<u64>,
}

impl TraceProfileEscapeEdit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        if self.revision == 0
            || self
                .expires_revision
                .is_some_and(|expiry| expiry <= self.revision)
        {
            return Err("trace profile escape requires a positive source revision and a later optional expiry".into());
        }
        let reason = self.reason.trim();
        if !(3..=500).contains(&reason.len()) {
            return Err("trace profile escape reason must contain 3 to 500 bytes".into());
        }
        let track = board
            .tracks
            .get(&self.track)
            .ok_or_else(|| format!("unknown track {}", self.track))?;
        if board.net_rules(&track.net).trace_profile.is_none() {
            return Err("trace profile escape requires a net with a trace profile".into());
        }
        if board.trace_profile_escapes.contains_key(&self.id) {
            return Err(format!("duplicate trace profile escape {}", self.id).into());
        }
        let track_fingerprint = format!("{:x}", sha2::Sha256::digest(serde_json::to_vec(track)?));
        board.trace_profile_escapes.insert(
            self.id,
            TraceProfileEscape {
                track_id: self.track,
                reason: reason.to_owned(),
                source_revision: self.revision,
                expires_revision: self.expires_revision,
                track_fingerprint,
            },
        );
        Ok(())
    }
}

pub(crate) fn layer_bit(layer: crate::geometry::CopperLayer, _inner_count: usize) -> u64 {
    let index = match layer {
        crate::geometry::CopperLayer::Top => 0,
        crate::geometry::CopperLayer::Bottom => 63,
        crate::geometry::CopperLayer::Inner(index) => index + 1,
    };
    1u64 << index
}

pub(crate) fn trace_profile_allows(
    profile: TraceProfile,
    layer: crate::geometry::CopperLayer,
    inner_count: usize,
) -> bool {
    profile.permissible_layers & layer_bit(layer, inner_count) != 0
}

fn net_fingerprint(net: &str) -> u64 {
    let digest = sha2::Sha256::digest(net.as_bytes());
    u64::from_le_bytes(
        digest[..8]
            .try_into()
            .expect("SHA-256 has eight leading bytes"),
    )
}

pub(crate) fn expected_return_net(board: &Board, profile: TraceProfile) -> Option<String> {
    let fingerprint = profile.expected_return_net_fingerprint?;
    let resolved = board.resolved_net_names();
    board.nets.keys().find_map(|net| {
        let identity = resolved.get(net).map_or(net.as_str(), String::as_str);
        (net_fingerprint(identity) == fingerprint).then(|| identity.to_owned())
    })
}

pub const DEFAULT_CLASS: NetClass = NetClass {
    revision: 1,
    trace_width: TRACK,
    clearance: CLEARANCE as i32,
    via_land: MIN_DRILL + 2 * ANNULUS,
    via_drill: MIN_DRILL,
    requested_impedance_mohm: None,
    trace_profile: None,
};

fn portable_rule_table(board: &Board) -> Value {
    let mut classes = vec![(DEFAULT, DEFAULT_CLASS)];
    classes.extend(
        board
            .net_classes
            .iter()
            .map(|(name, rules)| (name.as_str(), *rules)),
    );
    let resolved: Vec<_> = board.rule_regions.iter().flat_map(|(id, region)| {
        classes.iter().filter(move |(name, _)| region.net_class.as_deref().is_none_or(|required| required == *name))
            .map(move |(name, rules)| json!({
                "id":id,"polygon_um":region.polygon,"layers":region.layers,
                "net_class":region.net_class,"net":region.net,"precedence":region.precedence,
                "class":name,"requested_impedance_mohm":rules.requested_impedance_mohm,
                "trace_profile":rules.trace_profile.map(|profile| json!({
                    "revision":profile.revision,
                    "layer":match profile.layer { crate::geometry::CopperLayer::Top => "top", crate::geometry::CopperLayer::Bottom => "bottom", crate::geometry::CopperLayer::Inner(index) => board.inner_copper_layers[index].as_str() },
                    "trace_width_um":profile.trace_width_um,
                    "tolerance_um":profile.tolerance_um,
                    "expected_return_net":expected_return_net(board,profile),
                    "permissible_layers":board.copper_layer_names().enumerate().filter_map(|(index,name)| {
                        let layer = crate::geometry::CopperLayer::at(index, board.inner_copper_layers.len() + 2);
                        trace_profile_allows(profile, layer, board.inner_copper_layers.len()).then_some(name)
                    }).collect::<Vec<_>>(),
                })),
                "effective_trace_width_um":rules.trace_width.max(region.minimum_trace_width_um.unwrap_or(0)),
                "effective_clearance_um":rules.clearance.max(region.clearance_um.unwrap_or(0)),
                "width_source":if region.minimum_trace_width_um.is_some() {"region"} else {"class"},
                "clearance_source":if region.clearance_um.is_some() {"region"} else {"class"}
            }))
    }).collect();
    json!({"schema_version":1,"coordinate_unit":"um","revision_scoped":true,
        "copper_layers":board.copper_layer_names().collect::<Vec<_>>(),"regions":resolved})
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClassEdit {
    name: String,
    revision: u32,
    trace_width: f64,
    clearance: f64,
    via_land: f64,
    via_drill: f64,
    requested_impedance_ohm: Option<f64>,
    trace_profile: Option<TraceProfileEdit>,
}

impl ClassEdit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.name)?;
        if self.name == DEFAULT
            || self.revision == 0
            || board
                .net_classes
                .get(&self.name)
                .is_some_and(|current| self.revision <= current.revision)
        {
            return Err("use a new positive revision for a named class other than default".into());
        }
        let trace_profile = self
            .trace_profile
            .map(|profile| -> Result<TraceProfile> {
                let resolve_layer = |name: &str| -> Result<crate::geometry::CopperLayer> {
                    match name {
                        "top" => Ok(crate::geometry::CopperLayer::Top),
                        "bottom" => Ok(crate::geometry::CopperLayer::Bottom),
                        name => board
                            .inner_copper_layers
                            .iter()
                            .position(|layer| layer == name)
                            .map(crate::geometry::CopperLayer::Inner)
                            .ok_or_else(|| {
                                format!("trace profile names unknown copper layer {name}").into()
                            }),
                    }
                };
                let layer = resolve_layer(&profile.layer)?;
                let permissible_layers = if profile.permissible_layers.is_empty() {
                    layer_bit(layer, board.inner_copper_layers.len())
                } else {
                    let layers = profile
                        .permissible_layers
                        .iter()
                        .map(|name| resolve_layer(name))
                        .collect::<Result<Vec<_>>>()?;
                    let mask = layers.iter().fold(0, |mask, layer| {
                        mask | layer_bit(*layer, board.inner_copper_layers.len())
                    });
                    if mask.count_ones() as usize != layers.len() {
                        return Err("trace profile permissible_layers must be unique".into());
                    }
                    mask
                };
                if permissible_layers & layer_bit(layer, board.inner_copper_layers.len()) == 0 {
                    return Err(
                        "trace profile permissible_layers must include its width layer".into(),
                    );
                }
                let trace_width_um = size(profile.trace_width_mm)?;
                let tolerance_um = if profile.tolerance_mm == 0.0 {
                    0
                } else {
                    size(profile.tolerance_mm)?
                };
                if profile.revision == 0 || trace_width_um < TRACK {
                    return Err(
                        "trace profile requires a positive revision and supported trace width"
                            .into(),
                    );
                }
                Ok(TraceProfile {
                    revision: profile.revision,
                    layer,
                    trace_width_um,
                    tolerance_um,
                    expected_return_net_fingerprint: profile
                        .expected_return_net
                        .map(|net| {
                            board.require_net(&net)?;
                            let identity =
                                board.resolved_net_names().get(&net).cloned().unwrap_or(net);
                            Ok::<_, Box<dyn std::error::Error>>(net_fingerprint(&identity))
                        })
                        .transpose()?,
                    permissible_layers,
                })
            })
            .transpose()?;
        let class = NetClass {
            revision: self.revision,
            trace_width: size(self.trace_width)?,
            clearance: size(self.clearance)?,
            via_land: size(self.via_land)?,
            via_drill: size(self.via_drill)?,
            requested_impedance_mohm: self
                .requested_impedance_ohm
                .map(|ohms| (ohms * 1000.0).round() as u32),
            trace_profile,
        };
        if self.requested_impedance_ohm.is_some_and(|ohms| {
            !ohms.is_finite()
                || !(1.0..=1000.0).contains(&ohms)
                || (ohms * 1000.0 - (ohms * 1000.0).round()).abs() > 1e-7
        }) {
            return Err(
                "requested impedance must be between 1 and 1000 ohms with milliohm precision"
                    .into(),
            );
        }
        if class.trace_width < TRACK
            || class.clearance < CLEARANCE as i32
            || class.via_drill < MIN_DRILL
            || class.via_land < class.via_drill + 2 * ANNULUS
        {
            return Err(
                "net class dimensions must meet board minima and the via annular ring".into(),
            );
        }
        board.net_classes.insert(self.name, class);
        Ok(())
    }
}

impl Board {
    pub fn class_name(&self, net: &str) -> &str {
        self.net_assignments
            .get(net)
            .map_or(DEFAULT, String::as_str)
    }

    pub fn net_rules(&self, net: &str) -> NetClass {
        if !self.schematic.has_bindings() {
            let mut rules = self
                .net_classes
                .get(self.class_name(net))
                .copied()
                .unwrap_or(DEFAULT_CLASS);
            if let Some(clearance) = self.net_clearance_overrides.get(net) {
                rules.clearance = *clearance;
            }
            if let Some(width) = self.paired_width(net) {
                rules.trace_width = rules.trace_width.max(width);
            }
            if let Some((_, clearance)) = self.paired_member_rule(net) {
                rules.clearance = rules.clearance.max(clearance);
            }
            return rules;
        }
        self.net_rules_resolved(net, &self.resolved_net_names())
    }

    pub(crate) fn net_rules_resolved(
        &self,
        net: &str,
        resolved: &BTreeMap<String, String>,
    ) -> NetClass {
        let mut rules = self
            .net_classes
            .get(self.class_name(net))
            .copied()
            .unwrap_or(DEFAULT_CLASS);
        if let Some(clearance) = self.net_clearance_overrides.get(net) {
            rules.clearance = *clearance;
        }
        if let Some(width) = self.paired_width_resolved(net, resolved) {
            rules.trace_width = rules.trace_width.max(width);
        }
        if let Some((_, clearance)) = self.paired_member_rule(net) {
            rules.clearance = rules.clearance.max(clearance);
        }
        rules
    }

    pub fn routing_via(&self, net: &str) -> [i32; 2] {
        if self.class_name(net) == DEFAULT {
            VIA
        } else {
            let rules = self.net_rules(net);
            [rules.via_land, rules.via_drill]
        }
    }

    pub fn copper_clearance(&self, first: Option<&str>, second: Option<&str>) -> f64 {
        if !self.schematic.has_bindings() {
            let minimum = first
                .into_iter()
                .chain(second)
                .map(|net| f64::from(self.net_rules(net).clearance))
                .fold(CLEARANCE, f64::max);
            return match (first, second) {
                (Some(first), Some(second)) => self
                    .paired_spacing(first, second)
                    .map_or(minimum, |(_, spacing)| minimum.max(f64::from(spacing))),
                _ => minimum,
            };
        }
        self.copper_clearance_resolved(first, second, &self.resolved_net_names())
    }

    pub(crate) fn copper_clearance_resolved(
        &self,
        first: Option<&str>,
        second: Option<&str>,
        resolved: &BTreeMap<String, String>,
    ) -> f64 {
        let minimum = first
            .into_iter()
            .chain(second)
            .map(|net| f64::from(self.net_rules_resolved(net, resolved).clearance))
            .fold(CLEARANCE, f64::max);
        match (first, second) {
            (Some(first), Some(second)) => self
                .paired_spacing_resolved(first, second, resolved)
                .map_or(minimum, |(_, spacing)| minimum.max(f64::from(spacing))),
            _ => minimum,
        }
    }

    pub(crate) fn set_net_clearance(
        &mut self,
        net: String,
        clearance_mm: Option<f64>,
    ) -> Result<()> {
        self.require_net(&net)?;
        if let Some(mm) = clearance_mm {
            let clearance = size(mm)?;
            validate_net_clearance(clearance)?;
            self.net_clearance_overrides.insert(net, clearance);
        } else {
            self.net_clearance_overrides.remove(&net);
        }
        Ok(())
    }

    pub(crate) fn assign_class(&mut self, net: String, class: String) -> Result<()> {
        self.require_net(&net)?;
        if class == DEFAULT {
            self.net_assignments.remove(&net);
        } else {
            if !self.net_classes.contains_key(&class) {
                return Err(format!("unknown net class {class}").into());
            }
            self.net_assignments.insert(net, class);
        }
        Ok(())
    }
}

pub(crate) fn validate_net_clearance(clearance: i32) -> Result<()> {
    if (CLEARANCE as i32..=crate::model::LIMIT).contains(&clearance) {
        Ok(())
    } else {
        Err("net clearance must meet the board minimum and native geometry range".into())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ClearanceWitnessRequest {
    first: String,
    second: String,
    layer: String,
}

impl ClearanceWitnessRequest {
    fn evaluate(&self, board: &Board) -> Result<Value> {
        if self.first == self.second {
            return Err("clearance witnesses require two distinct objects".into());
        }
        let count = board.inner_copper_layers.len() + 2;
        let index = board
            .copper_layer_names()
            .position(|layer| layer == self.layer)
            .ok_or_else(|| format!("unknown conductor layer {}", self.layer))?;
        let layer = crate::geometry::CopperLayer::at(index, count);
        let reversed = self.first > self.second;
        let [first, second] = if reversed {
            [&self.second, &self.first]
        } else {
            [&self.first, &self.second]
        };
        let items = crate::geometry::items(board);
        let mut minimum = None::<(f64, &crate::geometry::Copper, &crate::geometry::Copper)>;
        for left in items.iter().filter(|item| &item.id == first) {
            for right in items.iter().filter(|item| &item.id == second) {
                let Some((a, b)) = left
                    .copper_on_layer(layer)
                    .zip(right.copper_on_layer(layer))
                else {
                    continue;
                };
                let gap = a.gap(b);
                if minimum.is_none_or(|(previous, _, _)| gap < previous) {
                    minimum = Some((gap, a, b));
                }
            }
        }
        let (gap, a, b) =
            minimum.ok_or("both clearance objects need copper on the selected layer")?;
        if gap <= 0.0 {
            return Err("nearest clearance witnesses require disjoint copper".into());
        }
        let [left, right] =
            crate::land::core_witness(&a.core(), &b.core()).ok_or("missing copper contour")?;
        let difference = [right[0] - left[0], right[1] - left[1]];
        let magnitude = difference[0].hypot(difference[1]);
        let first = std::array::from_fn::<_, 2, _>(|axis| {
            left[axis] + a.radius * difference[axis] / magnitude
        });
        let second = std::array::from_fn::<_, 2, _>(|axis| {
            right[axis] - b.radius * difference[axis] / magnitude
        });
        let [first_um, second_um] = if reversed {
            [second, first]
        } else {
            [first, second]
        };
        let object_net = |id: &str| {
            items
                .iter()
                .find(|item| item.id == id)
                .and_then(|item| item.net)
        };
        let first_net = object_net(&self.first);
        let second_net = object_net(&self.second);
        let identities = board.resolved_net_names();
        let same_net = first_net.zip(second_net).is_some_and(|(a, b)| {
            a == b
                || identities
                    .get(a)
                    .zip(identities.get(b))
                    .is_some_and(|(a, b)| a == b)
        });
        let minimum = (!same_net).then(|| board.copper_clearance(first_net, second_net));
        Ok(
            json!({"first_um":first_um,"second_um":second_um,"gap_um":gap,
            "first":{"id":self.first,"net":first_net},"second":{"id":self.second,"net":second_net},
            "layer":self.layer,"units":"um",
            "rule":{"kind":"net_clearance","minimum_um":minimum,
                "passed":minimum.is_none_or(|needed|gap+1e-7>=needed)}}),
        )
    }
}

pub(crate) struct Probe<'a> {
    pub gate: Option<gate::Profile>,
    pub dependencies: Option<dependencies::Request>,
    pub witness: Option<ClearanceWitnessRequest>,
    pub point: Option<crate::model::Point>,
    pub layer: Option<&'a str>,
    pub class: Option<&'a str>,
    pub net: Option<&'a str>,
    pub trace: Option<&'a str>,
    pub via: Option<&'a str>,
    pub router_grid: Option<crate::router::OccupancyRequest>,
}

fn clearance_policy(board: &Board, net: &str, effective: i32) -> Value {
    let class = board.class_name(net);
    let inherited = board
        .net_classes
        .get(class)
        .map_or(DEFAULT_CLASS.clearance, |rule| rule.clearance);
    let explicit = board.net_clearance_overrides.get(net).copied();
    let selected = explicit.unwrap_or(inherited);
    let source = if effective > selected {
        "differential_pair"
    } else if explicit.is_some() {
        "net_override"
    } else if class == DEFAULT {
        "board_default"
    } else {
        "net_class"
    };
    let pair_floor = board
        .paired_member_rule(net)
        .map(|(_, clearance)| clearance);
    json!({"net":net,"class":class,"source":source,"inherited_um":inherited,
        "explicit_um":explicit,"effective_um":effective,"pair_floor_um":pair_floor})
}

fn regional_quantization(board: &Board, resolution: &RegionalClearance) -> Option<Value> {
    let region = board
        .rule_regions
        .get(resolution.selected_region.as_ref()?)?;
    let authored = region.clearance_authored_mm.as_ref()?;
    let requested = authored.parse::<f64>().ok()? * 1000.0;
    let resolved = resolution.clearance_um?;
    let signed = f64::from(resolved) - requested;
    let direction = if signed < 0.0 { "down" } else { "up" };
    Some(json!({"authored_mm":authored,"resolved_um":resolved,
        "signed_delta_um":signed,"absolute_delta_um":signed.abs(),"direction":direction,
        "rule_id":resolution.selected_region,"input_field":"clearance_mm",
        "board_floor_um":CLEARANCE}))
}

pub(crate) fn report(
    board: &Board,
    revision: u64,
    path: &Path,
    probe: Probe<'_>,
    baseline: Option<(&Board, u64)>,
) -> Result<(Value, Value)> {
    let nets: BTreeMap<_, _> = board
        .nets
        .keys()
        .map(|net| {
            let minima = board.net_rules(net);
            (
                net,
                json!({"class":board.class_name(net),"minimums_um":minima,
                    "clearance_policy":clearance_policy(board,net,minima.clearance),
                    "effective_route_trace_width_um":route_trace_width(board, net),
                    "requested_trace_profile":minima.trace_profile.map(|profile| json!({
                        "revision":profile.revision,
                        "layer":match profile.layer { crate::geometry::CopperLayer::Top => "top", crate::geometry::CopperLayer::Bottom => "bottom", crate::geometry::CopperLayer::Inner(index) => board.inner_copper_layers[index].as_str() },
                        "trace_width_um":profile.trace_width_um,
                        "expected_return_net":expected_return_net(board,profile),
                        "permissible_layers":board.copper_layer_names().enumerate().filter_map(|(index,name)| {
                            let layer = crate::geometry::CopperLayer::at(index, board.inner_copper_layers.len()+2);
                            trace_profile_allows(profile,layer,board.inner_copper_layers.len()).then_some(name)
                        }).collect::<Vec<_>>(),
                    })),
                    "source":if board.class_name(net) == DEFAULT {"board_default"} else {"net_class"},
                    "routing_via_land_drill_um":board.routing_via(net)}),
            )
        })
        .collect();
    let (dependencies, findings) = if let Some(query) = probe.dependencies {
        let (report, findings) = query.evaluate(board, baseline)?;
        (Some(report), findings)
    } else {
        (None, crate::geometry::check(board))
    };
    let clearance_waiver_review = board.drc_waivers.review(board, &findings);
    let (waived, active): (Vec<_>, Vec<_>) = findings
        .into_iter()
        .partition(|issue| board.drc_waivers.applies(board, issue));
    let gate = probe
        .gate
        .map(|profile| profile.evaluate(board, &active))
        .transpose()?;
    let issues: Vec<Value> = active
        .into_iter()
        .filter(|issue| {
            matches!(
                issue.code,
                "trace_width"
                    | "regional_via_span"
                    | "via_size"
                    | "drill_rule"
                    | "clearance"
                    | "short"
                    | "drill_clearance"
                    | "hole_copper_clearance"
                    | "differential_pair_max_length"
                    | "differential_pair_spacing"
                    | "differential_pair_skew"
                    | "differential_pair_width"
                    | "differential_pair_route_ambiguous"
                    | "differential_pair_terminal_stale"
            )
        })
        .map(|issue| {
            let measured = issue.actual_um.is_some() || issue.limit_um.is_some();
            let mut finding = serde_json::to_value(issue)?;
            if measured {
                finding["unit"] = json!("um");
            }
            Ok(finding)
        })
        .collect::<Result<_>>()?;
    let mut value = json!({"revision":revision,"nets":nets,
        "classes_um":board.net_classes,"default_um":DEFAULT_CLASS,"issues":issues,
        "rule_regions":board.rule_regions,"portable_resolved_rules":portable_rule_table(board),
        "regional_clearance_violations":regional_clearance_violations(board),
        "trace_profile_measurements":trace_profile_measurements(board)});
    if let Some(report) = &gate {
        value["drc_gate"] = report.clone();
    }
    if let Some(report) = dependencies {
        value["drc_dependencies"] = report;
    }
    if let Some(review) = clearance_waiver_review {
        value["clearance_waiver_review"] = review;
    }
    if !waived.is_empty() {
        value["waived_clearance"] = json!(waived);
    }
    value["route_measurement_report"] = json!({
        "schema_version":1,
        "coordinate_unit":"um",
        "tracks":value["trace_profile_measurements"]
    });
    let profile_exceptions = trace_profile_exceptions(board, revision);
    let active_escape_tracks: std::collections::BTreeSet<_> = profile_exceptions
        .iter()
        .filter(|exception| exception["status"] == "active")
        .filter_map(|exception| exception["track_id"].as_str())
        .collect();
    value["trace_profile_violations"] = json!(
        value["trace_profile_measurements"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|measurement| measurement["within_tolerance"] == false
                && !active_escape_tracks.contains(measurement["track_id"].as_str().unwrap_or("")))
            .cloned()
            .collect::<Vec<_>>()
    );
    value["trace_profile_exceptions"] = json!(profile_exceptions);
    if let Some(request) = probe.router_grid {
        let occupancy = crate::router::tile_occupancy(board, request)?;
        value["router_occupancy"] = occupancy.clone();
        let overlay = board
            .outline
            .ok_or("router pressure overlay requires a board outline")?;
        let svg = crate::router::pressure_svg(&occupancy, overlay)?;
        let overlay_path = path.with_file_name(format!("router-pressure-r{revision}.svg"));
        crate::project::publish_atomic(&overlay_path, |out| {
            use std::io::Write;
            out.write_all(svg.as_bytes())?;
            Ok(())
        })?;
        value["router_pressure_overlay"] =
            json!({"path":crate::native_path::encode(&overlay_path)});
    }
    if let Some((previous, previous_revision)) = baseline {
        let track_ids: std::collections::BTreeSet<_> =
            previous.tracks.keys().chain(board.tracks.keys()).collect();
        let mut metadata_only_tracks = Vec::new();
        let mut changed_measurement_tracks = Vec::new();
        for track_id in track_ids {
            let before_track = previous.tracks.get(track_id);
            let after_track = board.tracks.get(track_id);
            let before_profile =
                before_track.and_then(|track| previous.net_rules(&track.net).trace_profile);
            let after_profile =
                after_track.and_then(|track| board.net_rules(&track.net).trace_profile);
            if before_track != after_track {
                changed_measurement_tracks
                    .push(json!({"track_id":track_id,"before":before_track,"after":after_track}));
            } else if before_profile != after_profile {
                metadata_only_tracks.push(json!({"track_id":track_id,
                    "before_profile":before_profile,"after_profile":after_profile}));
            }
        }
        value["trace_profile_revision_diff"] = json!({"against_revision":previous_revision,
            "metadata_only_tracks":metadata_only_tracks,"changed_measurement_tracks":changed_measurement_tracks});
        let before: std::collections::BTreeSet<_> = regional_clearance_violations(previous)
            .into_iter()
            .map(|item| serde_json::to_string(&item))
            .collect::<std::result::Result<_, _>>()?;
        let newly_violating: Vec<_> = regional_clearance_violations(board)
            .into_iter()
            .filter(|item| {
                serde_json::to_string(item).is_ok_and(|encoded| !before.contains(&encoded))
            })
            .collect();
        value["regional_hierarchy_impact"] = json!({"against_revision":previous_revision,
            "newly_violating_objects":newly_violating});
    }
    if let Some(witness) = probe.witness {
        value["clearance_witness"] = witness.evaluate(board)?;
    }
    if let Some(point) = probe.point {
        let resolution = regional_clearance(board, point, probe.layer, probe.class, probe.net);
        let quantization = regional_quantization(board, &resolution);
        let mut regional = json!({"at_um":point,"layer":probe.layer,"net_class":probe.class,"net":probe.net,
            "resolution":resolution});
        if let Some(trace) = quantization {
            regional["quantization"] = trace;
        }
        value["regional_clearance"] = regional;
    }
    if let Some(id) = probe.trace {
        value["regional_trace_segments"] = trace_regional_segments(board, id)?;
    }
    if let Some(id) = probe.via {
        value["regional_via_constraint"] = json!(regional_via_constraint(board, id)?);
    }
    if !board.differential_pairs.is_empty() {
        value["differential_pairs"] = json!(board.differential_pairs);
        value["differential_pair_lengths"] = crate::pairs::length_breakdown(board);
    }
    crate::project::publish_atomic(path, |out| {
        serde_json::to_writer_pretty(out, &value)?;
        Ok(())
    })?;
    let mut summary = json!({"revision":revision,"nets":nets.len(),"issue_count":issues.len(),"report":crate::native_path::encode(path)});
    if !board.differential_pairs.is_empty() {
        summary["differential_pairs"] = json!(board.differential_pairs.len());
    }
    if let Some(report) = gate {
        summary["ok"] = report["ok"].clone();
        summary["blocking_count"] = report["blocking_count"].clone();
        summary["advisory_count"] = report["advisory_count"].clone();
    }
    Ok((summary, value))
}

#[cfg(test)]
mod regional_tests {
    use super::{RegionalClearance, RuleRegion, regional_clearance, validate_regional_clearances};
    use crate::model::Board;

    fn square(min: i32, max: i32) -> Vec<[i32; 2]> {
        vec![[min, min], [max, min], [max, max], [min, max]]
    }

    #[test]
    fn highest_precedence_wins_and_equal_precedence_is_reported_as_a_tie() {
        let mut board = Board::default();
        board.rule_regions.insert(
            "base".into(),
            RuleRegion {
                polygon: square(0, 10_000),
                layers: std::collections::BTreeSet::new(),
                net_class: None,
                net: None,
                minimum_via_diameter_um: None,
                minimum_via_drill_um: None,
                minimum_trace_width_um: None,
                forbid_via_capture: false,
                adjacent_vias_only: false,
                precedence: 10,
                clearance_um: Some(400),
                clearance_authored_mm: None,
            },
        );
        board.rule_regions.insert(
            "priority".into(),
            RuleRegion {
                polygon: square(5_000, 15_000),
                layers: std::collections::BTreeSet::new(),
                net_class: None,
                net: None,
                minimum_via_diameter_um: None,
                minimum_via_drill_um: None,
                minimum_trace_width_um: None,
                forbid_via_capture: false,
                adjacent_vias_only: false,
                precedence: 20,
                clearance_um: Some(750),
                clearance_authored_mm: None,
            },
        );
        assert_eq!(
            regional_clearance(&board, [7_000, 7_000], None, None, None),
            RegionalClearance {
                selected_region: Some("priority".into()),
                clearance_um: Some(750),
                source: "region".into(),
                tied_regions: vec![]
            }
        );
        board.rule_regions.get_mut("priority").unwrap().precedence = 10;
        assert_eq!(
            regional_clearance(&board, [7_000, 7_000], None, None, None),
            RegionalClearance {
                selected_region: None,
                clearance_um: None,
                source: "tied_precedence".into(),
                tied_regions: vec!["base".into(), "priority".into()]
            }
        );
    }

    #[test]
    fn moved_track_is_checked_against_the_regional_clearance() {
        let mut board = Board::default();
        let track = |net: &str, y| crate::model::Track {
            a: [0, y],
            b: [10_000, y],
            arc: None,
            taper_end_width_um: None,
            layer: crate::model::TrackLayer::Outer {
                side: crate::model::Side::Top,
            },
            width: 200,
            net: net.into(),
        };
        board.tracks.insert("N1".into(), track("N1", 0));
        board.tracks.insert("N2".into(), track("N2", 800));
        board.rule_regions.insert(
            "tight-clearance".into(),
            RuleRegion {
                polygon: square(-1000, 11_000),
                layers: Default::default(),
                net_class: None,
                net: Some("N1".into()),
                minimum_via_diameter_um: None,
                minimum_via_drill_um: None,
                minimum_trace_width_um: None,
                forbid_via_capture: false,
                adjacent_vias_only: false,
                precedence: 0,
                clearance_um: Some(800),
                clearance_authored_mm: None,
            },
        );
        assert!(
            validate_regional_clearances(&board, None)
                .unwrap_err()
                .to_string()
                .contains("tight-clearance")
        );
    }
}
