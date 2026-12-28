use super::model::{MAX_MODEL_BYTES, ModelTriangle, RenderModel};
use super::{Key, Lifecycle, Part};
use crate::model::Result;
use crate::project::publish_atomic;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;

pub(super) const MAX_ENTRIES: usize = 4096;
pub(super) const MAX_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub(super) parts: Vec<Part>,
    pub(super) models: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    catalog: Catalog,
}

#[derive(Debug, Serialize)]
pub struct PackConflicts {
    pub insert: Vec<Key>,
    pub existing: Vec<Key>,
    pub part_conflicts: Vec<Key>,
    pub model_conflicts: Vec<String>,
}

impl Catalog {
    /// Marks a published revision obsolete without erasing its provenance or qualification.
    pub fn unpublish(path: &Path, key: &Key) -> Result<bool> {
        key.validate()?;
        let mut lock_path = path.as_os_str().to_owned();
        lock_path.push(".lock");
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(lock_path)?;
        lock.lock()?;
        let mut catalog = Self::open(path)?;
        let part = catalog
            .parts
            .iter_mut()
            .find(|part| &part.key == key)
            .ok_or_else(|| format!("unknown catalog part {key}"))?;
        if part.metadata.lifecycle == Lifecycle::Obsolete {
            return Ok(false);
        }
        part.metadata.lifecycle = Lifecycle::Obsolete;
        catalog.validate(false)?;
        let bytes = serde_json::to_vec(&Snapshot {
            version: catalog.format_version(),
            catalog,
        })?;
        publish_atomic(path, |output| {
            output.write_all(&bytes)?;
            Ok(())
        })?;
        Ok(true)
    }

