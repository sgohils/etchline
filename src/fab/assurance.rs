use crate::model::Result;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::Path;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FabricationReviewReceipt {
    decision: super::signoff::DecisionStatus,
    manifest_sha256: String,
    members: BTreeMap<String, String>,
    #[serde(default)]
    declared_roles: Option<BTreeSet<String>>,
}

const MANIFEST: &str = "manifest.json";
const MAX_EXPANDED_BYTES: usize = 128 * 1024 * 1024;
const MAX_ENTRY_BYTES: usize = 32 * 1024 * 1024;
const MAX_ENTRIES: usize = 4096;

struct BundleContents {
    entries: BTreeMap<String, Vec<u8>>,
    manifest: Value,
}

impl BundleContents {
    fn read(path: &Path) -> Result<Self> {
        Self::read_with_limits(path, MAX_ENTRY_BYTES, MAX_EXPANDED_BYTES)
    }

    fn read_with_limits(
        path: &Path,
        max_entry_bytes: usize,
        max_expanded_bytes: usize,
    ) -> Result<Self> {
        let archive = read_archive_bytes(path)?;
        Self::from_archive(&archive, max_entry_bytes, max_expanded_bytes)
    }

    fn from_archive(
        archive: &[u8],
        max_entry_bytes: usize,
        max_expanded_bytes: usize,
    ) -> Result<Self> {
        let mut zip = zip::ZipArchive::new(Cursor::new(archive))?;
        validate_directory(archive, zip.len())?;
        if zip.len() > MAX_ENTRIES {
            return Err("fabrication archive has too many members".into());
        }
        let mut expanded = 0usize;
        let mut entries = BTreeMap::new();
        let mut names = BTreeSet::new();
        for index in 0..zip.len() {
            let file = zip.by_index(index)?;
            let name = file.name().to_owned();
            if !names.insert(name.to_ascii_lowercase()) {
                return Err(format!("duplicate or case-folded fabrication member {name}").into());
            }
            if file.is_dir() {
                continue;
            }
            let expected = usize::try_from(file.size())?;
            let remaining = max_expanded_bytes.saturating_sub(expanded);
            if expected > max_entry_bytes || expected > remaining {
                return Err(format!(
                    "expanded fabrication archive would exceed its limit at {name}"
                )
                .into());
            }
            let mut bytes = Vec::new();
            file.take((expected + 1) as u64).read_to_end(&mut bytes)?;
            if bytes.len() != expected {
                return Err(format!("fabrication member {name} exceeds its declared size").into());
            }
            expanded += bytes.len();
            entries.insert(name, bytes);
        }
        let manifest = serde_json::from_slice(
            entries
                .get(MANIFEST)
                .ok_or("fabrication bundle is missing manifest.json")?,
        )?;
        if !matches!(manifest, Value::Object(_)) {
            return Err("invalid fabrication manifest".into());
        }
        Ok(Self { entries, manifest })
    }

    fn digests(&self) -> Result<Value> {
        let Some(digests) = self.manifest.get("member_sha256") else {
            return Ok(json!({"present":false}));
        };
        let digests = digests
            .as_object()
            .ok_or("invalid fabrication member digest inventory")?;
        let mut mismatches = Vec::new();
        for (name, expected) in digests {
            let expected = expected
                .as_str()
                .ok_or("invalid fabrication member digest")?;
            if expected.len() != 64
                || !expected
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            {
                return Err(format!("invalid fabrication member digest for {name}").into());
            }
            if self
                .entries
                .get(name)
                .is_none_or(|bytes| member_digest(bytes) != expected)
            {
                mismatches.push(name);
            }
        }
        let missing: Vec<_> = self
            .entries
            .keys()
            .filter(|name| name.as_str() != MANIFEST && !digests.contains_key(*name))
            .collect();
        Ok(
            json!({"present":true,"matches":mismatches.is_empty() && missing.is_empty(),
            "mismatches":mismatches,"missing":missing}),
        )
    }

    fn inventory(&self) -> Result<Value> {
        let declared = self.manifest["files"]
            .as_array()
            .ok_or("fabrication manifest has no member inventory")?;
        let mut expected = BTreeSet::new();
        let mut duplicates = BTreeSet::new();
        for filename in declared {
            let name = filename
                .as_str()
                .ok_or("fabrication manifest contains a non-string member name")?;
            if !expected.insert(name) {
                duplicates.insert(name);
            }
        }
        let present: BTreeSet<_> = self.entries.keys().map(String::as_str).collect();
        let missing: Vec<_> = expected.difference(&present).copied().collect();
        let unexpected: Vec<_> = present.difference(&expected).copied().collect();
        Ok(
            json!({"matches":missing.is_empty() && unexpected.is_empty() && duplicates.is_empty(),
            "missing":missing,"unexpected":unexpected,"duplicate_declarations":duplicates}),
        )
    }

