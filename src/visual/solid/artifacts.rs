use crate::model::Result;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) fn publish_directory(path: &Path, files: &[(&str, &[u8])]) -> Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let already_published = || {
        path.symlink_metadata()
            .is_ok_and(|metadata| metadata.is_dir())
            && files.iter().all(|(name, bytes)| {
                fs::read(path.join(name)).is_ok_and(|existing| existing == *bytes)
            })
    };
    if path.symlink_metadata().is_ok() {
        return if already_published() {
            Ok(())
        } else {
            Err(format!("artifact directory already exists: {}", path.display()).into())
        };
    }
    let stage = loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let stage = path.with_extension(format!("pending-{}-{id}", std::process::id()));
        match fs::create_dir(&stage) {
            Ok(()) => break stage,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    };
    let result = (|| {
        for (name, bytes) in files {
            let mut file = File::create_new(stage.join(name))?;
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        match fs::rename(&stage, path) {
            Ok(()) => Ok(()),
            Err(_) if already_published() => Ok(()),
            Err(error) => Err(error.into()),
        }
    })();
    if stage.exists() {
        fs::remove_dir_all(stage)?;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_sidecar_write_never_exposes_a_partial_bundle() {
        let root = std::env::temp_dir().join(format!("etchline-obj-stage-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("mesh.obj");
        assert!(
            publish_directory(
                &path,
                &[("mesh.obj", b"draft"), ("missing/material.mtl", b"data")]
            )
            .is_err()
        );
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        let complete: &[(&str, &[u8])] = &[("mesh.obj", b"mesh"), ("mesh.mtl", b"material")];
        publish_directory(&path, complete).unwrap();
        publish_directory(&path, complete).unwrap();
        assert!(publish_directory(&path, &[("mesh.obj", b"other")]).is_err());
        assert_eq!(fs::read(path.join("mesh.obj")).unwrap(), b"mesh");
        fs::remove_dir_all(root).unwrap();
    }
}
