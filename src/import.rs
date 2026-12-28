use crate::model::{Board, Edit, Footprint, Result, edit};
use crate::parts;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Digest;

pub(crate) mod capabilities;
pub(crate) mod crosscheck;
mod kicad;
pub(crate) mod local_geometry;
mod netlist;
mod outline;
mod sexpr;

#[derive(Debug)]
pub(crate) struct InvalidSyntax {
    error: sexpr::ParseError,
    pub source_sha256: String,
    source_file: Option<String>,
    source_bytes: usize,
    token: Option<char>,
}

impl InvalidSyntax {
    pub(crate) fn details(&self) -> Value {
        let mut result = json!(self.error);
        result["source_file"] = json!(self.source_file);
        result["source_sha256"] = json!(self.source_sha256);
        result["source_bytes"] = json!(self.source_bytes);
        result["token"] = json!(self.token);
        result["source_byte_range"] = json!([
            self.error.byte_offset,
            self.error.byte_offset + self.token.map_or(0, char::len_utf8)
        ]);
        result["rule"] = json!("one_complete_kicad_sexpression");
        result["decision"] = json!("blocked_before_revision_publish");
        result
    }
}

impl std::fmt::Display for InvalidSyntax {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.error.fmt(formatter)
    }
}

impl std::error::Error for InvalidSyntax {}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Netlist,
    Kicad,
    KicadPcb,
    KicadNetlist,
    Dxf,
    Svg,
}

