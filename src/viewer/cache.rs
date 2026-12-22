use crate::model::Result;
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 32;

#[derive(Default)]
pub(super) struct Responses {
    fingerprint: Option<[u8; 32]>,
    stored: BTreeMap<String, Vec<u8>>,
    bytes: usize,
}

fn fingerprint(path: &Path) -> std::io::Result<[u8; 32]> {
    let mut project = File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = [0; 8192];
    loop {
        let count = project.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    Ok(digest.finalize().into())
}

impl Responses {
    pub(super) fn get(
        &mut self,
        project: &Path,
        request: &str,
        render: impl FnOnce() -> Result<Vec<u8>>,
    ) -> Result<Cow<'_, [u8]>> {
        let Ok(current) = fingerprint(project) else {
            return render().map(Cow::Owned);
        };
        if self.fingerprint != Some(current) {
            self.stored.clear();
            self.bytes = 0;
            self.fingerprint = Some(current);
        }
        if self.stored.contains_key(request) {
            return Ok(Cow::Borrowed(&self.stored[request]));
        }
        let bytes = render()?;
        if bytes.len() > MAX_BYTES || fingerprint(project).ok() != Some(current) {
            return Ok(Cow::Owned(bytes));
        }
        if self.bytes + bytes.len() > MAX_BYTES || self.stored.len() >= MAX_ENTRIES {
            self.stored.clear();
            self.bytes = 0;
        }
        self.bytes += bytes.len();
        Ok(Cow::Borrowed(
            self.stored.entry(request.to_owned()).or_insert(bytes),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_cache_reuses_the_renderer_until_project_changes() {
        let project =
            std::env::temp_dir().join(format!("etchline-viewer-cache-{}", std::process::id()));
        std::fs::write(&project, "original").unwrap();
        let mut cache = Responses::default();
        assert_eq!(
            cache.get(&project, "r1", || Ok(vec![1])).unwrap().as_ref(),
            [1]
        );
        assert_eq!(
            cache
                .get(&project, "r1", || panic!("rendered cached drawing"))
                .unwrap()
                .as_ref(),
            [1]
        );
        assert_eq!(
            cache.get(&project, "r2", || Ok(vec![2])).unwrap().as_ref(),
            [2]
        );
        std::fs::write(&project, "modified").unwrap();
        assert_eq!(
            cache.get(&project, "r1", || Ok(vec![3])).unwrap().as_ref(),
            [3]
        );
        std::fs::remove_file(project).unwrap();
    }

    #[test]
    fn retained_viewer_geometry_is_bounded_and_project_changes_evict_old_entries() {
        let project = std::env::temp_dir().join(format!(
            "etchline-viewer-cache-budget-{}",
            std::process::id()
        ));
        std::fs::write(&project, "project-a").unwrap();
        let mut cache = Responses::default();
        for index in 0..=MAX_ENTRIES {
            cache
                .get(&project, &format!("revision-{index}"), || {
                    Ok(vec![index as u8])
                })
                .unwrap();
            assert!(cache.stored.len() <= MAX_ENTRIES);
            assert!(cache.bytes <= MAX_BYTES);
        }
        let mut rebuilt = false;
        cache
            .get(&project, "revision-0", || {
                rebuilt = true;
                Ok(vec![42])
            })
            .unwrap();
        assert!(rebuilt, "the oldest response must be evicted at capacity");

        std::fs::write(&project, "project-b").unwrap();
        let mut recomputed = false;
        cache
            .get(&project, "revision-0", || {
                recomputed = true;
                Ok(vec![7])
            })
            .unwrap();
        assert!(
            recomputed,
            "a different project fingerprint must evict all prior entries"
        );
        assert_eq!(cache.stored.len(), 1);
        std::fs::remove_file(project).unwrap();
    }

    #[test]
    fn alternating_revision_renders_evict_without_reusing_wrong_payloads() {
        let project = std::env::temp_dir().join(format!(
            "etchline-viewer-alternating-revisions-{}",
            std::process::id()
        ));
        std::fs::write(&project, "project-a").unwrap();
        let mut cache = Responses::default();
        for revision in 0..MAX_ENTRIES + 8 {
            let key = format!("revision:{revision}:copper:top");
            let payload = [revision as u8, 0x54];
            assert_eq!(
                cache
                    .get(&project, &key, || Ok(payload.to_vec()))
                    .unwrap()
                    .as_ref(),
                payload
            );
            assert!(cache.stored.len() <= MAX_ENTRIES);
        }

        let newest = format!("revision:{}:copper:top", MAX_ENTRIES + 7);
        assert_eq!(
            cache
                .get(&project, &newest, || panic!("newest render was evicted"))
                .unwrap()
                .as_ref(),
            [MAX_ENTRIES as u8 + 7, 0x54]
        );
        let mut evicted_revision_rendered = false;
        assert_eq!(
            cache
                .get(&project, "revision:0:copper:top", || {
                    evicted_revision_rendered = true;
                    Ok(vec![0, 0x54])
                })
                .unwrap()
                .as_ref(),
            [0, 0x54]
        );
        assert!(
            evicted_revision_rendered,
            "the evicted revision should be rebuilt"
        );

        std::fs::write(&project, "project-b").unwrap();
        let mut rebuilt_for_project = false;
        cache
            .get(&project, &newest, || {
                rebuilt_for_project = true;
                Ok(vec![0xff, 0x54])
            })
            .unwrap();
        assert!(
            rebuilt_for_project,
            "same revision number in another project must not reuse payload"
        );
        std::fs::remove_file(project).unwrap();
    }

    #[test]
    fn equivalent_snapshot_keys_reuse_immutable_renders_but_keep_layer_overlays_distinct() {
        let project = std::env::temp_dir().join(format!(
            "etchline-viewer-snapshot-cache-{}",
            std::process::id()
        ));
        std::fs::write(&project, "same project history").unwrap();
        let mut cache = Responses::default();
        let top = "snapshot:board-digest:copper:top";
        assert_eq!(
            cache.get(&project, top, || Ok(vec![1])).unwrap().as_ref(),
            [1]
        );
        let mut rendered_equivalent = false;
        assert_eq!(
            cache
                .get(&project, top, || {
                    rendered_equivalent = true;
                    Ok(vec![2])
                })
                .unwrap()
                .as_ref(),
            [1]
        );
        assert!(
            !rendered_equivalent,
            "equivalent revisions share their immutable render"
        );
        assert_eq!(
            cache
                .get(&project, "snapshot:board-digest:copper:bottom", || Ok(
                    vec![3]
                ))
                .unwrap()
                .as_ref(),
            [3]
        );
        assert_eq!(
            cache.stored.len(),
            2,
            "different layer views remain separate"
        );
        std::fs::remove_file(project).unwrap();
    }
}
