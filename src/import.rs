use crate::model::{Board, Edit, Result, edit};
use crate::parts;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

mod netlist;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Format {
    Netlist,
}

impl Format {
    pub fn prepare(self, path: &std::path::Path) -> Result<Plan> {
        let text = std::fs::read_to_string(path)?;
        match self {
            Self::Netlist => netlist::parse(&text),
        }
    }
}

#[derive(Default, Serialize)]
pub(crate) struct Preview {
    pub units: Option<&'static str>,
    pub objects: Vec<Value>,
    pub missing_mappings: Vec<String>,
    pub unsupported_geometry: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Plan {
    pub preview: Preview,
    pub edits: Vec<Edit>,
}

impl Plan {
    pub fn native(footprint: Edit) -> Result<Self> {
        let Edit::Footprint {
            id, revision, pads, ..
        } = &footprint
        else {
            return Err("import expects an Etchline footprint edit".into());
        };
        Ok(Self {
            preview: Preview {
                units: Some("mm"),
                objects: vec![
                    json!({"kind":"footprint","id":id,"library_revision":revision,"pads":pads.keys().collect::<Vec<_>>()}),
                ],
                ..Preview::default()
            },
            edits: vec![footprint],
        })
    }

    pub fn ready(&self) -> bool {
        self.preview.errors.is_empty()
            && self.preview.missing_mappings.is_empty()
            && self.preview.unsupported_geometry.is_empty()
    }

    pub fn execute(self, board: &mut Board) -> Result<()> {
        for change in self.edits {
            edit(board, change, parts::get)?;
        }
        Ok(())
    }
}