impl Format {
    pub(crate) fn prepare(
        self,
        path: &std::path::Path,
        mut options: Option<Value>,
        board: &Board,
    ) -> Result<Plan> {
        let mut selected_variant = None;
        let path = {
            let mut selected_path = path.to_path_buf();
            if path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("kicad_pcb"))
            {
                let manifest_path = path.with_extension("etchline-variants.json");
                let requested_variant = options
                    .as_mut()
                    .and_then(Value::as_object_mut)
                    .and_then(|values| values.remove("variant"))
                    .map(|value| {
                        value
                            .as_str()
                            .map(str::to_owned)
                            .ok_or("KiCad variant option must be a string")
                    })
                    .transpose()?;
                if manifest_path.is_file() {
                    #[derive(Deserialize)]
                    #[serde(deny_unknown_fields)]
                    struct VariantManifest {
                        format: u32,
                        variants: std::collections::BTreeMap<String, std::path::PathBuf>,
                    }
                    let manifest: VariantManifest =
                        serde_json::from_slice(&std::fs::read(&manifest_path)?)?;
                    if manifest.format != 1 || manifest.variants.is_empty() {
                        return Err("unsupported or empty KiCad board variants manifest".into());
                    }
                    let name = requested_variant
                        .as_deref()
                        .ok_or("select a KiCad board variant by name")?;
                    crate::model::id(name)?;
                    let relative = manifest
                        .variants
                        .get(name)
                        .ok_or_else(|| format!("unknown KiCad board variant {name}"))?;
                    if relative.is_absolute()
                        || relative.components().any(|part| {
                            matches!(
                                part,
                                std::path::Component::ParentDir
                                    | std::path::Component::RootDir
                                    | std::path::Component::Prefix(_)
                            )
                        })
                    {
                        return Err(format!(
                            "KiCad board variant {name} must use a local relative path"
                        )
                        .into());
                    }
                    let root = path
                        .parent()
                        .unwrap_or_else(|| std::path::Path::new("."))
                        .canonicalize()?;
                    selected_path = root.join(relative).canonicalize()?;
                    if !selected_path.starts_with(&root) || !selected_path.is_file() {
                        return Err(format!("KiCad board variant {name} is missing or outside the manifest directory").into());
                    }
                    selected_variant = Some((
                        name.to_owned(),
                        manifest
                            .variants
                            .keys()
                            .filter(|variant| variant.as_str() != name)
                            .cloned()
                            .collect::<Vec<_>>(),
                    ));
                } else if requested_variant.is_some() {
                    return Err(
                        "KiCad board variant option requires an .etchline-variants.json manifest"
                            .into(),
                    );
                }
            }
            selected_path
        };
        let text = std::fs::read_to_string(&path)?;
        let source_sha256 = format!("{:x}", sha2::Sha256::digest(text.as_bytes()));
        let expected_source_sha256 = options
            .as_mut()
            .and_then(Value::as_object_mut)
            .and_then(|options| options.remove("expected_source_sha256"))
            .map(|value| {
                value
                    .as_str()
                    .map(str::to_owned)
                    .ok_or("expected_source_sha256 must be a string")
            })
            .transpose()?;
        if expected_source_sha256
            .as_deref()
            .is_some_and(|expected| expected != source_sha256)
        {
            return Err("import source changed after review; request a new preview".into());
        }
        let reject = options
            .as_mut()
            .and_then(Value::as_object_mut)
            .and_then(|options| options.remove("reject_loss"))
            .map(serde_json::from_value::<std::collections::BTreeSet<LossCategory>>)
            .transpose()?;
        let allow = options
            .as_mut()
            .and_then(Value::as_object_mut)
            .and_then(|options| options.remove("allow_loss"))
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
        if (reject.is_some() || allow.is_some() || tolerance.is_some())
            && options
                .as_ref()
                .and_then(Value::as_object)
                .is_some_and(|map| map.is_empty())
        {
            options = None;
        }
        let is_kicad_board = matches!(&self, Self::KicadPcb | Self::Kicad);
        let net_alias_sidecar = if is_kicad_board
            && path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("kicad_pcb"))
        {
            let sidecar_path = path.with_extension("etchline-nets.json");
            if sidecar_path.is_file() {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct NetAliasesSidecar {
                    format: u32,
                    net_aliases: std::collections::BTreeMap<String, String>,
                }
                let sidecar: NetAliasesSidecar =
                    serde_json::from_slice(&std::fs::read(&sidecar_path)?)?;
                if sidecar.format != 1 {
                    return Err("unsupported Etchline net aliases sidecar format".into());
                }
                let options = options.get_or_insert_with(|| json!({}));
                let object = options
                    .as_object_mut()
                    .ok_or("KiCad import options must be an object")?;
                if object.contains_key("net_aliases") {
                    return Err(
                        "net aliases must come from either options or the sidecar, not both".into(),
                    );
                }
                object.insert("net_aliases".into(), json!(sidecar.net_aliases));
                Some(sidecar_path)
            } else {
                None
            }
        } else {
            None
        };
        let identity_source = options
            .as_ref()
            .and_then(|input| input["identity_source"].as_str())
            .or_else(|| path.file_name().and_then(|name| name.to_str()))
            .map(str::to_owned);
        let prepared = match self {
            Self::Netlist if options.is_none() => netlist::parse(&text),
            Self::KicadNetlist if options.is_none() => {
                kicad::netlist::parse(&text, board.nets.keys().cloned().collect())
            }
            Self::KicadPcb => kicad::board::parse(&text, &path, options),
            Self::Kicad
                if path
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("kicad_pcb")) =>
            {
                kicad::board::parse(&text, &path, options)
            }
            Self::Kicad => kicad::parse(&text, &path, options, &board.inner_copper_layers),
            Self::Dxf if options.is_none() => outline::dxf::parse(&text),
            Self::Svg if options.is_none() => outline::svg::parse(&text),
            _ => Err("this import format takes no options".into()),
        };
        let mut plan = prepared.map_err(|error| match error.downcast::<sexpr::ParseError>() {
            Ok(error) => Box::new(InvalidSyntax {
                token: text
                    .get(error.byte_offset..)
                    .and_then(|input| input.chars().next()),
                source_bytes: text.len(),
                error: *error,
                source_file: identity_source,
                source_sha256: source_sha256.clone(),
            }) as Box<dyn std::error::Error>,
            Err(error) => error,
        })?;
        if let Some((selected, unused)) = selected_variant {
            plan.preview
                .objects
                .push(json!({"kind":"board_variant_selection",
                "selected":selected,"unused_variants":unused}));
        }
        plan.preview.locate_unsupported_primitives(&text);
        if !plan.preview.unsupported_primitives.is_empty() {
            plan.preview.unsupported_primitive_source = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned());
        }
        plan.preview.source_sha256 = Some(source_sha256);
        plan.expected_source_sha256 = expected_source_sha256;
        if let Some(sidecar_path) = net_alias_sidecar {
            plan.preview
                .objects
                .push(json!({"kind":"net_aliases_sidecar",
                "path":crate::native_path::encode(&sidecar_path),"status":"loaded"}));
        }
        if is_kicad_board
            && path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("kicad_pcb"))
        {
            let sidecar_path = path.with_extension("etchline-stackup.json");
            if sidecar_path.is_file() {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct StackupSidecar {
                    format: u32,
                    physical_stackup: crate::stackup::Stackup,
                }
                let sidecar: StackupSidecar =
                    serde_json::from_slice(&std::fs::read(&sidecar_path)?)?;
                if sidecar.format != 1 {
                    return Err("unsupported Etchline stackup sidecar format".into());
                }
                let imported = plan
                    .board
                    .as_mut()
                    .ok_or("KiCad board import produced no board")?;
                sidecar.physical_stackup.validate(imported)?;
                sidecar
                    .physical_stackup
                    .validate_total(imported.thickness_um())?;
                imported.physical_stackup = Some(sidecar.physical_stackup);
                plan.preview.objects.push(json!({"kind":"stackup_sidecar","path":crate::native_path::encode(&sidecar_path),"status":"loaded"}));
            }
            let sidecar_path = path.with_extension("etchline-rules.json");
            if sidecar_path.is_file() {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct RuleRegionsSidecar {
                    format: u32,
                    rule_regions: std::collections::BTreeMap<String, crate::rules::RuleRegion>,
                }
                let sidecar: RuleRegionsSidecar =
                    serde_json::from_slice(&std::fs::read(&sidecar_path)?)?;
                if sidecar.format != 1 {
                    return Err("unsupported Etchline rule regions sidecar format".into());
                }
                let imported = plan
                    .board
                    .as_mut()
                    .ok_or("KiCad board import produced no board")?;
                for (name, region) in sidecar.rule_regions {
                    region
                        .validate()
                        .map_err(|error| format!("rule region {name}: {error}"))?;
                    if imported.rule_regions.insert(name.clone(), region).is_some() {
                        return Err(
                            format!("duplicate rule region {name} in import sidecar").into()
                        );
                    }
                    plan.preview
                        .objects
                        .push(json!({"kind":"regional_rule","id":name,
                        "scope":"board_region","purpose":"routing_constraint","status":"loaded"}));
                }
                plan.preview
                    .objects
                    .push(json!({"kind":"rule_regions_sidecar",
                    "path":crate::native_path::encode(&sidecar_path),"status":"loaded"}));
            }
        }
        plan.reject_loss = reject.unwrap_or_default();
        plan.allow_loss = allow.unwrap_or_default();
        plan.preview.accepted_losses = plan.allow_loss.clone();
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_sha256: Option<String>,
    pub units: Option<&'static str>,
    pub objects: Vec<Value>,
    pub missing_mappings: Vec<String>,
    pub unsupported_geometry: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unsupported_primitives: Vec<UnsupportedPrimitive>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsupported_primitive_source: Option<String>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub property_retention: std::collections::BTreeMap<&'static str, Value>,
    pub errors: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub syntax_error: Option<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub omissions: Vec<String>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub syntax_omissions: std::collections::BTreeMap<String, SyntaxOmission>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub net_aliases: std::collections::BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub net_alias_conflicts: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub endpoint_aliases: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub source_identities: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversion_manifest: Option<Value>,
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
    #[serde(skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub accepted_losses: std::collections::BTreeSet<LossCategory>,
}

