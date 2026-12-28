use super::{Frame, mm};
use crate::model::{Assembly, AssemblyMetadata, Board, Component, Result, Side, id};
use crate::parts;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotRole {
    MechanicalClearance,
    Fastening,
    EdgeCutout,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SlotDrawingCallout {
    pub id: String,
    pub role: SlotRole,
    pub ends_um: [crate::model::Point; 2],
    pub width_um: i32,
}

pub fn slot_drawing_callouts(
    board: &Board,
    roles: &BTreeMap<String, SlotRole>,
) -> Result<Vec<SlotDrawingCallout>> {
    roles
        .iter()
        .map(|(id, role)| {
            let hole = board
                .holes
                .get(id)
                .ok_or_else(|| format!("slot role references unknown mechanical feature {id}"))?;
            let mut ends_um = hole.slot.map_or([hole.center(); 2], |slot| slot.ends());
            ends_um.sort_unstable();
            Ok(SlotDrawingCallout {
                id: id.clone(),
                role: *role,
                ends_um,
                width_um: hole.slot.map_or(hole.diameter, |slot| slot.width),
            })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Variant(BTreeMap<String, bool>);

impl Variant {
    pub(crate) fn retain_components(&mut self, mut retain: impl FnMut(&str) -> bool) {
        self.0.retain(|reference, _| retain(reference));
    }

    pub(crate) fn put(
        board: &mut Board,
        name: String,
        populate: BTreeMap<String, bool>,
    ) -> Result<()> {
        id(&name)?;
        if board
            .assembly_variants
            .keys()
            .any(|key| key != &name && key.eq_ignore_ascii_case(&name))
        {
            return Err(format!("assembly variant {name} conflicts with an existing name").into());
        }
        let variant = Self(populate);
        variant.validate(board, &name)?;
        board.assembly_variants.insert(name, variant);
        Ok(())
    }

    pub(crate) fn select<'a>(board: &'a Board, name: Option<&str>) -> Result<Option<&'a Self>> {
        name.map(|name| {
            id(name)?;
            let variant = board
                .assembly_variants
                .get(name)
                .ok_or_else(|| format!("unknown assembly variant {name}"))?;
            variant.validate(board, name)?;
            Ok(variant)
        })
        .transpose()
    }

    fn validate(&self, board: &Board, name: &str) -> Result<()> {
        for reference in self.0.keys() {
            if !board.components.contains_key(reference) && !board.unplaced.contains_key(reference)
            {
                return Err(
                    format!("unknown component {reference} in assembly variant {name}").into(),
                );
            }
        }
        Ok(())
    }

    pub(crate) fn populated(variant: Option<&Self>, reference: &str) -> bool {
        variant
            .and_then(|selected| selected.0.get(reference))
            .copied()
            .unwrap_or(true)
    }

    pub(crate) fn dnp(&self) -> impl Iterator<Item = &str> {
        self.0
            .iter()
            .filter_map(|(reference, &populate)| (!populate).then_some(reference.as_str()))
    }
}

pub(crate) fn population_provenance(
    project: &crate::project::Project,
    revision: u64,
    name: &str,
    selected: &Variant,
) -> Result<serde_json::Value> {
    let board = project.board(revision)?;
    let history = project
        .revision_ancestry(revision)?
        .into_iter()
        .rev()
        .map(|revision| Ok((revision, project.board(revision)?)))
        .collect::<Result<Vec<_>>>()?;
    let mut rows = BTreeMap::new();
    let mut sources = BTreeMap::new();
    for reference in board.components.keys().chain(board.unplaced.keys()) {
        let populate = Variant::populated(Some(selected), reference);
        let mut source_revision = revision;
        let mut authored = selected.0.get(reference).copied();
        for &(ancestor, previous) in &history {
            let Some(variant) = previous.assembly_variants.get(name) else {
                break;
            };
            if !(previous.components.contains_key(reference)
                || previous.unplaced.contains_key(reference))
                || Variant::populated(Some(variant), reference) != populate
            {
                break;
            }
            source_revision = ancestor;
            authored = variant.0.get(reference).copied();
        }
        let source = match sources.entry(source_revision) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(project.snapshot_identity(source_revision)?)
            }
        };
        let decision = match authored {
            Some(false) => "explicit_dnp",
            Some(true) => "explicit_populated",
            None => "default_populated",
        };
        rows.insert(
            reference,
            serde_json::json!({
                "populate":populate,
                "source_revision":source_revision,
                "source_snapshot_id":source["snapshot_id"],
                "decision":decision,
                "authored_populate":authored
            }),
        );
    }
    Ok(serde_json::json!({"variant":name,"rows":rows}))
}