    pub fn open(path: &Path) -> Result<Self> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        let snapshot: Snapshot = serde_json::from_slice(&read_limited(file, MAX_BYTES)?)?;
        if !matches!(snapshot.version, 1..=5)
            || snapshot.version < snapshot.catalog.format_version()
        {
            return Err("unsupported catalog version".into());
        }
        let catalog = snapshot.catalog;
        catalog.validate(false)?;
        Ok(catalog)
    }

    pub(crate) fn evidence_snapshot(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(
            &serde_json::json!({"version":self.format_version(),"catalog":self}),
        )?)
    }

    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    pub(super) fn format_version(&self) -> u32 {
        if self.parts.iter().any(|part| {
            part.footprint
                .pads
                .values()
                .any(|pad| pad.apertures.has_face_mask_presence())
        }) {
            return 5;
        }
        if self.parts.iter().any(|part| {
            part.footprint
                .pads
                .values()
                .any(|pad| pad.apertures.has_face_paste())
        }) {
            return 4;
        }
        if self.parts.iter().any(|part| {
            part.footprint
                .pads
                .values()
                .any(|pad| pad.apertures.has_face_mask())
        }) {
            return 3;
        }
        if self.parts.iter().any(|part| {
            part.footprint
                .pads
                .values()
                .any(|pad| !pad.layer_overrides.is_empty())
        }) {
            2
        } else {
            1
        }
    }

    pub fn get(&self, key: &Key) -> Option<&Part> {
        self.parts
            .binary_search_by(|part| part.key.cmp(key))
            .ok()
            .map(|index| &self.parts[index])
    }

    pub fn commit(path: &Path, incoming: Self) -> Result<usize> {
        Self::update(path, incoming, false, false)
    }

    pub fn preview(path: &Path, incoming: Self) -> Result<usize> {
        Self::update(path, incoming, true, false)
    }

    pub fn write_reduced_copy(&self, keys: &[Key], path: &Path) -> Result<usize> {
        if keys.is_empty() {
            return Err("a reduced catalog requires at least one retained part revision".into());
        }
        Self::update(path, self.select(keys)?, false, true)
    }

    fn update(path: &Path, incoming: Self, preview: bool, require_new: bool) -> Result<usize> {
        incoming.validate(true)?;
        let _lock = if preview {
            None
        } else {
            let mut lock_path = path.as_os_str().to_owned();
            lock_path.push(".lock");
            let file = OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(lock_path)?;
            file.lock()?;
            Some(file)
        };
        if require_new && path.try_exists()? {
            return Err("reduced catalog destination already exists".into());
        }
        let mut catalog = Self::open(path)?;
        let existing = catalog.parts.len();
        let existing_models = catalog.models.len();
        catalog.merge(incoming)?;
        let inserted = catalog.parts.len() - existing;
        if inserted > 0 || catalog.models.len() > existing_models {
            let data = serde_json::to_vec(&Snapshot {
                version: catalog.format_version(),
                catalog,
            })?;
            if data.len() > MAX_BYTES {
                return Err("catalog exceeds 64 MiB".into());
            }
            if !preview {
                publish_atomic(path, |out| {
                    out.write_all(&data)?;
                    Ok(())
                })?;
            }
        }
        Ok(inserted)
    }

    pub fn check_pack(&self, incoming: &Self) -> PackConflicts {
        let mut result = PackConflicts {
            insert: Vec::new(),
            existing: Vec::new(),
            part_conflicts: Vec::new(),
            model_conflicts: Vec::new(),
        };
        for part in incoming.parts() {
            match self.get(&part.key) {
                Some(known) if known == part => result.existing.push(part.key.clone()),
                Some(_) => result.part_conflicts.push(part.key.clone()),
                None => result.insert.push(part.key.clone()),
            }
        }
        result.model_conflicts.extend(
            incoming
                .models
                .iter()
                .filter(|(hash, text)| self.models.get(*hash).is_some_and(|known| known != *text))
                .map(|(hash, _)| hash.clone()),
        );
        result
    }

    fn merge(&mut self, incoming: Self) -> Result<()> {
        let report = self.check_pack(&incoming);
        if let Some(key) = report.part_conflicts.first() {
            return Err(format!("revision conflict for {key}").into());
        }
        if let Some(hash) = report.model_conflicts.first() {
            return Err(format!("model content conflict for SHA-256 {hash}").into());
        }
        for part in incoming.parts {
            if let Err(index) = self
                .parts
                .binary_search_by(|known| known.key.cmp(&part.key))
            {
                self.parts.insert(index, part);
            }
        }
        self.models.extend(incoming.models);
        self.validate(true)
    }

    pub(super) fn validate(&self, require_models: bool) -> Result<()> {
        if self.parts.len() > MAX_ENTRIES {
            return Err("catalog exceeds 4,096 revisions".into());
        }
        if self.parts.windows(2).any(|pair| pair[0].key >= pair[1].key) {
            return Err("catalog part revisions must be unique and sorted".into());
        }
        let mut referenced = BTreeSet::new();
        let mut ordering_codes = BTreeMap::<String, (&Part, bool)>::new();
        for part in &self.parts {
            part.validate()?;
            let canonical = part
                .metadata
                .manufacturer_part_number
                .iter()
                .map(String::as_str);
            for (code, alias) in canonical.map(|code| (code, false)).chain(
                part.metadata
                    .manufacturer_aliases
                    .iter()
                    .map(|code| (code.as_str(), true)),
            ) {
                let normalized: String = code
                    .chars()
                    .filter(|character| character.is_ascii_alphanumeric())
                    .flat_map(char::to_uppercase)
                    .collect();
                if let Some((existing, existing_alias)) = ordering_codes.get(&normalized)
                    && (alias || *existing_alias)
                    && existing.key.qualified() != part.key.qualified()
                {
                    let sources = |candidate: &Part| {
                        candidate
                            .metadata
                            .sources
                            .iter()
                            .map(|source| source.document.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    };
                    return Err(format!(
                        "ambiguous manufacturer ordering alias {code}: {} source rows [{}] conflicts with {} source rows [{}]",
                        existing.key,
                        sources(existing),
                        part.key,
                        sources(part)
                    )
                    .into());
                }
                ordering_codes.entry(normalized).or_insert((part, alias));
            }
            if let Some(model) = &part.model {
                if let Some(text) = self.models.get(&model.sha256) {
                    if require_models {
                        model.decode(text)?;
                    } else if text.len() > MAX_MODEL_BYTES {
                        return Err("catalog model exceeds 2 MiB".into());
                    }
                } else if require_models {
                    return Err(format!("missing model for {} ({})", part.key, model.sha256).into());
                }
                referenced.insert(&model.sha256);
            }
        }
        if self
            .models
            .keys()
            .any(|digest| !referenced.contains(digest))
        {
            return Err("catalog has an unreferenced model".into());
        }
        Ok(())
    }

    pub(crate) fn model(&self, part: &Part) -> Option<Vec<ModelTriangle>> {
        let model = part.model.as_ref()?;
        model.decode(self.models.get(&model.sha256)?).ok()
    }

    pub(crate) fn render_model(&self, part: &Part) -> Option<RenderModel> {
        let model = part.model.as_ref()?;
        model.render_model(self.models.get(&model.sha256)?).ok()
    }

    pub(crate) fn model_available(&self, part: &Part) -> bool {
        self.model(part).is_some()
    }

    pub(super) fn select(&self, keys: &[Key]) -> Result<Self> {
        let mut parts = Vec::new();
        let mut models = BTreeMap::new();
        let mut unique = BTreeSet::new();
        for key in keys {
            key.validate()?;
            if !unique.insert(key) {
                return Err(format!("duplicate pack part {key}").into());
            }
            let part = self.get(key).ok_or_else(|| format!("unknown part {key}"))?;
            if let Some(model) = &part.model {
                let asset = self
                    .models
                    .get(&model.sha256)
                    .ok_or_else(|| format!("missing model for {} ({})", part.key, model.sha256))?;
                models.insert(model.sha256.clone(), asset.clone());
            }
            parts.push(part.clone());
        }
        parts.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(Self { parts, models })
    }
}

pub(super) fn read_limited(reader: impl Read, limit: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    reader.take(limit as u64 + 1).read_to_end(&mut data)?;
    if data.len() > limit {
        return Err(format!("file exceeds the {limit}-byte limit").into());
    }
    Ok(data)
}
