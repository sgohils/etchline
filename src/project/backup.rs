use crate::model::Result;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Read, Seek, Write},
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_ARCHIVE_BYTES: usize = MAX_BYTES + 4096;
const MANIFEST_LIMIT: usize = 4096;
const MANIFEST: &str = "manifest.json";
const HISTORY: &str = "history.json";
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
    write_archive(out, project, None).map(|_| ())
}

pub(crate) fn write_history_archive<W: Write + Seek>(
    out: W,
    project: &super::Project,
) -> Result<BTreeMap<&'static str, usize>> {
    let history = history_index(project)?;
    write_archive(out, project, Some(&history))
}

fn history_index(project: &super::Project) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&serde_json::json!({
        "head": project.head(),
        "revision_count": project.revisions.len(),
    }))?)
}

fn write_archive<W: Write + Seek>(
    out: W,
    project: &super::Project,
    history: Option<&[u8]>,
) -> Result<BTreeMap<&'static str, usize>> {
    let data = serde_json::to_vec(project)?;
    if data.len() > MAX_BYTES {
        return Err("backup project exceeds 64 MiB".into());
    }
    let manifest = Manifest {
        format: "etchline-backup".into(),
        version: if history.is_some() { 2 } else { 1 },
        bytes: data.len(),
        sha256: digest(&data),
    };
    let mut zip = ZipWriter::new(out);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let manifest = serde_json::to_vec(&manifest)?;
    zip.start_file(MANIFEST, options)?;
    zip.write_all(&manifest)?;
    zip.start_file(PROJECT, options)?;
    zip.write_all(&data)?;
    let mut members = BTreeMap::from([(MANIFEST, manifest.len()), (PROJECT, data.len())]);
    if let Some(history) = history {
        zip.start_file(HISTORY, options)?;
        zip.write_all(history)?;
        members.insert(HISTORY, history.len());
    }
    zip.finish()?;
    Ok(members)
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
    if !matches!(zip.len(), 2 | 3) {
        return Err("backup must contain two or three members".into());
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
    let manifest_bytes = read_member(&mut zip, MANIFEST, MANIFEST_LIMIT)?;
    let manifest: Manifest = serde_json::from_slice(&manifest_bytes)?;
    if manifest.format != "etchline-backup" || !matches!(manifest.version, 1 | 2) {
        return Err("unsupported backup format or version".into());
    }
    let mut expected = std::collections::BTreeSet::from([MANIFEST, PROJECT]);
    if manifest.version == 2 {
        expected.insert(HISTORY);
    }
    if zip.file_names().collect::<std::collections::BTreeSet<_>>() != expected {
        return Err("backup contains missing or unexpected members".into());
    }
    if manifest.bytes > MAX_BYTES || !valid_digest(&manifest.sha256) {
        return Err("invalid backup project size or digest".into());
    }
    let data = read_member(&mut zip, PROJECT, manifest.bytes)?;
    if data.len() != manifest.bytes || digest(&data) != manifest.sha256 {
        return Err("backup project size or SHA-256 mismatch".into());
    }
    let project = super::Project::from_reader(data.as_slice())?;
    if manifest.version == 2
        && read_member(&mut zip, HISTORY, MANIFEST_LIMIT)? != history_index(&project)?
    {
        return Err("history index does not match the project".into());
    }
    Ok(project)
}

pub(crate) fn rotate_bundle(destination: &std::path::Path, project: &super::Project) -> Result<()> {
    let _lock = super::lock_project(destination)?;
    rotate_bundle_checked(destination, project, |pending| {
        let saved = read_bundle(std::io::BufReader::new(std::fs::File::open(pending)?))?;
        if saved.head() != project.head() {
            return Err("new backup has a different revision".into());
        }
        Ok(())
    })
}

fn rotate_bundle_checked(
    destination: &std::path::Path,
    project: &super::Project,
    validate: impl FnOnce(&std::path::Path) -> Result<()>,
) -> Result<()> {
    super::write_atomic_checked(destination, |out| write_bundle(out, project), validate)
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

    #[test]
    fn refused_backup_rotation_leaves_previous_verified_backup_readable() {
        let directory =
            std::env::temp_dir().join(format!("etchline-backup-rotation-{}", std::process::id()));
        std::fs::create_dir(&directory).unwrap();
        let latest = directory.join("latest.zip");
        let mut project = super::super::Project::default();
        rotate_bundle(&latest, &project).unwrap();
        let older = std::fs::read(&latest).unwrap();
        project.apply(0, |_| Ok(())).unwrap();

        let error = rotate_bundle_checked(&latest, &project, |pending| {
            assert_eq!(
                read_bundle(std::fs::File::open(pending).unwrap())
                    .unwrap()
                    .head(),
                1
            );
            Err("injected refusal before backup rotation".into())
        })
        .unwrap_err();
        assert_eq!(error.to_string(), "injected refusal before backup rotation");
        assert_eq!(std::fs::read(&latest).unwrap(), older);
        assert_eq!(
            read_bundle(std::fs::File::open(&latest).unwrap())
                .unwrap()
                .head(),
            0
        );
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 2);
        rotate_bundle(&latest, &project).unwrap();
        assert_eq!(
            read_bundle(std::fs::File::open(&latest).unwrap())
                .unwrap()
                .head(),
            1
        );
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn archived_checkpoint_annotation_keeps_exact_decoded_newlines() {
        let mut project = super::super::Project::default();
        project.apply(0, |_| Ok(())).unwrap();
        project.checkpoint(1, "reviewed".into()).unwrap();
        let note = " First line  \r\nSecond line\n";
        project
            .annotate(
                1,
                serde_json::from_value(serde_json::json!({"note":note})).unwrap(),
            )
            .unwrap();
        let mut archive = std::io::Cursor::new(Vec::new());
        write_history_archive(&mut archive, &project).unwrap();
        archive.set_position(0);
        let restored = read_bundle(archive).unwrap();
        assert_eq!(restored.checkpoints()["reviewed"], 1);
        assert_eq!(
            restored.annotation(1).unwrap()["annotation"]["note"].as_str(),
            Some(note)
        );
        assert_eq!(restored.history_report(), project.history_report());
    }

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
