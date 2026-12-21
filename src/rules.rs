use crate::model::{ANNULUS, Board, CLEARANCE, MIN_DRILL, Result, TRACK, VIA, id, size};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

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
    #[serde(default)]
    pub precedence: i32,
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
    #[serde(default)]
    precedence: i32,
    clearance_mm: Option<f64>,
}

impl RegionEdit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let polygon = self
            .polygon
            .into_iter()
            .map(crate::model::point)
            .collect::<Result<Vec<_>>>()?;
        let region = RuleRegion {
            polygon,
            layers: self.layers,
            net_class: self.net_class,
            net: self.net,
            precedence: self.precedence,
            clearance_um: self.clearance_mm.map(size).transpose()?,
        };
        region.validate()?;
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RegionalClearance {
    pub selected_region: Option<String>,
    pub clearance_um: Option<i32>,
    pub source: String,
    pub tied_regions: Vec<String>,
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

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct NetClass {
    pub revision: u32,
    pub trace_width: i32,
    pub clearance: i32,
    pub via_land: i32,
    pub via_drill: i32,
}

pub const DEFAULT_CLASS: NetClass = NetClass {
    revision: 1,
    trace_width: TRACK,
    clearance: CLEARANCE as i32,
    via_land: MIN_DRILL + 2 * ANNULUS,
    via_drill: MIN_DRILL,
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClassEdit {
    name: String,
    revision: u32,
    trace_width: f64,
    clearance: f64,
    via_land: f64,
    via_drill: f64,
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
        let class = NetClass {
            revision: self.revision,
            trace_width: size(self.trace_width)?,
            clearance: size(self.clearance)?,
            via_land: size(self.via_land)?,
            via_drill: size(self.via_drill)?,
        };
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
            if let Some(width) = self.paired_width(net) {
                rules.trace_width = rules.trace_width.max(width);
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
        if let Some(width) = self.paired_width_resolved(net, resolved) {
            rules.trace_width = rules.trace_width.max(width);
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

pub(crate) fn report(
    board: &Board,
    revision: u64,
    path: &Path,
    rule_point: Option<crate::model::Point>,
    rule_layer: Option<&str>,
    rule_class: Option<&str>,
    rule_net: Option<&str>,
) -> Result<Value> {
    let nets: BTreeMap<_, _> = board
        .nets
        .keys()
        .map(|net| {
            (
                net,
                json!({"class":board.class_name(net),"minimums_um":board.net_rules(net),
                    "source":if board.class_name(net) == DEFAULT {"board_default"} else {"net_class"},
                    "routing_via_land_drill_um":board.routing_via(net)}),
            )
        })
        .collect();
    let issues: Vec<_> = crate::geometry::check(board)
        .into_iter()
        .filter(|issue| {
            matches!(
                issue.code,
                "trace_width"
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
        .collect();
    let mut value = json!({"revision":revision,"nets":nets,
        "classes_um":board.net_classes,"default_um":DEFAULT_CLASS,"issues":issues,
        "rule_regions":board.rule_regions});
    if let Some(point) = rule_point {
        value["regional_clearance"] = json!({"at_um":point,"layer":rule_layer,"net_class":rule_class,"net":rule_net,
                "resolution":regional_clearance(board, point, rule_layer, rule_class, rule_net)});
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
    Ok(summary)
}

#[cfg(test)]
mod regional_tests {
    use super::{RegionalClearance, RuleRegion, regional_clearance};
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
                precedence: 10,
                clearance_um: Some(400),
            },
        );
        board.rule_regions.insert(
            "priority".into(),
            RuleRegion {
                polygon: square(5_000, 15_000),
                layers: std::collections::BTreeSet::new(),
                net_class: None,
                net: None,
                precedence: 20,
                clearance_um: Some(750),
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
}
