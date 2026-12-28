use super::{Engine, file_and_lock, overlaps, resolve_destination, resolve_suffix};
use crate::library::{Catalog, Key, Lifecycle, Metadata, Part, PinMapping, UpgradePreview};
use crate::model::{Board, Result};
use crate::project::read_snapshot;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct KeepLocalPart {
    key: Key,
    local_sha256: String,
    incoming_sha256: String,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Request {
    Publish {
        catalog: usize,
        revision: u64,
        component: String,
        key: Key,
        #[serde(default)]
        metadata: Box<Metadata>,
        model: Option<PathBuf>,
        #[serde(default)]
        preview: bool,
    },
    WriteReducedCatalog {
        catalog: usize,
        path: PathBuf,
    },
    UnusedRevisions {
        revision: Option<u64>,
    },
    ExportProjectPack {
        revision: Option<u64>,
        path: PathBuf,
        catalog: Option<usize>,
        #[serde(default)]
        preview: bool,
    },
    AuditDependencies {
        revision: Option<u64>,
        catalog: usize,
    },
    DependencyManifest {
        revision: Option<u64>,
        path: Option<PathBuf>,
    },
    Consumers {
        revision: Option<u64>,
        key: Key,
    },
    PreviewUpgrade {
        revision: Option<u64>,
        reference: String,
        target: Key,
        catalog: Option<usize>,
        pin_map: Option<Vec<PinMapping>>,
    },
    ReviewUpgradeBatch {
        revision: Option<u64>,
        upgrades: Vec<UpgradeChoice>,
        #[serde(default)]
        evidence: bool,
    },
    PreviewPackSync {
        before: PathBuf,
        after: PathBuf,
        before_revision: u32,
        after_revision: u32,
        project_revision: Option<u64>,
        #[serde(default)]
        evidence: bool,
    },
    EvaluateFork {
        catalog: usize,
        key: Key,
        #[serde(default)]
        evidence: bool,
    },
    Compare {
        catalog: usize,
        from: Key,
        to: Key,
    },
    ImportPack {
        catalog: usize,
        path: PathBuf,
        keep_local: Option<KeepLocalPart>,
        #[serde(default)]
        review_evidence: bool,
        #[serde(default)]
        preview: bool,
    },
    ExportPack {
        catalog: usize,
        path: PathBuf,
        parts: Vec<Key>,
        #[serde(default)]
        preview: bool,
    },
    Unpublish {
        catalog: usize,
        key: Key,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UsePart {
    op: UseOp,
    part: String,
    library_revision: u32,
    catalog: Option<usize>,
}

#[derive(Deserialize)]
enum UseOp {
    #[serde(rename = "use_part")]
    UsePart,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UpgradePart {
    op: UpgradeOp,
    reference: String,
    from: Key,
    target: Key,
    catalog: Option<usize>,
    pin_map: Option<Vec<PinMapping>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum UpgradeOp {
    UpgradePart,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UpgradeParts {
    op: UpgradePartsOp,
    upgrades: Vec<UpgradeChoice>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum UpgradePartsOp {
    UpgradeParts,
}

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UpgradeChoice {
    reference: String,
    from: Key,
    target: Key,
    catalog: Option<usize>,
    pin_map: Option<Vec<PinMapping>>,
}

#[derive(Debug, serde::Serialize)]
struct UpgradeIdentity {
    reference: String,
    from: Key,
    target: Key,
}

#[derive(Debug)]
pub(super) struct UpgradeBatchRejection {
    unapplied: Vec<UpgradeIdentity>,
    rejected: UpgradeIdentity,
    cause: Box<dyn std::error::Error>,
}

impl std::fmt::Display for UpgradeBatchRejection {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.cause, formatter)
    }
}

impl std::error::Error for UpgradeBatchRejection {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.cause.as_ref())
    }
}

impl UpgradeBatchRejection {
    pub(super) fn receipt(&self) -> Value {
        json!({"outcome":"rolled_back","unapplied":self.unapplied,"rejected":self.rejected,
            "rule":"all_batch_upgrades_must_succeed","reason": self.cause.to_string()})
    }
}

fn catalog_sync_changes(baseline: &Catalog, candidate: &Catalog) -> Result<Vec<Value>> {
    use std::collections::{BTreeMap, BTreeSet};
    let mut previous = BTreeMap::new();
    let mut incoming = BTreeMap::new();
    for part in baseline.parts() {
        previous.insert(part.key.qualified(), part);
    }
    for part in candidate.parts() {
        incoming.insert(part.key.qualified(), part);
    }
    let package_ids: BTreeSet<_> = previous.keys().chain(incoming.keys()).collect();
    let mut rows = Vec::new();
    for id in package_ids {
        let old = previous.get(id);
        let new = incoming.get(id);
        let change = match (old, new) {
            (None, Some(_)) => Some("add"),
            (Some(_), None) => Some("remove"),
            (Some(old), Some(new)) if old.geometry_identity()? != new.geometry_identity()? => {
                Some("geometry_change")
            }
            _ => None,
        };
        if let Some(change) = change {
            let describe = |part: &&Part| -> Result<Value> {
                let measurements: BTreeMap<_, _> = part
                    .footprint
                    .pads
                    .iter()
                    .map(|(pad, geometry)| {
                        (
                            pad,
                            json!({"at_um":geometry.a,"diameter_um":geometry.diameter}),
                        )
                    })
                    .collect();
                Ok(json!({"geometry_sha256":part.geometry_identity()?,
                    "pad_count":measurements.len(),"pads":measurements,
                    "source":part.footprint.source}))
            };
            rows.push(json!({"package":id,"change":change,
                "rule":"compare_latest_numeric_revision_per_qualified_package",
                "before":old.map(|part| &part.key),"after":new.map(|part| &part.key),
                "before_inputs":old.map(describe).transpose()?,
                "after_inputs":new.map(describe).transpose()?}));
        }
    }
    Ok(rows)
}

impl Engine {
    pub(super) fn model_catalogs(&self, board: &Board) -> Vec<Catalog> {
        if !board.components.values().any(|component| {
            board
                .library_part(&component.part, component.library_revision)
                .is_some_and(|part| part.model.is_some())
        }) {
            return Vec::new();
        }
        self.catalogs
            .iter()
            .filter_map(|path| Catalog::open(path).ok())
            .collect()
    }

    pub(super) fn library(&self, request: Request) -> Result<Value> {
        match request {
            Request::Publish {
                catalog,
                revision,
                component,
                key,
                metadata,
                model,
                preview,
            } => {
                let path = self.catalog_path(catalog)?;
                key.validate()?;
                let project = read_snapshot(&self.project)?;
                let incoming = Catalog::capture(
                    project.board(revision)?,
                    &component,
                    key.clone(),
                    *metadata,
                    model.as_deref(),
                )?;
                let added = update(path, incoming, preview)?;
                Ok(
                    json!({"catalog":catalog,"part":key.qualified(),"library_revision":key.revision,
                    "preview":preview,"added":added}),
                )
            }
            Request::WriteReducedCatalog { catalog, path } => {
                let local = Catalog::open(self.catalog_path(catalog)?)?;
                let destination = self.pack_destination(&path)?;
                let project = read_snapshot(&self.project)?;
                let mut retained = Vec::new();
                for (key, revisions) in project.retained_library_use()? {
                    let published = local
                        .get(&key)
                        .ok_or_else(|| format!("catalog is missing retained revision {key}"))?;
                    for revision in revisions {
                        let saved = project
                            .board(revision)?
                            .library_part(&key.qualified(), key.revision);
                        if saved != Some(published) {
                            return Err(format!(
                                "catalog drift for {key} in project revision {revision}"
                            )
                            .into());
                        }
                    }
                    retained.push(key);
                }
                let count = local.write_reduced_copy(&retained, &destination)?;
                Ok(json!({"catalog":catalog,"path":destination,"count":count,"retained":retained}))
            }
            Request::Unpublish { catalog, key } => {
                let changed = Catalog::unpublish(self.catalog_path(catalog)?, &key)?;
                Ok(json!({"catalog":catalog,"key":key,"unpublished":changed}))
            }
            Request::UnusedRevisions { revision } => {
                let project = read_snapshot(&self.project)?;
                let revision = revision.unwrap_or(project.head());
                let board = project.board(revision)?;
                let active = board.external_part_revisions()?;
                let history = project.retained_library_use()?;
                let mut unused = Vec::new();
                let mut retained = Vec::new();
                for part in board
                    .library
                    .values()
                    .flat_map(|revisions| revisions.values())
                {
                    if active.contains(&part.key) {
                        continue;
                    }
                    if let Some(revisions) = history.get(&part.key) {
                        retained.push(json!({"key":part.key,"project_revisions":revisions}));
                    } else {
                        unused.push(&part.key);
                    }
                }
                Ok(json!({"revision":revision,"unused":unused,"retained_by_history":retained}))
            }
            Request::ExportProjectPack {
                revision,
                path,
                catalog,
                preview,
            } => {
                let project = read_snapshot(&self.project)?;
                let revision = revision.unwrap_or(project.head());
                let catalogs = if let Some(index) = catalog {
                    vec![(index, Catalog::open(self.catalog_path(index)?)?)]
                } else {
                    self.open_catalogs()?
                };
                let path = self.pack_destination(&path)?;
                let (count, bytes) = Catalog::export_project_pack(
                    project.board(revision)?,
                    catalogs.iter().map(|(_, local)| local),
                    &path,
                    preview,
                )?;
                Ok(
                    json!({"revision":revision,"pack":path,"count":count,"bytes":bytes,"preview":preview}),
                )
            }
            Request::AuditDependencies { revision, catalog } => {
                let path = self.catalog_path(catalog)?;
                let local = Catalog::open(path)?;
                let project = read_snapshot(&self.project)?;
                let revision = revision.unwrap_or(project.head());
                let manifest = crate::library::DependencyManifest::new(project.board(revision)?)?;
                let audit = manifest.audit(&local)?;
                Ok(
                    json!({"revision":revision,"catalog":catalog,"catalog_present":path.is_file(),"dependencies":audit}),
                )
            }
            Request::DependencyManifest { revision, path } => {
                let project = read_snapshot(&self.project)?;
                let revision = revision.unwrap_or(project.head());
                let manifest = crate::library::DependencyManifest::new(project.board(revision)?)?;
                let path = path.map(|path| self.pack_destination(&path)).transpose()?;
                if let Some(path) = &path {
                    crate::project::publish_atomic(path, |file| {
                        serde_json::to_writer_pretty(file, &manifest)?;
                        Ok(())
                    })?;
                }
                Ok(json!({"revision":revision,"manifest":manifest,"path":path}))
            }
            Request::Consumers { revision, key } => {
                let project = read_snapshot(&self.project)?;
                let revision = revision.unwrap_or(project.head());
                let consumers = project.board(revision)?.library_consumers(&key)?;
                Ok(json!({"revision":revision,"key":key,"consumers":consumers}))
            }
            Request::PreviewUpgrade {
                revision,
                reference,
                target,
                catalog,
                pin_map,
            } => {
                let project = read_snapshot(&self.project)?;
                let revision = revision.unwrap_or(project.head());
                let board = project.board(revision)?;
                let after = self.upgrade_target(board, &target, catalog)?;
                let preview = UpgradePreview::new(board, &reference, &after, pin_map.as_deref())?;
                Ok(json!({"revision":revision,"upgrade":preview}))
            }
            Request::ReviewUpgradeBatch {
                revision,
                upgrades,
                evidence,
            } => {
                let project = read_snapshot(&self.project)?;
                let revision = revision.unwrap_or(project.head());
                let selected = project.board(revision)?;
                let replay = if evidence {
                    if upgrades.iter().any(|upgrade| {
                        upgrade.catalog.is_some()
                            || selected
                                .library_part(&upgrade.target.qualified(), upgrade.target.revision)
                                .is_none()
                    }) {
                        return Err("portable batch review requires target revisions embedded in the project".into());
                    }
                    Some(json!({"action":"review_upgrade_batch","revision":0,"upgrades":upgrades}))
                } else {
                    None
                };
                let mut candidate = selected.clone();
                let input = UpgradeParts {
                    op: UpgradePartsOp::UpgradeParts,
                    upgrades,
                };
                let decision = match self.upgrade_parts(&mut candidate, input) {
                    Ok(()) => json!({"outcome":"ready"}),
                    Err(error) => match error.downcast_ref::<UpgradeBatchRejection>() {
                        Some(rollback) => rollback.receipt(),
                        None => return Err(error),
                    },
                };
                let mut report =
                    json!({"revision":revision,"decision":decision,"project_modified":false});
                if let Some(request) = replay {
                    report["evidence"] = self.publish_review_evidence(
                        "library-batch-review",
                        &project,
                        revision,
                        request,
                        serde_json::to_string_pretty(&report)?,
                    )?;
                }
                Ok(report)
            }
            Request::PreviewPackSync {
                before,
                after,
                before_revision,
                after_revision,
                project_revision,
                evidence,
            } => {
                if before_revision >= after_revision || before_revision == 0 {
                    return Err("pack sync requires positive, increasing revisions".into());
                }
                let (baseline, baseline_bytes) = Catalog::capture_pack(&before)?;
                let (candidate, candidate_bytes) = Catalog::capture_pack(&after)?;
                let mut differences = catalog_sync_changes(&baseline, &candidate)?;
                let mut application = Vec::new();
                let project = project_revision
                    .map(|_| read_snapshot(&self.project))
                    .transpose()?;
                let board = project
                    .as_ref()
                    .zip(project_revision)
                    .map(|(project, revision)| project.board(revision))
                    .transpose()?;
                for row in &mut differences {
                    let mut pinned = Vec::new();
                    if let Some(board) = board
                        && !row["before"].is_null()
                    {
                        let key: Key = serde_json::from_value(row["before"].clone())?;
                        pinned = board.library_consumers(&key)?;
                    }
                    if pinned.is_empty() {
                        application.push(row["package"].clone());
                    }
                    row["eligible"] = json!(pinned.is_empty());
                    row["pinned_consumers"] = json!(pinned);
                }
                let mut report = json!({"before_revision":before_revision,"after_revision":after_revision,
                    "project_revision":project_revision,"apply_set":application,
                    "differences":differences});
                if evidence {
                    report["evidence"] =
                        self.publish_pack_sync_evidence(baseline_bytes, candidate_bytes, &report)?;
                }
                Ok(report)
            }
            Request::EvaluateFork {
                catalog,
                key,
                evidence,
            } => {
                let input = Catalog::open(self.catalog_path(catalog)?)?;
                let fork = input.get(&key).ok_or("unknown saved fork")?;
                let mut sources = fork.metadata.sources.iter().filter_map(|source| {
                    source
                        .document
                        .strip_prefix("library:")
                        .map(|part| (part, source))
                });
                let (name, reference) = sources.next().ok_or("missing persisted fork source")?;
                if sources.next().is_some() {
                    return Err("fork has more than one persisted library source".into());
                }
                let revision = reference
                    .revision
                    .as_deref()
                    .ok_or("missing fork source revision")?
                    .parse()?;
                let source_key = Key::parse(name, revision)?;
                if source_key == key {
                    return Err("fork source must be a different saved part revision".into());
                }
                let source = input
                    .get(&source_key)
                    .ok_or("saved fork source is missing from the catalog")?;
                let source_identity = source.geometry_identity()?;
                let geometry_identity = fork.geometry_identity()?;
                let ids: std::collections::BTreeSet<_> = source
                    .footprint
                    .pads
                    .keys()
                    .chain(fork.footprint.pads.keys())
                    .collect();
                let pad_changes: Vec<_> = ids
                    .into_iter()
                    .filter_map(|id| {
                        let current = source.footprint.pads.get(id);
                        let modified = fork.footprint.pads.get(id);
                        let measured = |pad: &crate::model::PadSpec| {
                            json!({
                                "at_um":pad.a,"diameter_um":pad.diameter,"drill_um":pad.drill
                            })
                        };
                        (current != modified).then(|| {
                            json!({"pad":id,
                        "source":current.map(measured),"fork":modified.map(measured)})
                        })
                    })
                    .collect();
                let mut report = json!({"key":key,"package":fork.metadata.package,
                    "lineage_rule":"saved_library_source_key",
                    "source_reference":reference,"source_lifecycle":source.metadata.lifecycle,
                    "pad_changes":pad_changes,
                    "source_key":source_key,"source_revision":revision,
                    "source_geometry_sha256":source_identity,"geometry_sha256":geometry_identity,
                    "geometry_changed":source_identity != geometry_identity});
                if evidence {
                    report["evidence"] =
                        self.publish_library_fork_evidence(&input, &key, &report)?;
                }
                Ok(report)
            }
            Request::Compare { catalog, from, to } => {
                let local = Catalog::open(self.catalog_path(catalog)?)?;
                Ok(serde_json::to_value(local.compare(&from, &to)?)?)
            }
            Request::ImportPack {
                catalog,
                path,
                keep_local,
                review_evidence,
                preview,
            } => {
                if review_evidence && !preview {
                    return Err("library import review evidence requires preview".into());
                }
                if keep_local.is_some() && !preview {
                    return Err("keep_local records a read-only import review decision".into());
                }
                let destination = self.catalog_path(catalog)?;
                let (incoming, incoming_bytes) = Catalog::capture_pack(&path)?;
                let count = incoming.parts().len();
                let parts: Vec<_> = incoming
                    .parts()
                    .iter()
                    .take(20)
                    .map(|part| part.key.clone())
                    .collect();
                if preview {
                    let local = Catalog::open(destination)?;
                    let plan = local.check_pack(&incoming);
                    let added = if plan.part_conflicts.is_empty() && plan.model_conflicts.is_empty()
                    {
                        plan.insert.len()
                    } else {
                        0
                    };
                    let mut report = json!({"catalog":catalog,"count":count,"parts":parts,
                        "preview":true,"added":added,"plan":plan});
                    if !plan.part_conflicts.is_empty() {
                        let row = |part: &Part| -> Result<Value> {
                            use sha2::{Digest, Sha256};
                            let pads: std::collections::BTreeMap<_,_> = part.footprint.pads.iter()
                                .map(|(id, geometry)| (id, json!({
                                    "at_um":geometry.a,"diameter_um":geometry.diameter,"drill_um":geometry.drill
                                }))).collect();
                            Ok(json!({
                                "footprint_source":part.footprint.source,
                                "sources":part.metadata.sources,
                                "record_sha256":format!("{:x}",Sha256::digest(serde_json::to_vec(part)?)),
                                "pad_count":pads.len(),"pads":pads
                            }))
                        };
                        let mut conflicts = Vec::new();
                        for key in &plan.part_conflicts {
                            let known = local.get(key).ok_or("missing local conflict record")?;
                            let proposed = incoming
                                .get(key)
                                .ok_or("missing incoming conflict record")?;
                            conflicts.push(
                                json!({"key":key,"rule":"immutable_key_requires_identical_content",
                                "local":row(known)?,"incoming":row(proposed)?}),
                            );
                        }
                        report["part_conflict_details"] = json!(conflicts);
                    }
                    if let Some(choice) = keep_local {
                        let key = json!(choice.key);
                        let row = report["part_conflict_details"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .find(|row| row["key"] == key)
                            .ok_or("keep_local requires a currently conflicting part key")?;
                        if row["local"]["record_sha256"] != choice.local_sha256
                            || row["incoming"]["record_sha256"] != choice.incoming_sha256
                        {
                            return Err(
                                "keep_local requires the current reviewed record identities".into(),
                            );
                        }
                        report["decision"] = json!({"selected":"local","retained":choice});
                    }
                    if review_evidence {
                        report["review_evidence"] =
                            self.publish_library_import_evidence(&local, incoming_bytes, &report)?;
                    }
                    return Ok(report);
                }
                let added = Catalog::commit(destination, incoming)?;
                Ok(
                    json!({"catalog":catalog,"count":count,"parts":parts,"preview":preview,"added":added}),
                )
            }
            Request::ExportPack {
                catalog,
                path,
                parts,
                preview,
            } => {
                let catalog = Catalog::open(self.catalog_path(catalog)?)?;
                let path = self.pack_destination(&path)?;
                let bytes = catalog.export_pack(&parts, &path, preview)?;
                Ok(json!({"pack":path,"count":parts.len(),"bytes":bytes,"preview":preview}))
            }
        }
    }

    fn publish_pack_sync_evidence(
        &self,
        before: Vec<u8>,
        after: Vec<u8>,
        report: &Value,
    ) -> Result<Value> {
        use sha2::{Digest, Sha256};
        let project = read_snapshot(&self.project)?;
        let original = report["project_revision"].as_u64();
        let revision = original.unwrap_or(project.head());
        let snapshot = project.single_revision_snapshot(revision)?;
        let request = serde_json::to_vec_pretty(&json!({"action":"preview_pack_sync",
            "before":"before.zip","after":"after.zip","project_revision":original.map(|_| 0),
            "before_revision":report["before_revision"],"after_revision":report["after_revision"]}))?;
        let outcome = serde_json::to_vec_pretty(report)?;
        let manifest = serde_json::to_vec_pretty(&json!({
            "schema_version":1,"source":project.snapshot_identity(revision)?,
            "snapshot":"project.etch","request":"request.json","report":"review.json",
            "members":{"before.zip":format!("{:x}",Sha256::digest(&before)),
                "after.zip":format!("{:x}",Sha256::digest(&after)),"request.json":format!("{:x}",Sha256::digest(&request)),
                "review.json":format!("{:x}",Sha256::digest(&outcome))}
        }))?;
        let digest = Sha256::digest(&manifest);
        let path = self.output_path(&format!("library-pack-sync-{digest:x}.zip"))?;
        let members = std::collections::BTreeMap::from([
            ("manifest.json".into(), manifest),
            ("project.etch".into(), serde_json::to_vec(&snapshot)?),
            ("before.zip".into(), before),
            ("after.zip".into(), after),
            ("request.json".into(), request),
            ("review.json".into(), outcome),
        ]);
        crate::fab::publish_binary_archive(&path, &members)?;
        Ok(crate::native_path::encode(&path))
    }

    fn publish_library_fork_evidence(
        &self,
        catalog: &Catalog,
        key: &Key,
        report: &Value,
    ) -> Result<Value> {
        use sha2::{Digest, Sha256};
        let project = read_snapshot(&self.project)?;
        let revision = project.head();
        let snapshot = project.single_revision_snapshot(revision)?;
        let catalog = catalog.evidence_snapshot()?;
        let report_bytes = serde_json::to_vec_pretty(report)?;
        let manifest = json!({
            "schema_version":1,"source":project.snapshot_identity(revision)?,
            "source_key":report["source_key"],"fork_key":key,
            "catalog":"fork.catalog.json","project":"project.etch","report":"review.json","request":"request.json",
            "catalog_sha256":format!("{:x}",Sha256::digest(&catalog)),
            "report_sha256":format!("{:x}",Sha256::digest(&report_bytes))
        });
        let manifest = serde_json::to_vec_pretty(&manifest)?;
        let digest = Sha256::digest(&manifest);
        let request = json!({"action":"evaluate_fork","catalog":0,"key":key});
        let files = std::collections::BTreeMap::from([
            ("manifest.json".into(), manifest),
            ("project.etch".into(), serde_json::to_vec(&snapshot)?),
            ("fork.catalog.json".into(), catalog),
            ("request.json".into(), serde_json::to_vec_pretty(&request)?),
            ("review.json".into(), report_bytes),
        ]);
        let destination = self.output_path(&format!("library-fork-review-{digest:x}.zip"))?;
        crate::fab::publish_binary_archive(&destination, &files)?;
        Ok(crate::native_path::encode(&destination))
    }

    fn publish_library_import_evidence(
        &self,
        local: &Catalog,
        incoming: Vec<u8>,
        report: &Value,
    ) -> Result<Value> {
        use sha2::{Digest, Sha256};
        let project = read_snapshot(&self.project)?;
        let revision = project.head();
        let snapshot = project.single_revision_snapshot(revision)?;
        let local_catalog = local.evidence_snapshot()?;
        let mut request =
            json!({"action":"import_pack","catalog":0,"path":"incoming.zip","preview":true});
        if let Some(decision) = report.get("decision") {
            request["keep_local"] = decision["retained"].clone();
        }
        let request = serde_json::to_vec_pretty(&request)?;
        let outcome = serde_json::to_vec_pretty(report)?;
        let manifest = json!({
            "schema_version":1,"source":project.snapshot_identity(revision)?,
            "snapshot":"project.etch","catalog":"local.catalog.json","pack":"incoming.zip",
            "request":"request.json","report":"review.json",
            "source_catalog_index":report["catalog"],
            "catalog_sha256":format!("{:x}",Sha256::digest(&local_catalog)),
            "pack_sha256":format!("{:x}",Sha256::digest(&incoming)),
            "request_sha256":format!("{:x}",Sha256::digest(&request)),
            "report_sha256":format!("{:x}",Sha256::digest(&outcome))
        });
        let manifest = serde_json::to_vec_pretty(&manifest)?;
        let digest = Sha256::digest(&manifest);
        let path = self.output_path(&format!("library-import-review-{digest:x}.zip"))?;
        let files = std::collections::BTreeMap::from([
            ("manifest.json".into(), manifest),
            ("project.etch".into(), serde_json::to_vec(&snapshot)?),
            ("local.catalog.json".into(), local_catalog),
            ("incoming.zip".into(), incoming),
            ("request.json".into(), request),
            ("review.json".into(), outcome),
        ]);
        crate::fab::publish_binary_archive(&path, &files)?;
        Ok(crate::native_path::encode(&path))
    }

    pub(super) fn upgrade_part(&self, board: &mut Board, request: UpgradePart) -> Result<()> {
        let UpgradePart {
            op: UpgradeOp::UpgradePart,
            reference,
            from,
            target,
            catalog,
            pin_map,
        } = request;
        let target = self.upgrade_target(board, &target, catalog)?;
        UpgradePreview::apply_upgrade(board, &reference, &from, target, pin_map.as_deref())
    }

    pub(super) fn upgrade_parts(&self, board: &mut Board, request: UpgradeParts) -> Result<()> {
        let UpgradeParts {
            op: UpgradePartsOp::UpgradeParts,
            upgrades,
        } = request;
        if upgrades.is_empty() || upgrades.len() > 512 {
            return Err("upgrade 1 to 512 selected references".into());
        }
        let mut unique = std::collections::BTreeSet::new();
        let mut candidate = board.clone();
        let mut unapplied = Vec::new();
        for upgrade in upgrades {
            if !unique.insert(upgrade.reference.clone()) {
                return Err(format!(
                    "component {} appears twice in the upgrade batch",
                    upgrade.reference
                )
                .into());
            }
            let identity = UpgradeIdentity {
                reference: upgrade.reference,
                from: upgrade.from,
                target: upgrade.target,
            };
            let result = self
                .upgrade_target(&candidate, &identity.target, upgrade.catalog)
                .and_then(|target| {
                    UpgradePreview::apply_upgrade(
                        &mut candidate,
                        &identity.reference,
                        &identity.from,
                        target,
                        upgrade.pin_map.as_deref(),
                    )
                });
            if let Err(cause) = result {
                return Err(Box::new(UpgradeBatchRejection {
                    unapplied,
                    rejected: identity,
                    cause,
                }));
            }
            unapplied.push(identity);
        }
        *board = candidate;
        Ok(())
    }

    fn upgrade_target(&self, board: &Board, key: &Key, catalog: Option<usize>) -> Result<Part> {
        key.validate()?;
        let embedded = board.library_part(&key.qualified(), key.revision);
        if catalog.is_none()
            && let Some(part) = embedded
        {
            return Ok(part.clone());
        }
        let catalogs = if let Some(index) = catalog {
            vec![(index, Catalog::open(self.catalog_path(index)?)?)]
        } else {
            self.open_catalogs()?
        };
        let part = Catalog::resolve(
            catalogs.iter().map(|(index, catalog)| (*index, catalog)),
            key,
        )?;
        if embedded.is_some_and(|existing| existing != part) {
            return Err(format!("project revision conflict for {key}").into());
        }
        Ok(part.clone())
    }

    fn catalog_path(&self, index: usize) -> Result<&Path> {
        self.catalogs
            .get(index)
            .map(PathBuf::as_path)
            .ok_or_else(|| {
                format!("unknown catalog index {index}; configure paths with --catalog").into()
            })
    }

    pub(super) fn open_catalogs(&self) -> Result<Vec<(usize, Catalog)>> {
        self.catalogs
            .iter()
            .enumerate()
            .map(|(index, path)| {
                Catalog::open(path)
                    .map(|catalog| (index, catalog))
                    .map_err(|error| {
                        format!("catalog {index} ({}): {error}", path.display()).into()
                    })
            })
            .collect()
    }

    pub(super) fn use_part(&self, board: &mut Board, request: UsePart) -> Result<()> {
        let UsePart {
            op: UseOp::UsePart,
            part,
            library_revision,
            catalog,
        } = request;
        let key = Key::parse(&part, library_revision)?;
        if let Some(index) = catalog {
            let local = Catalog::open(self.catalog_path(index)?)?;
            let part = Catalog::resolve(std::iter::once((index, &local)), &key)?;
            if part.metadata.lifecycle == Lifecycle::Obsolete {
                return Err(format!(
                    "catalog revision {key} is no longer available for new placement"
                )
                .into());
            }
            return board.embed_library_part(part.clone());
        }
        let catalogs = self.open_catalogs()?;
        let part = Catalog::resolve(
            catalogs.iter().map(|(index, catalog)| (*index, catalog)),
            &key,
        )?;
        if part.metadata.lifecycle == Lifecycle::Obsolete {
            return Err(
                format!("catalog revision {key} is no longer available for new placement").into(),
            );
        }
        board.embed_library_part(part.clone())
    }

    fn pack_destination(&self, path: &Path) -> Result<PathBuf> {
        let path = resolve_destination(&std::path::absolute(path)?)?;
        let mut project_files = file_and_lock(&self.project)?.to_vec();
        project_files.push(resolve_suffix(&self.project, ".pending")?);
        if project_files.iter().any(|file| overlaps(file, &path)) {
            return Err("pack destination overlaps a project file".into());
        }
        self.check_catalog_output(&path)?;
        Ok(path)
    }

    pub(super) fn check_catalog_output(&self, path: &Path) -> Result<()> {
        for reserved in &self.catalogs {
            if file_and_lock(reserved)?
                .iter()
                .any(|file| overlaps(file, path))
            {
                return Err("output overlaps a catalog file or lock".into());
            }
        }
        Ok(())
    }
}

fn update(path: &Path, incoming: Catalog, preview: bool) -> Result<usize> {
    if preview {
        Catalog::preview(path, incoming)
    } else {
        Catalog::commit(path, incoming)
    }
}