fn valid_variant_component(board: &Board, variant: &str, component: &str) -> Result<()> {
    Variant::select(board, Some(variant))?;
    if !board.components.contains_key(component) && !board.unplaced.contains_key(component) {
        return Err(format!("unknown component {component} in assembly variant {variant}").into());
    }
    Ok(())
}

fn validate_value(value: &str) -> Result<()> {
    if value.trim().is_empty() || value.chars().any(char::is_control) || value.len() > 256 {
        return Err(
            "assembly variant value must be nonempty printable text up to 256 bytes".into(),
        );
    }
    Ok(())
}

pub(crate) fn set_variant_value(
    board: &mut Board,
    variant: String,
    component: String,
    value: Option<String>,
) -> Result<()> {
    valid_variant_component(board, &variant, &component)?;
    if let Some(value) = value {
        validate_value(&value)?;
        board
            .assembly_variant_values
            .entry(variant)
            .or_default()
            .insert(component, value);
    } else if let Some(values) = board.assembly_variant_values.get_mut(&variant) {
        values.remove(&component);
        if values.is_empty() {
            board.assembly_variant_values.remove(&variant);
        }
    }
    Ok(())
}

pub(crate) fn validate_variant_values(board: &Board) -> Result<()> {
    for (variant, values) in &board.assembly_variant_values {
        for (component, value) in values {
            valid_variant_component(board, variant, component)?;
            validate_value(value)?;
        }
    }
    Ok(())
}

fn validate_alternate(
    board: &Board,
    variant: &str,
    reference: &str,
    target: &crate::model::PartRef,
) -> Result<()> {
    valid_variant_component(board, variant, reference)?;
    let (key, revision) = if let Some(component) = board.components.get(reference) {
        (component.part.as_str(), component.library_revision)
    } else {
        let component = &board.unplaced[reference];
        (component.part.as_str(), component.library_revision)
    };
    let footprint = |part: &str, revision| {
        board
            .local_footprint(part, revision)
            .cloned()
            .or_else(|| parts::get(part, revision))
            .ok_or_else(|| format!("unknown footprint {part}@{revision} for assembly alternate"))
    };
    let installed = footprint(key, revision)?;
    let alternate = footprint(&target.part, target.library_revision)?;
    if installed.pads != alternate.pads
        || installed.assembly != alternate.assembly
        || installed.geometry != alternate.geometry
    {
        return Err(format!(
            "assembly alternate {} is incompatible with the placed footprint of {reference}",
            target.part
        )
        .into());
    }
    Ok(())
}

pub(crate) fn set_variant_alternate(
    board: &mut Board,
    variant: String,
    component: String,
    alternate: Option<crate::model::PartRef>,
) -> Result<()> {
    if let Some(alternate) = alternate {
        validate_alternate(board, &variant, &component, &alternate)?;
        board
            .assembly_variant_alternates
            .entry(variant)
            .or_default()
            .insert(component, alternate);
    } else if let Some(alternates) = board.assembly_variant_alternates.get_mut(&variant) {
        alternates.remove(&component);
        if alternates.is_empty() {
            board.assembly_variant_alternates.remove(&variant);
        }
    }
    Ok(())
}

pub(crate) fn validate_variant_alternates(board: &Board) -> Result<()> {
    for (variant, alternates) in &board.assembly_variant_alternates {
        for (reference, target) in alternates {
            validate_alternate(board, variant, reference, target)?;
        }
    }
    Ok(())
}