    fn gerber_functions(&self) -> Result<Value> {
        let mut expected = BTreeMap::from([
            ("copper-top.gbr", "Copper,L1,Top".to_owned()),
            ("copper-bottom.gbr", "Copper,L2,Bot".to_owned()),
            ("mask-top.gbr", "Soldermask,Top".to_owned()),
            ("mask-bottom.gbr", "Soldermask,Bot".to_owned()),
            ("paste-top.gbr", "Paste,Top".to_owned()),
            ("paste-bottom.gbr", "Paste,Bot".to_owned()),
            ("silk-top.gbr", "Legend,Top".to_owned()),
            ("silk-bottom.gbr", "Legend,Bot".to_owned()),
            ("outline.gbr", "Profile,NP".to_owned()),
        ]);
        if let Some(layers) = self.manifest["copper_layers"].as_array() {
            for layer in layers {
                let file = layer["file"]
                    .as_str()
                    .ok_or("layer entry has no Gerber filename")?;
                let index = layer["index"]
                    .as_u64()
                    .ok_or("layer entry has no ordinal")?;
                let face = match file {
                    "copper-top.gbr" => "Top",
                    "copper-bottom.gbr" => "Bot",
                    _ => "Inr",
                };
                expected.insert(file, format!("Copper,L{index},{face}"));
            }
        }
        let declared = self.manifest["files"]
            .as_array()
            .ok_or("fabrication manifest has no member inventory")?;
        let mut issues = Vec::new();
        for (name, function) in expected {
            if !self.entries.contains_key(name)
                && function.starts_with("Copper,")
                && (declared.iter().any(|file| file == name)
                    || self.manifest["copper_layers"]
                        .as_array()
                        .is_some_and(|layers| layers.iter().any(|layer| layer["file"] == name)))
            {
                let layer = self.manifest["copper_layers"]
                    .as_array()
                    .and_then(|layers| layers.iter().find(|layer| layer["file"] == name))
                    .cloned()
                    .or_else(|| {
                        let (side, index) = match name {
                            "copper-top.gbr" => ("top", 1),
                            "copper-bottom.gbr" => ("bottom", 2),
                            _ => return None,
                        };
                        Some(json!({"name":side,"index":index,"file":name}))
                    });
                issues.push(json!({"file":name,"expected":function,
                    "code":"required_copper_member_missing",
                    "rule":"declared_copper_layer_requires_an_archive_member",
                    "layer":layer,
                    "source_revision":self.manifest["source_revision"]}));
            }
            if let Some(bytes) = self.entries.get(name) {
                let text = std::str::from_utf8(bytes)?;
                let actual = file_function(text);
                if actual != Some(function.as_str()) {
                    issues.push(json!({"file":name,"expected":function,"actual":actual,"code":"gerber_file_function"}));
                }
                let expected_polarity = if name.starts_with("mask-") {
                    "Negative"
                } else {
                    "Positive"
                };
                let polarity = text.lines().find_map(|line| {
                    line.strip_prefix("%TF.FilePolarity,")
                        .and_then(|tail| tail.strip_suffix("*%"))
                });
                if polarity.is_some() && polarity != Some(expected_polarity) {
                    issues.push(json!({"file":name,"expected":expected_polarity,"actual":polarity,"code":"gerber_file_polarity"}));
                }
            }
        }
        Ok(json!({"matches":issues.is_empty(),"issues":issues}))
    }

    fn profile_closure(&self) -> Result<Value> {
        let Some(body) = self.entries.get("outline.gbr") else {
            return Ok(json!({"present":false}));
        };
        let shape = std::str::from_utf8(body)?;
        let mut current = None;
        let mut endpoints = BTreeMap::<[i64; 2], usize>::new();
        let mut issues = Vec::new();
        for (index, line) in shape.lines().enumerate() {
            let Some(point) = plot_point(line) else {
                continue;
            };
            if line.ends_with("D02*") {
                current = Some(point);
                continue;
            }
            if !line.ends_with("D01*") {
                continue;
            }
            let Some(start) = current.replace(point) else {
                issues.push(json!({"code":"profile_draw_without_start","line":index+1}));
                continue;
            };
            *endpoints.entry(start).or_default() += 1;
            *endpoints.entry(point).or_default() += 1;
            if let Some((_, arc)) = line.split_once('I') {
                let center = arc.split_once('J').and_then(|(i, j)| {
                    Some([
                        i.parse::<i32>().ok()?,
                        j.split_once('D')?.0.parse::<i32>().ok()?,
                    ])
                });
                if let Some([i, j]) = center {
                    let [i, j] = [f64::from(i), f64::from(j)];
                    let radii = [
                        i.hypot(j),
                        ((point[0] - start[0]) as f64 - i).hypot((point[1] - start[1]) as f64 - j),
                    ];
                    if (radii[0] - radii[1]).abs() > 1.0 {
                        issues.push(json!({"code":"profile_arc_radius_discontinuity","line":index+1,"from":start,"to":point}));
                    }
                } else {
                    issues.push(json!({"code":"invalid_profile_arc_offset","line":index+1}));
                }
            }
        }
        for (point, count) in endpoints {
            if count % 2 != 0 {
                issues.push(json!({"code":"open_profile_endpoint","at":point}));
            }
        }
        Ok(
            json!({"present":true,"closed":issues.is_empty(),"units":"gerber_4_6_mm","issues":issues}),
        )
    }

    fn drill_role_review(&self) -> Result<Value> {
        let Some(declared) = self.manifest.get("drill_roles") else {
            return Ok(json!({"present":false}));
        };
        let declared = declared
            .as_object()
            .ok_or("fabrication drill roles must be keyed by member filename")?;
        let names = declared
            .keys()
            .chain(self.entries.keys().filter(|name| name.ends_with(".drl")))
            .map(String::as_str)
            .collect::<BTreeSet<_>>();
        let mut matches = true;
        let mut members = Vec::new();
        for name in names {
            let expected = declared.get(name);
            let observed = self
                .entries
                .get(name)
                .map(|bytes| drill_member_inventory(std::str::from_utf8(bytes)?))
                .transpose()?;
            let member_matches = expected.is_some() && expected == observed.as_ref();
            matches &= member_matches;
            members.push(json!({"file":name,"declared":expected,"observed":observed,"matches":member_matches}));
        }
        Ok(json!({"present":true,"matches":matches,"members":members}))
    }

    fn report(&self) -> Result<Value> {
        let mut layers = Vec::new();
        let mut drills = Vec::new();
        for (name, bytes) in &self.entries {
            if name.ends_with(".gbr") {
                let text = std::str::from_utf8(bytes)?;
                let function = file_function(text);
                layers.push(json!({"file":name,"function":function}));
            } else if name.ends_with(".drl") {
                let text = std::str::from_utf8(bytes)?;
                let tools:Vec<_>=text.lines().filter_map(|line| {
                    let (tool,diameter)=line.strip_prefix('T')?.split_once('C')?;
                    Some(json!({"tool":tool.parse::<u32>().ok()?,"diameter_mm":diameter.parse::<f64>().ok()?}))
                }).collect();
                drills.push(json!({"file":name,"tools":tools}));
            }
        }
        Ok(
            json!({"drill_role_review":self.drill_role_review()?,"source_revision":self.manifest["source_revision"],"status":self.manifest["status"],"board_sha256":self.manifest["board_sha256"],
            "checks":self.manifest["checks"],"inventory":self.inventory()?,"digests":self.digests()?,"gerber_functions":self.gerber_functions()?,"profile_closure":self.profile_closure()?,"layers":layers,"drills":drills,"members":self.entries.keys().collect::<Vec<_>>() }),
        )
    }
}

