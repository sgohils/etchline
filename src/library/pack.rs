use super::catalog::{MAX_BYTES, MAX_ENTRIES, read_limited};
use super::model::{MAX_MODEL_BYTES, digest};
use super::{Catalog, Key, Part};
use crate::model::{FootprintGeometry, PadSpec, Result};
use crate::project::publish_atomic;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Cursor, Write};
use std::path::Path;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const MANIFEST: &str = "manifest.json";
const MANIFEST_LIMIT: usize = 4 * 1024 * 1024;
const PART_LIMIT: usize = 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: String,
    version: u32,
    parts: Vec<Entry>,
    models: Vec<Member>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    geometry: Vec<Member>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    key: Key,
    file: Member,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    geometry_sha256: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Member {
    path: String,
    bytes: usize,
    sha256: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Geometry {
    pads: BTreeMap<String, PadSpec>,
    drawing: FootprintGeometry,
}

fn shareable_geometry(part: &Part) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&Geometry {
        pads: part.footprint.pads.clone(),
        drawing: part.footprint.geometry.clone(),
    })?)
}

impl Part {
    pub(crate) fn geometry_identity(&self) -> Result<String> {
        Ok(digest(&shareable_geometry(self)?))
    }
}

fn part_with_geometry(mut value: Value, geometry: &Geometry) -> Result<Part> {
    let footprint = value["footprint"]
        .as_object_mut()
        .ok_or("missing footprint")?;
    if footprint.contains_key("pads") || footprint.contains_key("geometry") {
        return Err("library pack contains both inline and shared geometry".into());
    }
    footprint.insert("pads".into(), serde_json::to_value(&geometry.pads)?);
    footprint.insert("geometry".into(), serde_json::to_value(&geometry.drawing)?);
    Ok(serde_json::from_value(value)?)
}

impl Member {
    fn new(path: String, data: &[u8]) -> Self {
        Self {
            path,
            bytes: data.len(),
            sha256: digest(data),
        }
    }

    fn read(
        &self,
        archive: &mut ZipArchive<Cursor<&[u8]>>,
        path: &str,
        limit: usize,
    ) -> Result<Vec<u8>> {
        if self.path != path || self.bytes > limit {
            return Err(format!("invalid manifest member {:?}; expected {path}", self.path).into());
        }
        let data = member(archive, path, self.bytes)?;
        if data.len() != self.bytes || digest(&data) != self.sha256 {
            return Err(format!("size or SHA-256 mismatch for {path}").into());
        }
        Ok(data)
    }
}

fn member(archive: &mut ZipArchive<Cursor<&[u8]>>, path: &str, limit: usize) -> Result<Vec<u8>> {
    let file = archive
        .by_name(path)
        .map_err(|error| format!("pack member {path}: {error}"))?;
    if file.name_raw() != path.as_bytes()
        || !file.is_file()
        || file.is_symlink()
        || file.size() > limit as u64
    {
        return Err(format!("invalid or oversized pack member {path}").into());
    }
    read_limited(file, limit)
}

impl Catalog {
    pub fn read_pack(path: &Path) -> Result<Self> {
        Self::capture_pack(path).map(|(pack, _)| pack)
    }

    pub(crate) fn capture_pack(path: &Path) -> Result<(Self, Vec<u8>)> {
        let bytes = read_limited(File::open(path)?, MAX_BYTES)?;
        let pack = Self::read_pack_bytes(&bytes)?;
        Ok((pack, bytes))
    }