pub(crate) fn population_matrix(board: &Board) -> serde_json::Value {
    use serde_json::json;
    let variants: Vec<_> = board.assembly_variants.keys().map(String::as_str).collect();
    let components: std::collections::BTreeSet<_> = board
        .components
        .keys()
        .chain(board.unplaced.keys())
        .collect();
    let mut grouped = BTreeMap::<Vec<&str>, Vec<&str>>::new();
    for reference in components {
        let included = board
            .assembly_variants
            .iter()
            .filter(|(_, variant)| Variant::populated(Some(variant), reference))
            .map(|(name, _)| name.as_str())
            .collect();
        grouped.entry(included).or_default().push(reference);
    }
    let groups: Vec<_> = grouped
        .into_iter()
        .map(|(included, references)| {
            json!({
        "included_in":included,"references":references})
        })
        .collect();
    json!({"variants":variants,"groups":groups})
}

pub(crate) fn classification<'a>(
    board: &'a Board,
    component: &'a Component,
) -> (Option<Assembly>, &'a str) {
    let part = component.part.as_str();
    let revision = component.library_revision;
    if let Some(saved) = board.library_part(part, revision) {
        (saved.footprint.assembly, &saved.metadata.package)
    } else if let Some(footprint) = board.local_footprint(part, revision) {
        (footprint.assembly, part)
    } else if let Some((mounting, package)) = parts::assembly(part, revision) {
        (Some(mounting), package)
    } else {
        (None, part)
    }
}

pub struct Tables<'a> {
    pub bom: String,
    pub placement: String,
    pub omitted: BTreeMap<&'a str, &'static str>,
}

pub fn tables(board: &Board, frame: Frame) -> Tables<'_> {
    variant_tables(board, frame, None, None)
}

fn library_metadata(board: &Board, part: &str, revision: u32) -> AssemblyMetadata {
    let mut base = board
        .local_footprint(part, revision)
        .map(|footprint| footprint.metadata.clone())
        .or_else(|| parts::get(part, revision).map(|footprint| footprint.metadata))
        .unwrap_or_default();
    if let Some(saved) = board.library_part(part, revision) {
        if base.manufacturer.is_none() {
            base.manufacturer = saved.metadata.manufacturer.clone();
        }
        if base.manufacturer_part_number.is_none() {
            base.manufacturer_part_number = saved.metadata.manufacturer_part_number.clone();
        }
        if base.supplier_sku.is_none() {
            base.supplier_sku = saved.metadata.supplier_sku.clone();
        }
        if base.package_height_um.is_none() {
            base.package_height_um = saved.metadata.package_height_um;
        }
    }
    base
}

fn effective_metadata(board: &Board, component: &Component) -> AssemblyMetadata {
    let base = library_metadata(board, &component.part, component.library_revision);
    let mut metadata = component.metadata.overlay(&base);
    for field in &component.metadata_cleared {
        metadata.clear(*field);
    }
    metadata
}

pub(crate) fn inspect(board: &Board) -> BTreeMap<String, serde_json::Value> {
    board
        .components
        .iter()
        .filter_map(|(reference, component)| {
            let metadata = effective_metadata(board, component);
            let footprint = board
                .local_footprint(&component.part, component.library_revision)
                .cloned()
                .or_else(|| parts::get(&component.part, component.library_revision));
            let insertion_vector = footprint
                .as_ref()
                .and_then(|footprint| footprint.geometry.insertion_vector)
                .map(|vector| {
                    crate::model::ComponentTransform::from_component(component).vector(vector)
                });
            (has_metadata(&metadata)
                || !component.metadata_cleared.is_empty()
                || insertion_vector.is_some())
            .then(|| {
                (
                    reference.clone(),
                    serde_json::json!({
                        "metadata":metadata,
                        "cleared":component.metadata_cleared,
                        "insertion_vector_native":insertion_vector
                    }),
                )
            })
        })
        .collect()
}