fn review_receipt_report(archive: &BundleContents, receipt: FabricationReviewReceipt) -> Value {
    let actual_manifest_sha256 = member_digest(&archive.entries[MANIFEST]);
    let actual_members: BTreeMap<_, _> = archive
        .entries
        .iter()
        .filter(|(name, _)| name.as_str() != MANIFEST)
        .map(|(name, bytes)| (name.clone(), member_digest(bytes)))
        .collect();
    let manifest_matches = receipt.manifest_sha256 == actual_manifest_sha256;
    let members_match = receipt.members == actual_members;
    let missing_members: Vec<_> = receipt
        .members
        .keys()
        .filter(|name| !actual_members.contains_key(*name))
        .collect();
    let added_members: Vec<_> = actual_members
        .keys()
        .filter(|name| !receipt.members.contains_key(*name))
        .collect();
    let changed_members: Vec<_> = receipt
        .members
        .iter()
        .filter_map(|(name, digest)| {
            actual_members
                .get(name)
                .is_some_and(|actual| actual != digest)
                .then_some(name)
        })
        .collect();
    let declared: BTreeSet<_> = archive.manifest["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let roles_changed = receipt.declared_roles.as_ref().map(|expected| {
        !expected
            .iter()
            .map(String::as_str)
            .eq(declared.iter().copied())
    });
    let mut stale_reasons = Vec::new();
    if roles_changed == Some(true) {
        stale_reasons.push("declared_roles_changed");
    }
    if !members_match {
        stale_reasons.push("archive_members_changed");
    }
    if !manifest_matches && roles_changed != Some(true) {
        stale_reasons.push("manifest_changed");
    }
    let state = if manifest_matches && members_match && roles_changed != Some(true) {
        "current"
    } else {
        "stale"
    };
    json!({
        "decision":receipt.decision,
        "state":state,
        "source_revision":archive.manifest["source_revision"],
        "stale_reasons":stale_reasons,
        "declared_roles":{"expected":receipt.declared_roles,"actual":declared,
            "matches":roles_changed.map(|changed| !changed)},
        "manifest_sha256":{"expected":receipt.manifest_sha256,
            "actual":actual_manifest_sha256,"matches":manifest_matches},
        "members":{"expected":receipt.members,"actual":actual_members,"matches":members_match,
            "removed":missing_members,"added":added_members,"changed":changed_members}
    })
}

fn validate_directory(bytes: &[u8], entries: usize) -> Result<()> {
    let eocd = bytes
        .len()
        .checked_sub(22)
        .ok_or("invalid fabrication ZIP footer")?;
    let start = eocd.saturating_sub(usize::from(u16::MAX));
    let record = (start..=eocd)
        .rev()
        .find_map(|start| {
            let footer = bytes.get(start..start + 22)?;
            let comment = u16::from_le_bytes([footer[20], footer[21]]);
            (footer.starts_with(b"PK\x05\x06") && start + 22 + usize::from(comment) == bytes.len())
                .then_some(footer)
        })
        .ok_or("invalid fabrication ZIP directory")?;
    let total = usize::from(u16::from_le_bytes([record[10], record[11]]));
    if record[4..8] != [0, 0, 0, 0] || record[8..10] != record[10..12] || total != entries {
        return Err("invalid fabrication ZIP directory or duplicate members".into());
    }
    Ok(())
}

fn file_function(text: &str) -> Option<&str> {
    text.lines().find_map(|line| {
        line.strip_prefix("%TF.FileFunction,")
            .and_then(|attribute| attribute.strip_suffix("*%"))
    })
}

pub(super) fn member_digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

pub(crate) fn read_archive_bytes(path: &Path) -> Result<Vec<u8>> {
    let mut archive = Vec::new();
    File::open(path)?
        .take(64 * 1024 * 1024 + 1)
        .read_to_end(&mut archive)?;
    if archive.len() > 64 * 1024 * 1024 {
        return Err("fabrication archive exceeds 64 MiB".into());
    }
    Ok(archive)
}

pub(crate) fn inspect_bytes_against(
    archive: &[u8],
    snapshot: super::Snapshot<'_>,
    frame_attestation: Option<FrameAttestation>,
    receipt: Option<FabricationReviewReceipt>,
) -> Result<Value> {
    let archive = BundleContents::from_archive(archive, MAX_ENTRY_BYTES, MAX_EXPANDED_BYTES)?;
    inspect_loaded(archive, snapshot, frame_attestation, receipt)
}

