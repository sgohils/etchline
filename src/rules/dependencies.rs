use crate::geometry::{Issue, Item, edge_clearance};
use crate::model::{Board, EDGE, Rect, Result};
use crate::pour::FillSnapshot;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    component: String,
    zone: String,
    edge_pad: String,
}

struct Entry<T> {
    key: String,
    result: T,
}

#[derive(Default)]
struct Cache {
    component: Option<Entry<Value>>,
    edge: Option<Entry<Value>>,
    fills: Option<Entry<FillSnapshot>>,
}

fn remember<T>(
    entry: &mut Option<Entry<T>>,
    key: String,
    check: impl FnOnce() -> Result<T>,
) -> Result<(&Entry<T>, bool)> {
    let reused = entry.as_ref().is_some_and(|previous| previous.key == key);
    if !reused {
        *entry = Some(Entry {
            key,
            result: check()?,
        });
    }
    Ok((entry.as_ref().expect("entry evaluated or reused"), reused))
}

fn input_key(input: &impl Serialize) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(input)?)))
}

fn edge_result(item: &Item<'_>, board: &Board, bounds: Rect) -> Result<Value> {
    let gap = item
        .lands()
        .map(|land| edge_clearance(land, bounds, board.profile.as_ref()))
        .reduce(f64::min)
        .ok_or("board edge check requires a copper land")?;
    Ok(json!({"object":item.id,"clearance_um":gap,"minimum_um":EDGE,"passed":gap>=EDGE}))
}

impl Cache {
    fn evaluate(&mut self, board: &Board, request: &Request) -> Result<(Value, Vec<Issue>)> {
        let board_bounds = board
            .outline
            .ok_or("DRC dependency checks require an outline")?;
        let component = board
            .components
            .get(&request.component)
            .ok_or("unknown DRC component")?;
        let pad = board.pad(&request.edge_pad)?;
        let config = board
            .pours
            .get(&request.zone)
            .ok_or("unknown named DRC copper zone")?;
        let items = crate::geometry::items(board);
        let profile = (&board.outline, &board.profile, &board.inner_copper_layers);
        let fingerprints = input_key(&(component, profile))?;
        let (component_result, component_reused) = remember(
            &mut self.component,
            fingerprints,
            || {
                let pads = items.iter().filter(|item| {
                    item.id
                        .split_once('.')
                        .is_some_and(|(reference, _)| reference == request.component)
                });
                let checks = pads
                    .map(|pad| edge_result(pad, board, board_bounds))
                    .collect::<Result<Vec<_>>>()?;
                Ok(
                    json!({"component":request.component,"position_um":component.at,"edge_checks":checks}),
                )
            },
        )?;
        let key = input_key(&(pad, profile))?;
        let (edge, edge_reused) = remember(&mut self.edge, key, || {
            let item = items
                .iter()
                .find(|item| item.id == request.edge_pad)
                .ok_or("unknown DRC edge pad copper")?;
            edge_result(item, board, board_bounds)
        })?;
        let key = crate::project::snapshot_digest(board)?;
        let (fills, zone_reused) = remember(&mut self.fills, key, || {
            Ok(FillSnapshot::evaluate(board, &items))
        })?;
        let zones = fills.result.named_fills();
        let zone = zones
            .get(&request.zone)
            .ok_or("DRC copper zone has no resolved fill")?;
        let result = json!({
            "component":{"reused":component_reused,"inputs_sha256":component_result.key,"result":component_result.result},
            "edge":{"reused":edge_reused,"inputs_sha256":edge.key,"result":edge.result},
            "zone":{"reused":zone_reused,"inputs_sha256":fills.key,
                "result":{"id":request.zone,"bounds_um":config.bounds,"fill":zone}}
        });
        let issues = crate::geometry::check_snapshot(
            board,
            &crate::silk::artwork(board),
            &items,
            fills.result.primary(),
        );
        Ok((result, issues))
    }
}

impl Request {
    pub(crate) fn evaluate(
        &self,
        board: &Board,
        baseline: Option<(&Board, u64)>,
    ) -> Result<(Value, Vec<Issue>)> {
        let mut cache = Cache::default();
        let first = baseline
            .map(|(board, revision)| {
                let (result, _) = cache.evaluate(board, self)?;
                Ok::<_, Box<dyn std::error::Error>>(json!({"revision":revision,"checks":result}))
            })
            .transpose()?;
        let (current, issues) = cache.evaluate(board, self)?;
        Ok((json!({"baseline":first,"current":current}), issues))
    }
}
