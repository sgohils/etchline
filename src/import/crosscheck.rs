use super::Format;
use crate::model::{Board, Edit, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub(crate) path: PathBuf,
    pub(crate) source_file: Option<String>,
    #[serde(default)]
    pub(crate) evidence: bool,
}

pub(crate) fn report(board: &Board, revision: u64, request: &Request) -> Result<Value> {
    let mut plan = Format::KicadNetlist.prepare(&request.path, None, board)?;
    plan.check_mappings(board);
    let mut physical = BTreeMap::new();
    let mut declared = BTreeMap::<_, BTreeSet<_>>::new();
    for (net, endpoints) in &board.nets {
        for endpoint in endpoints
            .iter()
            .filter(|endpoint| board.pad(endpoint).is_ok())
        {
            physical.insert(endpoint.as_str(), net.as_str());
        }
    }
    for edit in &plan.edits {
        if let Edit::Connect { net, pads } = edit {
            for pad in pads {
                declared
                    .entry(pad.as_str())
                    .or_default()
                    .insert(net.as_str());
            }
        }
    }
    let endpoints = physical
        .keys()
        .chain(declared.keys())
        .copied()
        .collect::<BTreeSet<_>>();
    let mut findings = Vec::new();
    for endpoint in endpoints {
        let board_net = physical.get(endpoint).copied();
        let declaration = declared.get(endpoint);
        let declared_net =
            declaration.and_then(|nets| (nets.len() == 1).then(|| nets.first().copied()).flatten());
        let kind = match (board_net, declared_net) {
            _ if declaration.is_some_and(|nets| nets.len() > 1) => "ambiguous_declared",
            (Some(_), None) => "missing",
            (None, Some(_)) => "missing_physical",
            (Some(a), Some(b)) if a != b => "mismatched",
            _ => continue,
        };
        let pad = board.pad(endpoint).ok();
        let source_file = request
            .source_file
            .as_deref()
            .or_else(|| request.path.file_name().and_then(|name| name.to_str()))
            .filter(|name| {
                !name.is_empty()
                    && !matches!(*name, "." | "..")
                    && !name
                        .chars()
                        .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
            });
        let source_nets = plan
            .preview
            .net_aliases
            .iter()
            .filter(|(_, native)| declaration.is_some_and(|nets| nets.contains(native.as_str())))
            .map(|(source, _)| source)
            .collect::<Vec<_>>();
        findings.push(json!({"endpoint":endpoint,"kind":kind,"rule":"physical_and_declared_pad_net_membership",
            "physical":{"pad":pad.map(|_|endpoint),"net":board_net,
                "center_um":pad.map(crate::placement::pad_center),"diameter_um":pad.map(|p|p.diameter)},
            "declared":{"net":declared_net,"nets":declaration,"source_nets":source_nets,
                "source_file":source_file,"source_sha256":plan.preview.source_sha256}}));
    }
    Ok(
        json!({"revision":revision,"matches":findings.is_empty(),"findings":findings,
        "source_sha256":plan.preview.source_sha256}),
    )
}