pub(crate) fn inspect(path: &Path) -> Result<Value> {
    BundleContents::read(path)?.report()
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FrameAttestation {
    datum: String,
    pad: String,
    placement: String,
}

pub(crate) fn inspect_against(
    path: &Path,
    snapshot: super::Snapshot<'_>,
    frame_attestation: Option<FrameAttestation>,
    receipt: Option<FabricationReviewReceipt>,
) -> Result<Value> {
    let archive = BundleContents::read(path)?;
    inspect_loaded(archive, snapshot, frame_attestation, receipt)
}

fn inspect_loaded(
    archive: BundleContents,
    snapshot: super::Snapshot<'_>,
    frame_attestation: Option<FrameAttestation>,
    receipt: Option<FabricationReviewReceipt>,
) -> Result<Value> {
    let revision = snapshot.revision;
    let options = super::Options {
        variant: archive.manifest["assembly"]["variant"].as_str(),
        stencil: archive.manifest["stencil"]["requested"] == true,
        ..Default::default()
    };
    let stencil_requested = options.stencil;
    let variant_name = options.variant;
    let board = snapshot.board;
    let expected = super::Bundle::build_with_options(snapshot, options)?;
    let mut report = archive.report()?;
    let designed = board.outline.map(|outline| {
        let size = [
            outline.max[0] - outline.min[0],
            outline.max[1] - outline.min[1],
        ];
        json!({"min_um":outline.min,"max_um":outline.max,"size_um":size})
    });
    let observed = archive
        .entries
        .get("outline.gbr")
        .map(|bytes| std::str::from_utf8(bytes).map(plot_coordinates))
        .transpose()?
        .filter(|points| !points.is_empty())
        .map(|points| {
            let mut min = [i64::MAX; 2];
            let mut max = [i64::MIN; 2];
            for point in points {
                for axis in 0..2 {
                    min[axis] = min[axis].min(point[axis]);
                    max[axis] = max[axis].max(point[axis]);
                }
            }
            let scale = |point: [i64; 2]| point.map(|value| value as f64 / 1000.0);
            json!({"min_um":scale(min),"max_um":scale(max),
                "size_um":[(max[0]-min[0]) as f64 / 1000.0,(max[1]-min[1]) as f64 / 1000.0]})
        });
    report["board_dimensions"] =
        json!({"units":"um","designed_outline":designed,"observed_profile_file":observed});
    let digest = member_digest(&serde_json::to_vec(board)?);
    report["board_provenance"] = json!({"expected":digest,"actual":archive.manifest["board_sha256"],
        "matches":archive.manifest["board_sha256"].as_str().map(|actual|actual==digest)});
    report["project_revision"] = json!(revision);
    let mut empty_copper = Vec::new();
    for features in expected.gerber_feature_inventory() {
        let name = &features.file;
        if !name.starts_with("copper-") {
            continue;
        }
        let Some(member) = archive.entries.get(name) else {
            continue;
        };
        let observed = super::inventory_gerber(name, std::str::from_utf8(member)?);
        let expected_operations = features.strokes + features.flashes;
        let observed_operations = observed.strokes + observed.flashes;
        if expected_operations > 0 && observed_operations == 0 {
            empty_copper.push(json!({"file":name,
                "code":"required_copper_member_empty",
                "observed_operations":observed_operations,
                "expected_operations":expected_operations,
                "source_revision":revision}));
        }
    }
    if !empty_copper.is_empty() {
        let check = &mut report["gerber_functions"];
        check["matches"] = json!(false);
        check["issues"]
            .as_array_mut()
            .expect("constructed Gerber issue list")
            .extend(empty_copper);
    }

    report["plated_drill_counts"] = compare_plated_drills(&archive, expected.files())?;
    report["slot_endpoints"] = compare_slots(&archive, expected.files())?;
    if stencil_requested {
        report["stencil_population"] =
            compare_stencil_population(&archive, expected.files(), board, variant_name)?;
    }
    if let Some(request) = frame_attestation {
        report["frame_attestation"] = attest_frame(board, &archive, expected.files(), request)?;
    }
    explain_native_drills(board, &archive, &mut report["drill_role_review"])?;
    report["coordinate_frames"] = compare_coordinate_frames(&archive, expected.files())?;
    if let Some(receipt) = receipt {
        report["fabrication_review_receipt"] = review_receipt_report(&archive, receipt);
    }
    Ok(report)
}

fn attest_frame(
    board: &crate::model::Board,
    archive: &BundleContents,
    expected: &BTreeMap<String, String>,
    request: FrameAttestation,
) -> Result<Value> {
    let frame = super::Frame::new(board.outline);
    let datum = board
        .assembly_datums
        .get(&request.datum)
        .ok_or("unknown assembly datum for frame attestation")?;
    let angle = board
        .assembly_datum_x_axes_deg
        .get(&request.datum)
        .copied()
        .unwrap_or(0);
    let datum_matches = board.assembly_datum.as_deref() == Some(request.datum.as_str())
        && *datum == frame.origin
        && angle == 0;
    let (component_id, _) = request
        .pad
        .split_once('.')
        .ok_or("frame attestation requires a component and pin")?;
    if !board.components.contains_key(component_id)
        || !board.components.contains_key(&request.placement)
    {
        return Err("unknown frame attestation component".into());
    }
    let pad = board.pad(&request.pad)?;
    if pad.a != pad.b || pad.shape.is_some() || pad.drill.is_none() || pad.slot.is_some() {
        return Err("frame attestation requires a round pad with a round plated drill".into());
    }
    let file = if pad.side == crate::model::Side::Top {
        "copper-top.gbr"
    } else {
        "copper-bottom.gbr"
    };
    let artwork = |text: &str| {
        text.lines()
            .filter(|line| line.ends_with("D03*"))
            .filter_map(plot_point)
            .filter(|point| point.iter().all(|v| v % 1000 == 0))
            .map(|point| point.map(|v| v / 1000))
            .collect::<Vec<_>>()
    };
    let actual = |member: &str| -> Result<&str> {
        Ok(std::str::from_utf8(
            archive
                .entries
                .get(member)
                .ok_or_else(|| format!("missing fabrication member {member}"))?,
        )?)
    };
    let expected_copper = frame.point(pad.a);
    let copper = observed_member_point(
        &artwork(&expected[file]),
        &artwork(actual(file)?),
        expected_copper,
    )?;
    let drill_at = pad
        .drill_offset
        .map_or(pad.a, |offset| [pad.a[0] + offset[0], pad.a[1] + offset[1]]);
    let expected_drill = frame.point(drill_at);
    let drill_file = "plated.drl";
    let drill = observed_member_point(
        &read_round_drills(&expected[drill_file])?,
        &read_round_drills(actual(drill_file)?)?,
        expected_drill,
    )?;
    let placement_file = "placement.csv";
    let expected_placement = read_placement_point(&expected[placement_file], &request.placement)?;
    let placement = read_placement_point(actual(placement_file)?, &request.placement)?;
    let matches = datum_matches
        && copper == Some(expected_copper)
        && drill == Some(expected_drill)
        && placement == expected_placement
        && placement.is_some();
    Ok(
        json!({"datum":request.datum,"origin_um":datum,"outline_frame_origin_um":frame.origin,
        "datum_matches":datum_matches,"matches":matches,"pad":request.pad,"component":component_id,"placement":request.placement,
        "measurement":"native_lower_left_frame","axis_rotation_deg":angle,
        "members":{
            "copper":frame_member(file,&request.pad,pad.a,Some(expected_copper),copper),
            "drill":frame_member(drill_file,&request.pad,drill_at,Some(expected_drill),drill),
            "placement":frame_member(placement_file,&request.placement,board.components[&request.placement].at,expected_placement,placement)
        }}),
    )
}

fn frame_member(
    file: &str,
    id: &str,
    native: crate::model::Point,
    expected: Option<[i64; 2]>,
    actual: Option<[i64; 2]>,
) -> Value {
    let delta = expected
        .zip(actual)
        .map(|(expected, actual)| [actual[0] - expected[0], actual[1] - expected[1]]);
    json!({"file":file,"native_id":id,"native_um":native,"expected_um":expected,"actual_um":actual,
        "offset_um":delta,"matches":expected.is_some() && expected==actual})
}

fn observed_member_point(
    expected: &[[i64; 2]],
    actual: &[[i64; 2]],
    target: [i64; 2],
) -> Result<Option<[i64; 2]>> {
    let index = expected
        .iter()
        .position(|point| *point == target)
        .ok_or("reference member does not contain the selected native witness")?;
    Ok(if actual.contains(&target) {
        Some(target)
    } else {
        actual.get(index).copied()
    })
}

fn read_round_drills(text: &str) -> Result<Vec<[i64; 2]>> {
    text.lines()
        .map(round_drill_position)
        .filter_map(|result| result.transpose())
        .collect()
}

fn round_drill_position(line: &str) -> Result<Option<[i64; 2]>> {
    let Some(data) = line.strip_prefix('X').filter(|data| !data.contains("G85")) else {
        return Ok(None);
    };
    let (x, y) = data
        .split_once('Y')
        .ok_or("invalid round drill coordinate")?;
    Ok(Some([
        i64::from(crate::model::um(x.parse()?)?),
        i64::from(crate::model::um(y.parse()?)?),
    ]))
}

fn round_drill_witnesses(source: &str) -> Result<BTreeSet<(i32, [i64; 2])>> {
    let mut tools = BTreeMap::new();
    let mut active = None;
    let mut hits = BTreeSet::new();
    for line in source.lines() {
        if let Some(tool) = line.strip_prefix('T') {
            if let Some((number, diameter)) = tool.split_once('C') {
                tools.insert(number, crate::model::size(diameter.parse()?)?);
            } else {
                active = Some(*tools.get(tool).ok_or("undefined drill witness tool")?);
            }
        } else if let Some(point) = round_drill_position(line)? {
            hits.insert((
                active.ok_or("round drill witness precedes its tool")?,
                point,
            ));
        }
    }
    Ok(hits)
}

fn explain_native_drills(
    board: &crate::model::Board,
    archive: &BundleContents,
    review: &mut Value,
) -> Result<()> {
    let Some(members) = review["members"].as_array_mut() else {
        return Ok(());
    };
    let frame = super::Frame::new(board.outline);
    let mut records = Vec::new();
    for (reference, component) in &board.components {
        for (pin, pad) in &component.pads {
            if let Some(diameter) = pad.drill.filter(|_| pad.a == pad.b && pad.slot.is_none()) {
                let [x, y] = pad.drill_offset.unwrap_or([0, 0]);
                records.push((
                    "PTH",
                    format!("{reference}.{pin}"),
                    diameter,
                    [pad.a[0] + x, pad.a[1] + y],
                ));
            }
        }
    }
    records.extend(
        board
            .vias
            .iter()
            .filter(|(_, via)| via.span.is_none())
            .map(|(id, via)| ("PTH", format!("via/{id}"), via.drill, via.at)),
    );
    records.extend(
        board
            .holes
            .iter()
            .filter(|(_, hole)| hole.slot.is_none())
            .map(|(id, hole)| ("NPTH", id.clone(), hole.diameter, hole.center())),
    );
    for row in members {
        let (Some(file), Some(role)) = (row["file"].as_str(), row["observed"]["role"].as_str())
        else {
            continue;
        };
        let program = std::str::from_utf8(&archive.entries[file])?;
        let hits = round_drill_witnesses(program)?;
        let resolved = records
            .iter()
            .filter(|(expected, _, diameter, at)| {
                *expected == role && hits.contains(&(*diameter, frame.point(*at)))
            })
            .map(|(_, id, diameter, native)| {
                json!({"id":id,"diameter_um":diameter,
                "native_um":native,"plot_um":frame.point(*native)})
            })
            .collect::<Vec<_>>();
        row["native_sources"] = json!(resolved);
    }
    Ok(())
}

fn read_placement_point(text: &str, reference: &str) -> Result<Option<[i64; 2]>> {
    let row = text
        .lines()
        .skip(1)
        .find(|line| line.split_once(',').is_some_and(|(id, _)| id == reference));
    row.map(|line| {
        let fields = line.rsplitn(5, ',').collect::<Vec<_>>();
        let [_, _, y, x, _] = fields.as_slice() else {
            return Err("invalid native placement row".into());
        };
        Ok([
            i64::from(crate::model::um(x.parse()?)?),
            i64::from(crate::model::um(y.parse()?)?),
        ])
    })
    .transpose()
}

fn plot_point(line: &str) -> Option<[i64; 2]> {
    let (x, tail) = line.strip_prefix('X')?.split_once('Y')?;
    let y_end = tail
        .find(|char: char| !char.is_ascii_digit() && char != '-')
        .unwrap_or(tail.len());
    Some([
        i64::from(x.parse::<i32>().ok()?),
        i64::from(tail[..y_end].parse::<i32>().ok()?),
    ])
}

fn plot_coordinates(text: &str) -> Vec<[i64; 2]> {
    text.lines().filter_map(plot_point).collect()
}

fn compare_coordinate_frames(
    archive: &BundleContents,
    expected: &BTreeMap<String, String>,
) -> Result<Value> {
    let mut issues = Vec::new();
    for (file, source) in expected.iter().filter(|(file, _)| file.ends_with(".gbr")) {
        let Some(actual) = archive.entries.get(file) else {
            continue;
        };
        let a = plot_coordinates(source);
        let b = plot_coordinates(std::str::from_utf8(actual)?);
        if a == b {
            continue;
        }
        let translation = if a.len() == b.len() {
            a.first()
                .zip(b.first())
                .map(|(a, b)| [b[0] - a[0], b[1] - a[1]])
                .filter(|&delta| {
                    a.iter()
                        .zip(&b)
                        .all(|(a, b)| [b[0] - a[0], b[1] - a[1]] == delta)
                })
        } else {
            None
        };
        issues.push(json!({"file":file,"code":if translation.is_some() {"shifted_origin"} else {"plotted_coordinates_differ"},
            "offset_plot_units":translation,"expected_points":a.len(),"actual_points":b.len()}));
    }
    Ok(json!({"matches":issues.is_empty(),"units":"gerber_4_6_mm","issues":issues}))
}

pub(super) fn drill_member_inventory(text: &str) -> Result<Value> {
    let mut functions = text
        .lines()
        .filter_map(|line| line.strip_prefix("; #@! TF.FileFunction,"));
    let function = functions
        .next()
        .ok_or("drill member lacks a declared file function")?;
    let fields = function.split(',').collect::<Vec<_>>();
    let [plating, from, to, role] = fields.as_slice() else {
        return Err("invalid drill member file function".into());
    };
    if functions.next().is_some() {
        return Err("drill member declares more than one file function".into());
    }
    let plating = match *plating {
        "Plated" => "plated",
        "NonPlated" => "non_plated",
        _ => return Err("unknown drill member plating".into()),
    };
    let tools = drill_counts(text)?
        .into_iter()
        .map(|(diameter, hits)| json!({"diameter_um":diameter,"hits":hits}))
        .collect::<Vec<_>>();
    let layers = [from.parse::<usize>()?, to.parse::<usize>()?];
    Ok(json!({"plating":plating,"layers":layers,"role":role,"tools":tools}))
}

fn drill_counts(text: &str) -> Result<BTreeMap<i32, usize>> {
    let mut tools = BTreeMap::new();
    let mut counts = BTreeMap::new();
    let mut active = None;
    for line in text.lines() {
        if let Some(tool) = line.strip_prefix('T') {
            if let Some((number, diameter)) = tool.split_once('C') {
                let diameter = crate::model::size(diameter.parse()?)?;
                tools.insert(number, diameter);
                counts.entry(diameter).or_default();
            } else {
                active = Some(
                    *tools
                        .get(tool)
                        .ok_or("drill data selects an undefined tool")?,
                );
            }
        } else if line.starts_with('X') {
            let diameter = active.ok_or("drill hit precedes tool selection")?;
            *counts.entry(diameter).or_default() += 1;
        }
    }
    Ok(counts)
}

fn compare_plated_drills(
    archive: &BundleContents,
    expected: &BTreeMap<String, String>,
) -> Result<Value> {
    let mut issues = Vec::new();
    for (file, source) in expected
        .iter()
        .filter(|(file, _)| file.starts_with("plated") && file.ends_with(".drl"))
    {
        let counts = drill_counts(source)?;
        let found = archive
            .entries
            .get(file)
            .map(|bytes| drill_counts(std::str::from_utf8(bytes)?))
            .transpose()?;
        if found.as_ref() != Some(&counts) {
            issues.push(
                json!({"file":file,"code":"plated_drill_count","expected":counts,"actual":found}),
            );
        }
    }
    Ok(json!({"matches":issues.is_empty(),"issues":issues}))
}

fn slots(text: &str) -> Result<BTreeSet<[[i32; 2]; 2]>> {
    fn coordinate(text: &str) -> Result<[i32; 2]> {
        let (x, y) = text
            .strip_prefix('X')
            .and_then(|line| line.split_once('Y'))
            .ok_or("invalid Excellon slot coordinate")?;
        Ok([crate::model::um(x.parse()?)?, crate::model::um(y.parse()?)?])
    }
    text.lines()
        .filter_map(|line| line.split_once("G85"))
        .map(|(start, end)| {
            let mut pair = [coordinate(start)?, coordinate(end)?];
            pair.sort_unstable();
            Ok(pair)
        })
        .collect()
}

fn compare_slots(archive: &BundleContents, expected: &BTreeMap<String, String>) -> Result<Value> {
    let mut issues = Vec::new();
    for (file, source) in expected.iter().filter(|(file, _)| file.ends_with(".drl")) {
        let original = slots(source)?;
        let exported = archive
            .entries
            .get(file)
            .map(|body| slots(std::str::from_utf8(body)?))
            .transpose()?
            .unwrap_or_default();
        if original != exported {
            issues.push(json!({"file":file,"code":"slot_endpoints","missing":original.difference(&exported).collect::<Vec<_>>(),
                "unexpected":exported.difference(&original).collect::<Vec<_>>()}));
        }
    }
    Ok(json!({"matches":issues.is_empty(),"units":"um","issues":issues}))
}

fn compare_stencil_population(
    archive: &BundleContents,
    expected: &BTreeMap<String, String>,
    board: &crate::model::Board,
    variant_name: Option<&str>,
) -> Result<Value> {
    use crate::model::Side;
    let selection = super::assembly::Variant::select(board, variant_name)?;
    let excluded: BTreeSet<_> = selection
        .into_iter()
        .flat_map(super::assembly::Variant::dnp)
        .collect();
    let full = crate::apertures::Stencil::build(board, None)?;
    let frame = super::Frame::new(board.outline);
    let mut issues = Vec::new();
    for (filename, side) in [
        ("paste-top.gbr", Side::Top),
        ("paste-bottom.gbr", Side::Bottom),
    ] {
        let actual = archive
            .entries
            .get(filename)
            .map(|bytes| {
                Ok::<_, Box<dyn std::error::Error>>(plot_coordinates(std::str::from_utf8(bytes)?))
            })
            .transpose()?
            .unwrap_or_default();
        let expected = expected
            .get(filename)
            .map(|text| plot_coordinates(text))
            .unwrap_or_default();
        let found: BTreeSet<_> = actual.into_iter().collect();
        let required: BTreeSet<_> = expected.into_iter().collect();
        let unexpected: BTreeSet<_> = found.difference(&required).copied().collect();
        let mut dnp = BTreeSet::new();
        for aperture in full.layers.get(&side).into_iter().flatten() {
            let Some((reference, _)) = aperture.id.split_once('.') else {
                continue;
            };
            if !excluded.contains(reference) {
                continue;
            }
            let candidates = std::iter::once(aperture.shape.a)
                .chain(aperture.paste_regions().into_iter().flatten().flatten());
            if candidates
                .map(|point| frame.point(point).map(|axis| axis * 1000))
                .any(|point| unexpected.contains(&point))
            {
                dnp.insert(reference);
            }
        }
        if found != required {
            issues.push(json!({"file":filename,"code":"stencil_population","dnp_references":dnp,
                "missing_points":required.difference(&found).count(),"extra_points":unexpected.len()}));
        }
    }
    Ok(json!({"matches":issues.is_empty(),"issues":issues}))
}

type Roles<'a> = BTreeMap<String, Vec<(&'a str, &'a [u8])>>;

fn roles(bundle: &BundleContents) -> Result<Roles<'_>> {
    let mut roles: Roles<'_> = BTreeMap::new();
    for (name, bytes) in &bundle.entries {
        if name == MANIFEST {
            continue;
        }
        let role = if name.ends_with(".gbr") {
            file_function(std::str::from_utf8(bytes)?).map(|role| format!("gerber/{role}"))
        } else if name.ends_with(".drl") {
            std::str::from_utf8(bytes)?
                .lines()
                .find_map(|line| line.strip_prefix("; #@! TF.FileFunction,"))
                .map(|role| format!("drill/{role}"))
        } else {
            None
        };
        roles
            .entry(role.unwrap_or_else(|| name.clone()))
            .or_default()
            .push((name, bytes));
    }
    Ok(roles)
}

