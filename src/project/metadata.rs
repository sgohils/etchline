use crate::model::Result;
use serde::{Deserialize, Serialize, de::IgnoredAny};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufReader, ErrorKind, Read, Seek};
use std::path::Path;

#[derive(Deserialize)]
struct ProjectHeader {
    format: u32,
    head: u64,
    revisions: Vec<RevisionHeader>,
    checkpoints: BTreeMap<String, u64>,
    snapshots: Option<IgnoredAny>,
}

#[derive(Deserialize)]
struct RevisionHeader {
    parent: Option<u64>,
    board: Option<IgnoredAny>,
    snapshot_id: Option<IgnoredAny>,
}

const INDEX_VERSION: u32 = 1;
const INDEX_SUFFIX: &str = ".etchline-topology-index.json";

#[derive(Serialize, Deserialize)]
struct Index {
    version: u32,
    source_sha256: String,
    report_sha256: String,
    report: Value,
}

fn empty_report() -> Value {
    json!({"format":super::TWO_LAYER_FORMAT,"revision":0,
        "revisions":[{"revision":0,"parent":null}],"checkpoints":{}})
}

/// Read the committed topology without building board values or acquiring a write lock.
pub(crate) fn read(path: &Path, cache: bool) -> Result<Value> {
    let source = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(empty_report()),
        Err(error) => return Err(error.into()),
    };
    if !cache {
        return read_header(BufReader::new(source));
    }
    let mut source = BufReader::new(source);
    let mut digest = Sha256::new();
    io::copy(&mut source, &mut digest)?;
    let digest = format!("{:x}", digest.finalize());
    let cache_path = super::sibling(path, INDEX_SUFFIX);
    let cached = File::open(&cache_path)
        .ok()
        .and_then(|file| serde_json::from_reader::<_, Index>(BufReader::new(file)).ok());
    let (mut report, status) = if let Some(index) = cached
        && index.version == INDEX_VERSION
        && index.source_sha256 == digest
        && index.report.is_object()
        && index.report_sha256 == report_digest(&index.report)?
    {
        (index.report, "hit")
    } else {
        source.rewind()?;
        let report = read_header(source)?;
        let index = Index {
            version: INDEX_VERSION,
            source_sha256: digest,
            report_sha256: report_digest(&report)?,
            report,
        };
        super::publish_atomic(&cache_path, |file| {
            serde_json::to_writer(file, &index)?;
            Ok(())
        })?;
        (index.report, "rebuilt")
    };
    report["cache"] = json!({"status":status,"path":crate::native_path::encode(&cache_path)});
    Ok(report)
}

fn report_digest(report: &Value) -> Result<String> {
    let mut digest = Sha256::new();
    serde_json::to_writer(&mut digest, report)?;
    Ok(format!("{:x}", digest.finalize()))
}

fn read_header(reader: impl Read) -> Result<Value> {
    let project: ProjectHeader = serde_json::from_reader(reader)?;
    let [minimum, maximum] = super::supported_format_range();
    let deduplicated = project.format == super::DEDUPLICATED_SNAPSHOT_FORMAT;
    let storage_matches = project.snapshots.is_some() == deduplicated
        && project.revisions.iter().all(|entry| {
            entry.board.is_some() != deduplicated && entry.snapshot_id.is_some() == deduplicated
        });
    if !storage_matches
        || !(minimum..=maximum).contains(&project.format)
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
