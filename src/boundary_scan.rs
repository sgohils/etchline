//! Authored boundary scan metadata for board manufacturing review.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct BoundaryScan {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    package_maps: BTreeMap<String, PackageMap>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PackagePin {
    pad: String,
    cell: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PackageMap {
    component: String,
    package: String,
    pins: BTreeMap<String, PackagePin>,
}

impl PackageMap {
    fn validate(&self, board: &Board) -> Result<()> {
        if !board.components.contains_key(&self.component) {
            return Err(format!("unknown boundary scan component {:?}", self.component).into());
        }
        id(&self.package)?;
        if !(1..=1000).contains(&self.pins.len()) {
            return Err("a BSDL package map requires 1 to 1000 pin records".into());
        }
        for (pin, mapping) in &self.pins {
            id(pin)?;
            id(&mapping.pad)?;
        }
        Ok(())
    }
}

impl BoundaryScan {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_package_maps()
    }

    pub(crate) fn has_package_maps(&self) -> bool {
        !self.package_maps.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, map) in &self.package_maps {
            id(name)?;
            map.validate(board)?;
        }
        Ok(())
    }
}

/// Save package pins and cell indices transcribed from a BSDL source.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBsdlPackageMap {
    id: String,
    map: PackageMap,
}

impl SetBsdlPackageMap {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.map.validate(board)?;
        board.boundary_scan.package_maps.insert(self.id, self.map);
        Ok(())
    }
}
