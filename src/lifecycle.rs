//! Revision-owned inputs for synthetic design lifecycle rehearsals.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct LifecycleRehearsals {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    controller_changes: BTreeMap<String, ControllerChange>,
}

impl LifecycleRehearsals {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_controller_changes()
    }

    pub(crate) fn has_controller_changes(&self) -> bool {
        !self.controller_changes.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, record) in &self.controller_changes {
            id(name)?;
            record.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ControllerChange {
    owner_id: String,
    firmware_map_id: String,
    fixture_map_id: String,
    signals: [String; 2],
    fixture_pins: [String; 2],
}

impl ControllerChange {
    fn validate(&self) -> Result<()> {
        for value in [&self.owner_id, &self.firmware_map_id, &self.fixture_map_id]
            .into_iter()
            .chain(&self.signals)
            .chain(&self.fixture_pins)
        {
            id(value)?;
        }
        if self.signals[0] == self.signals[1] || self.fixture_pins[0] == self.fixture_pins[1] {
            return Err(
                "a controller swap requires distinct signals and fixture pin assignments".into(),
            );
        }
        Ok(())
    }
}

/// Store the authored inputs for a project-local rehearsal.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetControllerChangeRehearsal {
    id: String,
    controller_changes: ControllerChange,
}

impl SetControllerChangeRehearsal {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.controller_changes.validate()?;
        board
            .lifecycle
            .controller_changes
            .insert(self.id, self.controller_changes);
        Ok(())
    }
}
