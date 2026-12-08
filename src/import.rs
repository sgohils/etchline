use crate::model::{Board, Edit, Footprint, Result, edit};
use crate::parts;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

mod kicad;
mod netlist;
mod outline;
mod sexpr;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Format {
    Netlist,
    Kicad,
    KicadPcb,
    KicadNetlist,
    Dxf,
    Svg,
}

impl Format {
    pub fn prepare(self, path: &std::path::Path, options: Option<Value>) -> Result<Plan> {
        let text = std::fs::read_to_string(path)?;
        match self {
            Self::Netlist if options.is_none() => netlist::parse(&text),
            Self::KicadNetlist if options.is_none() => kicad::netlist::parse(&text),
            Self::KicadPcb if options.is_none() => kicad::board::parse(&text, path),
            Self::Kicad
                if options.is_none()
                    && path
                        .extension()
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("kicad_pcb")) =>
            {
                kicad::board::parse(&text, path)
            }
            Self::Kicad => kicad::parse(&text, path, options),
            Self::Dxf if options.is_none() => outline::dxf::parse(&text),
            Self::Svg if options.is_none() => outline::svg::parse(&text),
            _ => Err("this import format takes no options".into()),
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
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub omissions: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Plan {
    pub preview: Preview,
    pub edits: Vec<Edit>,
    pub footprint: Option<Footprint>,
    pub board: Option<Box<Board>>,
}

impl Preview {
    pub fn ready(&self) -> bool {
        self.errors.is_empty()
            && self.missing_mappings.is_empty()
            && self.unsupported_geometry.is_empty()
    }
}

impl Plan {
    pub fn native(footprint: Edit) -> Result<Self> {
        let Edit::Footprint {
            id,
            revision,
            pads,
            courtyard,
            ..
        } = &footprint
        else {
            return Err("import expects an Etchline footprint edit".into());
        };
        let mut review = json!({"kind":"footprint","id":id,"library_revision":revision,"pads":pads.keys().collect::<Vec<_>>()});
        if let Some(courtyard) = courtyard {
            review["courtyard_um"] =
                json!(crate::model::Rect::from_mm(courtyard.min, courtyard.max)?);
        }
        Ok(Self {
            preview: Preview {
                units: Some("mm"),
                objects: vec![review],
                ..Preview::default()
            },
            edits: vec![footprint],
            ..Self::default()
        })
    }

    pub fn check_mappings(&mut self, board: &Board) {
        for edit in &self.edits {
            if let Edit::Connect { pads, .. } = edit {
                self.preview.missing_mappings.extend(
                    pads.iter()
                        .filter(|pad| board.require_endpoint(pad, crate::parts::get).is_err())
                        .cloned(),
                );
            }
        }
    }

    pub fn execute(self, board: &mut Board) -> Result<()> {
        if let Some(imported) = self.board {
            if *board != Board::default() {
                return Err("a KiCad board requires an empty Etchline revision".into());
            }
            *board = *imported;
        }
        if let Some(footprint) = self.footprint {
            board.add_footprint(footprint, parts::get)?;
        }
        for change in self.edits {
            edit(board, change, parts::get)?;
        }
        Ok(())
    }
}
