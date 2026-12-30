use crate::error::{CallError, tool_codes};
use crate::model::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_STAGE: AtomicU64 = AtomicU64::new(0);

pub(super) const MANIFEST_NAME: &str = "publication-manifest.json";

#[derive(Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct Member {
    pub(super) bytes: u64,
    pub(super) sha256: String,
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct Manifest {
    format: u32,
    pub(crate) source_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) board_sha256: Option<String>,
    members: BTreeMap<String, Member>,
}

impl Manifest {
    pub(crate) fn files(&self) -> Vec<&str> {
        self.members.keys().map(String::as_str).collect()
    }
}

pub(super) fn member(path: &Path) -> Result<Member> {
    let mut digest = Sha256::new();
    let bytes = io::copy(&mut File::open(path)?, &mut digest)?;
    Ok(Member {
        bytes,
        sha256: format!("{:x}", digest.finalize()),
    })
}

fn reserve_members(stage: &Path, requested: &[String]) -> Result<BTreeSet<String>> {
    let invalid =
        |message| CallError::new(tool_codes::INVALID_ARGUMENTS, message).at("publication_members");
    let mut folded = BTreeSet::new();
    for name in requested {
        let upper = name
            .split('.')
            .next()
            .expect("filename stem")
            .to_ascii_uppercase();
        let device = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (upper.len() == 4
                && (upper.starts_with("COM") || upper.starts_with("LPT"))
                && matches!(upper.as_bytes()[3], b'1'..=b'9'));
        if name.is_empty()
            || name.len() > 255
            || name.ends_with(['.', ' '])
            || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
            || name.chars().any(char::is_control)
            || device
            || name.eq_ignore_ascii_case(MANIFEST_NAME)
        {
            return Err(invalid(format!("Invalid publication filename {name:?}")).into());
        }
        if !folded.insert(name.to_ascii_lowercase()) {
            return Err(invalid(format!("Repeated publication filename {name:?}")).into());
        }
    }
    if !requested.is_empty() {
        let reservation = stage.join(".reservation");
        fs::create_dir(&reservation)?;
        for name in requested {
            OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(reservation.join(name))
                .map_err(|error| {
                    invalid(format!(
                        "Cannot reserve publication filename {name:?}. {error}"
                    ))
                })?;
        }
        fs::remove_dir_all(reservation)?;
    }
    Ok(requested.iter().cloned().collect())
}

fn collect_members(stage: &Path, verify: bool) -> Result<BTreeMap<String, Member>> {
    let mut members = BTreeMap::new();
    for entry in stage.read_dir()? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "Publication member name must be UTF-8")?;
        let regular = entry.file_type()?.is_file();
        if verify && name == MANIFEST_NAME && regular {
            continue;
        }
        if name == MANIFEST_NAME || !regular {
            return Err(format!("Unexpected publication member {name:?}").into());
        }
        members.insert(name, member(&entry.path())?);
    }
    Ok(members)
}

pub(crate) fn inspect_member(path: &Path) -> Result<Value> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("publication member must have a UTF-8 filename")?;
    let manifest = verify_manifest(directory)?;
    let member = manifest
        .members
        .get(name)
        .ok_or("archive is not listed in its publication receipt")?;
    Ok(serde_json::json!({
        "status":"verified",
        "file":name,
        "receipt":MANIFEST_NAME,
        "source_revision":manifest.source_revision,
        "source_board_sha256":manifest.board_sha256,
        "member":member
    }))
}

pub(crate) fn archive_receipt(archive_path: &Path, archive_bytes: &[u8]) -> Result<Vec<u8>> {
    let directory = archive_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = archive_path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("publication member must have a UTF-8 filename")?;
    let manifest = verify_manifest(directory)?;
    let expected = Member {
        bytes: archive_bytes.len() as u64,
        sha256: format!("{:x}", Sha256::digest(archive_bytes)),
    };
    if manifest.members.len() != 1 || manifest.members.get(name) != Some(&expected) {
        return Err("portable fabrication publication requires one verified archive member".into());
    }
    Ok(serde_json::to_vec_pretty(&manifest)?)
}

fn write_manifest(
    stage: &Path,
    source_revision: Option<u64>,
    board_sha256: Option<String>,
    expected: &BTreeSet<String>,
) -> Result<()> {
    let members = collect_members(stage, false)?;
    if !expected.is_empty() && !members.keys().eq(expected.iter()) {
        return Err(CallError::new(
            tool_codes::INVALID_ARGUMENTS,
            "Completed export members do not match the reserved filenames.",
        )
        .at("publication_members")
        .into());
    }
    if members.is_empty() {
        return Err("Export did not produce any publication members".into());
    }
    let manifest = Manifest {
        format: 1,
        source_revision,
        board_sha256,
        members,
    };
    crate::project::publish_atomic(&stage.join(MANIFEST_NAME), |output| {
        serde_json::to_writer_pretty(output, &manifest)?;
        Ok(())
    })
}