    fn read_pack_bytes(bytes: &[u8]) -> Result<Self> {
        let mut zip = ZipArchive::new(Cursor::new(bytes))?;
        check_directory(bytes, &mut zip)?;
        let manifest: Manifest =
            serde_json::from_slice(&member(&mut zip, MANIFEST, MANIFEST_LIMIT)?)?;
        if manifest.format != "etchline-library-pack" || !matches!(manifest.version, 1..=6) {
            return Err("unsupported library pack format or version".into());
        }
        if !(1..=MAX_ENTRIES).contains(&manifest.parts.len())
            || manifest.models.len() > manifest.parts.len()
            || manifest.geometry.len() > manifest.parts.len() / 2
            || zip.len()
                != 1 + manifest.parts.len() + manifest.models.len() + manifest.geometry.len()
            || (manifest.version < 6
                && (!manifest.geometry.is_empty()
                    || manifest
                        .parts
                        .iter()
                        .any(|part| part.geometry_sha256.is_some())))
        {
            return Err("library pack has missing or unexpected members".into());
        }
        let mut expected = BTreeSet::from([MANIFEST.to_owned()]);
        let mut parts = Vec::new();
        let mut models = BTreeMap::new();
        let mut expanded = 0;
        let mut stored_geometry = BTreeMap::<String, (Geometry, usize)>::new();
        for member in manifest.geometry {
            let name = geometry_name(&member.sha256);
            if !valid_digest(&member.sha256) || !expected.insert(name.clone()) {
                return Err("invalid or duplicate pack geometry SHA-256".into());
            }
            count_bytes(&mut expanded, member.bytes)?;
            let asset: Geometry =
                serde_json::from_slice(&member.read(&mut zip, &name, PART_LIMIT)?)?;
            stored_geometry.insert(member.sha256, (asset, 0));
        }
        let mut reconstructed = 0;
        for (index, entry) in manifest.parts.into_iter().enumerate() {
            let name = part_name(index);
            expected.insert(name.clone());
            count_bytes(&mut expanded, entry.file.bytes)?;
            let data = entry.file.read(&mut zip, &name, PART_LIMIT)?;
            let part: Part = if let Some(hash) = entry.geometry_sha256 {
                let (geometry, uses) = stored_geometry
                    .get_mut(&hash)
                    .ok_or_else(|| format!("missing shared geometry {hash} for {}", entry.key))?;
                *uses += 1;
                part_with_geometry(serde_json::from_slice(&data)?, geometry)?
            } else {
                serde_json::from_slice(&data)?
            };
            let bytes = if manifest.version < 6 {
                data.len()
            } else {
                serde_json::to_vec(&part)?.len()
            };
            if bytes > PART_LIMIT {
                return Err("reconstructed library pack part exceeds 1 MiB".into());
            }
            count_bytes(&mut reconstructed, bytes)?;
            if part.key != entry.key {
                return Err(format!("part identity differs from manifest for {name}").into());
            }
            parts.push(part);
        }
        if stored_geometry.values().any(|(_, uses)| *uses < 2) {
            return Err("library pack geometry must be referenced by multiple parts".into());
        }
        for model in manifest.models {
            let name = model_name(&model.sha256);
            if !expected.insert(name.clone()) || !valid_digest(&model.sha256) {
                return Err("invalid or duplicate pack model SHA-256".into());
            }
            count_bytes(&mut expanded, model.bytes)?;
            count_bytes(&mut reconstructed, model.bytes)?;
            let text = String::from_utf8(model.read(&mut zip, &name, MAX_MODEL_BYTES)?)?;
            models.insert(model.sha256, text);
        }
        if zip.file_names().any(|name| !expected.contains(name)) {
            return Err("library pack contains an unexpected path".into());
        }
        let pack = Self { parts, models };
        if manifest.version < pack.format_version() {
            return Err(format!(
                "part geometry requires library pack version {}",
                pack.format_version()
            )
            .into());
        }
        pack.validate(true)?;
        Ok(pack)
    }

    pub fn export_pack(&self, keys: &[Key], path: &Path, preview: bool) -> Result<usize> {
        if !(1..=MAX_ENTRIES).contains(&keys.len()) {
            return Err("select 1 to 4,096 part revisions to export".into());
        }
        let pack = self.select(keys)?;
        pack.validate(true)?;
        let mut manifest = Manifest {
            format: "etchline-library-pack".into(),
            version: pack.format_version(),
            parts: Vec::new(),
            models: Vec::new(),
            geometry: Vec::new(),
        };
        let mut files = BTreeMap::new();
        let mut assets = BTreeMap::<String, (Vec<u8>, usize)>::new();
        let mut identities = Vec::new();
        for part in &pack.parts {
            let data = shareable_geometry(part)?;
            let hash = digest(&data);
            let (stored, count) = assets
                .entry(hash.clone())
                .or_insert_with(|| (data.clone(), 0));
            if *stored != data {
                return Err("shared library geometry digest conflict".into());
            }
            *count += 1;
            identities.push(hash);
        }
        for (hash, (bytes, count)) in &assets {
            if *count < 2 {
                continue;
            }
            let name = geometry_name(hash);
            manifest.geometry.push(Member::new(name.clone(), bytes));
            files.insert(name, bytes.clone());
        }
        if !manifest.geometry.is_empty() {
            manifest.version = 6;
        }
        let mut reconstructed = 0;
        for (index, (part, hash)) in pack.parts.iter().zip(identities).enumerate() {
            let data = serde_json::to_vec(part)?;
            if data.len() > PART_LIMIT {
                return Err("library pack part exceeds 1 MiB".into());
            }
            count_bytes(&mut reconstructed, data.len())?;
            let share = assets[&hash].1 >= 2;
            let data = if share {
                let mut record: Value = serde_json::from_slice(&data)?;
                let footprint = record["footprint"]
                    .as_object_mut()
                    .expect("encoded footprint");
                footprint.remove("pads");
                footprint.remove("geometry");
                serde_json::to_vec(&record)?
            } else {
                data
            };
            let name = part_name(index);
            manifest.parts.push(Entry {
                key: part.key.clone(),
                file: Member::new(name.clone(), &data),
                geometry_sha256: share.then_some(hash),
            });
            files.insert(name, data);
        }
        for (digest, text) in pack.models {
            let name = model_name(&digest);
            let data = text.into_bytes();
            count_bytes(&mut reconstructed, data.len())?;
            manifest.models.push(Member::new(name.clone(), &data));
            files.insert(name, data);
        }
        files.insert(MANIFEST.into(), serde_json::to_vec_pretty(&manifest)?);
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in files {
            zip.start_file(name, SimpleFileOptions::default())?;
            zip.write_all(&data)?;
        }
        let bytes = zip.finish()?.into_inner();
        if bytes.len() > MAX_BYTES {
            return Err("library pack exceeds 64 MiB".into());
        }
        if !preview {
            publish_atomic(path, |out| {
                out.write_all(&bytes)?;
                Ok(())
            })?;
        }
        Ok(bytes.len())
    }
}