pub(crate) fn compare_bundles(left: &Path, right: &Path) -> Result<Value> {
    let left = BundleContents::read(left)?;
    let right = BundleContents::read(right)?;
    compare_loaded(&left, &right)
}

pub(crate) fn compare_bundle_bytes(left: &[u8], right: &[u8]) -> Result<Value> {
    let left = BundleContents::from_archive(left, MAX_ENTRY_BYTES, MAX_EXPANDED_BYTES)?;
    let right = BundleContents::from_archive(right, MAX_ENTRY_BYTES, MAX_EXPANDED_BYTES)?;
    compare_loaded(&left, &right)
}

fn compare_loaded(left: &BundleContents, right: &BundleContents) -> Result<Value> {
    let member_names: BTreeSet<_> = left.entries.keys().chain(right.entries.keys()).collect();
    let member_checksums: Vec<_> = member_names
        .into_iter()
        .map(|name| {
            let left_payload = left.entries.get(name);
            let right_payload = right.entries.get(name);
            let before = left_payload.map(|bytes| member_digest(bytes));
            let after = right_payload.map(|bytes| member_digest(bytes));
            let changed = before != after;
            json!({"member":name,"left":before,"right":after,"changed":changed,
                "left_bytes":left_payload.map(Vec::len),"right_bytes":right_payload.map(Vec::len)})
        })
        .collect();
    let manifest_left = left.entries.get(MANIFEST).map(|bytes| member_digest(bytes));
    let manifest_right = right
        .entries
        .get(MANIFEST)
        .map(|bytes| member_digest(bytes));
    let manifest_changed = manifest_left != manifest_right;
    let a = roles(left)?;
    let b = roles(right)?;
    let keys: BTreeSet<_> = a.keys().chain(b.keys()).collect();
    let mut drill_tools = Vec::new();
    let mut copper = Vec::new();
    let mut differences = Vec::new();
    for key in keys {
        let from = a.get(key).map_or(&[][..], Vec::as_slice);
        let to = b.get(key).map_or(&[][..], Vec::as_slice);
        let content = |members: &[(&str, &[u8])]| {
            let mut digests: Vec<_> = members
                .iter()
                .map(|(_, bytes)| member_digest(bytes))
                .collect();
            digests.sort_unstable();
            digests
        };
        if key.starts_with("drill/") {
            let combine = |files: &[(&str, &[u8])]| -> Result<BTreeMap<i32, usize>> {
                let mut result = BTreeMap::new();
                for (_, body) in files {
                    for (diameter, hits) in drill_counts(std::str::from_utf8(body)?)? {
                        *result.entry(diameter).or_default() += hits;
                    }
                }
                Ok(result)
            };
            let before = combine(from)?;
            let after = combine(to)?;
            let sizes: BTreeSet<_> = before.keys().chain(after.keys()).collect();
            let changes:Vec<_>=sizes.into_iter().filter_map(|diameter|{
                let a=before.get(diameter).copied().unwrap_or(0);
                let b=after.get(diameter).copied().unwrap_or(0);
                (a!=b).then(||json!({"diameter_um":diameter,"before":a,"after":b,"delta":b as i64-a as i64}))
            }).collect();
            if !changes.is_empty() {
                drill_tools.push(json!({"role":key,"changes":changes}));
            }
        }
        if key.starts_with("gerber/Copper,") && content(from) != content(to) {
            let before = copper_operations(from)?;
            let after = copper_operations(to)?;
            let removed: Vec<_> = before.difference(&after).take(64).collect();
            let added: Vec<_> = after.difference(&before).take(64).collect();
            copper.push(json!({"role":key,"geometry_changed":before!=after,"removed":removed,"added":added}));
        }
        if content(from) != content(to) {
            let files = |members: &[(&str, &[u8])]| {
                members
                    .iter()
                    .map(|(name, _)| (*name).to_owned())
                    .collect::<Vec<_>>()
            };
            differences.push(json!({"role":key,"left":files(from),"right":files(to)}));
        }
    }
    let physical_matches = copper.is_empty() && drill_tools.is_empty();
    let exact_member_parity = left.entries.len() == right.entries.len()
        && left.entries.keys().eq(right.entries.keys())
        && member_checksums
            .iter()
            .all(|check| check["changed"] == false);
    Ok(json!({
        "matches":differences.is_empty(),
        "exact_member_parity":exact_member_parity,
        "differences":differences,
        "copper_geometry":copper,
        "drill_tools":drill_tools,
        "physical_matches":physical_matches,
        "source_packages":{
            "left":{"revision":left.manifest["source_revision"],"board_sha256":left.manifest["board_sha256"]},
            "right":{"revision":right.manifest["source_revision"],"board_sha256":right.manifest["board_sha256"]}
        },
        "manifest_checksums":{"left":manifest_left,"right":manifest_right,"changed":manifest_changed},
        "member_checksums":member_checksums
    }))
}