pub(crate) fn verify_manifest(directory: &Path) -> Result<Manifest> {
    let result: Result<Manifest> = (|| {
        let path = directory.join(MANIFEST_NAME);
        if !path.symlink_metadata()?.is_file() {
            return Err("Publication manifest must be a regular file".into());
        }
        let manifest: Manifest = serde_json::from_reader(File::open(path)?)?;
        let observed = collect_members(directory, true)?;
        if let Some(name) = manifest
            .members
            .keys()
            .find(|name| !observed.contains_key(*name))
        {
            return Err(format!("Publication artifact is missing: {name}").into());
        }
        if manifest.format != 1 || manifest.members.is_empty() || manifest.members != observed {
            return Err("Publication members do not match the manifest".into());
        }
        Ok(manifest)
    })();
    result.map_err(|error| {
        CallError::new(tool_codes::PUBLICATION_VERIFICATION, error)
            .at("publish_directory")
            .into()
    })
}

fn conflict(destination: &Path, reason: &str) -> CallError {
    CallError::new(
        tool_codes::PUBLICATION_CONFLICT,
        format!("Publication destination {} {reason}", destination.display()),
    )
    .at("publish_directory")
}

pub(crate) fn lock_path(destination: &Path) -> Result<PathBuf> {
    let name = destination
        .file_name()
        .ok_or("Publication needs a named destination directory")?;
    let mut lock = name.to_owned();
    lock.push(".etchline-publication.lock");
    Ok(destination.with_file_name(lock))
}

const OWNER_RECORD: &str = "publication-owner.json";

pub(crate) fn journal_path(destination: &Path) -> Result<PathBuf> {
    let name = destination
        .file_name()
        .ok_or("Publication needs a named destination directory")?;
    let mut journal = name.to_owned();
    journal.push(".etchline-publication.pending");
    Ok(destination.with_file_name(journal))
}

struct Stage {
    root: Option<PathBuf>,
    journal: Option<PathBuf>,
}

