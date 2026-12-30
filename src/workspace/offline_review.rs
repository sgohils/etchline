mod links;
mod notes;

pub use links::SetOfflinePortableLinks;
pub use notes::SetOfflineNoteMerge;

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct OfflineReview {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    manifests: BTreeMap<String, ArtifactManifest>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    note_merges: BTreeMap<String, notes::NoteMerge>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    portable_links: BTreeMap<String, links::PortableLinks>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ArtifactManifest {
    bundle_id: String,
    relative_root: String,
    members: BTreeMap<String, ArtifactMember>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ArtifactMember {
    member_role: String,
    relative_path: String,
    declared_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    digest: Option<ContentDigest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    membership: Option<Membership>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Requirement {
    Required,
    Optional,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Membership {
    membership_requirement: Requirement,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ContentDigest {
    digest_value: String,
}

impl ContentDigest {
    fn validate(&self) -> Result<()> {
        if self.digest_value.len() != 64
            || !self
                .digest_value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err("digest_value must contain 64 lowercase SHA-256 hexadecimal digits".into());
        }
        Ok(())
    }
}

fn validate_relative_path(path: &str) -> Result<()> {
    if !(1..=512).contains(&path.len())
        || !super::is_relative_file(Path::new(path))
        || path.contains(['\\', ':'])
        || path.chars().any(char::is_control)
        || path.split('/').any(|part| {
            part.is_empty() || part == "." || part == ".." || part.ends_with(['.', ' '])
        })
    {
        return Err(format!("expected a portable workspace-relative path, got {path:?}").into());
    }
    Ok(())
}

impl ArtifactManifest {
    fn validate(&self) -> Result<()> {
        id(&self.bundle_id)?;
        validate_relative_path(&self.relative_root)?;
        if !(1..=128).contains(&self.members.len()) {
            return Err("artifact manifest requires 1 to 128 members".into());
        }
        let mut paths = BTreeSet::new();
        for (id_value, member) in &self.members {
            id(id_value)?;
            id(&member.member_role)?;
            validate_relative_path(&member.relative_path)?;
            if let Some(digest) = &member.digest {
                digest.validate()?;
            }
            if !paths.insert(member.relative_path.to_lowercase()) {
                return Err(
                    format!("duplicate artifact member path {:?}", member.relative_path).into(),
                );
            }
        }
        Ok(())
    }
}

impl OfflineReview {
    pub(crate) fn has_membership_requirements(&self) -> bool {
        self.manifests.values().any(|manifest| {
            manifest
                .members
                .values()
                .any(|member| member.membership.is_some())
        })
    }

    pub(crate) fn has_content_digests(&self) -> bool {
        self.manifests.values().any(|manifest| {
            manifest
                .members
                .values()
                .any(|member| member.digest.is_some())
        })
    }

    pub(crate) fn has_manifests(&self) -> bool {
        !self.manifests.is_empty()
    }

    pub(crate) fn has_note_merges(&self) -> bool {
        !self.note_merges.is_empty()
    }

    pub(crate) fn has_portable_links(&self) -> bool {
        !self.portable_links.is_empty()
    }

    pub(crate) fn is_empty(&self) -> bool {
        !self.has_manifests() && !self.has_note_merges() && !self.has_portable_links()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (id_value, record) in &self.portable_links {
            id(id_value)?;
            record.validate()?;
        }
        for (id_value, record) in &self.note_merges {
            id(id_value)?;
            record.validate()?;
        }
        for (id_value, record) in &self.manifests {
            id(id_value)?;
            record.validate()?;
        }
        Ok(())
    }
}

/// Store an authored local artifact manifest for inventory review.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetOfflineArtifactManifest {
    id: String,
    record: ArtifactManifest,
}

impl SetOfflineArtifactManifest {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.offline_review.manifests.insert(self.id, self.record);
        Ok(())
    }
}

fn rooted_path(base: &Path, relative: &str) -> Result<Option<PathBuf>> {
    validate_relative_path(relative)?;
    match base.join(relative).canonicalize() {
        Ok(resolved) if resolved.starts_with(base) => Ok(Some(resolved)),
        Ok(_) => Err(format!("artifact path {relative:?} resolves outside its local root").into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

struct CapturedFiles {
    files: BTreeMap<String, Vec<u8>>,
    remaining: u64,
}

impl CapturedFiles {
    fn new() -> Self {
        Self {
            files: BTreeMap::new(),
            remaining: 64 * 1024 * 1024,
        }
    }

    fn add(&mut self, name: String, path: PathBuf) -> Result<&[u8]> {
        use std::collections::btree_map::Entry;
        match self.files.entry(name) {
            Entry::Occupied(entry) => Ok(entry.into_mut()),
            Entry::Vacant(entry) => {
                let mut data = Vec::new();
                std::fs::File::open(path)?
                    .take(self.remaining + 1)
                    .read_to_end(&mut data)?;
                self.remaining = self
                    .remaining
                    .checked_sub(data.len() as u64)
                    .ok_or("offline artifact evidence exceeds the 64 MiB file limit")?;
                Ok(entry.insert(data))
            }
        }
    }
}

fn observed_path(root: Option<&Path>, relative: &str) -> Result<Option<PathBuf>> {
    let Some(root) = root else { return Ok(None) };
    let Some(path) = rooted_path(root, relative)? else {
        return Ok(None);
    };
    let metadata = path.metadata()?;
    if !metadata.is_file() {
        return Err(format!("artifact member {relative:?} must be a regular file").into());
    }
    Ok(Some(path))
}

impl OfflineReview {
    pub(crate) fn manifest_report(
        &self,
        revision: u64,
        name: &str,
        project: &Path,
    ) -> Result<serde_json::Value> {
        self.review_manifest(revision, name, project, None)
    }

    pub(crate) fn manifest_evidence(
        &self,
        revision: u64,
        name: &str,
        project: &Path,
    ) -> Result<(serde_json::Value, BTreeMap<String, Vec<u8>>)> {
        let mut captured = CapturedFiles::new();
        let report = self.review_manifest(revision, name, project, Some(&mut captured))?;
        Ok((report, captured.files))
    }

    fn review_manifest(
        &self,
        revision: u64,
        name: &str,
        project: &Path,
        mut files: Option<&mut CapturedFiles>,
    ) -> Result<serde_json::Value> {
        let manifest = self
            .manifests
            .get(name)
            .ok_or_else(|| format!("unknown offline artifact manifest {name:?}"))?;
        let directory = super::project_directory(project)?;
        let root = rooted_path(&directory, &manifest.relative_root)?;
        let mut rows = BTreeMap::new();
        let mut required_missing = Vec::new();
        let mut optional_missing = Vec::new();
        for (id_value, member) in &manifest.members {
            let (observed, observed_digest) = if let Some(files) = files.as_deref_mut() {
                match observed_path(root.as_deref(), &member.relative_path)? {
                    Some(path) => {
                        let data = files.add(
                            format!("{}/{}", manifest.relative_root, member.relative_path),
                            path,
                        )?;
                        let length = data.len() as u64;
                        let digest = member
                            .digest
                            .as_ref()
                            .map(|_| format!("{:x}", Sha256::digest(data)));
                        (Some(length), digest)
                    }
                    None => (None, None),
                }
            } else {
                match observed_path(root.as_deref(), &member.relative_path)? {
                    Some(path) if member.digest.is_some() => {
                        let observed = super::publication::member(&path)?;
                        (Some(observed.bytes), Some(observed.sha256))
                    }
                    Some(path) => (Some(path.metadata()?.len()), None),
                    None => (None, None),
                }
            };
            let status = match observed {
                Some(bytes) if bytes == member.declared_bytes => "matches",
                Some(_) => "length_mismatch",
                None => "missing",
            };
            let mut row = serde_json::json!({"declared_bytes":member.declared_bytes,
                "observed_bytes":observed,"status":status,"input_source":{
                    "bundle_id":manifest.bundle_id,"member_id":id_value,
                    "member_role":member.member_role,"relative_path":member.relative_path}});
            if let Some(digest) = &member.digest {
                let digest_status = match observed_digest.as_deref() {
                    Some(value) if value == digest.digest_value => "matches",
                    Some(_) => "digest_mismatch",
                    None => "missing",
                };
                row["integrity"] = serde_json::json!({"algorithm":"sha256","status":digest_status,
                    "declared":digest.digest_value,"observed":observed_digest,
                    "bundle_id":manifest.bundle_id,"member_id":id_value});
            }
            if let Some(membership) = member.membership {
                row["input_source"]["membership_requirement"] =
                    serde_json::json!(membership.membership_requirement);
                if observed.is_none() {
                    match membership.membership_requirement {
                        Requirement::Required => required_missing.push(id_value),
                        Requirement::Optional => optional_missing.push(id_value),
                    }
                }
            }
            rows.insert(id_value, row);
        }
        let mut report = serde_json::json!({"revision":revision,"record_id":name,"bundle_id":manifest.bundle_id,
            "relative_root":manifest.relative_root,"members":rows});
        if manifest
            .members
            .values()
            .any(|member| member.membership.is_some())
        {
            report["membership"] = serde_json::json!({"required_missing":required_missing,
                "optional_missing":optional_missing,"complete":required_missing.is_empty()});
        }
        Ok(report)
    }
}

impl OfflineReview {
    pub(crate) fn note_merge_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let merge = self
            .note_merges
            .get(name)
            .ok_or_else(|| format!("unknown offline note merge {name:?}"))?;
        Ok(merge.report(revision, name))
    }
}

impl OfflineReview {
    pub(crate) fn portable_links_report(
        &self,
        revision: u64,
        name: &str,
        project: &Path,
    ) -> Result<serde_json::Value> {
        let record = self
            .portable_links
            .get(name)
            .ok_or_else(|| format!("unknown offline portable links {name:?}"))?;
        record.report(revision, name, project, None)
    }

    pub(crate) fn portable_links_evidence(
        &self,
        revision: u64,
        name: &str,
        project: &Path,
    ) -> Result<(serde_json::Value, BTreeMap<String, Vec<u8>>)> {
        let record = self
            .portable_links
            .get(name)
            .ok_or_else(|| format!("unknown offline portable links {name:?}"))?;
        let mut captured = CapturedFiles::new();
        let report = record.report(revision, name, project, Some(&mut captured))?;
        Ok((report, captured.files))
    }
}