fn has_metadata(metadata: &AssemblyMetadata) -> bool {
    metadata.manufacturer.is_some()
        || metadata.manufacturer_part_number.is_some()
        || metadata.supplier_sku.is_some()
        || metadata.package_height_um.is_some()
}

fn metadata_fields(metadata: &AssemblyMetadata) -> [String; 4] {
    [
        metadata.manufacturer.clone().unwrap_or_default(),
        metadata
            .manufacturer_part_number
            .clone()
            .unwrap_or_default(),
        metadata.supplier_sku.clone().unwrap_or_default(),
        metadata
            .package_height_um
            .map(|height| mm(i64::from(height)))
            .unwrap_or_default(),
    ]
}

pub(super) fn variant_tables<'a>(
    board: &'a Board,
    frame: Frame,
    variant: Option<&Variant>,
    variant_name: Option<&str>,
) -> Tables<'a> {
    let mut output = Tables {
        bom: "part,library_revision,package,mounting,quantity,references".into(),
        placement: "reference,part,library_revision,package,x_mm,y_mm,side,rotation_ccw_deg".into(),
        omitted: BTreeMap::new(),
    };
    if board.bottom_placement.is_some() {
        output.placement = output.placement.replace("rotation_ccw_deg", "rotation_deg");
    }
    let mut groups =
        BTreeMap::<(&str, u32, &str, &str, AssemblyMetadata, Option<&str>), Vec<&str>>::new();
    let mut component_data = Vec::new();
    let mut include_metadata = false;
    let values = variant_name.and_then(|name| board.assembly_variant_values.get(name));
    let mut include_value = false;
    let alternates = variant_name.and_then(|name| board.assembly_variant_alternates.get(name));
    for (reference, component) in &board.components {
        let alternate = alternates.and_then(|selection| selection.get(reference));
        let (part, revision) = alternate.map_or(
            (component.part.as_str(), component.library_revision),
            |alternate| (alternate.part.as_str(), alternate.library_revision),
        );
        let (mounting, package) = classification(board, component);
        let mounting = match mounting {
            Some(Assembly::Smd) => "smd",
            Some(Assembly::ThroughHole) => "through_hole",
            excluded => {
                let reason = match excluded {
                    Some(Assembly::BareLand) => "bare_land",
                    Some(Assembly::WireTermination) => "wire_termination",
                    _ => "unspecified_mounting",
                };
                output.omitted.insert(reference.as_str(), reason);
                continue;
            }
        };
        if !Variant::populated(variant, reference) {
            continue;
        }
        let metadata = match alternate {
            Some(_) => library_metadata(board, part, revision),
            None => effective_metadata(board, component),
        };
        include_metadata |= has_metadata(&metadata);
        let value = values
            .and_then(|values| values.get(reference))
            .map(String::as_str);
        include_value |= value.is_some();
        groups
            .entry((part, revision, package, mounting, metadata.clone(), value))
            .or_default()
            .push(reference.as_str());
        component_data.push((
            reference.as_str(),
            component,
            part,
            revision,
            package,
            mounting,
            metadata,
            value,
        ));
    }
    if include_metadata {
        output
            .bom
            .push_str(",manufacturer,manufacturer_part_number,supplier_sku,package_height_mm");
        output
            .placement
            .push_str(",manufacturer,manufacturer_part_number,supplier_sku,package_height_mm");
    }
    if include_value {
        output.bom.push_str(",value");
        output.placement.push_str(",value");
    }
    output.bom.push_str("\r\n");
    output.placement.push_str("\r\n");
    for (reference, component, part, revision, package, mounting, metadata, value) in component_data
    {
        if mounting == "smd" {
            let ([x, y], rotation) = placement_pose(board, frame, component);
            let side = match component.side {
                Side::Top => "top",
                Side::Bottom => "bottom",
            };
            let mut fields = vec![
                reference.to_owned(),
                part.to_owned(),
                revision.to_string(),
                package.to_owned(),
                x,
                y,
                side.to_owned(),
                rotation,
            ];
            if include_metadata {
                fields.extend(metadata_fields(&metadata));
            }
            if include_value {
                fields.push(value.unwrap_or_default().to_owned());
            }
            row_fields(&mut output.placement, &fields);
        }
    }
    for ((part, revision, package, mounting, metadata, value), references) in groups {
        let mut fields = vec![
            part.to_owned(),
            revision.to_string(),
            package.to_owned(),
            mounting.to_owned(),
            references.len().to_string(),
            references.join(" "),
        ];
        if include_metadata {
            fields.extend(metadata_fields(&metadata));
        }
        if include_value {
            fields.push(value.unwrap_or_default().to_owned());
        }
        row_fields(&mut output.bom, &fields);
    }
    output
}