impl Stage {
    fn create(parent: &Path) -> io::Result<Self> {
        loop {
            let ordinal = NEXT_STAGE.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".etchline-stage-{}-{ordinal}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => {
                    return Ok(Self {
                        root: Some(path),
                        journal: None,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
    }
    fn track(&mut self, destination: &Path) -> Result<()> {
        let root = self.root.as_deref().expect("active staging directory");
        let name = root
            .file_name()
            .and_then(|name| name.to_str())
            .expect("staging filename");
        let data = serde_json::to_vec(&owner_record(destination, name)?)?;
        fs::write(root.join(OWNER_RECORD), &data)?;
        let journal = journal_path(destination)?;
        crate::project::publish_fresh(&journal, |output| {
            std::io::Write::write_all(output, &data)?;
            Ok(())
        })?;
        self.journal = Some(journal);
        Ok(())
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if let Some(path) = self.root.take()
            && fs::remove_dir_all(path).is_ok()
            && let Some(journal) = self.journal.take()
        {
            let _ = fs::remove_file(journal);
        }
    }
}

fn owner_record(destination: &Path, stage: &str) -> Result<Value> {
    let name = destination
        .file_name()
        .ok_or("Publication needs a named destination directory")?;
    Ok(serde_json::json!({"version":1,"stage":stage,
        "destination_name":crate::native_path::encode(Path::new(name))}))
}

fn recover_interrupted(destination: &Path) -> Result<()> {
    let journal = journal_path(destination)?;
    match journal.symlink_metadata() {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Err(conflict(destination, "has an unreadable recovery record").into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    }
    let record: Value = serde_json::from_reader(File::open(&journal)?)?;
    let name = record["stage"]
        .as_str()
        .ok_or("Publication recovery record lacks the staging name")?;
    let recognized = name
        .strip_prefix(".etchline-stage-")
        .and_then(|name| name.split_once('-'))
        .is_some_and(|parts| {
            [parts.0, parts.1]
                .into_iter()
                .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        });
    if !recognized || record != owner_record(destination, name)? {
        return Err(conflict(destination, "has an invalid recovery record").into());
    }
    let root = destination.with_file_name(name);
    match root.symlink_metadata() {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Err(conflict(destination, "has an invalid recovery directory").into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            fs::remove_file(journal)?;
            return Ok(());
        }
        Err(error) => return Err(error.into()),
    }
    let owner = root.join(OWNER_RECORD);
    if !owner.symlink_metadata()?.is_file() || fs::read(&owner)? != serde_json::to_vec(&record)? {
        return Err(conflict(
            destination,
            "has a recovery directory for a different publication",
        )
        .into());
    }

    let previous = root.join("previous");
    let previous_exists = match previous.symlink_metadata() {
        Ok(metadata) if metadata.is_dir() => true,
        Ok(_) => return Err(conflict(destination, "has an invalid previous publication").into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => return Err(error.into()),
    };
    if previous_exists {
        match destination.symlink_metadata() {
            Ok(metadata) if metadata.is_dir() => {
                verify_manifest(destination)?;
            }
            Ok(_) => {
                return Err(conflict(destination, "cannot restore over an unmanaged file").into());
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                verify_manifest(&previous)?;
                fs::rename(previous, destination)?;
            }
            Err(error) => return Err(error.into()),
        }
    }
    fs::remove_dir_all(root)?;
    fs::remove_file(journal)?;
    Ok(())
}

fn lock_destination(destination: &Path) -> Result<File> {
    let lock = lock_path(destination)?;
    let parent = destination
        .parent()
        .ok_or("Publication needs a parent directory")?;
    fs::create_dir_all(parent)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(lock)?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            return Err(conflict(destination, "already has an active writer").into());
        }
        Err(TryLockError::Error(error)) => return Err(error.into()),
    }
    Ok(lock)
}

pub(crate) fn publish_fresh_directory(
    destination: &Path,
    write: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    let parent = destination
        .parent()
        .ok_or("Publication needs a parent directory")?;
    let _lock = lock_destination(destination)?;
    recover_interrupted(destination)?;
    match destination.symlink_metadata() {
        Ok(_) => return Err(conflict(destination, "already exists").into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let mut stage = Stage::create(parent)?;
    stage.track(destination)?;
    let root = stage.root.as_deref().expect("active staging directory");
    let working = root.join("next");
    fs::create_dir(&working)?;
    write(&working)?;
    fs::rename(working, destination)?;
    Ok(())
}

pub(crate) fn publish(
    destination: &Path,
    requested: &[String],
    replace: bool,
    write: impl FnOnce(&Path) -> Result<Value>,
) -> Result<Value> {
    let parent = destination
        .parent()
        .ok_or("Publication needs a parent directory")?;
    let _lock = lock_destination(destination)?;
    recover_interrupted(destination)?;
    let previous = match destination.symlink_metadata() {
        Ok(metadata) if replace && metadata.is_dir() => {
            verify_manifest(destination)?;
            true
        }
        Ok(_) => return Err(conflict(destination, "already exists").into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => return Err(error.into()),
    };
    let mut stage = Stage::create(parent)?;
    stage.track(destination)?;
    let working = stage
        .root
        .as_deref()
        .expect("active staging directory")
        .join("next");
    fs::create_dir(&working)?;
    let expected = reserve_members(&working, requested)?;
    let mut response = write(&working)?;
    write_manifest(
        &working,
        response["revision"].as_u64(),
        response["publication_board_sha256"]
            .as_str()
            .map(str::to_owned),
        &expected,
    )?;
    crate::native_path::rewrite(&mut response, |path| {
        let relative = path.strip_prefix(&working).ok()?;
        Some(crate::native_path::encode(&destination.join(relative)))
    });
    let result = response
        .as_object_mut()
        .ok_or("Export response must be an object")?;
    result.insert(
        "publication".into(),
        crate::native_path::encode(destination),
    );
    result.insert(
        "publication_manifest".into(),
        crate::native_path::encode(&destination.join(MANIFEST_NAME)),
    );
    install(&mut stage, &working, destination, previous)?;
    Ok(response)
}

fn copy_verified_members(source: &Path, stage: &Path, manifest: &Manifest) -> Result<()> {
    for (name, expected) in &manifest.members {
        let input = source.join(name);
        if !input.symlink_metadata()?.is_file() {
            return Err(CallError::new(
                tool_codes::PUBLICATION_VERIFICATION,
                format!("Unexpected historical member {name:?}"),
            )
            .at("source")
            .into());
        }
        let output = stage.join(name);
        fs::copy(input, &output)?;
        if &member(&output)? != expected {
            return Err(CallError::new(
                tool_codes::PUBLICATION_VERIFICATION,
                format!("Historical member {name:?} changed while restoring."),
            )
            .at("source")
            .into());
        }
    }
    Ok(())
}

pub(crate) fn copy_verified_group(
    source: &Path,
    destination: &Path,
    manifest: &Manifest,
) -> Result<()> {
    fs::create_dir(destination)?;
    copy_verified_members(source, destination, manifest)?;
    fs::copy(source.join(MANIFEST_NAME), destination.join(MANIFEST_NAME))?;
    if verify_manifest(destination)? != *manifest {
        return Err(CallError::new(
            tool_codes::PUBLICATION_VERIFICATION,
            "Historical manifest changed while copying its publication.",
        )
        .at("source")
        .into());
    }
    Ok(())
}

pub(crate) fn restore(source: &Path, destination: &Path) -> Result<Value> {
    let source = source.canonicalize()?;
    let manifest = verify_manifest(&source)?;
    let filenames: Vec<_> = manifest.members.keys().cloned().collect();
    publish(destination, &filenames, false, |stage| {
        copy_verified_members(&source, stage, &manifest)?;
        Ok(serde_json::json!({
            "revision":manifest.source_revision,"publication_board_sha256":manifest.board_sha256,
            "restored_from":crate::native_path::encode(&source)
        }))
    })
}

fn install(stage: &mut Stage, working: &Path, destination: &Path, previous: bool) -> Result<()> {
    verify_manifest(working)?;
    if !previous {
        return Ok(fs::rename(working, destination)?);
    }

    let backup = stage
        .root
        .as_deref()
        .expect("active staging directory")
        .join("previous");
    fs::rename(destination, &backup)?;
    if let Err(error) = fs::rename(working, destination) {
        if let Err(restore) = fs::rename(&backup, destination) {
            stage.root = None;
            return Err(format!("Publication failed: {error}. Prior data remains at {} after rollback failed: {restore}",
                backup.display()).into());
        }
        return Err(error.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publication_recovers_after_interruption_at_each_installation_phase() {
        let parent = std::env::temp_dir().join(format!(
            "etchline-interrupted-{}-{}",
            std::process::id(),
            NEXT_STAGE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&parent).unwrap();
        for phase in ["staged", "verified", "reserved"] {
            let destination = parent.join(phase);
            if phase == "reserved" {
                publish(&destination, &[], false, |working| {
                    fs::write(working.join("board.svg"), b"previous payload")?;
                    Ok(serde_json::json!({"revision":1}))
                })
                .unwrap();
            }
            let lock = lock_destination(&destination).unwrap();
            let mut stage = Stage::create(&parent).unwrap();
            stage.track(&destination).unwrap();
            let root = stage.root.take().unwrap();
            let working = root.join("next");
            fs::create_dir(&working).unwrap();
            fs::write(working.join("board.svg"), b"candidate data").unwrap();
            if phase != "staged" {
                write_manifest(&working, Some(2), None, &BTreeSet::new()).unwrap();
                verify_manifest(&working).unwrap();
            }
            if phase == "reserved" {
                fs::rename(&destination, root.join("previous")).unwrap();
            }
            drop(stage);
            drop(lock);

            assert!(!destination.exists());
            assert!(journal_path(&destination).unwrap().is_file());
            let lock = lock_destination(&destination).unwrap();
            recover_interrupted(&destination).unwrap();
            drop(lock);
            assert!(!root.exists());
            assert!(!journal_path(&destination).unwrap().exists());
            if phase == "reserved" {
                assert_eq!(
                    fs::read(destination.join("board.svg")).unwrap(),
                    b"previous payload"
                );
                verify_manifest(&destination).unwrap();
            } else {
                assert!(!destination.exists());
            }
        }
        fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn corrupt_staged_payload_preserves_the_previous_publication() {
        let parent = std::env::temp_dir().join(format!(
            "etchline-corrupt-stage-{}-{}",
            std::process::id(),
            NEXT_STAGE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&parent).unwrap();
        let destination = parent.join("publication");
        publish(&destination, &[], false, |stage| {
            fs::write(stage.join("board.svg"), b"original payload")?;
            Ok(serde_json::json!({"revision":1}))
        })
        .unwrap();
        let manifest = fs::read(destination.join(MANIFEST_NAME)).unwrap();
        let mut stage = Stage::create(&parent).unwrap();
        let working = stage.root.as_deref().unwrap().join("next");
        fs::create_dir(&working).unwrap();
        fs::write(working.join("board.svg"), b"staged payload").unwrap();
        write_manifest(&working, Some(2), None, &BTreeSet::new()).unwrap();
        fs::write(working.join("board.svg"), b"corrupt payload").unwrap();
        let error = install(&mut stage, &working, &destination, true).unwrap_err();
        assert_eq!(
            error.downcast_ref::<CallError>().unwrap().code(),
            tool_codes::PUBLICATION_VERIFICATION
        );
        assert_eq!(
            fs::read(destination.join("board.svg")).unwrap(),
            b"original payload"
        );
        assert_eq!(fs::read(destination.join(MANIFEST_NAME)).unwrap(), manifest);
        assert!(!stage.root.as_deref().unwrap().join("previous").exists());
        drop(stage);
        fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn fabrication_publication_rejects_corrupt_staged_zip_without_replacing_approved_package() {
        use crate::engine::Engine;
        use serde_json::json;

        let parent = std::env::temp_dir().join(format!(
            "etchline-fab-corrupt-stage-{}-{}",
            std::process::id(),
            NEXT_STAGE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&parent).unwrap();
        let path = parent.join("native.etch");
        let engine = Engine::new(&path, Some(parent.join("rendered")));
        let fixture: Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/fab_handoff/fab_handoff_07.json"
        ))
        .unwrap();
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap();
        let destination = parent.join("approved");
        let first = engine
            .call(
                "export",
                json!({"format":"fab","revision":1,
            "publish_directory":destination}),
            )
            .unwrap();
        let approved_path = Path::new(first["zip"].as_str().unwrap());
        let approved_zip = fs::read(approved_path).unwrap();
        let approved_receipt = fs::read(destination.join(MANIFEST_NAME)).unwrap();
        engine
            .call(
                "apply",
                json!({"revision":1,"edits":[
                    {"op":"outline","min":[0,0],"max":[19,12]}
                ]}),
            )
            .unwrap();
        let saved = fs::read(&path).unwrap();
        let candidate = engine
            .call("export", json!({"format":"fab","revision":2}))
            .unwrap();
        let candidate_path = Path::new(candidate["zip"].as_str().unwrap());
        let mut stage = Stage::create(&parent).unwrap();
        let working = stage.root.as_deref().unwrap().join("next");
        fs::create_dir(&working).unwrap();
        let staged_archive = working.join(candidate_path.file_name().unwrap());
        fs::copy(candidate_path, &staged_archive).unwrap();
        write_manifest(&working, Some(2), None, &BTreeSet::new()).unwrap();
        assert_eq!(verify_manifest(&working).unwrap().source_revision, Some(2));
        fs::write(
            &staged_archive,
            b"archive changed after staging the receipt",
        )
        .unwrap();

        let error = install(&mut stage, &working, &destination, true).unwrap_err();
        assert_eq!(
            error.downcast_ref::<CallError>().unwrap().code(),
            tool_codes::PUBLICATION_VERIFICATION
        );
        assert_eq!(
            verify_manifest(&destination).unwrap().source_revision,
            Some(1)
        );
        assert_eq!(fs::read(approved_path).unwrap(), approved_zip);
        assert_eq!(
            fs::read(destination.join(MANIFEST_NAME)).unwrap(),
            approved_receipt
        );
        assert_eq!(
            crate::fab::assurance::inspect(approved_path).unwrap()["source_revision"],
            1
        );
        assert!(
            !destination
                .join(candidate_path.file_name().unwrap())
                .exists()
        );
        assert_eq!(fs::read(path).unwrap(), saved);
        drop(stage);
        fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn failed_writer_never_exposes_the_staged_directory() {
        let parent = std::env::temp_dir().join(format!(
            "etchline-staged-test-{}-{}",
            std::process::id(),
            NEXT_STAGE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&parent).unwrap();
        let destination = parent.join("publication");
        let result = publish(&destination, &[], false, |stage| {
            fs::write(stage.join("partial.svg"), b"partial output")?;
            assert!(!destination.exists());
            Err("injected export failure".into())
        });
        assert_eq!(result.unwrap_err().to_string(), "injected export failure");
        assert!(!destination.exists());
        assert!(
            fs::read_dir(&parent)
                .unwrap()
                .all(|entry| { entry.unwrap().path() == lock_path(&destination).unwrap() })
        );

        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("previous.svg"), b"previous output").unwrap();
        let result = publish(&destination, &[], false, |_| {
            panic!("a fresh destination is required")
        });
        assert!(result.unwrap_err().to_string().contains("already exists"));
        assert_eq!(
            fs::read(destination.join("previous.svg")).unwrap(),
            b"previous output"
        );
        fs::remove_dir_all(parent).unwrap();
    }
}
