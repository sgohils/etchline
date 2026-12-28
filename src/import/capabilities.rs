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
    local_footprint: Option<PathBuf>,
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
    Ok(
        json!({"revision":revision,"format":"kicad","profile":request.profile,
        "supported":supported,"outside_scope":outside_scope,"unsupported":unsupported}),
    )
}
