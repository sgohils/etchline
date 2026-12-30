use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct OfflineReview {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    manifests: BTreeMap<String, ArtifactManifest>,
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
    pub(crate) fn is_empty(&self) -> bool {
        self.manifests.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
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

fn rooted_path(base: &Path, relative: &str) -> Result<Option<std::path::PathBuf>> {
    validate_relative_path(relative)?;
    match base.join(relative).canonicalize() {
        Ok(resolved) if resolved.starts_with(base) => Ok(Some(resolved)),
        Ok(_) => Err(format!("artifact path {relative:?} resolves outside its local root").into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn observed_length(root: Option<&Path>, relative: &str) -> Result<Option<u64>> {
    let Some(root) = root else { return Ok(None) };
    let Some(path) = rooted_path(root, relative)? else {
        return Ok(None);
    };
    let metadata = path.metadata()?;
    if !metadata.is_file() {
        return Err(format!("artifact member {relative:?} must be a regular file").into());
    }
    Ok(Some(metadata.len()))
}

impl OfflineReview {
    pub(crate) fn manifest_report(
        &self,
        revision: u64,
        name: &str,
        project: &Path,
    ) -> Result<serde_json::Value> {
        let manifest = self
            .manifests
            .get(name)
            .ok_or_else(|| format!("unknown offline artifact manifest {name:?}"))?;
        let directory = super::project_directory(project)?;
        let root = rooted_path(&directory, &manifest.relative_root)?;
        let mut rows = BTreeMap::new();
        for (id_value, member) in &manifest.members {
            let observed = observed_length(root.as_deref(), &member.relative_path)?;
            let status = match observed {
                Some(bytes) if bytes == member.declared_bytes => "matches",
                Some(_) => "length_mismatch",
                None => "missing",
            };
            rows.insert(
                id_value,
                serde_json::json!({"declared_bytes":member.declared_bytes,
                "observed_bytes":observed,"status":status,"input_source":{
                    "bundle_id":manifest.bundle_id,"member_id":id_value,
                    "member_role":member.member_role,"relative_path":member.relative_path}}),
            );
        }
        Ok(
            serde_json::json!({"revision":revision,"record_id":name,"bundle_id":manifest.bundle_id,
            "relative_root":manifest.relative_root,"members":rows}),
        )
    }
}
