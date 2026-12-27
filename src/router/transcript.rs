use crate::model::{Board, Point, Result};
use crate::ratsnest::{Ratsnest, metrics};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Candidate {
    net: String,
    at_um: Point,
    layer: String,
    step_um: i32,
    phase: String,
}

pub(crate) fn record(trace: &super::trace::Capture, seed: u64, after: &Board) -> Result<Value> {
    let trace = trace.borrow();
    let visited: Vec<Candidate> = serde_json::from_slice(&trace.document())?;
    let ids = visited
        .iter()
        .map(|candidate| {
            let [x, y] = candidate.at_um;
            format!(
                "{}/{}/{}/{}/{x}/{y}",
                candidate.net, candidate.phase, candidate.layer, candidate.step_um
            )
        })
        .collect::<Vec<_>>();
    let nest = Ratsnest::new(after);
    Ok(
        json!({"version":1,"seed":seed,"aim":"complete connected nets",
        "candidate_ids":ids,"trace_limit_bytes":trace.limit,
        "retained_candidates":trace.retained,"omitted_candidates":trace.omitted,
        "connectivity":metrics(&nest.nets())}),
    )
}
