//! Board-local functional test plan inputs.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct FunctionalFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    resource_bindings: BTreeMap<String, ResourceBinding>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ResourceBinding {
    steps: BTreeMap<String, String>,
}

impl ResourceBinding {
    fn validate(&self) -> Result<()> {
        if !(1..=1024).contains(&self.steps.len()) {
            return Err("a functional resource binding requires 1 to 1024 steps".into());
        }
        for (step, resource) in &self.steps {
            id(step)?;
            id(resource)?;
        }
        Ok(())
    }
}

impl FunctionalFixture {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_resource_bindings()
    }

    pub(crate) fn has_resource_bindings(&self) -> bool {
        !self.resource_bindings.is_empty()
    }

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, binding) in &self.resource_bindings {
            id(name)?;
            binding.validate()?;
        }
        Ok(())
    }
}

/// Bind functional steps to the instrument resources they use.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFunctionalResourceBinding {
    id: String,
    binding: ResourceBinding,
}

impl SetFunctionalResourceBinding {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.binding.validate()?;
        board
            .functional_fixture
            .resource_bindings
            .insert(self.id, self.binding);
        Ok(())
    }
}
