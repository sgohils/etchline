use crate::model::{Board, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Profile {
    WholeBoard,
    FootprintOnly,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    profile: Profile,
    pub(crate) local_footprint: Option<PathBuf>,
    #[serde(default)]
    pub(crate) evidence: bool,
}

pub(crate) fn report(board: &Board, revision: u64, request: &Request) -> Result<Value> {
    let (supported, outside_scope): (&[&str], &[&str]) = match request.profile {
        Profile::WholeBoard => (&["arc", "slot", "zone"], &[]),
        Profile::FootprintOnly => (&["arc", "slot"], &["zone"]),
    };
    let mut unsupported = vec![json!({"feature":"custom_pad_anchor_union",
        "decision":"unsupported"})];
    if let Some(path) = request.local_footprint.as_deref() {
        let plan = super::Format::Kicad.prepare(path, None, board)?;
        unsupported[0]["inputs"] = json!(plan.preview.unsupported_geometry);
        unsupported[0]["source_sha256"] = json!(plan.preview.source_sha256);
    }
    let mut report = json!({"revision":revision,"format":"kicad","profile":request.profile,
        "supported":supported,"outside_scope":outside_scope,"unsupported":unsupported,
        "rules":{"arc":"native_circular_geometry","slot":"native_mechanical_slot",
            "zone":"board_copper_zones","custom_pad_anchor_union":"only_single_polygon_pad_primitive"}});
    if matches!(request.profile, Profile::WholeBoard) {
        let arcs: std::collections::BTreeMap<_, _> = board
            .tracks
            .iter()
            .filter_map(|(id, track)| {
                track.arc.as_ref().map(|arc| {
                    (
                        id,
                        json!({"start_um":track.a,"mid_um":arc.mid,
                "end_um":track.b,"width_um":track.width,"net":track.net}),
                    )
                })
            })
            .collect();
        let slots: std::collections::BTreeMap<_, _> = board
            .holes
            .iter()
            .filter_map(|(id, hole)| hole.slot.as_ref().map(|slot| (id, slot)))
            .collect();
        let zones: std::collections::BTreeMap<_, _> = board
            .pours
            .iter()
            .map(|(id, pour)| (id, json!({"net":pour.net,"bounds_um":pour.bounds})))
            .collect();
        report["objects"] = json!({"arcs":arcs,"slots":slots,"zones":zones});
    }
    Ok(report)
}