pub(crate) fn procurement_notes(
    board: &Board,
    variant: Option<&Variant>,
    variant_name: &str,
) -> String {
    let alternates = board.assembly_variant_alternates.get(variant_name);
    let mut output = String::from(
        "variant,reference,selected_part,library_revision,alternate,status,reason,manufacturer,manufacturer_part_number,supplier_sku\r\n",
    );
    for (reference, component) in &board.components {
        let alternate = alternates.and_then(|parts| parts.get(reference));
        let (part, revision) = alternate.map_or(
            (component.part.as_str(), component.library_revision),
            |target| (target.part.as_str(), target.library_revision),
        );
        let populated = Variant::populated(variant, reference);
        let metadata = if alternate.is_some() {
            library_metadata(board, part, revision)
        } else {
            effective_metadata(board, component)
        };
        row_fields(
            &mut output,
            &[
                variant_name,
                reference,
                part,
                &revision.to_string(),
                if alternate.is_some() { "yes" } else { "no" },
                if populated { "selected" } else { "blocked" },
                if populated {
                    ""
                } else {
                    "not_populated_by_variant"
                },
                metadata.manufacturer.as_deref().unwrap_or_default(),
                metadata
                    .manufacturer_part_number
                    .as_deref()
                    .unwrap_or_default(),
                metadata.supplier_sku.as_deref().unwrap_or_default(),
            ],
        );
    }
    output
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum BottomMirror {
    X,
    Y,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BottomPlacement {
    mirror: BottomMirror,
    clockwise: bool,
}

impl BottomPlacement {
    fn transform(self, [x, y]: [i64; 2], ccw: i32) -> ([i64; 2], i32) {
        let (position, angle) = match self.mirror {
            BottomMirror::X => ([-x, y], 180_000 - ccw),
            BottomMirror::Y => ([x, -y], -ccw),
            BottomMirror::None => ([x, y], ccw),
        };
        (position, if self.clockwise { -angle } else { angle })
    }
}

pub(crate) fn placement_coordinates(
    board: &Board,
    frame: Frame,
    at: crate::model::Point,
) -> [i64; 2] {
    board
        .assembly_datum
        .as_ref()
        .and_then(|name| board.assembly_datums.get(name))
        .map_or_else(
            || frame.point(at),
            |origin| {
                let [dx, dy] = [at[0] - origin[0], at[1] - origin[1]];
                match board
                    .assembly_datum
                    .as_ref()
                    .and_then(|name| board.assembly_datum_x_axes_deg.get(name))
                    .copied()
                    .unwrap_or(0)
                {
                    0 => [i64::from(dx), -i64::from(dy)],
                    90 => [i64::from(dy), i64::from(dx)],
                    180 => [-i64::from(dx), i64::from(dy)],
                    270 => [-i64::from(dy), -i64::from(dx)],
                    _ => unreachable!("assembly datum axes are validated"),
                }
            },
        )
}

fn placement_pose(board: &Board, frame: Frame, component: &Component) -> ([String; 2], String) {
    let xy = placement_coordinates(board, frame, component.at);
    let ccw = -component.pose_rotation_mdeg()
        + i32::from(
            board
                .assembly_datum
                .as_ref()
                .and_then(|name| board.assembly_datum_x_axes_deg.get(name))
                .copied()
                .unwrap_or(0),
        ) * 1000;
    let (xy, angle) = if component.side == Side::Bottom {
        board
            .bottom_placement
            .map_or((xy, ccw), |convention| convention.transform(xy, ccw))
    } else {
        (xy, ccw)
    };
    let angle = angle.rem_euclid(360_000);
    let text = if component.rotation_mdeg.is_some() {
        format!("{:.3}", f64::from(angle) / 1000.0)
    } else {
        (angle / 1000).to_string()
    };
    (xy.map(mm), text)
}

pub(crate) fn insertion_list(
    board: &Board,
    variant: Option<&Variant>,
    variant_name: Option<&str>,
) -> String {
    let frame = Frame::new(board.outline);
    let mut output =
        String::from("reference,part,library_revision,package,x_mm,y_mm,side,rotation_deg\r\n");
    let alternates = variant_name.and_then(|name| board.assembly_variant_alternates.get(name));
    for (reference, component) in &board.components {
        let (mounting, package) = classification(board, component);
        if mounting != Some(Assembly::ThroughHole) || !Variant::populated(variant, reference) {
            continue;
        }
        let alternate = alternates.and_then(|parts| parts.get(reference));
        let (part, revision) = alternate.map_or(
            (component.part.as_str(), component.library_revision),
            |target| (target.part.as_str(), target.library_revision),
        );
        let ([x, y], rotation) = placement_pose(board, frame, component);
        let side = if component.side == Side::Top {
            "top"
        } else {
            "bottom"
        };
        row_fields(
            &mut output,
            &[
                reference.clone(),
                part.to_owned(),
                revision.to_string(),
                package.to_owned(),
                x,
                y,
                side.to_owned(),
                rotation,
            ],
        );
    }
    output
}

pub(crate) fn polarity_svg(board: &Board, variant: Option<&Variant>) -> Result<String> {
    use std::fmt::Write as _;
    let outline = board
        .outline
        .ok_or("assembly polarity drawing requires a board outline")?;
    let frame = Frame::new(Some(outline));
    let width = mm(i64::from(outline.max[0] - outline.min[0]));
    let height = mm(i64::from(outline.max[1] - outline.min[1]));
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}">
    <title>Assembly pin one markers in top-view coordinates</title>
    <rect width="{width}" height="{height}" fill="#f3f3f0" stroke="#808080" stroke-width=".1"/>"##
    );
    for (reference, component) in &board.components {
        if !Variant::populated(variant, reference) {
            continue;
        }
        let footprint = board
            .local_footprint(&component.part, component.library_revision)
            .cloned()
            .or_else(|| parts::get(&component.part, component.library_revision));
        let original = footprint.as_ref().and_then(|footprint| {
            footprint
                .geometry
                .pad_numbers
                .iter()
                .find_map(|(pin, number)| (number == "1").then_some(pin.as_str()))
        });
        let pin = original.unwrap_or("1");
        let Some(land) = component
            .pads
            .get(pin)
            .filter(|_| !component.mechanical_pads.contains(pin))
        else {
            continue;
        };
        let [x, y] = frame.point(land.a).map(mm);
        let side = if component.side == Side::Top {
            "top"
        } else {
            "bottom"
        };
        let reference = crate::visual::svg::escape(reference);
        writeln!(
            svg,
            r##"<g data-reference="{reference}" data-pin="1" data-side="{side}">
        <circle cx="{x}" cy="{y}" r=".25" fill="#aa502c"/>
        <text x="{x}" y="{y}" dx=".35" font-size=".8">{reference} · 1</text></g>"##
        )?;
    }
    svg.push_str("</svg>\n");
    Ok(svg)
}

