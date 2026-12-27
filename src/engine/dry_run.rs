use super::{Engine, read_snapshot};
use crate::model::Result;
use crate::ratsnest::{Ratsnest, metrics};
use crate::route_edit::{LengthDelta, centerline_lengths};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

impl Engine {
    pub(super) fn dry_run(
        &self,
        revision: u64,
        edits: Value,
        command: Value,
        auto_place: Option<crate::placement::InitialPlacementOptions>,
        placement_request: Value,
    ) -> Result<Value> {
        let project = read_snapshot(&self.project)?;
        project.check_head(revision)?;
        let before = project.board(revision)?;
        let catalogs = self.fingerprint_catalogs()?;
        let fingerprint = Self::apply_fingerprint(
            revision,
            before,
            [&edits, &command, &placement_request],
            &catalogs,
        )?;
        let mut after = before.clone();
        let (edits, placement_summary) = if let Some(options) = auto_place {
            let (edits, summary) = crate::placement::initial_edits(before, revision, options)?;
            (edits, Some(summary))
        } else {
            (edits, None)
        };
        let outcome = self.evaluate_apply(&mut after, revision, edits, command, true)?;
        if self.fingerprint_catalogs()? != catalogs {
            return Err(Self::stale_fingerprint(revision));
        }
        let old_nest = Ratsnest::new(before);
        let new_nest = Ratsnest::new(&after);
        let old_nets = old_nest.nets();
        let new_nets = new_nest.nets();
        let old = metrics(&old_nets);
        let new = metrics(&new_nets);
        let affected = old_nets
            .keys()
            .chain(new_nets.keys())
            .copied()
            .collect::<BTreeSet<_>>();
        let changed_nets: BTreeMap<_, _> = affected
            .into_iter()
            .filter_map(|name| {
                let (old, new) = (old_nets.get(name), new_nets.get(name));
                (old != new).then(|| (name, json!({"before":old,"after":new})))
            })
            .collect();
        let copper_by_net = copper_delta_by_net(before, &after);
        let mut report = json!({
            "revision": revision,
            "candidate_revision": revision + 1,
            "affected_components":object_delta("component", &before.components, &after.components),
            "candidate_format": project.resulting_format(&after),
            "dry_run": true,
            "fingerprint": fingerprint,
            "changed": before != &after,
            "erc": issue_delta(crate::schematic::issues(before), crate::schematic::issues(&after))?,
            "drc": issue_delta(crate::geometry::check(before), crate::geometry::check(&after))?,
            "copper": {
                "tracks": object_delta("track", &before.tracks, &after.tracks),
                "vias": object_delta("via", &before.vias, &after.vias),
                "by_net": copper_by_net
            },
            "stale_routes": {
                "added": after.stale_routes.difference(&before.stale_routes).collect::<Vec<_>>(),
                "cleared": before.stale_routes.difference(&after.stale_routes).collect::<Vec<_>>()
            },
            "placement": issue_delta(
                crate::placement::courtyards(before).issues,
                crate::placement::courtyards(&after).issues
            )?,
            "ratsnest": {
                "before": old,
                "after": new,
                "changed_nets": changed_nets,
                "connections_delta": new.connections as i64 - old.connections as i64,
                "estimated_remaining_delta_um": new.estimated_remaining_um as i64 - old.estimated_remaining_um as i64
            }
        });
        if let Some((unresolved, retry, budget)) = outcome.unresolved {
            if let (Some(seed), Some(trace)) = (budget["transcript_seed"].as_u64(), &retry.trace) {
                report["route_transcript"] =
                    crate::router::transcript::record(trace, seed, &after)?;
            }
            if let Some(rollback) = &retry.checkpoint_rollback {
                report["route_checkpoint_rollback"] = json!(rollback);
            }
            if let Some(accounting) = &retry.rip_up {
                report["rip_up"] = json!(accounting);
                report["rip_up_trials"] = json!(retry.trials);
            }
            report["unresolved"] = json!(unresolved);
            if retry.show_search_stats {
                report["search_stats"] = retry.search_stats();
                report["search_budget"] = budget;
            }
        }
        if let Some(changes) = crate::schematic::preview_template_changes(before, &after)? {
            report["template_changes"] = changes;
        }
        if let Some(summary) = placement_summary {
            report["initial_placement"] = summary;
        }
        let before_profiles = crate::rules::trace_profile_measurements(before);
        let after_profiles = crate::rules::trace_profile_measurements(&after);
        if before_profiles != after_profiles {
            let before_by_track: BTreeMap<_, _> = before_profiles
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|measurement| {
                    Some((
                        measurement["track_id"].as_str()?.to_owned(),
                        measurement.clone(),
                    ))
                })
                .collect();
            let after_by_track: BTreeMap<_, _> = after_profiles
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|measurement| {
                    Some((
                        measurement["track_id"].as_str()?.to_owned(),
                        measurement.clone(),
                    ))
                })
                .collect();
            let tracks = before_by_track
                .keys()
                .chain(after_by_track.keys())
                .collect::<BTreeSet<_>>();
            let affected_tracks = tracks
                .into_iter()
                .filter_map(|track| {
                    let before = before_by_track.get(track);
                    let after = after_by_track.get(track);
                    (before != after)
                        .then(|| json!({"track_id":track,"before":before,"after":after}))
                })
                .collect::<Vec<_>>();
            report["trace_profile_preview"] = json!({
                "before":before_profiles,"after":after_profiles,"affected_tracks":affected_tracks
            });
        }
        if before
            .physical_stackup
            .as_ref()
            .is_some_and(|stack| !stack.reference_planes.is_empty())
            || after
                .physical_stackup
                .as_ref()
                .is_some_and(|stack| !stack.reference_planes.is_empty())
        {
            let before_items = crate::geometry::items(before);
            let after_items = crate::geometry::items(&after);
            let before_fills = crate::pour::FillSnapshot::evaluate(before, &before_items);
            let after_fills = crate::pour::FillSnapshot::evaluate(&after, &after_items);
            report["reference_plane_changes"] = crate::stackup::reference_review_delta(
                before,
                Some(&before_fills),
                &after,
                Some(&after_fills),
            );
        }
        Ok(report)
    }
}

