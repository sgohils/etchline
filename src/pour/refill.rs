use super::polygon::{Shape, bounds, overlaps};
use super::{Fill, FillSnapshot, Pour, copper_clearance, keepout_paths};
use crate::geometry::CopperLayer;
use crate::model::{Board, Keepout, KeepoutClass, Rect};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize)]
pub(super) struct Decision {
    reused: bool,
    reason: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<String>,
}

pub(super) struct Refill<'a> {
    source: &'a Board,
    target: &'a Board,
    other_inputs_match: bool,
    changed_keepouts: Vec<(&'a str, &'a Keepout, Rect)>,
    pub(super) before: FillSnapshot,
    pub(super) decisions: BTreeMap<String, Decision>,
}

impl<'a> Refill<'a> {
    pub(super) fn new(source: &'a Board, target: &'a Board) -> Self {
        // Reused region contact indices require identical native copper and pad ordering.
        let without_pour_inputs = |board: &Board| {
            let mut remainder = board.clone();
            remainder.pour = None;
            remainder.pours.clear();
            remainder.keepouts.clear();
            remainder
        };
        let other_inputs_match = without_pour_inputs(source) == without_pour_inputs(target);
        let ids = source
            .keepouts
            .keys()
            .chain(target.keepouts.keys())
            .map(String::as_str)
            .collect::<BTreeSet<_>>();
        let mut changed_keepouts = Vec::new();
        for id in ids {
            let previous = source.keepouts.get(id);
            let selected = target.keepouts.get(id);
            if previous == selected {
                continue;
            }
            for keepout in previous.into_iter().chain(selected) {
                if keepout.restrictions().restricts(KeepoutClass::Pour) {
                    changed_keepouts.extend(
                        keepout_paths(keepout)
                            .iter()
                            .map(|path| (id, keepout, bounds(path))),
                    );
                }
            }
        }
        let before = FillSnapshot::evaluate(source, &crate::geometry::items(source));
        Self {
            source,
            target,
            other_inputs_match,
            changed_keepouts,
            before,
            decisions: BTreeMap::new(),
        }
    }

    pub(super) fn restore(
        &mut self,
        id: Option<&str>,
        config: &Pour,
        layer: CopperLayer,
        working: &FillSnapshot,
        resolved_names: &BTreeMap<String, String>,
    ) -> Option<Fill> {
        let id = id?;
        let previous = self.source.pours.get(id);
        let (reason, source) = if previous != Some(config) {
            ("configuration_changed", Some(id.to_owned()))
        } else if !self.other_inputs_match {
            ("board_geometry_or_rules_changed", None)
        } else if let Some((source, _, _)) =
            self.changed_keepouts.iter().find(|(_, keepout, bounds)| {
                keepout.includes_layer(layer_name(layer, self.target))
                    && overlaps(config.bounds, *bounds)
            })
        {
            ("local_keepout_changed", Some(format!("keepout/{source}")))
        } else {
            let old = self.upstream(&self.before, layer, config, Some(id), resolved_names);
            let new = self.upstream(working, layer, config, None, resolved_names);
            if old != new {
                let keys = old
                    .keys()
                    .chain(new.keys())
                    .copied()
                    .collect::<BTreeSet<_>>();
                let changed = keys
                    .into_iter()
                    .find(|key| old.get(key) != new.get(key))
                    .unwrap_or("upstream");
                ("higher_priority_copper_changed", Some(changed.to_owned()))
            } else if let Some((_, _, _, _, _, fill)) = self
                .before
                .layers
                .iter()
                .find(|(name, _, _, _, _, _)| name.as_deref() == Some(id))
            {
                self.decisions.insert(
                    id.into(),
                    Decision {
                        reused: true,
                        reason: "local_fill_inputs_unchanged",
                        source: None,
                    },
                );
                return Some(fill.clone());
            } else {
                ("no_baseline_fill", None)
            }
        };
        self.decisions.insert(
            id.into(),
            Decision {
                reused: false,
                reason,
                source,
            },
        );
        None
    }

    fn upstream<'b>(
        &self,
        snapshot: &'b FillSnapshot,
        layer: CopperLayer,
        config: &Pour,
        stop: Option<&str>,
        names: &BTreeMap<String, String>,
    ) -> Upstream<'b> {
        let mut sources = BTreeMap::new();
        for (id, source_layer, net, _, clearance, fill) in &snapshot.layers {
            if stop.is_some() && id.as_deref() == stop {
                break;
            }
            if *source_layer != layer || names.get(net) == names.get(&config.net) {
                continue;
            }
            let margin = copper_clearance(config, self.target, Some(net), names)
                .max(f64::from(clearance.unwrap_or(0)))
                .ceil() as i32;
            let near = Rect {
                min: config.bounds.min.map(|value| value.saturating_sub(margin)),
                max: config.bounds.max.map(|value| value.saturating_add(margin)),
            };
            let shapes = fill
                .regions
                .iter()
                .filter(|region| overlaps(near, bounds(&region.contours_um[0])))
                .map(|region| &region.contours_um)
                .collect::<Vec<_>>();
            if !shapes.is_empty() {
                sources.insert(
                    id.as_deref().unwrap_or("legacy"),
                    (net.as_str(), *clearance, shapes),
                );
            }
        }
        sources
    }
}

type Upstream<'a> = BTreeMap<&'a str, (&'a str, Option<i32>, Vec<&'a Shape>)>;

fn layer_name(layer: CopperLayer, board: &Board) -> &str {
    match layer {
        CopperLayer::Top => "top",
        CopperLayer::Bottom => "bottom",
        CopperLayer::Inner(index) => &board.inner_copper_layers[index],
    }
}
