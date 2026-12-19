//! Fabrication exports use a single immutable board and a shared coordinate frame.

use crate::geometry::{self, Issue};
use crate::model::{Board, Point, Rect, Result, Side};
use crate::project::{Project, publish_atomic};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use zip::write::SimpleFileOptions;

pub mod assembly;
pub mod drill;
pub mod gerber;

#[derive(Default)]
pub struct Options<'a> {
    pub variant: Option<&'a str>,
    pub stencil: bool,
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

impl Bundle {
    pub fn build(snapshot: Snapshot<'_>) -> Result<Self> {
        Self::build_with_options(snapshot, Options::default())
    }

    pub fn build_with_options(snapshot: Snapshot<'_>, options: Options<'_>) -> Result<Self> {
        let Snapshot { revision, board } = snapshot;
        if board.tracks.values().any(|track| track.arc.is_some()) {
            return Err(
                "fabrication export cannot faithfully encode native circular copper tracks yet"
                    .into(),
            );
        }
        let variant = assembly::Variant::select(board, options.variant)?;
        let stencil = options
            .stencil
            .then(|| crate::apertures::Stencil::build(board, variant))
            .transpose()?;
        let frame = Frame::new(board.outline);
        let artwork = crate::silk::artwork(board);
        let items = geometry::items(board);
        let fill = crate::pour::fill_items(board, &items);
        let mut issues = geometry::check_snapshot(board, &artwork, &items, fill.as_ref());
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
            let regions = fill.as_ref().filter(|_| {
                board.pour.as_ref().is_some_and(|pour| {
                    matches!(
                        (pour.layer, layer),
                        (Side::Top, geometry::CopperLayer::Top)
                            | (Side::Bottom, geometry::CopperLayer::Bottom)
                    )
                })
            });
            files.insert(
                filename.clone(),
                gerber::copper_layer(&items, frame, layer, ordinal, regions),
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
        }));
        let tables = assembly::variant_tables(board, frame, variant);
        files.insert("bom.csv".into(), tables.bom);
        files.insert("placement.csv".into(), tables.placement);
        let mut stencil_layers = Vec::new();
        for (side, name) in [
            (Side::Top, "paste-top.gbr"),
            (Side::Bottom, "paste-bottom.gbr"),
        ] {
            if let Some(stencil) = &stencil {
                let layer = stencil
                    .layers
                    .get(&side)
                    .map(|openings| gerber::paste(openings, frame, side));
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
        if layer_count > 2 {
            manifest["copper_layers"] = json!(copper_layers);
        }
        if !partial_drills.is_empty() {
            manifest["partial_drills"] = json!(partial_drills);
        }
        if fill.is_some() {
            manifest["copper_pour"] = crate::pour::summary(fill.as_ref());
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
            manifest["assembly"]["variant"] = json!(options.variant);
            manifest["assembly"]["dnp_references"] = json!(
                variant
                    .into_iter()
                    .flat_map(assembly::Variant::dnp)
                    .collect::<Vec<_>>()
            );
            manifest["stencil"] = json!({
                "requested": options.stencil,
                "layers": stencil_layers,
                "disabled_apertures": stencil.map_or_else(Vec::new, |stencil| stencil.omitted),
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

    pub fn publish(&self, path: &Path) -> Result<Value> {
        publish_atomic(path, |out| {
            let mut archive = zip::ZipWriter::new(out);
            let options = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored)
                .last_modified_time(zip::DateTime::default())
                .unix_permissions(0o644);
            for (name, contents) in self.files() {
                archive.start_file(name, options)?;
                archive.write_all(contents.as_bytes())?;
            }
            archive.finish()?;
            Ok(())
        })?;
        let mut reply = json!({
            "zip": path,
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
}
