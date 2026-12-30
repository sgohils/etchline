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

impl NoteMerge {
    pub(super) fn report(&self, revision: u64, record_id: &str) -> serde_json::Value {
        let mut merged: BTreeMap<&String, &PacketNote> = self.left.notes.iter().collect();
        let mut conflicts = BTreeMap::new();
        for (name, note) in &self.right.notes {
            match merged.get(name) {
                Some(left) if **left == *note => {}
                Some(left) => {
                    let endpoint = |packet: &DetachedNotes, note: &PacketNote| {
                        serde_json::json!({
                        "packet_id":self.packet_id,"packet_revision":packet.packet_revision,
                        "note_id":name,"note_revision":note.note_revision,"originating_revision":note.originating_revision})
                    };
                    conflicts.insert(
                        name,
                        serde_json::json!({"kind":"divergent_note",
                        "left":endpoint(&self.left,left),"right":endpoint(&self.right,note)}),
                    );
                    merged.remove(name);
                }
                None => {
                    merged.insert(name, note);
                }
            }
        }
        let merged = merged
            .into_iter()
            .map(|(name, note)| {
                (
                    name,
                    serde_json::json!({"note_id":name,"note_revision":note.note_revision,
                "originating_revision":note.originating_revision,"text":note.text}),
                )
            })
            .collect::<BTreeMap<_, _>>();
        serde_json::json!({"revision":revision,"record_id":record_id,"packet_id":self.packet_id,
            "left_revision":self.left.packet_revision,"right_revision":self.right.packet_revision,
            "complete":conflicts.is_empty(),"notes":merged,"conflicts":conflicts})
    }
}
