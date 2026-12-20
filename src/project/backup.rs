use crate::model::Result;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, Write};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_ARCHIVE_BYTES: usize = MAX_BYTES + 4096;
const MANIFEST_LIMIT: usize = 4096;
const MANIFEST: &str = "manifest.json";
const PROJECT: &str = "project.json";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: String,
    version: u32,
    bytes: usize,
    sha256: String,
}

fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

/// Write a versioned, stored ZIP containing one project snapshot and its digest manifest.
pub fn write_bundle<W: Write + Seek>(out: W, project: &super::Project) -> Result<()> {
    let data = serde_json::to_vec(project)?;
    if data.len() > MAX_BYTES {
        return Err("backup project exceeds 64 MiB".into());
    }
    let manifest = Manifest {
        format: "etchline-backup".into(),
        version: 1,
        bytes: data.len(),
        sha256: digest(&data),
    };
    let mut zip = ZipWriter::new(out);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    zip.start_file(MANIFEST, options)?;
    zip.write_all(&serde_json::to_vec(&manifest)?)?;
    zip.start_file(PROJECT, options)?;
    zip.write_all(&data)?;
    zip.finish()?;
    Ok(())
}

/// Verify and load a backup ZIP. Digest validation detects changed payloads; it is not authentication.
pub fn read_bundle(input: impl Read) -> Result<super::Project> {
    let mut bytes = Vec::new();
    input
        .take((MAX_ARCHIVE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_ARCHIVE_BYTES {
        return Err("backup archive exceeds 64 MiB plus ZIP overhead".into());
    }
    let mut zip = ZipArchive::new(std::io::Cursor::new(bytes.as_slice()))?;
    if zip.len() != 2 {
        return Err("backup must contain exactly two members".into());
    }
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
        return Err("invalid backup ZIP directory or duplicate members".into());
    }
    let dir_size = u32::from_le_bytes(footer[12..16].try_into()?);
    if zip.central_directory_start() + u64::from(dir_size) != (bytes.len() - 22) as u64 {
        return Err("invalid backup ZIP directory bounds".into());
    }
    let names: std::collections::BTreeSet<String> = zip.file_names().map(str::to_owned).collect();
    if names != std::collections::BTreeSet::from([MANIFEST.to_owned(), PROJECT.to_owned()]) {
        return Err("backup contains missing or unexpected members".into());
    }
    let manifest_bytes = read_member(&mut zip, MANIFEST, MANIFEST_LIMIT)?;
    let manifest: Manifest = serde_json::from_slice(&manifest_bytes)?;
    if manifest.format != "etchline-backup" || manifest.version != 1 {
        return Err("unsupported backup format or version".into());
    }
    if manifest.bytes > MAX_BYTES || !valid_digest(&manifest.sha256) {
        return Err("invalid backup project size or digest".into());
    }
    let data = read_member(&mut zip, PROJECT, manifest.bytes)?;
    if data.len() != manifest.bytes || digest(&data) != manifest.sha256 {
        return Err("backup project size or SHA-256 mismatch".into());
    }
    super::Project::from_reader(data.as_slice())
}

pub(crate) fn restore_bundle(input: impl Read, destination: &std::path::Path) -> Result<u64> {
    let project = read_bundle(input)?;
    let _lock = super::lock_project(destination)?;
    super::publish_fresh(destination, |out| {
        serde_json::to_writer(out, &project)?;
        Ok(())
    })?;
    Ok(project.head())
}

fn read_member<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    name: &str,
    limit: usize,
) -> Result<Vec<u8>> {
    let file = zip.by_name(name)?;
    if file.name_raw() != name.as_bytes()
        || !file.is_file()
        || file.is_symlink()
        || file.size() > limit as u64
    {
        return Err(format!("invalid or oversized backup member {name}").into());
    }
    let mut data = Vec::with_capacity(usize::try_from(file.size())?);
    file.take((limit + 1) as u64).read_to_end(&mut data)?;
    if data.len() > limit {
        return Err(format!("oversized backup member {name}").into());
    }
    Ok(data)
}

fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive(manifest: &[u8], project: &[u8]) -> Vec<u8> {
        let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        zip.start_file(MANIFEST, options).unwrap();
        zip.write_all(manifest).unwrap();
        zip.start_file(PROJECT, options).unwrap();
        zip.write_all(project).unwrap();
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn refuses_occupied_restore_path_and_reopens_fresh_project() {
        use std::{fs, io::Cursor};
        let dir =
            std::env::temp_dir().join(format!("etchline-restore-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let occupied = dir.join("existing.etch");
        let fresh = dir.join("restored.etch");
        fs::write(&occupied, b"keep existing bytes").unwrap();
        let mut original = super::super::Project::default();
        original
            .apply(0, |board| {
                board.thickness_um = Some(1400);
                Ok(())
            })
            .unwrap();
        let mut archive = Cursor::new(Vec::new());
        write_bundle(&mut archive, &original).unwrap();
        let bytes = archive.into_inner();
        let error = restore_bundle(bytes.as_slice(), &occupied).unwrap_err();
        assert_eq!(
            error.downcast_ref::<std::io::Error>().unwrap().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&occupied).unwrap(), b"keep existing bytes");
        assert_eq!(restore_bundle(bytes.as_slice(), &fresh).unwrap(), 1);
        let restored = super::super::Project::read(&fresh).unwrap();
        assert_eq!(restored.board(1).unwrap(), original.board(1).unwrap());
        assert!(!fs::read_dir(&dir).unwrap().flatten().any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .contains(".pending-fresh")
        }));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn clean_round_trip_and_changed_member_rejected() {
        let project = super::super::Project::default();
        let mut bytes = std::io::Cursor::new(Vec::new());
        write_bundle(&mut bytes, &project).unwrap();
        bytes.set_position(0);
        assert_eq!(read_bundle(bytes).unwrap().head(), project.head());

        let data = serde_json::to_vec(&project).unwrap();
        let manifest = serde_json::to_vec(&Manifest {
            format: "etchline-backup".into(),
            version: 1,
            bytes: data.len(),
            sha256: digest(&data),
        })
        .unwrap();
        let mut changed = data;
        changed[0] ^= 1;
        assert!(
            read_bundle(std::io::Cursor::new(archive(&manifest, &changed)))
                .unwrap_err()
                .to_string()
                .contains("SHA-256 mismatch")
        );
    }
}
