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

#[derive(Deserialize, Serialize)]
pub(super) struct Manifest {
    format: u32,
    pub(super) source_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) board_sha256: Option<String>,
    members: BTreeMap<String, Member>,
}

impl Manifest {
    pub(super) fn files(&self) -> Vec<&str> {
        self.members.keys().map(String::as_str).collect()
    }
}

pub(crate) fn board_digest(board: &crate::model::Board) -> Result<String> {
    let mut digest = Sha256::new();
    serde_json::to_writer(&mut digest, board)?;
    Ok(format!("{:x}", digest.finalize()))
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

pub(super) fn verify_manifest(directory: &Path) -> Result<Manifest> {
    let result: Result<Manifest> = (|| {
        let path = directory.join(MANIFEST_NAME);
        if !path.symlink_metadata()?.is_file() {
            return Err("Publication manifest must be a regular file".into());
        }
        let manifest: Manifest = serde_json::from_reader(File::open(path)?)?;
        if manifest.format != 1
            || manifest.members.is_empty()
            || manifest.members != collect_members(directory, true)?
        {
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

struct Stage(Option<PathBuf>);

impl Stage {
    fn create(parent: &Path) -> io::Result<Self> {
        loop {
            let ordinal = NEXT_STAGE.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".etchline-stage-{}-{ordinal}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(Some(path))),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = fs::remove_dir_all(path);
        }
    }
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

pub(super) fn publish_fresh_directory(
    destination: &Path,
    write: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    let parent = destination
        .parent()
        .ok_or("Publication needs a parent directory")?;
    let _lock = lock_destination(destination)?;
    match destination.symlink_metadata() {
        Ok(_) => return Err(conflict(destination, "already exists").into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let stage = Stage::create(parent)?;
    let root = stage.0.as_deref().expect("active staging directory");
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
    let working = stage
        .0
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

pub(crate) fn restore(source: &Path, destination: &Path) -> Result<Value> {
    let source = source.canonicalize()?;
    let manifest = verify_manifest(&source)?;
    let filenames: Vec<_> = manifest.members.keys().cloned().collect();
    publish(destination, &filenames, false, |stage| {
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
        .0
        .as_deref()
        .expect("active staging directory")
        .join("previous");
    fs::rename(destination, &backup)?;
    if let Err(error) = fs::rename(working, destination) {
        if let Err(restore) = fs::rename(&backup, destination) {
            stage.0 = None;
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
        let working = stage.0.as_deref().unwrap().join("next");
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
        assert!(!stage.0.as_deref().unwrap().join("previous").exists());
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
