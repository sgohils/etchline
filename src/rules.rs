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
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionEdit {
    id: String,
    polygon: Vec<[f64; 2]>,
}

impl RegionEdit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let polygon = self
            .polygon
            .into_iter()
            .map(crate::model::point)
            .collect::<Result<Vec<_>>>()?;
        let region = RuleRegion { polygon };
        region.validate()?;
        board.rule_regions.insert(self.id, region);
        Ok(())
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

pub(crate) fn report(board: &Board, revision: u64, path: &Path) -> Result<Value> {
    let nets: BTreeMap<_, _> = board
        .nets
        .keys()
        .map(|net| {
            (
                net,
                json!({"class":board.class_name(net),"minimums_um":board.net_rules(net),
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
