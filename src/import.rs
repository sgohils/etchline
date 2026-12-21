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
    pub fn prepare(
        self,
        path: &std::path::Path,
        mut options: Option<Value>,
        board: &Board,
    ) -> Result<Plan> {
        let text = std::fs::read_to_string(path)?;
        let reject = options
            .as_mut()
            .and_then(Value::as_object_mut)
            .and_then(|options| options.remove("reject_loss"))
            .map(serde_json::from_value::<std::collections::BTreeSet<LossCategory>>)
            .transpose()?;
        let tolerance = options
            .as_mut()
            .and_then(Value::as_object_mut)
            .and_then(|options| options.remove("maximum_rounding_error_um"))
            .map(serde_json::from_value::<f64>)
            .transpose()?;
        if tolerance.is_some_and(|limit| !(0.0..=0.5).contains(&limit)) {
            return Err("maximum rounding error must be between 0 and 0.5 micrometers".into());
        }
        if (reject.is_some() || tolerance.is_some())
            && options
                .as_ref()
                .and_then(Value::as_object)
                .is_some_and(|map| map.is_empty())
        {
            options = None;
        }
        let mut plan = match self {
            Self::Netlist if options.is_none() => netlist::parse(&text),
            Self::KicadNetlist if options.is_none() => {
                kicad::netlist::parse(&text, board.nets.keys().cloned().collect())
            }
            Self::KicadPcb => kicad::board::parse(&text, path, options),
            Self::Kicad
                if path
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("kicad_pcb")) =>
            {
                kicad::board::parse(&text, path, options)
            }
            Self::Kicad => kicad::parse(&text, path, options, &board.inner_copper_layers),
            Self::Dxf if options.is_none() => outline::dxf::parse(&text),
            Self::Svg if options.is_none() => outline::svg::parse(&text),
            _ => Err("this import format takes no options".into()),
        }?;
        plan.reject_loss = reject.unwrap_or_default();
        if let Some(limit) = tolerance
            && let Some(quantization) = &plan.preview.quantization
            && quantization.maximum_error_um > limit + 1e-7
        {
            plan.preview.errors.push(format!(
                "coordinate rounding error {:.6} micrometers exceeds {limit} micrometers",
                quantization.maximum_error_um
            ));
        }
        Ok(plan)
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
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub syntax_omissions: std::collections::BTreeMap<String, SyntaxOmission>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub net_aliases: std::collections::BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub endpoint_aliases: Vec<Value>,
    #[serde(skip)]
    pub source_graph: std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connectivity: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quantization: Option<sexpr::Quantization>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fallbacks: Vec<Fallback>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub component_models: Vec<Value>,
}

#[derive(Default, Serialize)]
pub(crate) struct SyntaxOmission {
    count: usize,
    first_byte_range: Option<[usize; 2]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LossCategory {
    Connectivity,
    Fabrication,
    Display,
}

#[derive(Serialize)]
pub(crate) struct Fallback {
    pub object: String,
    pub feature: String,
    pub disposition: String,
    pub consequence: LossCategory,
    pub reason: String,
}

#[derive(Default)]
pub(crate) struct Plan {
    pub preview: Preview,
    pub edits: Vec<Edit>,
    pub footprint: Option<Footprint>,
    pub board: Option<Box<Board>>,
    pub lookup_pad_numbers: bool,
    pub reject_loss: std::collections::BTreeSet<LossCategory>,
}

impl Preview {
    pub(crate) fn omit_syntax(
        &mut self,
        parent: &str,
        tag: &str,
        range: Option<std::ops::Range<usize>>,
    ) {
        let omission = self
            .syntax_omissions
            .entry(format!("{parent}/{tag}"))
            .or_default();
        if omission.count == 0 {
            omission.first_byte_range = range.map(|range| [range.start, range.end]);
        }
        omission.count += 1;
    }

    pub fn fallback(
        &mut self,
        object: impl Into<String>,
        feature: impl Into<String>,
        disposition: impl Into<String>,
        reason: impl Into<String>,
    ) {
        let feature = feature.into();
        let disposition = disposition.into();
        let consequence = match feature.as_str() {
            "pin_mapping" | "connectivity" => LossCategory::Connectivity,
            "external_3d_model" => LossCategory::Display,
            "silkscreen_text" if disposition == "omitted" => LossCategory::Display,
            _ => LossCategory::Fabrication,
        };
        self.fallbacks.push(Fallback {
            object: object.into(),
            feature,
            disposition,
            consequence,
            reason: reason.into(),
        });
    }

    pub fn loss_categories(&self) -> std::collections::BTreeSet<LossCategory> {
        let mut categories = self
            .fallbacks
            .iter()
            .map(|fallback| fallback.consequence)
            .collect::<std::collections::BTreeSet<_>>();
        if !self.missing_mappings.is_empty() {
            categories.insert(LossCategory::Connectivity);
        }
        if !self.unsupported_geometry.is_empty() {
            categories.insert(LossCategory::Fabrication);
        }
        if !self.syntax_omissions.is_empty() {
            categories.insert(LossCategory::Display);
        }
        categories
    }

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
        for edit in &mut self.edits {
            if let Edit::Connect { pads, .. } = edit {
                if self.lookup_pad_numbers {
                    *pads = pads.iter().flat_map(|endpoint| {
                        let mapped = kicad::netlist::map_pin(board, endpoint);
                        if mapped.is_empty() { vec![endpoint.clone()] } else {
                            if mapped.as_slice() != [endpoint.as_str()] {
                                self.preview.objects.push(json!({"kind":"pin_mapping","source":endpoint,"pins":mapped}));
                            }
                            mapped
                        }
                    }).collect();
                }
                self.preview.missing_mappings.extend(
                    pads.iter()
                        .filter(|pad| board.require_endpoint(pad, crate::parts::get).is_err())
                        .cloned(),
                );
            }
        }
    }

    pub(crate) fn rejected_losses(&self) -> Vec<LossCategory> {
        self.preview
            .loss_categories()
            .intersection(&self.reject_loss)
            .copied()
            .collect()
    }

    pub fn execute(self, board: &mut Board) -> Result<()> {
        if let Some(imported) = self.board {
            if *board != Board::default() {
                return Err("a KiCad board requires an empty Etchline revision".into());
            }
            *board = *imported;
        }
        if let Some(footprint) = self.footprint {
            crate::pad_geometry::validate_footprint_stack(&footprint, Some(board))?;
            board.add_footprint(footprint, parts::get)?;
        }
        for change in self.edits {
            edit(board, change, parts::get)?;
        }
        Ok(())
    }
}
