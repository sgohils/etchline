use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NoteMerge {
    packet_id: String,
    left: DetachedNotes,
    right: DetachedNotes,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DetachedNotes {
    packet_revision: u64,
    notes: BTreeMap<String, PacketNote>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PacketNote {
    note_revision: u64,
    originating_revision: u64,
    text: String,
}

impl NoteMerge {
    pub(super) fn validate(&self) -> Result<()> {
        id(&self.packet_id)?;
        if self.left.packet_revision == self.right.packet_revision {
            return Err("offline note packets require distinct packet revisions".into());
        }
        for packet in [&self.left, &self.right] {
            if packet.packet_revision == 0 || packet.notes.len() > 128 {
                return Err(
                    "offline note packets require a positive revision and at most 128 notes".into(),
                );
            }
            for (name, note) in &packet.notes {
                id(name)?;
                if note.note_revision == 0
                    || !(1..=packet.packet_revision).contains(&note.originating_revision)
                {
                    return Err(format!("note {name:?} requires a positive note revision and a valid originating revision").into());
                }
                if note.text.trim().is_empty() || note.text.len() > 4096 {
                    return Err(format!("note {name:?} requires 1 to 4096 bytes of text").into());
                }
            }
        }
        Ok(())
    }
}

/// Save the exact authored inputs to a detached-note merge.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetOfflineNoteMerge {
    id: String,
    record: NoteMerge,
}

impl SetOfflineNoteMerge {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .offline_review
            .note_merges
            .insert(self.id, self.record);
        Ok(())
    }
}