fn count_bytes(total: &mut usize, bytes: usize) -> Result<()> {
    *total = total
        .checked_add(bytes)
        .filter(|&value| value <= MAX_BYTES)
        .ok_or("expanded library pack exceeds 64 MiB")?;
    Ok(())
}

fn part_name(index: usize) -> String {
    format!("parts/{index:04}.json")
}

fn geometry_name(hash: &str) -> String {
    format!("geometry/{hash}.json")
}

fn model_name(hash: &str) -> String {
    format!("models/{hash}.json")
}

fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

// Version 1 uses a regular single-disk ZIP. Compare its declared entry count
// with the archive index, which otherwise collapses repeated filenames.
fn check_directory(bytes: &[u8], zip: &mut ZipArchive<Cursor<&[u8]>>) -> Result<()> {
    let footer = bytes
        .get(bytes.len().saturating_sub(22)..)
        .ok_or("invalid ZIP footer")?;
    if footer.len() != 22
        || footer[..8] != *b"PK\x05\x06\0\0\0\0"
        || footer[8..10] != footer[10..12]
        || usize::from(u16::from_le_bytes([footer[10], footer[11]])) != zip.len()
        || footer[20..] != [0, 0]
        || zip.offset() != 0
    {
        return Err("invalid library pack ZIP directory or duplicate members".into());
    }
    let directory_size = u32::from_le_bytes(footer[12..16].try_into()?);
    let directory_start = zip.central_directory_start();
    if directory_start + u64::from(directory_size) != (bytes.len() - footer.len()) as u64
        || zip.len() > 1 + 2 * MAX_ENTRIES + MAX_ENTRIES / 2
    {
        return Err("invalid library pack ZIP directory bounds".into());
    }
    let mut ranges = Vec::new();
    for index in 0..zip.len() {
        let file = zip.by_index_raw(index)?;
        let header = usize::try_from(file.header_start())?;
        let data = usize::try_from(file.data_start())?;
        let name_start = header.checked_add(30).ok_or("invalid ZIP header")?;
        let name_end = name_start
            .checked_add(file.name_raw().len())
            .ok_or("invalid ZIP name")?;
        let end = data
            .checked_add(usize::try_from(file.compressed_size())?)
            .ok_or("invalid ZIP size")?;
        let local_name_len = bytes
            .get(header + 26..name_start - 2)
            .and_then(|size| size.try_into().ok())
            .map(u16::from_le_bytes);
        if file.compression() != CompressionMethod::Stored
            || file.size() != file.compressed_size()
            || local_name_len.map(usize::from) != Some(file.name_raw().len())
            || bytes.get(name_start..name_end) != Some(file.name_raw())
            || name_end > data
            || end as u64 > directory_start
        {
            return Err(format!("invalid local ZIP member {:?}", file.name()).into());
        }
        ranges.push((header, end));
    }
    ranges.sort_unstable();
    let end = ranges.into_iter().try_fold(0, |offset, (start, end)| {
        (offset == start)
            .then_some(end)
            .ok_or("unexpected data between ZIP members")
    })?;
    if end as u64 != directory_start {
        return Err("unexpected data before ZIP directory".into());
    }
    Ok(())
}