fn copper_delta_by_net(before: &crate::model::Board, after: &crate::model::Board) -> Value {
    let nets: BTreeSet<_> = before
        .tracks
        .values()
        .map(|track| track.net.as_str())
        .chain(after.tracks.values().map(|track| track.net.as_str()))
        .chain(before.vias.values().map(|via| via.net.as_str()))
        .chain(after.vias.values().map(|via| via.net.as_str()))
        .collect();
    let before_lengths = centerline_lengths(before);
    let after_lengths = centerline_lengths(after);
    let mut result = serde_json::Map::new();
    for net in nets {
        let tracks = object_delta_for_net("track", &before.tracks, &after.tracks, net, |track| {
            track.net.as_str()
        });
        let vias = object_delta_for_net("via", &before.vias, &after.vias, net, |via| {
            via.net.as_str()
        });
        if tracks != json!({"added":[],"removed":[],"modified":[]})
            || vias != json!({"added":[],"removed":[],"modified":[]})
        {
            let length = LengthDelta::new(before_lengths.get(net), after_lengths.get(net));
            result.insert(
                net.to_owned(),
                json!({"tracks":tracks,"vias":vias,"length_um":length}),
            );
        }
    }
    Value::Object(result)
}

fn object_delta_for_net<T: PartialEq>(
    prefix: &str,
    before: &BTreeMap<String, T>,
    after: &BTreeMap<String, T>,
    net: &str,
    object_net: impl Fn(&T) -> &str,
) -> Value {
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut modified = Vec::new();
    for (id, value) in after {
        match before.get(id) {
            None if object_net(value) == net => added.push(format!("{prefix}/{id}")),
            Some(old) if old != value && (object_net(old) == net || object_net(value) == net) => {
                modified.push(format!("{prefix}/{id}"));
            }
            _ => {}
        }
    }
    for (id, value) in before {
        if !after.contains_key(id) && object_net(value) == net {
            removed.push(format!("{prefix}/{id}"));
        }
    }
    json!({"added":added,"removed":removed,"modified":modified})
}

fn object_delta<T: PartialEq>(
    prefix: &str,
    before: &BTreeMap<String, T>,
    after: &BTreeMap<String, T>,
) -> Value {
    let (mut added, mut removed, mut modified) = (Vec::new(), Vec::new(), Vec::new());
    for (id, value) in after {
        match before.get(id) {
            None => added.push(format!("{prefix}/{id}")),
            Some(old) if old != value => modified.push(format!("{prefix}/{id}")),
            Some(_) => {}
        }
    }
    for id in before.keys().filter(|id| !after.contains_key(*id)) {
        removed.push(format!("{prefix}/{id}"));
    }
    json!({"added":added,"removed":removed,"modified":modified})
}

fn issue_delta<T: Serialize>(before: Vec<T>, after: Vec<T>) -> Result<Value> {
    compare_issues(&before, &after, false)
}

pub(super) fn compare_issues<T: Serialize>(
    before: &[T],
    after: &[T],
    include_unchanged: bool,
) -> Result<Value> {
    fn counts<T: Serialize>(issues: &[T]) -> Result<BTreeMap<String, usize>> {
        let mut counts = BTreeMap::new();
        for issue in issues {
            *counts.entry(serde_json::to_string(issue)?).or_default() += 1;
        }
        Ok(counts)
    }

    fn difference(
        current: &BTreeMap<String, usize>,
        previous: &BTreeMap<String, usize>,
    ) -> Result<Vec<Value>> {
        let mut delta = Vec::new();
        for (issue, count) in current {
            let extra = count.saturating_sub(previous.get(issue).copied().unwrap_or(0));
            if extra != 0 {
                let issue: Value = serde_json::from_str(issue)?;
                delta.extend(std::iter::repeat_n(issue, extra));
            }
        }
        Ok(delta)
    }

    let (before_count, after_count) = (before.len(), after.len());
    let (before, after) = (counts(before)?, counts(after)?);
    let mut result = json!({
        "before_count": before_count,
        "after_count": after_count,
        "added": difference(&after, &before)?,
        "removed": difference(&before, &after)?
    });
    if include_unchanged {
        let mut unchanged = Vec::new();
        for (issue, count) in &before {
            if let Some(after_count) = after.get(issue) {
                let value = serde_json::from_str::<Value>(issue)?;
                unchanged.extend(std::iter::repeat_n(value, *count.min(after_count)));
            }
        }
        result["unchanged"] = json!(unchanged);
    }
    Ok(result)
}
