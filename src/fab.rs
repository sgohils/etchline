//! Fabrication exports use a single immutable board and a shared coordinate frame.

use crate::geometry::{self, Issue};
use crate::model::{Board, Point, Rect, Result, Side};
use crate::project::{Project, publish_atomic, publish_fresh};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use zip::write::SimpleFileOptions;

pub mod assembly;
pub(crate) mod assurance;
pub mod drill;
pub mod gerber;
pub(crate) mod instructions;
pub mod panel;
pub mod signoff;

#[derive(Default)]
pub struct Options<'a> {
    pub variant: Option<&'a str>,
    pub stencil: bool,
    pub member_digests: bool,
    pub issue_ledger: bool,
    pub verification_report: bool,
}

pub struct Snapshot<'a> {
    pub revision: u64,
    pub board: &'a Board,
}

impl<'a> Snapshot<'a> {
    pub fn select(project: &'a Project, revision: Option<u64>) -> Result<Self> {
        let revision = revision.unwrap_or_else(|| project.head());
        Ok(Self {
            revision,
            board: project.board(revision)?,
        })
    }
}

/// Lower-left outline origin, X right and Y up as viewed from the top.
#[derive(Clone, Copy)]
pub struct Frame {
    pub origin: Point,
}

impl Frame {
    pub fn new(outline: Option<Rect>) -> Self {
        Self {
            origin: outline.map_or([0, 0], |rect| [rect.min[0], rect.max[1]]),
        }
    }

    pub fn point(self, native: Point) -> [i64; 2] {
        [
            i64::from(native[0]) - i64::from(self.origin[0]),
            i64::from(self.origin[1]) - i64::from(native[1]),
        ]
    }
}

/// Format micrometers as exact decimal millimeters.
pub fn mm(um: i64) -> String {
    let sign = if um < 0 { "-" } else { "" };
    let magnitude = um.unsigned_abs();
    format!("{sign}{}.{:03}", magnitude / 1000, magnitude % 1000)
}