#[derive(Default, Serialize)]
pub(crate) struct SyntaxOmission {
    count: usize,
    first_byte_range: Option<[usize; 2]>,
    byte_ranges: Vec<[usize; 2]>,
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
    pub allow_loss: std::collections::BTreeSet<LossCategory>,
    pub expected_source_sha256: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct UnsupportedPrimitive {
    parent_footprint: String,
    primitive: String,
    layer: String,
    reason: &'static str,
    source_byte_range: [usize; 2],
    source_line: usize,
    source_column: usize,
}

impl Preview {
    pub(crate) fn unsupported_primitive(
        &mut self,
        parent_footprint: &str,
        primitive: &str,
        layer: &str,
        range: Option<std::ops::Range<usize>>,
    ) {
        if let Some(range) = range {
            self.unsupported_primitives.push(UnsupportedPrimitive {
                parent_footprint: parent_footprint.into(),
                primitive: primitive.into(),
                layer: layer.into(),
                reason: "unsupported_footprint_legend_primitive",
                source_byte_range: [range.start, range.end],
                source_line: 0,
                source_column: 0,
            });
        }
    }

    fn locate_unsupported_primitives(&mut self, source: &str) {
        self.unsupported_primitives
            .sort_by_key(|entry| entry.source_byte_range);
        let mut characters = source.char_indices().peekable();
        let (mut line, mut column) = (1, 1);
        for entry in &mut self.unsupported_primitives {
            while let Some((_, character)) =
                characters.next_if(|(offset, _)| *offset < entry.source_byte_range[0])
            {
                if character == '\n' {
                    line += 1;
                    column = 1;
                } else {
                    column += 1;
                }
            }
            entry.source_line = line;
            entry.source_column = column;
        }
    }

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
            omission.first_byte_range = range.as_ref().map(|range| [range.start, range.end]);
        }
        if let Some(range) = range.as_ref() {
            omission.byte_ranges.push([range.start, range.end]);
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
            .filter(|category| !self.allow_loss.contains(category))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loss_policy_rejects_fabrication_and_allows_display_loss() {
        let mut preview = Preview::default();
        preview.fallback("zone-1", "geometry", "omitted", "unsupported geometry");
        preview.fallback("note-1", "silkscreen_text", "omitted", "annotation omitted");
        let plan = Plan {
            preview,
            reject_loss: [LossCategory::Fabrication, LossCategory::Display]
                .into_iter()
                .collect(),
            allow_loss: [LossCategory::Display].into_iter().collect(),
            ..Plan::default()
        };
        assert_eq!(plan.rejected_losses(), [LossCategory::Fabrication]);
    }

    #[test]
    fn kicad_board_round_trip_loads_native_stackup_sidecar() {
        let path = std::env::temp_dir().join(format!(
            "etchline-stackup-sidecar-{}-{}.kicad_pcb",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut board = Board::default();
        board.rule_regions.insert(
            "quiet-zone".into(),
            crate::rules::RuleRegion {
                polygon: vec![[1000, 1000], [5000, 1000], [5000, 5000], [1000, 5000]],
                layers: ["top".into()].into_iter().collect(),
                net_class: None,
                net: None,
                minimum_via_diameter_um: None,
                minimum_via_drill_um: None,
                minimum_trace_width_um: None,
                forbid_via_capture: false,
                adjacent_vias_only: false,
                precedence: 0,
                clearance_um: Some(400),
                clearance_authored_mm: None,
            },
        );
        for value in [
            json!({"op":"outline","min":[0,0],"max":[20,12]}),
            json!({"op":"set_physical_stackup","inner":[],
                "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
                "materials":{"CUSTOM":{"name":"Preserved laminate","source":"Private specification"}},
                "dielectrics":[{"id":"core","upper":"top","lower":"bottom","thickness_mm":1.53,"material_id":"CUSTOM"}],"thickness_mm":1.6}),
        ] {
            crate::model::edit(
                &mut board,
                serde_json::from_value(value).unwrap(),
                parts::get,
            )
            .unwrap();
        }
        crate::kicad_export::board(&board, 1, &path, None).unwrap();
        let plan = Format::KicadPcb
            .prepare(&path, None, &Board::default())
            .unwrap();
        let imported = plan.board.unwrap();
        assert_eq!(
            imported.physical_stackup.as_ref().unwrap().materials["CUSTOM"].name,
            "Preserved laminate"
        );
        assert_eq!(
            imported.physical_stackup.as_ref().unwrap().dielectrics[0]
                .id
                .as_deref(),
            Some("core")
        );
        assert_eq!(imported.rule_regions, board.rule_regions);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("etchline-stackup.json"));
    }
}
