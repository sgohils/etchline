use crate::model::{Board, Result};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct RecipeComparison {
    pub placement_changed: bool,
    pub rails_changed: bool,
    pub reference_marks_changed: bool,
    pub separation_changed: bool,
}

pub fn compare_recipe_records(first: &Value, second: &Value) -> RecipeComparison {
    RecipeComparison {
        placement_changed: first["instances"] != second["instances"],
        rails_changed: first["rail_um"] != second["rail_um"]
            || first["size_um"] != second["size_um"],
        reference_marks_changed: first["fiducials"] != second["fiducials"],
        separation_changed: first["channels"] != second["channels"],
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Input {
    #[serde(default)]
    pub(crate) preview: bool,
    rows: u16,
    columns: u16,
    #[serde(default)]
    gap_mm: [f64; 2],
    maximum_size_mm: Option<[f64; 2]>,
    #[serde(default)]
    silk_labels: bool,
    #[serde(default)]
    rail_mm: f64,
    route_width_mm: Option<f64>,
    #[serde(default)]
    tabs: Vec<TabInput>,
    mouse_bites: Option<MouseBiteInput>,
    #[serde(default)]
    tooling_holes: Vec<CircleInput>,
    #[serde(default)]
    fiducials: Vec<CircleInput>,
    #[serde(default)]
    instance_order: Vec<String>,
    #[serde(default)]
    datums: Vec<DatumInput>,
    #[serde(default)]
    fixture_envelopes: Vec<FixtureEnvelopeInput>,
    #[serde(default)]
    keepaway_regions: Vec<KeepawayInput>,
    #[serde(default)]
    instance_rotations: std::collections::BTreeMap<String, u16>,
    #[serde(default = "default_assembly_rotations")]
    allowed_assembly_rotations_deg: Vec<u16>,
    #[serde(default)]
    instance_offsets_mm: std::collections::BTreeMap<String, [f64; 2]>,
    minimum_joint_coverage_mm: Option<f64>,
}

pub(crate) struct SerialCell {
    pub(crate) id: String,
    pub(crate) rotation_deg: u16,
    pub(crate) offset_um: [i64; 2],
}

pub(crate) fn serial_cells(
    board: &Board,
    rows: u16,
    columns: u16,
    rotations: &std::collections::BTreeMap<String, u16>,
) -> Result<Vec<SerialCell>> {
    let input = Input {
        rows,
        columns,
        instance_rotations: rotations.clone(),
        allowed_assembly_rotations_deg: default_assembly_rotations(),
        ..Default::default()
    };
    Ok(input
        .layout(board)?
        .instances
        .into_iter()
        .map(|instance| SerialCell {
            id: instance.id,
            rotation_deg: instance.assembly_frame.rotation_deg,
            offset_um: instance.offset_um,
        })
        .collect())
}

fn default_assembly_rotations() -> Vec<u16> {
    vec![0, 90, 180, 270]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Edge {
    Top,
    Right,
    Bottom,
    Left,
}

impl Edge {
    fn origin(self, instance: &Instance, [w, h]: [i32; 2]) -> (crate::model::Point, i32) {
        let [x, y] = instance.offset_um.map(|v| v as i32);
        match self {
            Self::Top => ([x, y + h], w),
            Self::Bottom => ([x, y], w),
            Self::Right => ([x + w, y], h),
            Self::Left => ([x, y], h),
        }
    }

    fn offset(self, mut point: crate::model::Point, distance: i32) -> crate::model::Point {
        point[usize::from(matches!(self, Self::Left | Self::Right))] += distance;
        point
    }
}

#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct TabInput {
    instance: String,
    edge: Edge,
    center_mm: f64,
    width_mm: f64,
    #[serde(default)]
    process: SeparationProcess,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum SeparationProcess {
    #[default]
    RoutedTab,
    Scoring,
}

#[derive(Debug, serde::Serialize)]
struct Tab {
    instance: String,
    edge: Edge,
    process: SeparationProcess,
    start_um: i32,
    end_um: i32,
}

impl TabInput {
    fn native(&self, layout: &Layout, cutter: i32) -> Result<Tab> {
        let instance = layout
            .instances
            .iter()
            .find(|item| item.id == self.instance)
            .ok_or("unknown panel tab instance")?;
        let (_, length) = self.edge.origin(instance, layout.source_um);
        let center = crate::model::size(self.center_mm)?;
        let width = crate::model::size(self.width_mm)?;
        let start = center - width / 2;
        let end = start + width;
        if start < cutter || end > length - cutter || width < cutter {
            return Err(
                "breakaway tab and its cutter margins must fit a straight board edge".into(),
            );
        }
        Ok(Tab {
            instance: self.instance.clone(),
            edge: self.edge,
            process: self.process,
            start_um: start,
            end_um: end,
        })
    }
}

impl Input {
    fn copy_count(&self) -> Result<usize> {
        const MAX_COPIES: usize = 100;
        let count = usize::from(self.rows)
            .checked_mul(usize::from(self.columns))
            .ok_or("panel copy count overflows")?;
        if !(1..=32).contains(&self.rows) || !(1..=32).contains(&self.columns) || count > MAX_COPIES
        {
            return Err("panel rows and columns must be 1 to 32 with at most 100 copies".into());
        }
        Ok(count)
    }

    fn layout(&self, board: &Board) -> Result<Layout> {
        let count = self.copy_count()?;
        let outline = board.outline.ok_or("panel source has no board outline")?;
        if let Some(profile) = &board.profile {
            let corners = crate::pour::polygon::corners(outline);
            if profile.has_arcs()
                || !profile.cutouts.is_empty()
                || profile.outer.len() != 4
                || !corners.iter().all(|corner| profile.outer.contains(corner))
            {
                return Err(
                    "panel source must have a rectangular perimeter without routed cutouts".into(),
                );
            }
        }
        let gap = self.gap_mm.map(crate::model::um);
        let [x, y] = gap;
        let gap = [x?, y?];
        if gap.iter().any(|&axis| axis < 0) {
            return Err("panel gaps must be nonnegative".into());
        }
        let extent: [i32; 2] = std::array::from_fn(|axis| outline.max[axis] - outline.min[axis]);
        if extent.iter().any(|&axis| axis <= 0) {
            return Err("panel source outline must have positive dimensions".into());
        }
        let rail = crate::model::um(self.rail_mm)?;
        if rail < 0 {
            return Err("panel rail width must be nonnegative".into());
        }
        let extra = i64::from(rail) * 2;
        let stride: [i64; 2] =
            std::array::from_fn(|axis| i64::from(extent[axis]) + i64::from(gap[axis]));
        let mut panel_size = [
            stride[0] * i64::from(self.columns) - i64::from(gap[0]) + extra,
            stride[1] * i64::from(self.rows) - i64::from(gap[1]) + extra,
        ];
        let maximum = self
            .maximum_size_mm
            .map(|[x, y]| {
                Ok::<_, Box<dyn std::error::Error>>([
                    i64::from(crate::model::size(x)?),
                    i64::from(crate::model::size(y)?),
                ])
            })
            .transpose()?
            .unwrap_or([i64::from(crate::model::LIMIT); 2]);
        if (0..2).any(|axis| panel_size[axis] > maximum[axis]) {
            return Err(format!(
                "panel extent {} × {} µm exceeds {} × {} µm",
                panel_size[0], panel_size[1], maximum[0], maximum[1]
            )
            .into());
        }
        let mut instances = Vec::with_capacity(count);
        for row in 0..self.rows {
            for column in 0..self.columns {
                let drawing = [
                    i64::from(column) * stride[0] + i64::from(rail),
                    i64::from(row) * stride[1] + i64::from(rail),
                ];
                let id = format!("R{:02}C{:02}", row + 1, column + 1);
                let extra = self
                    .instance_offsets_mm
                    .get(&id)
                    .map(|offset| crate::model::point(*offset))
                    .transpose()?
                    .unwrap_or([0, 0]);
                if extra.iter().any(|coordinate| *coordinate < 0) {
                    return Err("panel instance offsets must be nonnegative".into());
                }
                let drawing = [
                    drawing[0] + i64::from(extra[0]),
                    drawing[1] + i64::from(extra[1]),
                ];
                instances.push(Instance {
                    id: id.clone(),
                    row,
                    column,
                    offset_um: drawing,
                    assembly_frame: AssemblyFrame {
                        origin_um: drawing,
                        rotation_deg: self.instance_rotations.get(&id).copied().unwrap_or(0),
                        source_origin_um: outline.min,
                        source_size_um: extent,
                    },
                    native_translation_um: [
                        drawing[0] - i64::from(outline.min[0]),
                        -drawing[1] - i64::from(outline.max[1]),
                    ],
                });
            }
        }
        if self
            .instance_offsets_mm
            .keys()
            .any(|id| !instances.iter().any(|instance| &instance.id == id))
        {
            return Err("panel instance offsets reference an unknown instance".into());
        }
        for instance in &instances {
            for axis in 0..2 {
                panel_size[axis] = panel_size[axis]
                    .max(instance.offset_um[axis] + i64::from(extent[axis]) + i64::from(rail));
            }
        }
        if (0..2).any(|axis| panel_size[axis] > maximum[axis]) {
            return Err(format!(
                "panel extent {} × {} µm exceeds {} × {} µm",
                panel_size[0], panel_size[1], maximum[0], maximum[1]
            )
            .into());
        }
        if self.instance_rotations.iter().any(|(id, rotation)| {
            !instances.iter().any(|instance| &instance.id == id)
                || !matches!(rotation, 0 | 90 | 180 | 270)
        }) {
            return Err(
                "panel instance rotations require known instances and quarter turns".into(),
            );
        }
        if self
            .allowed_assembly_rotations_deg
            .iter()
            .any(|rotation| !matches!(rotation, 0 | 90 | 180 | 270))
        {
            return Err("allowed assembly rotations must be quarter turns".into());
        }
        if !self.instance_order.is_empty() {
            if self.instance_order.len() != instances.len() {
                return Err("panel instance_order must list every instance exactly once".into());
            }
            let mut by_id = instances
                .drain(..)
                .map(|instance| (instance.id.clone(), instance))
                .collect::<std::collections::BTreeMap<_, _>>();
            for id in &self.instance_order {
                instances.push(
                    by_id
                        .remove(id)
                        .ok_or("panel instance_order contains an unknown or repeated instance")?,
                );
            }
            if !by_id.is_empty() {
                return Err("panel instance_order must list every instance exactly once".into());
            }
        }
        Ok(Layout {
            rail_um: rail,
            source_um: extent,
            size_um: panel_size,
            instances,
        })
    }

    fn tooling(&self, layout: &Layout) -> Result<Vec<PanelCircle>> {
        self.tooling_holes
            .iter()
            .map(CircleInput::native)
            .map(|circle| {
                let circle = circle?;
                validate_circle(layout, circle)?;
                Ok(circle)
            })
            .collect()
    }

    fn datums(&self, layout: &Layout) -> Result<Vec<PanelDatum>> {
        let mut names = std::collections::BTreeSet::new();
        self.datums
            .iter()
            .map(|datum| {
                if datum.name.trim().is_empty() || !names.insert(datum.name.clone()) {
                    return Err("panel datum names must be nonempty and unique".into());
                }
                let at_um = crate::model::point(datum.at_mm)?;
                if at_um.iter().any(|coordinate| *coordinate < 0)
                    || at_um[0] > layout.size_um[0] as i32
                    || at_um[1] > layout.size_um[1] as i32
                {
                    return Err("panel datum must lie within the panel envelope".into());
                }
                Ok(PanelDatum {
                    name: datum.name.clone(),
                    at_um,
                })
            })
            .collect()
    }

    fn fixture_envelopes(&self, layout: &Layout) -> Result<Vec<FixtureEnvelope>> {
        self.fixture_envelopes
            .iter()
            .map(|input| {
                let min_um = crate::model::point(input.min_mm)?;
                let max_um = crate::model::point(input.max_mm)?;
                if input.name.trim().is_empty()
                    || (0..2).any(|axis| min_um[axis] >= max_um[axis])
                    || min_um.iter().any(|value| *value < 0)
                    || i64::from(max_um[0]) > layout.size_um[0]
                    || i64::from(max_um[1]) > layout.size_um[1]
                {
                    return Err("fixture envelope must be named and lie within the panel".into());
                }
                Ok(FixtureEnvelope {
                    name: input.name.clone(),
                    min_um,
                    max_um,
                })
            })
            .collect()
    }

    fn validate_fixture_clearances(
        &self,
        layout: &Layout,
        features: &[PanelCircle],
    ) -> Result<Vec<FixtureEnvelope>> {
        let envelopes = self.fixture_envelopes(layout)?;
        for envelope in &envelopes {
            for feature in features {
                let closest = std::array::from_fn::<_, 2, _>(|axis| {
                    feature.at_um[axis].clamp(envelope.min_um[axis], envelope.max_um[axis])
                });
                let distance = f64::from(feature.at_um[0] - closest[0])
                    .hypot(f64::from(feature.at_um[1] - closest[1]));
                let required = f64::from(feature.diameter_um) / 2.0 + crate::model::EDGE;
                if distance < required {
                    return Err(format!(
                        "panel rail feature intersects fixture envelope {}",
                        envelope.name
                    )
                    .into());
                }
            }
        }
        Ok(envelopes)
    }

    fn keepaway_findings(
        &self,
        layout: &Layout,
        tooling: &[PanelCircle],
    ) -> Result<Vec<KeepawayFinding>> {
        let mut findings = Vec::new();
        for region in &self.keepaway_regions {
            let min_um = crate::model::point(region.min_mm)?;
            let max_um = crate::model::point(region.max_mm)?;
            if region.name.trim().is_empty()
                || (0..2).any(|axis| min_um[axis] >= max_um[axis])
                || min_um.iter().any(|value| *value < 0)
                || i64::from(max_um[0]) > layout.size_um[0]
                || i64::from(max_um[1]) > layout.size_um[1]
            {
                return Err("panel keepaway must be named and lie within the panel".into());
            }
            for instance in &layout.instances {
                let overlaps = (0..2).all(|axis| {
                    let start = instance.offset_um[axis];
                    let end = start + i64::from(layout.source_um[axis]);
                    i64::from(max_um[axis]) > start && i64::from(min_um[axis]) < end
                });
                if overlaps {
                    findings.push(KeepawayFinding {
                        region: region.name.clone(),
                        role: region.role,
                        region_min_um: min_um,
                        region_max_um: max_um,
                        feature: "board_instance".into(),
                        instance: Some(instance.id.clone()),
                        feature_at_um: Some([
                            instance.offset_um[0] as i32,
                            instance.offset_um[1] as i32,
                        ]),
                    });
                }
            }
            for (index, circle) in tooling.iter().enumerate() {
                let closest = std::array::from_fn::<_, 2, _>(|axis| {
                    circle.at_um[axis].clamp(min_um[axis], max_um[axis])
                });
                let distance = f64::from(circle.at_um[0] - closest[0])
                    .hypot(f64::from(circle.at_um[1] - closest[1]));
                if distance < f64::from(circle.diameter_um) / 2.0 {
                    findings.push(KeepawayFinding {
                        region: region.name.clone(),
                        role: region.role,
                        region_min_um: min_um,
                        region_max_um: max_um,
                        feature: format!("tooling_hole_{}", index + 1),
                        instance: None,
                        feature_at_um: Some(circle.at_um),
                    });
                }
            }
        }
        Ok(findings)
    }

    fn adjacency_findings(&self, layout: &Layout) -> Vec<AdjacencyFinding> {
        let mut findings = Vec::new();
        for (index, first) in layout.instances.iter().enumerate() {
            for second in layout.instances.iter().skip(index + 1) {
                let a = first.offset_um;
                let b = second.offset_um;
                let width = i64::from(layout.source_um[0]);
                let height = i64::from(layout.source_um[1]);
                let vertical_overlap = (a[1] + height).min(b[1] + height) - a[1].max(b[1]);
                let horizontal_overlap = (a[0] + width).min(b[0] + width) - a[0].max(b[0]);
                let (axis, overlap_um, full_edge_um) =
                    if a[0] + width == b[0] || b[0] + width == a[0] {
                        ("vertical_edge", vertical_overlap, height)
                    } else if a[1] + height == b[1] || b[1] + height == a[1] {
                        ("horizontal_edge", horizontal_overlap, width)
                    } else {
                        continue;
                    };
                if overlap_um > 0 && overlap_um < full_edge_um {
                    findings.push(AdjacencyFinding {
                        first: first.id.clone(),
                        second: second.id.clone(),
                        axis: axis.into(),
                        overlap_um,
                        full_edge_um,
                    });
                }
            }
        }
        findings
    }

    fn recipe_identity(&self, layout: &Layout, board: &Board) -> Result<(String, String)> {
        let source_profile = serde_json::to_vec(&json!({
            "outline": board.outline,
            "profile": board.profile,
        }))?;
        let source_profile_sha256 = super::assurance::member_digest(&source_profile);
        let mut instances = layout
            .instances
            .iter()
            .map(|instance| {
                json!({
                    "id": instance.id,
                    "origin_um": instance.assembly_frame.origin_um,
                    "rotation_deg": instance.assembly_frame.rotation_deg,
                })
            })
            .collect::<Vec<_>>();
        instances.sort_by(|first, second| first["id"].as_str().cmp(&second["id"].as_str()));
        let recipe = json!({
            "rows": self.rows,
            "columns": self.columns,
            "gap_mm": self.gap_mm,
            "rail_mm": self.rail_mm,
            "maximum_size_mm": self.maximum_size_mm,
            "silk_labels": self.silk_labels,
            "route_width_mm": self.route_width_mm,
            "tabs": serde_json::to_value(&self.tabs)?,
            "mouse_bites": serde_json::to_value(&self.mouse_bites)?,
            "tooling_holes": serde_json::to_value(&self.tooling_holes)?,
            "fiducials": serde_json::to_value(&self.fiducials)?,
            "datums": serde_json::to_value(&self.datums)?,
            "fixture_envelopes": serde_json::to_value(&self.fixture_envelopes)?,
            "keepaway_regions": serde_json::to_value(&self.keepaway_regions)?,
            "instance_offsets_mm": self.instance_offsets_mm,
            "instance_rotations": self.instance_rotations,
            "allowed_assembly_rotations_deg": self.allowed_assembly_rotations_deg,
            "instances": instances,
            "source_profile_sha256": source_profile_sha256,
        });
        let recipe_sha256 = super::assurance::member_digest(&serde_json::to_vec(&recipe)?);
        Ok((recipe_sha256, source_profile_sha256))
    }

    fn fiducials(&self, layout: &Layout, tooling: &[PanelCircle]) -> Result<Vec<PanelCircle>> {
        let mut output = Vec::new();
        for input in &self.fiducials {
            let circle = input.native()?;
            let expanded = PanelCircle {
                diameter_um: circle.diameter_um + 400,
                ..circle
            };
            validate_circle(layout, expanded)?;
            for other in output.iter().chain(tooling) {
                let dx = f64::from(circle.at_um[0] - other.at_um[0]);
                let dy = f64::from(circle.at_um[1] - other.at_um[1]);
                let minimum =
                    f64::from(expanded.diameter_um + other.diameter_um) / 2.0 + crate::model::EDGE;
                if dx.hypot(dy) < minimum {
                    return Err("panel fiducial overlaps a tooling hole or fiducial".into());
                }
            }
            output.push(circle);
        }
        Ok(output)
    }

    fn routed_channels(&self, layout: &Layout) -> Result<Option<Channels>> {
        let Some(width) = self.route_width_mm.map(crate::model::size).transpose()? else {
            if !self.tabs.is_empty() {
                return Err("panel tabs require routed channels".into());
            }
            return Ok(None);
        };
        let [horizontal, vertical] = self.gap_mm.map(crate::model::um);
        if layout.rail_um < width
            || (self.columns > 1 && horizontal? < width)
            || (self.rows > 1 && vertical? < width)
        {
            return Err("panel routing cutter requires rail and neighboring board clearances at least equal to its diameter".into());
        }
        let tabs = self
            .tabs
            .iter()
            .map(|tab| tab.native(layout, width))
            .collect::<Result<Vec<_>>>()?;
        if let Some(minimum) = self
            .minimum_joint_coverage_mm
            .map(crate::model::size)
            .transpose()?
            && tabs.iter().any(|tab| tab.end_um - tab.start_um < minimum)
        {
            return Err("separation tab does not provide the required joint coverage".into());
        }
        let mut paths = Vec::new();
        for instance in &layout.instances {
            for edge in [Edge::Bottom, Edge::Right, Edge::Top, Edge::Left] {
                let (start, length) = edge.origin(instance, layout.source_um);
                let mut matching: Vec<_> = tabs
                    .iter()
                    .filter(|tab| tab.instance == instance.id && tab.edge == edge)
                    .collect();
                matching.sort_by_key(|tab| tab.start_um);
                let mut progress = 0;
                for tab in matching {
                    if tab.start_um - width / 2 < progress {
                        return Err("panel breakaway tabs overlap".into());
                    }
                    paths.push([
                        edge.offset(start, progress),
                        edge.offset(start, tab.start_um - width / 2),
                    ]);
                    progress = tab.end_um + (width + 1) / 2;
                }
                paths.push([edge.offset(start, progress), edge.offset(start, length)]);
            }
        }
        Ok(Some(Channels {
            width_um: width,
            paths,
            tabs,
        }))
    }

    fn validate_separation(
        &self,
        layout: &Layout,
        channels: Option<&Channels>,
        tooling: &[PanelCircle],
    ) -> Result<()> {
        let Some(channels) = channels else {
            if self.tabs.is_empty() {
                return Ok(());
            }
            return Err("separation tabs have no routed outline channels".into());
        };
        for tab in &channels.tabs {
            let instance = layout
                .instances
                .iter()
                .find(|instance| instance.id == tab.instance)
                .ok_or("separation tab is disconnected from its panel instance")?;
            let (origin, length) = tab.edge.origin(instance, layout.source_um);
            if tab.start_um < 0 || tab.end_um > length || tab.end_um <= tab.start_um {
                return Err("separation tab is disconnected from the derived outline".into());
            }
            let start = tab.edge.offset(origin, tab.start_um);
            let end = tab.edge.offset(origin, tab.end_um);
            for circle in tooling {
                if segment_intersects_circle(start, end, *circle) {
                    return Err(format!(
                        "separation tab for {} intersects panel tooling",
                        tab.instance
                    )
                    .into());
                }
            }
        }
        Ok(())
    }

    fn mouse_bites(
        &self,
        layout: &Layout,
        channels: Option<&Channels>,
    ) -> Result<Vec<PanelCircle>> {
        let Some(input) = &self.mouse_bites else {
            return Ok(Vec::new());
        };
        let channels = channels
            .filter(|channels| !channels.tabs.is_empty())
            .ok_or("mouse bites require retained tabs")?;
        let diameter = crate::model::size(input.diameter_mm)?;
        let pitch = crate::model::size(input.pitch_mm)?;
        let web = crate::model::size(input.minimum_web_mm)?;
        let margin = crate::model::size(input.end_margin_mm)?;
        if pitch - diameter < web {
            return Err("mouse-bite pitch leaves insufficient drill web".into());
        }
        let mut bites = Vec::new();
        for tab in &channels.tabs {
            let instance = layout
                .instances
                .iter()
                .find(|instance| instance.id == tab.instance)
                .expect("validated tab instance");
            let (origin, _) = tab.edge.origin(instance, layout.source_um);
            let usable = tab.end_um - tab.start_um - diameter - 2 * margin;
            if usable < 0 {
                return Err("mouse-bite drill and end margins do not fit the tab".into());
            }
            let steps = usable / pitch;
            if bites.len() + steps as usize + 1 > 4096 {
                return Err("panel exceeds 4096 mouse-bite holes".into());
            }
            let first = tab.start_um + (diameter + 1) / 2 + margin + (usable - steps * pitch) / 2;
            bites.extend((0..=steps).map(|step| PanelCircle {
                at_um: tab.edge.offset(origin, first + step * pitch),
                diameter_um: diameter,
                side: None,
            }));
        }
        Ok(bites)
    }

    pub(crate) fn preview_svg(&self, board: &Board) -> Result<String> {
        use std::fmt::Write as _;
        let layout = self.layout(board)?;
        let channels = self.routed_channels(&layout)?;
        let holes = self.tooling(&layout)?;
        let fiducials = self.fiducials(&layout, &holes)?;
        let bites = self.mouse_bites(&layout, channels.as_ref())?;
        self.validate_separation(&layout, channels.as_ref(), &holes)?;
        let mut rail_features = holes.clone();
        rail_features.extend(fiducials.iter().copied());
        rail_features.extend(bites.iter().copied());
        self.validate_fixture_clearances(&layout, &rail_features)?;
        let [width, height] = layout.size_um;
        let mut svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" role="img" aria-label="Routed fabrication panel">
        <rect width="{width}" height="{height}" fill="#ddd8c4"/>
        <g transform="translate(0 {height}) scale(1 -1)">"##
        );
        for instance in &layout.instances {
            let [x, y] = instance.offset_um;
            let [w, h] = layout.source_um.map(i64::from);
            writeln!(
                svg,
                r##"<rect data-instance="{}" data-rotation-deg="{}" x="{x}" y="{y}" width="{w}" height="{h}" transform="rotate(-{} {} {})" fill="#123f3d" stroke="#89a992" stroke-width="100"/>"##,
                instance.id,
                instance.assembly_frame.rotation_deg,
                instance.assembly_frame.rotation_deg,
                x + w / 2,
                y + h / 2
            )?;
        }
        if let Some(channels) = channels {
            for [[x, y], [u, v]] in channels.paths {
                writeln!(
                    svg,
                    r##"<path data-feature="channel" d="M{x} {y}L{u} {v}" stroke="#faf8ee" stroke-width="{}"/>"##,
                    channels.width_um
                )?;
            }
            for tab in channels.tabs {
                let instance = layout
                    .instances
                    .iter()
                    .find(|instance| instance.id == tab.instance)
                    .expect("validated tab instance");
                let (origin, _) = tab.edge.origin(instance, layout.source_um);
                let [x, y] = tab.edge.offset(origin, tab.start_um);
                let [u, v] = tab.edge.offset(origin, tab.end_um);
                writeln!(
                    svg,
                    r##"<path data-feature="tab" d="M{x} {y}L{u} {v}" stroke="#aa703d" stroke-width="250"/>"##
                )?;
            }
        }
        for (feature, circles) in [
            ("tooling", holes),
            ("fiducial", fiducials),
            ("mouse_bite", bites),
        ] {
            for circle in circles {
                let [x, y] = circle.at_um;
                let radius = f64::from(circle.diameter_um) / 2.0;
                let color = if feature == "fiducial" {
                    "#ca842e"
                } else {
                    "#202524"
                };
                writeln!(
                    svg,
                    r#"<circle data-feature="{feature}" cx="{x}" cy="{y}" r="{radius}" fill="{color}"/>"#
                )?;
            }
        }
        svg.push_str("</g></svg>\n");
        Ok(svg)
    }

    pub(crate) fn inspect(&self, revision: u64, board: &Board) -> Result<Value> {
        let layout = self.layout(board)?;
        let channels = self.routed_channels(&layout)?;
        let mouse_bites = self.mouse_bites(&layout, channels.as_ref())?;
        let tooling = self.tooling(&layout)?;
        self.validate_separation(&layout, channels.as_ref(), &tooling)?;
        let fiducials = self.fiducials(&layout, &tooling)?;
        let datums = self.datums(&layout)?;
        let mut rail_features = tooling.clone();
        rail_features.extend(fiducials.iter().copied());
        rail_features.extend(mouse_bites.iter().copied());
        let fixture_envelopes = self.validate_fixture_clearances(&layout, &rail_features)?;
        let keepaway_findings = self.keepaway_findings(&layout, &tooling)?;
        let adjacency_findings = self.adjacency_findings(&layout);
        let (recipe_sha256, source_profile_sha256) = self.recipe_identity(&layout, board)?;
        let assembly_orientation_findings = layout
            .instances
            .iter()
            .filter(|instance| {
                !self
                    .allowed_assembly_rotations_deg
                    .contains(&instance.assembly_frame.rotation_deg)
            })
            .map(|instance| {
                json!({
                    "instance": instance.id,
                    "rotation_deg": instance.assembly_frame.rotation_deg,
                    "allowed_rotations_deg": self.allowed_assembly_rotations_deg,
                })
            })
            .collect::<Vec<_>>();
        Ok(
            json!({"revision":revision,"rows":self.rows,"columns":self.columns,"copy_count":layout.instances.len(),
            "recipe_sha256":recipe_sha256,"source_profile_sha256":source_profile_sha256,"channels":channels,"rail_um":layout.rail_um,"source_size_um":layout.source_um,"tooling_holes":tooling,"fiducials":fiducials,"datums":datums,"fixture_envelopes":fixture_envelopes,"keepaway_findings":keepaway_findings,"assembly_orientation_findings":assembly_orientation_findings,"adjacency_findings":adjacency_findings,"mouse_bite_holes":mouse_bites,"size_um":layout.size_um,"instances":layout.instances}),
        )
    }
}

#[derive(Debug, serde::Serialize)]
pub(super) struct Instance {
    pub(super) id: String,
    row: u16,
    column: u16,
    pub(super) offset_um: [i64; 2],
    pub(super) assembly_frame: AssemblyFrame,
    native_translation_um: [i64; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct AssemblyFrame {
    pub origin_um: [i64; 2],
    pub rotation_deg: u16,
    pub source_origin_um: crate::model::Point,
    pub source_size_um: [i32; 2],
}

impl AssemblyFrame {
    pub(super) fn plot_point_um(self, point: [i64; 2]) -> [i64; 2] {
        let [width, height] = self.source_size_um.map(i64::from);
        let [x, y] = point;
        let local = match self.rotation_deg {
            0 => [x, y],
            90 => [height - y, x],
            180 => [width - x, height - y],
            270 => [y, width - x],
            _ => unreachable!("panel rotations are validated as quarter turns"),
        };
        [self.origin_um[0] + local[0], self.origin_um[1] + local[1]]
    }

    pub(super) fn plot_point_nm(self, point: [i64; 2]) -> [i64; 2] {
        let [width, height] = self.source_size_um.map(|value| i64::from(value) * 1000);
        let [x, y] = point;
        let local = match self.rotation_deg {
            0 => [x, y],
            90 => [height - y, x],
            180 => [width - x, height - y],
            270 => [y, width - x],
            _ => unreachable!("panel rotations are validated as quarter turns"),
        };
        [
            self.origin_um[0] * 1000 + local[0],
            self.origin_um[1] * 1000 + local[1],
        ]
    }

    pub fn board_to_panel(self, point: crate::model::Point) -> Option<[i32; 2]> {
        let x = i64::from(point[0] - self.source_origin_um[0]);
        let y = i64::from(point[1] - self.source_origin_um[1]);
        let [width, height] = self.source_size_um.map(i64::from);
        let local = match self.rotation_deg {
            0 => [x, y],
            90 => [height - y, x],
            180 => [width - x, height - y],
            270 => [y, width - x],
            _ => return None,
        };
        let mapped = [self.origin_um[0] + local[0], self.origin_um[1] + local[1]];
        Some([
            i32::try_from(mapped[0]).ok()?,
            i32::try_from(mapped[1]).ok()?,
        ])
    }

    pub fn panel_to_board(self, point: crate::model::Point) -> Option<crate::model::Point> {
        let x = i64::from(point[0]) - self.origin_um[0];
        let y = i64::from(point[1]) - self.origin_um[1];
        let [width, height] = self.source_size_um.map(i64::from);
        let local = match self.rotation_deg {
            0 => [x, y],
            90 => [y, height - x],
            180 => [width - x, height - y],
            270 => [width - y, x],
            _ => return None,
        };
        if local[0] < 0 || local[1] < 0 || local[0] > width || local[1] > height {
            return None;
        }
        Some([
            self.source_origin_um[0] + i32::try_from(local[0]).ok()?,
            self.source_origin_um[1] + i32::try_from(local[1]).ok()?,
        ])
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct InstanceCoordinateLookup {
    pub instance: String,
    pub reference: String,
    pub panel_at_um: crate::model::Point,
    pub board_at_um: crate::model::Point,
}

pub fn lookup_instance_coordinate(
    instance: impl Into<String>,
    reference: impl Into<String>,
    frame: AssemblyFrame,
    board_at_um: crate::model::Point,
) -> Option<InstanceCoordinateLookup> {
    Some(InstanceCoordinateLookup {
        instance: instance.into(),
        reference: reference.into(),
        panel_at_um: frame.board_to_panel(board_at_um)?,
        board_at_um,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FindingProvenance {
    pub instance: String,
    pub board_object_id: String,
    pub reference: String,
    pub panel_at_um: crate::model::Point,
    pub board_at_um: crate::model::Point,
}

pub fn trace_finding_provenance(
    instance: impl Into<String>,
    board_object_id: impl Into<String>,
    reference: impl Into<String>,
    frame: AssemblyFrame,
    panel_at_um: crate::model::Point,
) -> Option<FindingProvenance> {
    Some(FindingProvenance {
        instance: instance.into(),
        board_object_id: board_object_id.into(),
        reference: reference.into(),
        panel_at_um,
        board_at_um: frame.panel_to_board(panel_at_um)?,
    })
}

#[cfg(test)]
mod assembly_frame_tests {
    use super::AssemblyFrame;

    #[test]
    fn assembly_frames_map_native_rotated_and_translated_board_points() {
        let frame = |origin_um, rotation_deg| AssemblyFrame {
            origin_um,
            rotation_deg,
            source_origin_um: [10, 20],
            source_size_um: [8, 6],
        };
        assert_eq!(frame([0, 0], 0).board_to_panel([10, 20]), Some([0, 0]));
        assert_eq!(frame([0, 0], 90).board_to_panel([10, 20]), Some([6, 0]));
        assert_eq!(
            frame([100, 200], 0).board_to_panel([18, 26]),
            Some([108, 206])
        );
    }
}

#[cfg(test)]
mod separation_tests {
    use super::{PanelCircle, segment_intersects_circle};

    #[test]
    fn separation_segment_detects_tooling_intersection() {
        let tooling = PanelCircle {
            at_um: [1000, 0],
            diameter_um: 500,
            side: None,
        };
        assert!(segment_intersects_circle([0, 0], [2000, 0], tooling));
        assert!(!segment_intersects_circle(
            [0, 0],
            [2000, 0],
            PanelCircle {
                at_um: [1000, 2000],
                diameter_um: 500,
                side: None,
            }
        ));
    }
}

#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct CircleInput {
    at_mm: [f64; 2],
    diameter_mm: f64,
    side: Option<crate::model::Side>,
}

#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct DatumInput {
    name: String,
    at_mm: [f64; 2],
}

#[derive(Debug, serde::Serialize)]
struct PanelDatum {
    name: String,
    at_um: crate::model::Point,
}

#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct FixtureEnvelopeInput {
    name: String,
    min_mm: [f64; 2],
    max_mm: [f64; 2],
}

#[derive(Debug, serde::Serialize)]
struct FixtureEnvelope {
    name: String,
    min_um: crate::model::Point,
    max_um: crate::model::Point,
}

#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct KeepawayInput {
    name: String,
    #[serde(default = "default_keepaway_role")]
    role: KeepawayRole,
    min_mm: [f64; 2],
    max_mm: [f64; 2],
}

fn default_keepaway_role() -> KeepawayRole {
    KeepawayRole::Assembly
}

#[derive(Debug, Clone, Copy, serde::Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum KeepawayRole {
    Outline,
    Copper,
    Assembly,
    Tooling,
}

#[derive(Debug, serde::Serialize)]
struct KeepawayFinding {
    region: String,
    role: KeepawayRole,
    region_min_um: crate::model::Point,
    region_max_um: crate::model::Point,
    feature: String,
    instance: Option<String>,
    feature_at_um: Option<crate::model::Point>,
}

#[derive(Debug, serde::Serialize)]
struct AdjacencyFinding {
    first: String,
    second: String,
    axis: String,
    overlap_um: i64,
    full_edge_um: i64,
}

#[derive(Debug, Clone, Copy, serde::Serialize)]
struct PanelCircle {
    at_um: crate::model::Point,
    diameter_um: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    side: Option<crate::model::Side>,
}

impl CircleInput {
    fn native(&self) -> Result<PanelCircle> {
        Ok(PanelCircle {
            at_um: crate::model::point(self.at_mm)?,
            diameter_um: crate::model::size(self.diameter_mm)?,
            side: self.side,
        })
    }
}

#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct MouseBiteInput {
    diameter_mm: f64,
    pitch_mm: f64,
    minimum_web_mm: f64,
    end_margin_mm: f64,
}

#[derive(Debug, serde::Serialize)]
struct Channels {
    width_um: i32,
    tabs: Vec<Tab>,
    paths: Vec<[crate::model::Point; 2]>,
}

struct Layout {
    source_um: [i32; 2],
    rail_um: i32,
    size_um: [i64; 2],
    instances: Vec<Instance>,
}

impl Input {
    pub(crate) fn publish(
        &self,
        snapshot: super::Snapshot<'_>,
        variant: Option<&str>,
        stencil: bool,
        path: &std::path::Path,
    ) -> Result<Value> {
        let revision = snapshot.revision;
        let layout = self.layout(snapshot.board)?;
        let channels = self.routed_channels(&layout)?;
        let mouse_bites = self.mouse_bites(&layout, channels.as_ref())?;
        let tooling = self.tooling(&layout)?;
        self.validate_separation(&layout, channels.as_ref(), &tooling)?;
        let fiducials = self.fiducials(&layout, &tooling)?;
        let mut rail_features = tooling.clone();
        rail_features.extend(fiducials.iter().copied());
        rail_features.extend(mouse_bites.iter().copied());
        let fixture_envelopes = self.validate_fixture_clearances(&layout, &rail_features)?;
        let (recipe_sha256, source_profile_sha256) =
            self.recipe_identity(&layout, snapshot.board)?;
        let board = snapshot.board;
        let source = super::Bundle::build_with_options(
            snapshot,
            super::Options {
                variant,
                stencil,
                ..Default::default()
            },
        )?;
        let mut files = std::collections::BTreeMap::new();
        for (name, text) in source.files().iter().filter(|(name, _)| {
            ["copper-", "mask-", "paste-", "silk-"]
                .iter()
                .any(|prefix| name.starts_with(prefix))
                && name.ends_with(".gbr")
        }) {
            files.insert(name.clone(), repeat_gerber(text, &layout)?);
        }
        let outline = crate::model::Rect {
            min: [0, -(layout.size_um[1] as i32)],
            max: [layout.size_um[0] as i32, 0],
        };
        let profile = channels.as_ref().map_or_else(
            || super::gerber::profile(outline, super::Frame { origin: [0, 0] }),
            |channels| {
                let paths: Vec<_> = channels
                    .paths
                    .iter()
                    .map(|path| path.map(|[x, y]| [x, -y]))
                    .collect();
                super::gerber::panel_profile(outline, &paths, channels.width_um)
            },
        );
        files.insert("outline.gbr".into(), profile);
        if !fiducials.is_empty() {
            for (file, clearance, face) in [
                ("copper-top.gbr", 0, crate::model::Side::Top),
                ("mask-top.gbr", 400, crate::model::Side::Top),
                ("copper-bottom.gbr", 0, crate::model::Side::Bottom),
                ("mask-bottom.gbr", 400, crate::model::Side::Bottom),
            ] {
                let plot = files.get_mut(file).ok_or("panel aperture layer missing")?;
                append_fiducials(plot, &fiducials, clearance, face)?;
            }
        }
        let labels = if self.silk_labels {
            self.add_silk_labels(&layout, &mut files)?
        } else {
            Vec::new()
        };
        let drills = super::drill::Drills::from_board(board);
        let mut repeated = super::drill::Drills::default();
        let source_drill_frame = super::Frame::new(board.outline);
        for instance in &layout.instances {
            repeated.add_transformed_copy(&drills, source_drill_frame, instance.assembly_frame)?;
        }
        for hole in tooling.iter().chain(&mouse_bites) {
            repeated.add_tooling_hit([hole.at_um[0], -hole.at_um[1]], hole.diameter_um);
        }
        let drill_frame = super::Frame { origin: [0, 0] };
        let copper_layers = board.inner_copper_layers.len() + 2;
        for (_, group) in repeated.files(drill_frame, copper_layers) {
            files.extend(group);
        }
        for program in repeated.partial_programs(drill_frame, copper_layers) {
            files.insert(program.filename, program.contents);
        }
        let selection = super::assembly::Variant::select(board, variant)?;
        files.insert(
            "panel-placement.csv".into(),
            super::assembly::panel_placement(board, selection, variant, &layout.instances),
        );
        files.insert(
            "panel-disposition.csv".into(),
            super::assembly::panel_disposition(board, selection, variant, &layout.instances),
        );
        files.insert("unit-bom.csv".into(), source.files()["bom.csv"].clone());
        files.insert(
            "panel-bom.csv".into(),
            super::assembly::panel_bom(board, selection, variant, layout.instances.len()),
        );
        let source_manifest: Value = serde_json::from_str(&source.files()["manifest.json"])?;
        let inventory: Vec<_> = files
            .keys()
            .map(String::as_str)
            .chain(["manifest.json"])
            .collect();
        let manifest = json!({"format":1,"kind":"derived_panel","source_revision":revision,
            "board_sha256":source_manifest["board_sha256"],"recipe_sha256":recipe_sha256,
            "source_profile_sha256":source_profile_sha256,"status":source_manifest["status"],
            "checks":source_manifest["checks"],"units":"um","axes":"x_right_y_up_top_view",
            "panel_size_um":layout.size_um,"rows":self.rows,"columns":self.columns,
            "instances":layout.instances,"channels":channels,"rail_um":layout.rail_um,
            "source_size_um":layout.source_um,"files":inventory,"variant":variant,"silk_labels":labels,
            "tooling_holes":tooling,"fiducials":fiducials,"fixture_envelopes":fixture_envelopes,"mouse_bite_holes":mouse_bites});
        files.insert(
            "manifest.json".to_owned(),
            serde_json::to_string_pretty(&manifest)? + "\n",
        );
        super::publish_archive(path, &files)?;
        Ok(
            json!({"zip":crate::native_path::encode(path),"revision":revision,"copy_count":layout.instances.len(),"status":manifest["status"]}),
        )
    }

    fn add_silk_labels(
        &self,
        layout: &Layout,
        files: &mut std::collections::BTreeMap<String, String>,
    ) -> Result<Vec<String>> {
        use std::fmt::Write as _;
        let gap = crate::model::um(self.gap_mm[1])?;
        if gap < 1600 || self.rows < 2 || layout.source_um[0] < 3500 {
            return Ok(Vec::new());
        }
        let marks: Vec<_> = layout
            .instances
            .iter()
            .map(|instance| {
                let [x, y] = instance.offset_um;
                let y = if instance.row + 1 < self.rows {
                    y + i64::from(layout.source_um[1]) + 650
                } else {
                    y - 180
                };
                let text = crate::silk::Text {
                    text: instance.id.clone(),
                    at: [(x + 350) as i32, -(y as i32)],
                    side: crate::model::Side::Top,
                    rotation: 0,
                    rotation_mdeg: None,
                    height: 450,
                    width: 120,
                    align: crate::silk::Align::Left,
                    reference: None,
                    automatic: false,
                };
                crate::silk::Marking {
                    id: instance.id.as_str(),
                    lines: text.strokes(),
                }
            })
            .collect();
        let filename = "silk-top.gbr";
        if let Some(base) = files.get_mut(filename) {
            let index = base
                .lines()
                .filter_map(|line| {
                    let definition = line.strip_prefix("%ADD")?;
                    let end = definition.find(|character: char| !character.is_ascii_digit())?;
                    definition[..end].parse::<usize>().ok()
                })
                .max()
                .unwrap_or(9)
                + 1;
            let select = base
                .find("%LPD*%")
                .ok_or("panel legend is missing a plot header")?;
            base.insert_str(select, &format!("%ADD{index}C,0.120*%\n"));
            let end = base.rfind("M02*").ok_or("panel legend has no plot end")?;
            base.truncate(end);
            writeln!(base, "G01*\nD{index}*")?;
            for line in marks.iter().flat_map(|mark| &mark.lines) {
                let [x, y] = [i64::from(line.a[0]) * 1000, -i64::from(line.a[1]) * 1000];
                let [u, v] = [i64::from(line.b[0]) * 1000, -i64::from(line.b[1]) * 1000];
                if [x, y] == [u, v] {
                    writeln!(base, "X{x}Y{y}D03*")?;
                } else {
                    writeln!(base, "X{x}Y{y}D02*\nX{u}Y{v}D01*")?;
                }
            }
            base.push_str("M02*\n");
        } else if let Some(gerber) = super::gerber::silk_layer(
            &marks,
            super::Frame { origin: [0, 0] },
            crate::model::Side::Top,
        ) {
            files.insert(filename.to_owned(), gerber);
        }
        Ok(marks.iter().map(|mark| mark.id.to_owned()).collect())
    }
}

fn validate_circle(layout: &Layout, circle: PanelCircle) -> Result<()> {
    let radius = f64::from(circle.diameter_um) / 2.0 + crate::model::EDGE;
    let center = circle.at_um.map(f64::from);
    if (0..2)
        .any(|axis| center[axis] < radius || center[axis] + radius > layout.size_um[axis] as f64)
    {
        return Err("panel tooling or fiducial overlaps the panel perimeter".into());
    }
    for instance in &layout.instances {
        let distance: [f64; 2] = std::array::from_fn(|axis| {
            let start = instance.offset_um[axis] as f64;
            let end = start + f64::from(layout.source_um[axis]);
            (start - center[axis]).max(center[axis] - end).max(0.0)
        });
        if distance[0].hypot(distance[1]) < radius {
            return Err(format!(
                "panel tooling or fiducial is too close to board cut path {}",
                instance.id
            )
            .into());
        }
    }
    Ok(())
}

fn segment_intersects_circle(
    start: crate::model::Point,
    end: crate::model::Point,
    circle: PanelCircle,
) -> bool {
    let start = start.map(f64::from);
    let end = end.map(f64::from);
    let center = circle.at_um.map(f64::from);
    let direction = [end[0] - start[0], end[1] - start[1]];
    let length_squared = direction[0] * direction[0] + direction[1] * direction[1];
    let projection = if length_squared == 0.0 {
        0.0
    } else {
        (((center[0] - start[0]) * direction[0] + (center[1] - start[1]) * direction[1])
            / length_squared)
            .clamp(0.0, 1.0)
    };
    let closest = [
        start[0] + projection * direction[0],
        start[1] + projection * direction[1],
    ];
    let distance = (center[0] - closest[0]).hypot(center[1] - closest[1]);
    distance <= f64::from(circle.diameter_um) / 2.0 + crate::model::EDGE
}

fn append_fiducials(
    plot: &mut String,
    fiducials: &[PanelCircle],
    extra_diameter: i32,
    face: crate::model::Side,
) -> Result<()> {
    use std::{collections::BTreeMap, fmt::Write as _};
    let fiducials = fiducials
        .iter()
        .filter(|fiducial| fiducial.side.is_none_or(|side| side == face))
        .collect::<Vec<_>>();
    if fiducials.is_empty() {
        return Ok(());
    }
    let unused = plot
        .lines()
        .filter_map(|line| {
            let definition = line.strip_prefix("%ADD")?;
            let end = definition.find(|character: char| !character.is_ascii_digit())?;
            definition[..end].parse::<usize>().ok()
        })
        .max()
        .unwrap_or(9)
        + 1;
    let mut apertures: BTreeMap<_, _> = fiducials
        .iter()
        .map(|fiducial| (fiducial.diameter_um + extra_diameter, 0))
        .collect();
    let mut definitions = String::new();
    for (index, (diameter, tool)) in apertures.iter_mut().enumerate() {
        *tool = unused + index;
        writeln!(
            definitions,
            "%ADD{}C,{}*%",
            *tool,
            super::mm(i64::from(*diameter))
        )?;
    }
    let header = plot
        .find("%LPD*%")
        .ok_or("panel fiducial layer has no plot header")?;
    plot.insert_str(header, &definitions);
    let end = plot
        .rfind("M02*")
        .ok_or("panel fiducial layer has no plot end")?;
    plot.truncate(end);
    plot.push_str("G01*\n");
    for fiducial in fiducials {
        let [x, y] = fiducial.at_um.map(|n| i64::from(n) * 1000);
        writeln!(
            plot,
            "D{}*\nX{x}Y{y}D03*",
            apertures[&(fiducial.diameter_um + extra_diameter)]
        )?;
    }
    plot.push_str("M02*\n");
    Ok(())
}

fn repeat_gerber(text: &str, layout: &Layout) -> Result<String> {
    use std::fmt::Write as _;
    let lines: Vec<_> = text.lines().collect();
    let Some(first) = lines.iter().position(|line| line.starts_with(['D', 'X'])) else {
        return Ok(text.to_owned());
    };
    let mut output = String::new();
    for line in &lines[..first] {
        writeln!(output, "{line}")?;
    }
    for instance in &layout.instances {
        output.push_str("G01*\n");
        for line in lines[first..].iter().filter(|line| **line != "M02*") {
            if let Some((x, tail)) = line.strip_prefix('X').and_then(|line| line.split_once('Y')) {
                let end = tail
                    .find(|character: char| !character.is_ascii_digit() && character != '-')
                    .unwrap_or(tail.len());
                let [x, y] = instance
                    .assembly_frame
                    .plot_point_nm([x.parse::<i64>()?, tail[..end].parse::<i64>()?]);
                writeln!(output, "X{x}Y{y}{}", &tail[end..])?;
            } else {
                writeln!(output, "{line}")?;
            }
        }
    }
    output.push_str("M02*\n");
    Ok(output)
}
