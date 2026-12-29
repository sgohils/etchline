use super::{Board, Result, id};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ServiceUnit {
    assembly_id: String,
    assembly_revision: u32,
}

impl ServiceUnit {
    pub(super) fn validate(&self) -> Result<()> {
        id(&self.assembly_id)?;
        if self.assembly_revision == 0 {
            return Err("unit assembly_revision must be positive".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ServiceCaseLink {
    case_id: String,
    unit_serial: String,
    assembly_revision: u32,
}

impl ServiceCaseLink {
    pub(super) fn validate(&self) -> Result<()> {
        id(&self.case_id)?;
        id(&self.unit_serial)?;
        if self.assembly_revision == 0 {
            return Err("case assembly_revision must be positive".into());
        }
        Ok(())
    }
}

/// Register a serial and assembly revision within this project's service input.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetServiceAssemblyUnit {
    id: String,
    record: ServiceUnit,
}

impl SetServiceAssemblyUnit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .service_fixture
            .assembly_units
            .insert(self.id, self.record);
        Ok(())
    }
}

/// Record the serial and assembly revision expected by a service case.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetServiceCaseLink {
    id: String,
    record: ServiceCaseLink,
}

impl SetServiceCaseLink {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .service_fixture
            .case_links
            .insert(self.id, self.record);
        Ok(())
    }
}
