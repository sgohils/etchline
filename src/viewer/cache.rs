use crate::model::Result;
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 32;

pub(super) struct Responses {
    enabled: bool,
    fingerprint: Option<[u8; 32]>,
    project_path: Option<PathBuf>,
    identity: Option<CacheIdentity>,
    last_invalidation: Option<&'static str>,
    stored: BTreeMap<String, Vec<u8>>,
    bytes: usize,
}

impl Default for Responses {
    fn default() -> Self {
        Self::with_enabled(true)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CacheIdentity {
    revision: u64,
    rules: String,
}

impl CacheIdentity {
    fn parse(request: &str) -> Option<Self> {
        let mut fields = request.splitn(5, ':');
        if fields.next()? != "snapshot" {
            return None;
        }
        let revision = fields.next()?.parse().ok()?;
        let _board = fields.next()?;
        let rules = fields.next()?.to_owned();
        fields.next()?;
        Some(Self { revision, rules })
    }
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
    fn with_enabled(enabled: bool) -> Self {
        Self {
            enabled,
            fingerprint: None,
            project_path: None,
            identity: None,
            last_invalidation: None,
            stored: BTreeMap::new(),
            bytes: 0,
        }
    }

    pub(super) fn get(
        &mut self,
        project: &Path,
        request: &str,
        render: impl FnOnce() -> Result<Vec<u8>>,
    ) -> Result<Cow<'_, [u8]>> {
        if !self.enabled {
            return render().map(Cow::Owned);
        }
        let Ok(current) = fingerprint(project) else {
            return render().map(Cow::Owned);
        };
        if self.fingerprint != Some(current) || self.project_path.as_deref() != Some(project) {
            if self.fingerprint.is_some() {
                self.last_invalidation = Some(if self.project_path.as_deref() != Some(project) {
                    "workspace_relocated"
                } else if let (Some(previous), Some(next)) =
                    (&self.identity, CacheIdentity::parse(request))
                {
                    if previous.rules != next.rules {
                        "rule_changed"
                    } else if previous.revision != next.revision {
                        "revision_changed"
                    } else {
                        "project_changed"
                    }
                } else {
                    "project_changed"
                });
            }
            self.stored.clear();
            self.bytes = 0;
            self.fingerprint = Some(current);
            self.project_path = Some(project.to_path_buf());
        }
        self.identity = CacheIdentity::parse(request);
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
            self.last_invalidation = Some("capacity");
        }
        self.bytes += bytes.len();
        Ok(Cow::Borrowed(
            self.stored.entry(request.to_owned()).or_insert(bytes),
        ))
    }

    pub(super) fn debug_status(&self) -> serde_json::Value {
        serde_json::json!({
            "entries": self.stored.len(),
            "retained_bytes": self.bytes,
            "limits": {"entries": MAX_ENTRIES, "bytes": MAX_BYTES},
            "last_invalidation": self.last_invalidation
        })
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

    #[test]
    fn debug_status_distinguishes_revision_rule_and_workspace_invalidations() {
        let root = std::env::temp_dir().join(format!(
            "etchline-viewer-invalidation-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let first = root.join("first.etch");
        let moved = root.join("moved.etch");
        std::fs::write(&first, "r1").unwrap();
        let mut cache = Responses::default();
        let key = |revision, board: &str, rules: &str| {
            format!("snapshot:{revision}:{board}:{rules}:copper:top")
        };
        cache
            .get(&first, &key(1, "board-a", "rules-a"), || Ok(vec![1]))
            .unwrap();
        std::fs::write(&first, "r2").unwrap();
        cache
            .get(&first, &key(2, "board-b", "rules-a"), || Ok(vec![2]))
            .unwrap();
        assert_eq!(
            cache.debug_status()["last_invalidation"],
            "revision_changed"
        );
        std::fs::write(&first, "r3").unwrap();
        cache
            .get(&first, &key(3, "board-c", "rules-b"), || Ok(vec![3]))
            .unwrap();
        assert_eq!(cache.debug_status()["last_invalidation"], "rule_changed");
        std::fs::write(&moved, "r3").unwrap();
        cache
            .get(&moved, &key(3, "board-c", "rules-b"), || Ok(vec![4]))
            .unwrap();
        assert_eq!(
            cache.debug_status()["last_invalidation"],
            "workspace_relocated"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cached_and_uncached_artifact_payloads_are_identical() {
        let project =
            std::env::temp_dir().join(format!("etchline-cache-parity-{}", std::process::id()));
        std::fs::write(&project, "stable fixture").unwrap();
        let expected = b"<svg data-revision=\"4\"><path d=\"M0 0L10 10\"/></svg>";
        let mut cached = Responses::default();
        let cached_bytes = cached
            .get(&project, "snapshot:4:board:rules:svg", || {
                Ok(expected.to_vec())
            })
            .unwrap()
            .into_owned();
        let mut uncached = Responses::with_enabled(false);
        let uncached_bytes = uncached
            .get(&project, "snapshot:4:board:rules:svg", || {
                Ok(expected.to_vec())
            })
            .unwrap()
            .into_owned();
        assert_eq!(cached_bytes, uncached_bytes);
        assert_eq!(cached.debug_status()["entries"], 1);
        assert_eq!(uncached.debug_status()["entries"], 0);
        std::fs::remove_file(project).unwrap();
    }
}