fn copper_operations(members: &[(&str, &[u8])]) -> Result<BTreeSet<String>> {
    let mut signatures = BTreeSet::new();
    for (_, bytes) in members {
        let text = std::str::from_utf8(bytes)?;
        let mut apertures = BTreeMap::new();
        for line in text.lines().filter_map(|line| {
            line.strip_prefix("%ADD")
                .and_then(|line| line.strip_suffix("*%"))
        }) {
            let cut = line
                .find(|char: char| !char.is_ascii_digit())
                .ok_or("invalid Gerber aperture definition")?;
            apertures.insert(&line[..cut], &line[cut..]);
        }
        let mut active = "";
        let mut mode = "G01*";
        let mut start = "";
        let mut region = None::<Vec<&str>>;
        for line in text.lines() {
            match line {
                "G01*" | "G02*" | "G03*" => mode = line,
                "G36*" => region = Some(Vec::new()),
                "G37*" => {
                    if let Some(points) = region.take() {
                        signatures.insert(format!("region {}", points.join(" ")));
                    }
                }
                line if line.starts_with('X') => {
                    if let Some(points) = &mut region {
                        points.push(line);
                        continue;
                    }
                    if line.ends_with("D02*") {
                        start = line;
                    } else if line.ends_with("D03*") {
                        signatures.insert(format!("flash {active} {line}"));
                    } else if line.ends_with("D01*") {
                        signatures.insert(format!("stroke {mode} {active} {start} {line}"));
                        start = line;
                    }
                }
                line if line.starts_with('D') => {
                    if let Some(definition) = line
                        .strip_prefix('D')
                        .and_then(|line| line.strip_suffix('*'))
                        .and_then(|label| apertures.get(label))
                    {
                        active = definition;
                    }
                }
                _ => {}
            }
        }
    }
    Ok(signatures)
}

