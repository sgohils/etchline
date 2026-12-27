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

pub(crate) fn review(board: &Board, command: &str) -> Result<Value> {
    let (selector, options) = super::Options::parse(command)?;
    let seed = options
        .transcript_seed
        .ok_or("route_transcript requires --transcript-seed and --trace-bytes")?;
    let (net, waypoint) = super::parse(&selector)?;
    let net = net.ok_or("route_transcript requires an explicit net")?;
    board.require_net(net)?;
    let rules = board.net_rules(net);
    let terminals = board
        .resolved_net_endpoints(net)
        .into_iter()
        .map(|id| {
            let center = board.pad(&id).ok().map(|pad| pad.a);
            json!({"id":id,"anchor_um":center})
        })
        .collect::<Vec<_>>();
    let mut candidate = board.clone();
    let (unresolved, _, stats) = super::run(&mut candidate, &selector, options)?;
    let trace = stats
        .trace
        .as_ref()
        .ok_or("routing did not record a search trace")?;
    Ok(
        json!({"command":command,"net":net,"terminals":terminals,"waypoint_um":waypoint,
        "trace_width_um":rules.trace_width,"clearance_um":rules.clearance,
        "keepouts":board.keepouts,"search_budget":options.limits(),
        "transcript":record(trace,seed,&candidate)?,"unresolved":unresolved}),
    )
}

pub(crate) fn compare(before: &Value, after: &Value) -> Value {
    if before["omitted_candidates"] != 0 || after["omitted_candidates"] != 0 {
        return json!({"status":"inconclusive_truncated_trace"});
    }
    let baseline = before["candidate_ids"]
        .as_array()
        .expect("recorded candidate IDs");
    let candidate = after["candidate_ids"]
        .as_array()
        .expect("recorded candidate IDs");
    let shared = baseline.iter().zip(candidate).position(|(a, b)| a != b);
    let first = shared.or_else(|| {
        (baseline.len() != candidate.len()).then_some(baseline.len().min(candidate.len()))
    });
    match first {
        Some(index) => json!({"status":"diverged","first_changed_candidate":{"index":index,
            "before":baseline.get(index),"after":candidate.get(index)}}),
        None => json!({"status":"identical"}),
    }
}