pub(crate) fn reconciliation(board: &Board, variant: Option<&Variant>) -> serde_json::Value {
    use serde_json::json;
    let mut bom = 0_usize;
    let mut placement = 0_usize;
    let mut insertion = 0_usize;
    let mut omitted = BTreeMap::new();
    let mut unplaced = Vec::new();
    for (reference, component) in &board.components {
        if !Variant::populated(variant, reference) {
            omitted.insert(reference.as_str(), "do_not_populate");
            continue;
        }
        match classification(board, component).0 {
            Some(Assembly::Smd) => {
                bom += 1;
                placement += 1;
            }
            Some(Assembly::ThroughHole) => {
                bom += 1;
                insertion += 1;
            }
            Some(Assembly::BareLand) => {
                omitted.insert(reference.as_str(), "bare_land");
            }
            Some(Assembly::WireTermination) => {
                omitted.insert(reference.as_str(), "wire_termination");
            }
            None => {
                omitted.insert(reference.as_str(), "unspecified_mounting");
            }
        }
    }
    for reference in board
        .unplaced
        .keys()
        .filter(|reference| Variant::populated(variant, reference))
    {
        unplaced.push(reference);
    }
    json!({"purchasable_quantity":bom,"machine_placement_quantity":placement,"manual_insertion_quantity":insertion,
        "reconciled":bom==placement+insertion,"omitted":omitted,"unplaced":unplaced})
}

