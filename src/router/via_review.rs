use super::{Budget, REJECTION_NAMES, Rejection, Space, ViaTransitions};
use crate::geometry::{Copper, CopperLayer, LayerSet};
use crate::model::{Board, Result, ViaSpan, point};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    net: String,
    at: [f64; 2],
    candidates: Vec<ViaSpan>,
}

impl Request {
    pub(crate) fn evaluate(&self, board: &Board) -> Result<Value> {
        board.require_net(&self.net)?;
        let outline = board
            .outline
            .ok_or("a routing via preview requires a board outline")?;
        let at = point(self.at)?;
        if self.candidates.is_empty() || self.candidates.len() > 32 {
            return Err("supply between one and thirty-two via candidate spans".into());
        }
        let transitions = ViaTransitions::for_net(board, &self.net);
        let budget = Budget::new(0, 0, false);
        let space = Space::for_net(
            board,
            outline,
            &self.net,
            crate::geometry::items(board),
            &transitions,
            &budget,
            false,
        );
        let fill = board
            .physical_stackup
            .as_ref()
            .and_then(|stack| stack.via_capability_um.as_ref());
        let mut results = Vec::new();
        let layer_count = board.inner_copper_layers.len() + 2;
        let [diameter, drill] = space.via;
        for span in &self.candidates {
            let (lo, hi) = span.indices(&board.inner_copper_layers)?;
            let (from, to) = (
                CopperLayer::at(lo, layer_count),
                CopperLayer::at(hi, layer_count),
            );
            let through = lo == 0 && hi + 1 == layer_count;
            let layers = if through {
                LayerSet::All
            } else {
                LayerSet::Span { from, to }
            };
            let mut reasons = Vec::new();
            if transitions.scope(from, to) != Some(layers) {
                reasons.push(
                    json!({"code":"routing_via_span","net":self.net,"rule":"set_via_spans",
                    "allowed_spans":board.via_spans.get(&self.net)}),
                );
            }
            if fill.is_some_and(|capability| {
                !(capability.drill_min_um..=capability.drill_max_um).contains(&drill)
                    || !(capability.pad_min_um..=capability.pad_max_um).contains(&diameter)
            }) {
                reasons.push(json!({"code":"stackup_via_capability"}));
            }
            let copper = Copper {
                land: None,
                a: at,
                b: at,
                radius: f64::from(diameter) / 2.0,
                layers,
            };
            if let Some(rejection) = space.static_rejection(&copper, Some(drill)) {
                reasons.push(json!({"code":REJECTION_NAMES[rejection as usize]}));
            }
            for (index, (item, _)) in space.items.iter().enumerate() {
                if let Some(rejection) = space.item_rejection(&copper, Some(drill), index) {
                    let code = match rejection {
                        Rejection::Clearance => "copper_clearance",
                        other => REJECTION_NAMES[other as usize],
                    };
                    reasons.push(json!({"code":code,"object":item.id}));
                }
            }
            let via = crate::model::Via {
                at,
                diameter,
                drill,
                net: self.net.clone(),
                span: Some(span.clone()),
                tenting: Default::default(),
            };
            let policy = crate::rules::adjacent_via_policy(board, &via)?;
            if policy.steps > 1 {
                for region in policy.regions {
                    reasons.push(json!({"code":"regional_via_span","region":region}));
                }
            }
            results.push(json!({"span":span,"offered":reasons.is_empty(),"reasons":reasons}));
        }
        Ok(
            json!({"net":self.net,"position_um":at,"diameter_um":diameter,"drill_um":drill,"candidates":results}),
        )
    }
}