pub(crate) fn verify_assembly_sources(
    bytes: &[u8],
    revision: u64,
    board_sha256: &str,
) -> Result<()> {
    let bundle = BundleContents::from_archive(bytes, MAX_ENTRY_BYTES, MAX_EXPANDED_BYTES)?;
    for (name, source) in std::iter::once(("manifest.json", &bundle.manifest)).chain(
        ["bom.csv", "placement.csv"]
            .map(|name| (name, &bundle.manifest["assembly"]["member_sources"][name])),
    ) {
        if !bundle.entries.contains_key(name)
            || source["source_revision"] != revision
            || source["board_sha256"] != board_sha256
        {
            return Err(crate::error::CallError::new(
                "mixed_source_revision",
                format!("{name} does not bind to board revision {revision} and its source hash"),
            )
            .at("assembly_archive")
            .into());
        }
    }
    if bundle.inventory()?["matches"] != true || bundle.digests()?["matches"] != true {
        return Err(crate::error::CallError::new(
            "artifact_hash_mismatch",
            "Assembly archive inventory or member digests do not match",
        )
        .at("assembly_archive")
        .into());
    }
    Ok(())
}

pub(crate) fn verify_archive(path: &Path) -> Result<Value> {
    let bundle = BundleContents::read(path)?;
    let inventory = bundle.inventory()?;
    let digests = bundle.digests()?;
    let expected = &bundle.manifest["member_bytes"];
    let mut found = BTreeMap::new();
    for (name, bytes) in &bundle.entries {
        if name == MANIFEST {
            continue;
        }
        let digest = member_digest(bytes);
        if expected[name].as_u64() != Some(bytes.len() as u64)
            || bundle.manifest["member_sha256"][name] != digest
        {
            return Err(crate::error::CallError::new(
                "artifact_hash_mismatch",
                format!("Fabrication archive length or digest differs for {name}"),
            )
            .at("bundle")
            .into());
        }
        found.insert(name, json!({"bytes":bytes.len(),"sha256":digest}));
    }
    if inventory["matches"] != true
        || digests["matches"] != true
        || expected.as_object().map(serde_json::Map::len) != Some(found.len())
    {
        return Err(crate::error::CallError::new(
            "artifact_hash_mismatch",
            format!("Fabrication archive inventory differs: {inventory} {digests}"),
        )
        .at("bundle")
        .into());
    }
    Ok(
        json!({"verified":true,"source_revision":bundle.manifest["source_revision"],
        "board_sha256":bundle.manifest["board_sha256"],"members":found}),
    )
}

#[cfg(test)]
mod budget_tests {
    use super::*;
    use std::io::Write;

    fn archive(path: &Path, payload_bytes: usize) {
        let mut output = zip::ZipWriter::new(File::create(path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        output.start_file(MANIFEST, options).unwrap();
        output.write_all(br#"{"member_sha256":{}}"#).unwrap();
        output.start_file("payload.bin", options).unwrap();
        output.write_all(&vec![0; payload_bytes]).unwrap();
        output.finish().unwrap();
    }

    #[test]
    fn report_archive_budget_accepts_small_and_rejects_oversized_payloads() {
        let root = std::env::temp_dir().join(format!(
            "etchline-report-budget-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let small = root.join("small.zip");
        archive(&small, 512);
        assert!(BundleContents::read_with_limits(&small, 1024, 1024).is_ok());

        let large = root.join("large.zip");
        archive(&large, 2048);
        let error = BundleContents::read_with_limits(&large, 1024, 1024)
            .err()
            .unwrap();
        assert!(
            error
                .to_string()
                .contains("expanded fabrication archive would exceed its limit at payload.bin")
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