pub(super) fn panel_placement(
    board: &Board,
    variant: Option<&Variant>,
    name: Option<&str>,
    instances: &[super::panel::Instance],
) -> String {
    let mut out = String::from(
        "reference,instance,unit_reference,part,library_revision,package,x_mm,y_mm,side,rotation_deg\r\n",
    );
    let frame = Frame::new(board.outline);
    let alternates = name.and_then(|name| board.assembly_variant_alternates.get(name));
    for instance in instances {
        for (reference, component) in &board.components {
            let (mounting, package) = classification(board, component);
            if mounting != Some(Assembly::Smd) || !Variant::populated(variant, reference) {
                continue;
            }
            let alternate = alternates.and_then(|parts| parts.get(reference));
            let (part, revision) = alternate.map_or(
                (component.part.as_str(), component.library_revision),
                |alternate| (alternate.part.as_str(), alternate.library_revision),
            );
            let [x, y] = instance
                .assembly_frame
                .plot_point_um(frame.point(component.at))
                .map(mm);
            let side = if component.side == Side::Top {
                "top"
            } else {
                "bottom"
            };
            let (_, base_rotation) = placement_pose(board, frame, component);
            let base_rotation = base_rotation.parse::<f64>().unwrap_or(0.0);
            let rotation = if component.rotation_mdeg.is_some() {
                format!(
                    "{:.3}",
                    (base_rotation + f64::from(instance.assembly_frame.rotation_deg))
                        .rem_euclid(360.0)
                )
            } else {
                format!(
                    "{:.0}",
                    (base_rotation + f64::from(instance.assembly_frame.rotation_deg))
                        .rem_euclid(360.0)
                )
            };
            row_fields(
                &mut out,
                &[
                    format!("{}/{reference}", instance.id),
                    instance.id.clone(),
                    reference.clone(),
                    part.to_owned(),
                    revision.to_string(),
                    package.to_owned(),
                    x,
                    y,
                    side.to_owned(),
                    rotation,
                ],
            );
        }
    }
    out
}

pub(super) fn panel_disposition(
    board: &Board,
    variant: Option<&Variant>,
    name: Option<&str>,
    instances: &[super::panel::Instance],
) -> String {
    let mut out = String::from(
        "reference,instance,unit_reference,disposition,side,package,part,library_revision\r\n",
    );
    let alternates = name.and_then(|name| board.assembly_variant_alternates.get(name));
    for instance in instances {
        for (reference, component) in &board.components {
            let (mounting, package) = classification(board, component);
            if !matches!(mounting, Some(Assembly::Smd | Assembly::ThroughHole)) {
                continue;
            }
            let populated = Variant::populated(variant, reference);
            let alternate = alternates.and_then(|parts| parts.get(reference));
            let (part, revision) = alternate.map_or(
                (component.part.as_str(), component.library_revision),
                |alternate| (alternate.part.as_str(), alternate.library_revision),
            );
            let side = if component.side == Side::Top {
                "top"
            } else {
                "bottom"
            };
            row_fields(
                &mut out,
                &[
                    format!("{}/{reference}", instance.id),
                    instance.id.clone(),
                    reference.clone(),
                    if populated { "populate" } else { "dnp" }.into(),
                    side.into(),
                    package.to_owned(),
                    part.into(),
                    revision.to_string(),
                ],
            );
        }
    }
    out
}

