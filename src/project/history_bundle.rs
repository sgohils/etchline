use super::{Project, snapshot_digest};
use crate::model::Result;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

impl Project {
    pub(crate) fn compare_archived_history(&self, other: &Self) -> Result<Value> {
        let shared = self.head.min(other.head);
        let mut changed_parents = Vec::new();
        let mut changed_boards = Vec::new();
        for revision in 0..=shared {
            let before = self.entry(revision)?;
            let after = other.entry(revision)?;
            if before.parent != after.parent {
                changed_parents
                    .push(json!({"revision":revision,"before":before.parent,"after":after.parent}));
            }
            if before.board != after.board {
                changed_boards.push(
                    json!({"revision":revision,"before":snapshot_digest(&before.board)?,
                    "after":snapshot_digest(&after.board)?}),
                );
            }
        }
        let checkpoint_names: BTreeSet<_> = self
            .checkpoints
            .keys()
            .chain(other.checkpoints.keys())
            .collect();
        let changed_checkpoints: Vec<_> = checkpoint_names
            .into_iter()
            .filter_map(|name| {
                let before = self.checkpoints.get(name);
                let after = other.checkpoints.get(name);
                (before != after).then(|| json!({"name":name,"before":before,"after":after}))
            })
            .collect();
        let labels_by_revision = |project: &Project| {
            let mut labels = BTreeMap::<u64, Vec<String>>::new();
            for (name, revision) in &project.checkpoints {
                labels.entry(*revision).or_default().push(name.clone());
            }
            labels
        };
        let earlier_labels = labels_by_revision(self);
        let later_labels = labels_by_revision(other);
        let labeled_revisions: BTreeSet<_> =
            earlier_labels.keys().chain(later_labels.keys()).collect();
        let checkpoint_label_changes: Vec<_> = labeled_revisions
            .into_iter()
            .filter_map(|revision| {
                let before = earlier_labels.get(revision).map_or(&[][..], Vec::as_slice);
                let after = later_labels.get(revision).map_or(&[][..], Vec::as_slice);
                (before != after)
                    .then(|| json!({"revision":revision,"before":before,"after":after}))
            })
            .collect();
        let before: BTreeMap<_, _> = self
            .format_requirements()
            .into_iter()
            .map(|(format, (feature, first))| {
                (feature, json!({"format":format,"first_revision":first}))
            })
            .collect();
        let after: BTreeMap<_, _> = other
            .format_requirements()
            .into_iter()
            .map(|(format, (feature, first))| {
                (feature, json!({"format":format,"first_revision":first}))
            })
            .collect();
        let feature_names: BTreeSet<_> = before.keys().chain(after.keys()).copied().collect();
        let changed_features: Vec<_> = feature_names
            .into_iter()
            .filter_map(|feature| {
                let old = before.get(feature);
                let new = after.get(feature);
                (old != new).then(|| json!({"feature":feature,"before":old,"after":new}))
            })
            .collect();
        Ok(json!({
            "before":{"format":self.format,"head":self.head},"after":{"format":other.format,"head":other.head},
            "added_revisions":(shared+1..=other.head).collect::<Vec<_>>(),
            "retired_revisions":(shared+1..=self.head).collect::<Vec<_>>(),
            "changed_parents":changed_parents,"changed_boards":changed_boards,
            "checkpoint_label_changes":checkpoint_label_changes,
            "changed_checkpoints":changed_checkpoints,"changed_features":changed_features
        }))
    }
}
