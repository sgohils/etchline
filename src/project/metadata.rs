use crate::model::Result;
use serde::{Deserialize, de::IgnoredAny};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, ErrorKind};
use std::path::Path;

#[derive(Deserialize)]
struct ProjectHeader {
    format: u32,
    head: u64,
    revisions: Vec<RevisionHeader>,
    checkpoints: BTreeMap<String, u64>,
}

#[derive(Deserialize)]
struct RevisionHeader {
    parent: Option<u64>,
    #[serde(rename = "board")]
    _board: IgnoredAny,
}

/// Read the committed topology without building board values or acquiring a write lock.
pub(crate) fn read(path: &Path) -> Result<Value> {
    let project = match File::open(path) {
        Ok(file) => serde_json::from_reader::<_, ProjectHeader>(BufReader::new(file))?,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(json!({"format":super::TWO_LAYER_FORMAT,"revision":0,
                "revisions":[{"revision":0,"parent":null}],"checkpoints":{}}));
        }
        Err(error) => return Err(error.into()),
    };
    let [minimum, maximum] = super::supported_format_range();
    if !(minimum..=maximum).contains(&project.format)
        || !super::valid_topology(
            project.head,
            project.revisions.iter().map(|entry| entry.parent),
            &project.checkpoints,
        )
    {
        return Err("invalid or unsupported Etchline project metadata".into());
    }
    let revisions: Vec<_> = project
        .revisions
        .iter()
        .enumerate()
        .map(|(revision, entry)| json!({"revision":revision,"parent":entry.parent}))
        .collect();
    Ok(
        json!({"format":project.format,"revision":project.head,"revisions":revisions,
        "checkpoints":project.checkpoints}),
    )
}