pub(super) fn panel_bom(
    board: &Board,
    variant: Option<&Variant>,
    name: Option<&str>,
    copies: usize,
) -> String {
    let mut grouped = BTreeMap::<(&str, u32, AssemblyMetadata, Option<&str>), usize>::new();
    let alternates = name.and_then(|name| board.assembly_variant_alternates.get(name));
    let values = name.and_then(|name| board.assembly_variant_values.get(name));
    for (reference, component) in &board.components {
        if !matches!(
            classification(board, component).0,
            Some(Assembly::Smd | Assembly::ThroughHole)
        ) || !Variant::populated(variant, reference)
        {
            continue;
        }
        let alternate = alternates.and_then(|parts| parts.get(reference));
        let (part, revision, metadata) = alternate.map_or_else(
            || {
                (
                    component.part.as_str(),
                    component.library_revision,
                    effective_metadata(board, component),
                )
            },
            |alternate| {
                (
                    alternate.part.as_str(),
                    alternate.library_revision,
                    library_metadata(board, &alternate.part, alternate.library_revision),
                )
            },
        );
        let value = values
            .and_then(|values| values.get(reference))
            .map(String::as_str);
        *grouped
            .entry((part, revision, metadata, value))
            .or_default() += 1;
    }
    let mut output = String::from(
        "part,library_revision,unit_quantity,panel_quantity,value,manufacturer,manufacturer_part_number,supplier_sku,package_height_mm\r\n",
    );
    for ((part, revision, metadata, value), quantity) in grouped {
        let mut fields = vec![
            part.into(),
            revision.to_string(),
            quantity.to_string(),
            (copies * quantity).to_string(),
            value.unwrap_or_default().into(),
        ];
        fields.extend(metadata_fields(&metadata));
        row_fields(&mut output, &fields);
    }
    output
}

fn row_fields(output: &mut String, fields: &[impl AsRef<str>]) {
    for (index, field) in fields.iter().enumerate() {
        let field = field.as_ref();
        if index != 0 {
            output.push(',');
        }
        if field.contains([',', '"', '\r', '\n']) {
            output.push('"');
            output.push_str(&field.replace('"', "\"\""));
            output.push('"');
        } else {
            output.push_str(field);
        }
    }
    output.push_str("\r\n");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Edit, edit};

    #[test]
    fn groups_purchasable_parts_and_places_only_smd() {
        let mut board = Board::default();
        let fixture = include_str!("../../fixtures/fab-edge-cases.json");
        for change in serde_json::from_str::<Vec<Edit>>(fixture).unwrap() {
            edit(&mut board, change, parts::get).unwrap();
        }
        let result = tables(&board, Frame::new(board.outline));
        assert_eq!(
            result.bom.lines().skip(1).collect::<Vec<_>>(),
            [
                "C-0805,1,0805,smd,1,C1",
                "LED-5MM,1,LED-5MM,through_hole,1,D1",
                "R-0805,1,0805,smd,2,R1 R2",
            ]
        );
        assert_eq!(
            result.placement.lines().skip(1).collect::<Vec<_>>(),
            [
                "C1,C-0805,1,0805,19.000,14.000,top,270",
                "R1,R-0805,1,0805,7.000,14.000,bottom,270",
                "R2,R-0805,1,0805,13.000,14.000,bottom,90",
            ]
        );
        assert_eq!(
            result.omitted,
            BTreeMap::from([("TP1", "bare_land"), ("W1", "wire_termination")])
        );
        assert_eq!(board.pad("R2.1").unwrap().a, [8000, 5050]);
        assert!(crate::geometry::check(&board).is_empty());
    }
}
