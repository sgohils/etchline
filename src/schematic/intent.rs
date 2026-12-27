use super::Schematic;
use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Contract {
    template: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefineElectricalContract {
    id: String,
    template: String,
}

impl DefineElectricalContract {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let schematic = &mut board.schematic;
        id(&self.id)?;
        if !schematic.templates.contains_key(&self.template) {
            return Err(format!(
                "unknown template {} for electrical contract {}",
                self.template, self.id
            )
            .into());
        }
        match schematic.electrical_contracts.entry(self.id) {
            std::collections::btree_map::Entry::Occupied(entry) => {
                Err(format!("electrical contract {} already exists", entry.key()).into())
            }
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(Contract {
                    template: self.template,
                });
                Ok(())
            }
        }
    }
}

impl Schematic {
    pub(crate) fn has_electrical_contracts(&self) -> bool {
        !self.electrical_contracts.is_empty()
    }

    pub(super) fn validate_electrical_contracts(&self) -> Result<()> {
        for (name, contract) in &self.electrical_contracts {
            id(name)?;
            if !self.templates.contains_key(&contract.template) {
                return Err(format!(
                    "unknown template {} for electrical contract {name}",
                    contract.template
                )
                .into());
            }
        }
        Ok(())
    }

    pub(crate) fn electrical_contracts_report(&self, revision: u64) -> Result<Value> {
        let mut paths = BTreeMap::<&str, Vec<String>>::new();
        for (path, template) in self.expand_template_instances()? {
            paths.entry(template).or_default().push(String::from(path));
        }
        let contracts = self
            .electrical_contracts
            .iter()
            .map(|(name, contract)| {
                let instance_paths = paths
                    .get(contract.template.as_str())
                    .map_or(&[][..], Vec::as_slice);
                json!({"id":name,"template":contract.template,"instance_paths":instance_paths})
            })
            .collect::<Vec<_>>();
        Ok(json!({"revision":revision,"contracts":contracts}))
    }
}