pub struct Bundle {
    revision: u64,
    suffix: String,
    issues: Vec<Issue>,
    files: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GerberFeatureInventory {
    pub file: String,
    pub strokes: usize,
    pub flashes: usize,
    pub regions: usize,
    pub arcs: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtworkFlashMismatch {
    pub position_um: [i32; 2],
    pub expected_diameter_um: Option<i32>,
    pub actual_diameter_um: Option<i32>,
}

/// Compare resolved source pad flashes to those reconstructed from one layer.
pub fn compare_pad_flashes(
    expected: &BTreeMap<[i32; 2], i32>,
    actual: &BTreeMap<[i32; 2], i32>,
) -> Vec<ArtworkFlashMismatch> {
    expected
        .keys()
        .chain(actual.keys())
        .copied()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .filter_map(|position_um| {
            let expected_diameter_um = expected.get(&position_um).copied();
            let actual_diameter_um = actual.get(&position_um).copied();
            (expected_diameter_um != actual_diameter_um).then_some(ArtworkFlashMismatch {
                position_um,
                expected_diameter_um,
                actual_diameter_um,
            })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ArtworkTrace {
    pub layer: String,
    pub from_um: Point,
    pub to_um: Point,
    pub width_um: i32,
}

fn normalized_trace(mut trace: ArtworkTrace) -> ArtworkTrace {
    if trace.to_um < trace.from_um {
        std::mem::swap(&mut trace.from_um, &mut trace.to_um);
    }
    trace
}

pub fn compare_drawn_traces(
    expected: &[ArtworkTrace],
    actual: &[ArtworkTrace],
) -> Vec<ArtworkTrace> {
    let expected = expected
        .iter()
        .cloned()
        .map(normalized_trace)
        .collect::<std::collections::BTreeSet<_>>();
    let actual = actual
        .iter()
        .cloned()
        .map(normalized_trace)
        .collect::<std::collections::BTreeSet<_>>();
    expected.symmetric_difference(&actual).cloned().collect()
}

pub fn compare_outline_loops(native: &[Point], artwork: &[Point]) -> Vec<String> {
    fn check(points: &[Point], role: &str, findings: &mut Vec<String>) {
        if points.len() < 4 || points.first() != points.last() {
            findings.push(format!("{role} outline is not a closed loop"));
        }
        if points.windows(2).any(|edge| edge[0] == edge[1]) {
            findings.push(format!("{role} outline contains a zero-length segment"));
        }
    }
    let mut findings = Vec::new();
    check(native, "native", &mut findings);
    check(artwork, "artwork", &mut findings);
    if native.len() >= 4 && artwork.len() >= 4 && native != artwork {
        findings.push("native and artwork outline loops differ in position or orientation".into());
    }
    findings
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtworkBoundsFinding {
    pub layer: String,
    pub bounds_um: Rect,
    pub outside_board_envelope: bool,
}

pub fn artwork_layer_bounds(
    layer: &str,
    points: &[Point],
    board_envelope: Rect,
) -> Option<ArtworkBoundsFinding> {
    if points.is_empty() {
        return None;
    }
    let bounds_um = Rect {
        min: [
            points.iter().map(|point| point[0]).min()?,
            points.iter().map(|point| point[1]).min()?,
        ],
        max: [
            points.iter().map(|point| point[0]).max()?,
            points.iter().map(|point| point[1]).max()?,
        ],
    };
    let outside_board_envelope = bounds_um.min[0] < board_envelope.min[0]
        || bounds_um.min[1] < board_envelope.min[1]
        || bounds_um.max[0] > board_envelope.max[0]
        || bounds_um.max[1] > board_envelope.max[1];
    Some(ArtworkBoundsFinding {
        layer: layer.into(),
        bounds_um,
        outside_board_envelope,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtworkPackageComparison {
    pub artifact_bytes_changed: bool,
    pub physical_geometry_changed: bool,
    pub formatting_only: bool,
    pub trace_changes: usize,
    pub flash_changes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArchiveMemberDelta {
    pub member: String,
    pub kind: &'static str,
}

pub fn compare_archive_members(
    expected: &BTreeMap<String, String>,
    actual: &BTreeMap<String, String>,
) -> Vec<ArchiveMemberDelta> {
    expected
        .keys()
        .chain(actual.keys())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .filter_map(|member| match (expected.get(member), actual.get(member)) {
            (Some(_), None) => Some(ArchiveMemberDelta {
                member: member.to_string(),
                kind: "missing",
            }),
            (None, Some(_)) => Some(ArchiveMemberDelta {
                member: member.to_string(),
                kind: "unexpected",
            }),
            (Some(left), Some(right)) if left != right => Some(ArchiveMemberDelta {
                member: member.to_string(),
                kind: "changed",
            }),
            _ => None,
        })
        .collect()
}

pub fn verify_artwork_alignment(
    native_points_um: &[Point],
    artwork_points_um: &[Point],
) -> Result<[i32; 2]> {
    if native_points_um.is_empty() || native_points_um.len() != artwork_points_um.len() {
        return Err("artwork alignment requires matching nonempty native witness points".into());
    }
    let offset = [
        i32::try_from(i64::from(native_points_um[0][0]) - i64::from(artwork_points_um[0][0]))
            .map_err(|_| "artwork alignment offset exceeds native range")?,
        i32::try_from(i64::from(native_points_um[0][1]) - i64::from(artwork_points_um[0][1]))
            .map_err(|_| "artwork alignment offset exceeds native range")?,
    ];
    if native_points_um
        .iter()
        .zip(artwork_points_um)
        .any(|(native, artwork)| {
            i64::from(native[0]) - i64::from(artwork[0]) != i64::from(offset[0])
                || i64::from(native[1]) - i64::from(artwork[1]) != i64::from(offset[1])
        })
    {
        return Err("artwork alignment differs between design origin and drill witnesses".into());
    }
    Ok(offset)
}

pub fn compare_artwork_packages(
    first_bytes: &[u8],
    second_bytes: &[u8],
    first_traces: &[ArtworkTrace],
    second_traces: &[ArtworkTrace],
    first_flashes: &BTreeMap<[i32; 2], i32>,
    second_flashes: &BTreeMap<[i32; 2], i32>,
) -> ArtworkPackageComparison {
    let trace_changes = compare_drawn_traces(first_traces, second_traces).len();
    let flash_changes = compare_pad_flashes(first_flashes, second_flashes).len();
    let physical_geometry_changed = trace_changes != 0 || flash_changes != 0;
    let artifact_bytes_changed = first_bytes != second_bytes;
    ArtworkPackageComparison {
        artifact_bytes_changed,
        physical_geometry_changed,
        formatting_only: artifact_bytes_changed && !physical_geometry_changed,
        trace_changes,
        flash_changes,
    }
}

fn inventory_gerber(file: &str, source: &str) -> GerberFeatureInventory {
    let mut inventory = GerberFeatureInventory {
        file: file.into(),
        strokes: 0,
        flashes: 0,
        regions: 0,
        arcs: 0,
    };
    inventory.strokes = source.matches("D01*").count();
    inventory.flashes = source.matches("D03*").count();
    inventory.regions = source.matches("G36*").count();
    inventory.arcs = source.matches("G02*").count() + source.matches("G03*").count();
    inventory
}

impl Bundle {
    pub fn review_manifest(&self) -> Result<Value> {
        let manifest: Value = serde_json::from_str(
            self.files
                .get("manifest.json")
                .ok_or("fabrication manifest missing")?,
        )?;
        Ok(json!({
            "schema": "etchline.manufacturing_review.v1",
            "source_revision": manifest["source_revision"],
            "assembly_variant": manifest["assembly"]["variant"],
            "outputs": manifest["files"],
            "board_sha256": manifest["board_sha256"],
        }))
    }

    pub fn build(snapshot: Snapshot<'_>) -> Result<Self> {
        Self::build_with_options(snapshot, Options::default())
    }

    pub fn build_with_options(snapshot: Snapshot<'_>, options: Options<'_>) -> Result<Self> {
        let Snapshot { revision, board } = snapshot;
        let variant = assembly::Variant::select(board, options.variant)?;
        let stencil = options
            .stencil
            .then(|| crate::apertures::Stencil::build(board, variant))
            .transpose()?;
        let frame = Frame::new(board.outline);
        let artwork = crate::silk::artwork(board);
        let items = geometry::items(board);
        let fills = crate::pour::FillSnapshot::evaluate(board, &items);
        let mut issues = geometry::check_snapshot(board, &artwork, &items, fills.primary());
        let mut files = BTreeMap::new();
        let mut omitted = BTreeMap::new();
        let stack: Vec<_> = board.copper_layer_names().collect();
        let layer_count = stack.len();
        let mut copper_layers = Vec::new();
        for (index, name) in stack.into_iter().enumerate() {
            let ordinal = index + 1;
            let (layer, filename) = match index {
                0 => (geometry::CopperLayer::Top, "copper-top.gbr".to_owned()),
                _ if ordinal == layer_count => (
                    geometry::CopperLayer::Bottom,
                    "copper-bottom.gbr".to_owned(),
                ),
                _ => (
                    geometry::CopperLayer::Inner(index - 1),
                    format!("copper-L{ordinal}.gbr"),
                ),
            };
            let regions = fills.on_copper_layer(layer);
            files.insert(
                filename.clone(),
                gerber::copper_layer(board, &items, frame, layer, ordinal, regions)?,
            );
            copper_layers.push(json!({"name":name,"index":ordinal,"file":filename}));
        }
        for (side, mask, silk) in [
            (Side::Top, "mask-top.gbr", "silk-top.gbr"),
            (Side::Bottom, "mask-bottom.gbr", "silk-bottom.gbr"),
        ] {
            files.insert(mask.into(), gerber::mask(board, frame, side));
            record(
                &mut files,
                &mut omitted,
                silk,
                gerber::silk_layer(&artwork, frame, side),
                "no_silkscreen_geometry",
            );
        }
        let outline = match board.outline {
            Some(outline) => Some(match board.profile.as_ref() {
                Some(profile) if profile.has_arcs() => gerber::arc_profile(profile, frame)?,
                Some(profile) => gerber::polygonal_profile(profile, frame),
                None => gerber::profile(outline, frame),
            }),
            None => None,
        };
        record(
            &mut files,
            &mut omitted,
            "outline.gbr",
            outline,
            "missing_board_outline",
        );

        let drills = drill::Drills::from_board(board);
        for (group, programs) in drills.files(frame, layer_count) {
            if programs.is_empty() {
                let (filename, reason) = match group {
                    "plated" => ("plated.drl", "no_supported_plated_holes"),
                    _ => ("non-plated.drl", "no_non_plated_holes"),
                };
                omitted.insert(filename, reason);
            }
            files.extend(programs);
        }
        let mut partial_drills = Vec::new();
        for program in drills.partial_programs(frame, layer_count) {
            partial_drills
                .push(json!({"file":program.filename,"layers":program.layers,"kind":program.kind}));
            files.insert(program.filename, program.contents);
        }
        let unsupported = drills.unsupported;
        issues.extend(unsupported.iter().map(|id| Issue {
            code: "unsupported_drill_slot",
            net: None,
            items: vec![id.clone()],
            at_um: None,
            side: None,
            layer: None,
            reason: None,
            actual_um: None,
            limit_um: None,
        }));
        let tables = assembly::variant_tables(board, frame, variant, options.variant);
        files.insert("bom.csv".into(), tables.bom);
        files.insert("placement.csv".into(), tables.placement);
        if let Some(name) = options.variant {
            files.insert(
                "procurement-notes.csv".into(),
                assembly::procurement_notes(board, variant, name),
            );
        }
        let mut stencil_layers = Vec::new();
        for (side, name) in [
            (Side::Top, "paste-top.gbr"),
            (Side::Bottom, "paste-bottom.gbr"),
        ] {
            if let Some(stencil) = &stencil {
                let layer = stencil
                    .layers
                    .get(&side)
                    .map(|openings| gerber::paste(openings, frame, side))
                    .transpose()?;
                if layer.is_some() {
                    stencil_layers.push(name);
                }
                record(&mut files, &mut omitted, name, layer, "no_paste_apertures");
            } else {
                omitted.insert(
                    name,
                    if variant.is_some() {
                        "stencil_not_requested"
                    } else {
                        "paste_geometry_unavailable"
                    },
                );
            }
        }
        let fabrication_stackup = "stackup.json";
        if let Some(stackup) = &board.physical_stackup
            && let Some(conductors) = stackup.conductors(board)
        {
            let layers:Vec<_>=conductors.into_iter().zip(&copper_layers).map(|(layer,gerber)|json!({
                "layer":layer.layer,"gerber":gerber["file"],"ordinal":gerber["index"],
                "thickness_um":layer.thickness_um,"top_um":layer.top_um,"bottom_um":layer.bottom_um,
            })).collect();
            let mut text = serde_json::to_string_pretty(&json!({
                "units":"um","z_reference":"board_midplane","total_thickness_um":board.thickness_um(),
                "copper_layers":layers,"dielectric_intervals":stackup.dielectrics,
            }))?;
            text.push('\n');
            files.insert(fabrication_stackup.into(), text);
        }
        let ledger_name = "draft-issues.json";
        if options.issue_ledger && !issues.is_empty() {
            let mut by_code = BTreeMap::<&str, Vec<&Issue>>::new();
            for issue in &issues {
                by_code.entry(issue.code).or_default().push(issue);
            }
            files.insert(
                ledger_name.to_owned(),
                serde_json::to_string_pretty(&json!({
                    "source_revision":revision,"status":"draft","groups":by_code,
                }))? + "\n",
            );
        }
        let harness_wiring_file = if let Some(name) = options.variant {
            let evidence = crate::schematic::harness_variant_evidence(board, revision, name)?;
            if evidence["harnesses"]
                .as_array()
                .is_some_and(|items| !items.is_empty())
            {
                let file = "harness-wiring.json";
                files.insert(file.into(), serde_json::to_string_pretty(&evidence)? + "\n");
                Some(file)
            } else {
                None
            }
        } else {
            None
        };
        if options.verification_report {
            files.insert(
                "drc-report.json".into(),
                serde_json::to_string_pretty(&json!({
                    "source_revision":revision,"issue_count":issues.len(),"issues":issues,
                }))? + "
",
            );
        }
        let manifest_name = "manifest.json";
        let names: Vec<_> = files
            .keys()
            .map(String::as_str)
            .chain([manifest_name])
            .collect();
        let mut manifest = json!({
            "format": 1,
            "source_revision": revision,
            "status": if issues.is_empty() { "ready" } else { "draft" },
            "units": "mm",
            "coordinates": {
                "origin": if board.outline.is_some() { "outline_lower_left" } else { "native_zero" },
                "origin_native_mm": frame.origin.map(|um| f64::from(um) / 1000.0),
                "axes": "x_right_y_up_top_view",
                "gerber_integer_digits": 4,
                "gerber_decimal_digits": 6,
                "board_decimal_digits": 3,
                "drill_decimal_digits": 3,
                "bottom_layers_mirrored": false,
            },
            "files": names,
            "omitted_files": omitted,
            "unsupported_geometry": {"drilled_slots": unsupported},
            "solder_mask": {"pad_expansion_mm": 0, "vias": "tented_both_sides"},
            "assembly": {
                "placement": "smd_only",
                "rotation": "ccw_top_view_after_bottom_local_x_mirror",
                "omitted_components": tables.omitted,
            },
            "checks": {
                "status": if issues.is_empty() { "pass" } else { "fail" },
                "issue_count": issues.len(),
                "issues": issues,
            },
        });
        if board.dfm_preset != crate::dfm::Preset::Etchline || !board.dfm_rules.is_empty() {
            manifest["dfm"] =
                board
                    .dfm_preset
                    .report_with_fill(revision, board, &items, Some(&fills));
        }
        if let Some(convention) = board.bottom_placement {
            manifest["assembly"]["bottom_convention"] = json!(convention);
            manifest["assembly"]["rotation"] = json!("side_specific");
        }
        if let Some(name) = &board.assembly_datum {
            manifest["assembly"]["placement_datum"] =
                json!({"name":name,"native_um":board.assembly_datums[name]});
        }
        if files.contains_key(fabrication_stackup) {
            manifest["fabrication_stackup"] = json!(fabrication_stackup);
        }
        if let Some(stackup) = &board.physical_stackup {
            manifest["stackup"] = json!({
                "fabrication_profile":stackup.fabrication_profile,
                "fabrication_profile_version":stackup.fabrication_profile_version,
                "materials":stackup.materials,
                "dielectric_intervals":stackup.dielectrics,
                "missing_material_facts":crate::stackup::missing_material_facts(stackup),
            });
        }
        if layer_count > 2 {
            manifest["copper_layers"] = json!(copper_layers);
        }
        let drill_roles = files
            .iter()
            .filter(|(name, _)| name.ends_with(".drl"))
            .map(|(name, contents)| {
                assurance::drill_member_inventory(contents).map(|role| (name, role))
            })
            .collect::<Result<BTreeMap<_, _>>>()?;
        if !drill_roles.is_empty() {
            manifest["drill_roles"] = json!(drill_roles);
        }
        if !partial_drills.is_empty() {
            manifest["partial_drills"] = json!(partial_drills);
        }
        if fills.primary().is_some() {
            manifest["copper_pour"] = crate::pour::summary(fills.primary());
        }
        if crate::apertures::has_mask_settings(board) {
            manifest["solder_mask"] = json!({
                "default_pad_expansion_mm": 0, "per_pad_settings": true, "vias": "tented_both_sides"
            });
        }
        if let Some(vias) = crate::apertures::via_mask_report(board) {
            manifest["solder_mask"]["vias"] = vias;
        }
        if variant.is_some() || stencil.is_some() {
            manifest["assembly"]["reconciliation"] = assembly::reconciliation(board, variant);
            manifest["assembly"]["variant"] = json!(options.variant);
            if let Some(file) = harness_wiring_file {
                manifest["assembly"]["harness_wiring"] = json!({
                    "file":file,"variant":options.variant,"source_revision":revision
                });
            }
            manifest["assembly"]["dnp_references"] = json!(
                variant
                    .into_iter()
                    .flat_map(assembly::Variant::dnp)
                    .collect::<Vec<_>>()
            );
            if let (Some(paste), Some(thickness)) = (&stencil, board.dfm_rules.stencil_thickness_um)
            {
                manifest["paste_volume"] = paste.paste_volume(thickness);
            }
            manifest["stencil"] = json!({
                "requested": options.stencil,
                "layers": stencil_layers,
                "disabled_apertures": stencil.map_or_else(Vec::new, |stencil| stencil.omitted),
            });
        }
        manifest["board_sha256"] = json!(assurance::member_digest(&serde_json::to_vec(board)?));
        if files.contains_key(ledger_name) {
            manifest["draft_issue_ledger"] = json!(ledger_name);
        }
        if options.member_digests {
            manifest["member_sha256"] = json!(
                files
                    .iter()
                    .map(|(name, contents)| (name, assurance::member_digest(contents.as_bytes())))
                    .collect::<BTreeMap<_, _>>()
            );
        }
        if options.verification_report {
            let source =
                json!({"source_revision":revision,"board_sha256":manifest["board_sha256"]});
            manifest["member_bytes"] = json!(
                files
                    .iter()
                    .map(|(name, text)| (name, text.len()))
                    .collect::<BTreeMap<_, _>>()
            );
            manifest["assembly"]["member_sources"] =
                json!({"bom.csv":source,"placement.csv":source});
            manifest["artwork_verification"] = json!({
                "layers": files.iter().filter(|(name, _)| name.ends_with(".gbr"))
                    .map(|(name, contents)| inventory_gerber(name, contents))
                    .collect::<Vec<_>>(),
                "status": "inventory_only",
            });
        }
        files.insert(
            manifest_name.into(),
            serde_json::to_string_pretty(&manifest)? + "\n",
        );
        Ok(Self {
            revision,
            suffix: format!(
                "{}{}",
                if options.stencil { "-stencil" } else { "" },
                variant_suffix(options.variant)
            ),
            issues,
            files,
        })
    }

    pub fn filename(&self) -> String {
        let draft = if self.issues.is_empty() { "" } else { "-draft" };
        format!("board-r{}-fab{}{draft}.zip", self.revision, self.suffix)
    }

    pub fn files(&self) -> &BTreeMap<String, String> {
        &self.files
    }

    /// Count emitted drawing operations for each Gerber member in stable file order.
    pub fn gerber_feature_inventory(&self) -> Vec<GerberFeatureInventory> {
        self.files
            .iter()
            .filter(|(name, _)| name.ends_with(".gbr"))
            .map(|(name, contents)| inventory_gerber(name, contents))
            .collect()
    }

    pub(crate) fn require_ready(&self) -> Result<()> {
        if !self.issues.is_empty() {
            let nets = self
                .issues
                .iter()
                .filter(|issue| issue.code == "unconnected")
                .filter_map(|issue| issue.net.as_deref())
                .collect::<std::collections::BTreeSet<_>>();
            let mut message = format!(
                "fabrication release has {} blocking board findings",
                self.issues.len()
            );
            if !nets.is_empty() {
                message.push_str(": incomplete nets ");
                message.push_str(&nets.into_iter().take(16).collect::<Vec<_>>().join(", "));
            }
            for issue in self
                .issues
                .iter()
                .filter(|issue| issue.code == "clearance")
                .take(4)
            {
                message.push_str("; clearance between ");
                message.push_str(&issue.items.join(" and "));
            }
            return Err(message.into());
        }
        Ok(())
    }

    pub fn publish(&self, path: &Path) -> Result<Value> {
        publish_archive(path, self.files())?;
        let mut reply = json!({
            "zip": crate::native_path::encode(path),
            "revision": self.revision,
            "check_status": if self.issues.is_empty() { "pass" } else { "fail" },
            "issue_count": self.issues.len(),
        });
        if !self.issues.is_empty() {
            let mut by_code = BTreeMap::new();
            for issue in &self.issues {
                *by_code.entry(issue.code).or_insert(0usize) += 1;
            }
            reply["issue_summary"] = json!(by_code);
        }
        Ok(reply)
    }
}

pub(crate) fn publish_archive(path: &Path, files: &BTreeMap<String, String>) -> Result<()> {
    publish_atomic(path, |out| write_archive(out, files))
}

pub(crate) fn publish_fresh_archive(path: &Path, files: &BTreeMap<String, String>) -> Result<()> {
    publish_fresh(path, |out| write_archive(out, files))
}

pub(crate) fn publish_binary_archive(path: &Path, files: &BTreeMap<String, Vec<u8>>) -> Result<()> {
    publish_atomic(path, |out| write_archive(out, files))
}

pub(crate) fn publish_fresh_binary_archive(
    path: &Path,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<()> {
    publish_fresh(path, |out| write_archive(out, files))
}

fn write_archive<T: AsRef<[u8]>>(
    out: impl Write + std::io::Seek,
    files: &BTreeMap<String, T>,
) -> Result<()> {
    let mut archive = zip::ZipWriter::new(out);
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::default())
        .unix_permissions(0o644);
    for (name, contents) in files {
        archive.start_file(name, options)?;
        archive.write_all(contents.as_ref())?;
    }
    archive.finish()?;
    Ok(())
}

pub(crate) fn variant_suffix(variant: Option<&str>) -> String {
    variant.map_or_else(String::new, |name| format!("-variant-{name}"))
}

fn record(
    files: &mut BTreeMap<String, String>,
    omitted: &mut BTreeMap<&'static str, &'static str>,
    name: &'static str,
    contents: Option<String>,
    reason: &'static str,
) {
    if let Some(contents) = contents {
        files.insert(name.into(), contents);
    } else {
        omitted.insert(name, reason);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gerber_feature_inventory_counts_draws_flashes_regions_and_arcs() {
        let inventory = inventory_gerber("F_Cu.gbr", "D01*\nD03*\nG36*\nG02*\nG03*\n");
        assert_eq!(
            inventory,
            GerberFeatureInventory {
                file: "F_Cu.gbr".into(),
                strokes: 1,
                flashes: 1,
                regions: 1,
                arcs: 2,
            }
        );
    }

    #[test]
    fn selects_existing_revision_and_rejects_unknown_revision() {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                board.outline = Some(Rect::from_mm([-3.0, 2.0], [4.0, 7.0])?);
                Ok(())
            })
            .unwrap();
        assert!(
            Snapshot::select(&project, Some(0))
                .unwrap()
                .board
                .outline
                .is_none()
        );
        assert_eq!(Snapshot::select(&project, None).unwrap().revision, 1);
        assert!(Snapshot::select(&project, Some(2)).is_err());
    }

    #[test]
    fn converts_signed_coordinates_without_rounding() {
        let frame = Frame::new(Some(Rect {
            min: [-3000, 2000],
            max: [4000, 7000],
        }));
        assert_eq!(frame.point([-3000, 7000]), [0, 0]);
        assert_eq!(frame.point([4000, 2000]), [7000, 5000]);
        assert_eq!(frame.point([-3001, 7001]).map(mm), ["-0.001", "-0.001"]);
    }

    #[test]
    fn manifest_contains_fabrication_profile_and_interval_material_metadata() {
        let mut board = Board::default();
        for edit in [
            json!({"op":"outline","min":[0,0],"max":[20,12]}),
            json!({"op":"set_physical_stackup","inner":[],
                "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
                "materials":{"FR4":{"name":"Standard FR-4","source":"Fabricator sheet"}},
                "dielectrics":[{"id":"core-main","upper":"top","lower":"bottom","thickness_mm":1.53,"material_id":"FR4"}],
                "thickness_mm":1.6,"fabrication_profile":"prototype"}),
        ] {
            crate::model::edit(
                &mut board,
                serde_json::from_value(edit).unwrap(),
                crate::parts::get,
            )
            .unwrap();
        }
        let bundle = Bundle::build(Snapshot {
            revision: 1,
            board: &board,
        })
        .unwrap();
        let manifest: Value = serde_json::from_str(&bundle.files()["manifest.json"]).unwrap();
        assert_eq!(manifest["stackup"]["fabrication_profile"], "prototype");
        assert_eq!(manifest["stackup"]["fabrication_profile_version"], 1);
        assert_eq!(
            manifest["stackup"]["dielectric_intervals"][0]["id"],
            "core-main"
        );
        assert_eq!(
            manifest["stackup"]["dielectric_intervals"][0]["material_id"],
            "FR4"
        );
        assert_eq!(
            manifest["stackup"]["missing_material_facts"]["FR4"],
            json!(["relative_permittivity", "loss_tangent"])
        );
    }
}

#[cfg(test)]
#[test]
fn four_layer_coupon_plots_native_replaced_and_suppressed_lands() {
    use crate::pad_geometry::{LayerLand, LayerLandOverride, PadLayerOverride};
    use gerber_parser::gerber_types::{Aperture, Command, DCode, FunctionCode, Operation};

    let mut board = Board {
        inner_copper_layers: vec!["wide".into(), "bare".into()],
        ..Default::default()
    };
    for edit in [
        json!({"op":"outline","min":[0,0],"max":[25,20]}),
        json!({"op":"place","id":"J1","part":"POWER-2","library_revision":1,
               "at":[10,10],"rotation":0,"side":"top"}),
    ] {
        crate::model::edit(
            &mut board,
            serde_json::from_value(edit).unwrap(),
            crate::parts::get,
        )
        .unwrap();
    }
    let pad = &board.components["J1"].pads["POS"];
    let geometry = LayerLand {
        diameter: 2600,
        ..LayerLand::from(pad)
    };
    let overrides = PadLayerOverride::validate_all(
        &[
            PadLayerOverride {
                layer: "wide".into(),
                land: LayerLandOverride::Replace { geometry },
            },
            PadLayerOverride {
                layer: "bare".into(),
                land: LayerLandOverride::Suppress,
            },
        ],
        &board,
    )
    .unwrap();
    board
        .components
        .get_mut("J1")
        .unwrap()
        .pads
        .get_mut("POS")
        .unwrap()
        .layer_overrides = overrides;

    let bundle = Bundle::build(Snapshot {
        revision: 0,
        board: &board,
    })
    .unwrap();
    let flashes = |name: &str| {
        let plot =
            gerber_parser::parse(std::io::BufReader::new(bundle.files[name].as_bytes())).unwrap();
        assert!(plot.errors().is_empty(), "{name}: {:?}", plot.errors());
        let mut width = None;
        let mut found = BTreeMap::new();
        for cmd in plot.commands() {
            match cmd {
                Command::FunctionCode(FunctionCode::DCode(DCode::SelectAperture(code))) => {
                    let Aperture::Circle(circle) = &plot.apertures[code] else {
                        panic!("expected circle")
                    };
                    width = Some((circle.diameter * 1000.0).round() as i32);
                }
                Command::FunctionCode(FunctionCode::DCode(DCode::Operation(Operation::Flash(
                    Some(at),
                )))) => {
                    let mm_x: f64 = at.x.unwrap().into();
                    let mm_y: f64 = at.y.unwrap().into();
                    found.insert(
                        [
                            (mm_x * 1000.0).round() as i32,
                            (mm_y * 1000.0).round() as i32,
                        ],
                        width.unwrap(),
                    );
                }
                _ => {}
            }
        }
        found
    };
    let front = flashes("copper-top.gbr");
    assert_eq!(
        front,
        BTreeMap::from([([10_000, 10_000], 1600), ([10_000, 7460], 1600)])
    );
    assert_eq!(flashes("copper-bottom.gbr"), front);
    assert_eq!(
        flashes("copper-L2.gbr"),
        BTreeMap::from([([10_000, 10_000], 2600), ([10_000, 7460], 1600)])
    );
    assert_eq!(
        flashes("copper-L3.gbr"),
        BTreeMap::from([([10_000, 7460], 1600)])
    );
    let drill = &bundle.files["plated.drl"];
    assert!(drill.contains("TF.FileFunction,Plated,1,4,PTH"));
    assert!(drill.contains("C0.900"));
    assert_eq!(
        drill.lines().filter(|line| line.starts_with('X')).count(),
        2
    );
}
