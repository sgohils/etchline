use crate::model::{self, Board, Edit, Result};
use crate::ratsnest::Ratsnest;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

const MAX_OPTIONS: usize = 8;
const MAX_SEGMENTS: usize = 64;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    net: String,
    candidates: Vec<Candidate>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Candidate {
    id: String,
    edits: Vec<Edit>,
}

impl Request {
    pub(crate) fn preview(self, board: &Board) -> Result<Value> {
        board.require_net(&self.net)?;
        if board.resolved_net_endpoints(&self.net).len() < 2 {
            return Err("route completion requires at least two net endpoints".into());
        }
        if !(1..=MAX_OPTIONS).contains(&self.candidates.len()) {
            return Err(format!("route completion requires 1 to {MAX_OPTIONS} candidates").into());
        }
        let mut ids = BTreeSet::new();
        for candidate in &self.candidates {
            model::id(&candidate.id)?;
            if !ids.insert(candidate.id.as_str()) {
                return Err(
                    format!("duplicate route completion candidate {}", candidate.id).into(),
                );
            }
        }
        let net = self.net;
        let mut ranked = Vec::with_capacity(self.candidates.len());
        for candidate in self.candidates {
            let id = candidate.id.clone();
            let (cost, report) = candidate
                .evaluate(board, &net)
                .map_err(|error| format!("route completion candidate {id}: {error}"))?;
            ranked.push((cost, id, report));
        }
        ranked.sort_unstable_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        let winner = &ranked[0].1;
        let reports = ranked
            .iter()
            .map(|(_, _, report)| report)
            .collect::<Vec<_>>();
        Ok(json!({
            "net":net,"winner":winner,"candidates":reports,
            "ranking_rule":{"sort":["cost_um","candidate_id"],
                            "cost":"rounded centerline length plus via penalty",
                            "via_penalty_um":super::VIA_COST}
        }))
    }
}

impl Candidate {
    fn evaluate(self, board: &Board, net: &str) -> Result<(i64, Value)> {
        if !(1..=MAX_SEGMENTS).contains(&self.edits.len()) {
            return Err(
                format!("each completion candidate needs 1 to {MAX_SEGMENTS} edits").into(),
            );
        }
        let mut new = board.clone();
        let mut track_ids = BTreeSet::new();
        let mut via_ids = BTreeSet::new();
        for edit in self.edits {
            let added = match &edit {
                Edit::Track { id, net: owner, .. } | Edit::InnerTrack { id, net: owner, .. } => {
                    owner == net && !board.tracks.contains_key(id) && track_ids.insert(id.clone())
                }
                Edit::Via { id, net: owner, .. } => {
                    owner == net && !board.vias.contains_key(id) && via_ids.insert(id.clone())
                }
                _ => false,
            };
            if !added {
                return Err(
                    "candidate edits must add uniquely named tracks or vias on the selected net"
                        .into(),
                );
            }
            model::edit(&mut new, edit, crate::parts::get)?;
        }
        crate::route_edit::routing_edit_check(board, &new)?;
        let nest = Ratsnest::new(&new);
        let result = nest.net(net);
        if !result.missing_pads.is_empty()
            || !result.links.is_empty()
            || new.stale_routes.contains(net)
        {
            return Err(format!("candidate does not complete net {net}").into());
        }
        let length_um = track_ids
            .iter()
            .map(|id| new.tracks[id].centerline_length_um())
            .sum::<f64>()
            .round() as i64;
        let via_cost_um = via_ids.len() as i64 * i64::from(super::VIA_COST);
        let cost = length_um + via_cost_um;
        let tracks = track_ids
            .iter()
            .map(|id| {
                let track = &new.tracks[id];
                json!({"id":id,"layer":track.layer.conductor_name(),
                "from_um":track.a,"to_um":track.b,"width_um":track.width})
            })
            .collect::<Vec<_>>();
        let vias = via_ids
            .iter()
            .map(|id| json!({"id":id,"geometry":new.vias[id]}))
            .collect::<Vec<_>>();
        Ok((
            cost,
            json!({"id":self.id,"length_um":length_um,"via_count":via_ids.len(),
            "via_cost_um":via_cost_um,"cost_um":cost,"track_ids":track_ids,"via_ids":via_ids,
            "track_geometry":tracks,"via_geometry":vias}),
        ))
    }
}
