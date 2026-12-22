use super::mesh::{Plane, ScopedBore, Triangle, capsule, rectangle, volume, volume_with_bores};
use super::{Frame, drills};
use crate::geometry;
use crate::library::Catalog;
use crate::model::{Board, Result, Side};

pub(super) const COPPER: f64 = 0.000035;

pub(super) fn metres(um: f64) -> f64 {
    um / 1_000_000.0
}

pub(super) fn board_half_m(board: &Board) -> f64 {
    metres(f64::from(board.thickness_um())) / 2.0
}

pub(super) fn inner_layers(board: &Board) -> impl Iterator<Item = (&str, f64, f64)> {
    if let Some(layers) = board
        .physical_stackup
        .as_ref()
        .and_then(|stack| stack.conductors(board))
    {
        return layers
            .into_iter()
            .skip(1)
            .take(board.inner_copper_layers.len())
            .map(|layer| {
                (
                    layer.layer,
                    metres((layer.top_um + layer.bottom_um) / 2.0),
                    metres(f64::from(layer.thickness_um)),
                )
            })
            .collect::<Vec<_>>()
            .into_iter();
    }
    let half = board_half_m(board);
    let pitch = 2.0 * half / (board.inner_copper_layers.len() + 1) as f64;
    let thickness = COPPER.min(pitch / 2.0);
    board
        .inner_copper_layers
        .iter()
        .enumerate()
        .map(move |(index, name)| {
            let center = half - pitch * (index + 1) as f64;
            (name.as_str(), center, thickness)
        })
        .collect::<Vec<_>>()
        .into_iter()
}

mod bodies;

pub(super) struct Material {
    pub name: String,
    pub color: [f32; 4],
    pub metallic: f32,
}

pub(super) struct Mesh {
    pub name: String,
    pub material: usize,
    pub triangles: Vec<Triangle>,
}

#[derive(Default)]
pub(super) struct Scene {
    pub materials: Vec<Material>,
    pub meshes: Vec<Mesh>,
    pub approximate: Vec<String>,
    pub exact: Vec<String>,
    pub imported_models: std::collections::BTreeMap<String, Vec<String>>,
    pub missing: Vec<String>,
    pub accepted_drills: Vec<(Plane, Plane, f64)>,
    pub omitted_drills: Vec<String>,
    pub omitted_copper: Vec<String>,
}

impl Scene {
    fn material(&mut self, name: &str, color: [f32; 4], metallic: f32) -> usize {
        let index = self.materials.len();
        self.materials.push(Material {
            name: name.into(),
            color,
            metallic,
        });
        index
    }

    fn mesh(&mut self, name: &str, material: usize, triangles: Vec<Triangle>) {
        self.meshes.push(Mesh {
            name: name.into(),
            material,
            triangles,
        });
    }
}

pub(super) fn build(
    board: &Board,
    board_only: bool,
    include_inner_copper: bool,
    catalogs: &[Catalog],
) -> Result<(Scene, Frame)> {
    if !include_inner_copper && board.vias.values().any(|via| via.span.is_some()) {
        return Err("3D export does not yet support blind or buried vias".into());
    }
    let frame = Frame::new(board)?;
    let half = board_half_m(board);
    let [width, depth] = frame.size().map(|um| metres(f64::from(um)));
    let at = |point| frame.position(point).map(metres);
    let items = geometry::items(board);
    let mut scene = Scene::default();

    let substrate = scene.material("Board substrate", [0.035, 0.19, 0.13, 1.0], 0.0);
    let mut omitted_drills = Vec::new();
    let mut accepted: Vec<(geometry::Copper, [f64; 2])> = Vec::new();
    let bore_path = |bore: &geometry::Copper| capsule(at(bore.a), at(bore.b), metres(bore.radius));

    let inner: Vec<_> = inner_layers(board).collect();
    let layer_boundary = |layer, upper| match layer {
        geometry::CopperLayer::Top => half,
        geometry::CopperLayer::Bottom => -half,
        geometry::CopperLayer::Inner(index) => {
            let (_, center, thickness) = inner[index];
            center
                + if upper {
                    thickness / 2.0
                } else {
                    -thickness / 2.0
                }
        }
    };
    for drill in drills(board, &items) {
        let bore = drill.shape;
        let [low, high] = match bore.layers {
            geometry::LayerSet::Span { from, to } => {
                [layer_boundary(to, false), layer_boundary(from, true)]
            }
            _ => [-half, half],
        };
        let r = metres(bore.radius);
        if r <= 0.0
            || [at(bore.a), at(bore.b)]
                .into_iter()
                .any(|[x, z]| x - r <= 0.0 || z - r <= 0.0 || x + r >= width || z + r >= depth)
            || board
                .profile
                .as_ref()
                .is_some_and(|profile| !geometry::clear_profile(bore.clone(), profile, 0.001))
            || accepted.iter().any(|(previous, [bottom, top])| {
                low <= *top && high >= *bottom && bore.gap(previous) <= 0.0
            })
        {
            omitted_drills.push(drill.id);
            continue;
        }
        accepted.push((bore, [low, high]));
    }
    let mut cutouts: Vec<_> = board
        .profile
        .iter()
        .flat_map(|profile| &profile.cutouts)
        .map(|contour| contour.iter().copied().map(at).collect())
        .collect();
    let mut partial_bores = Vec::new();
    for (bore, [low, high]) in &accepted {
        let boundary = bore_path(bore);
        if *low == -half && *high == half {
            cutouts.push(boundary);
        } else {
            partial_bores.push(ScopedBore {
                boundary,
                low: *low,
                high: *high,
            });
        }
    }
    let board_triangles = volume_with_bores(
        board.profile.as_ref().map_or_else(
            || rectangle([0.0, 0.0], [width, depth]),
            |profile| profile.outer.iter().copied().map(at).collect(),
        ),
        cutouts,
        -half,
        half,
        &partial_bores,
    )?;
    if !partial_bores.is_empty() {
        super::solid::validate_board(&board_triangles)?;
    }
    scene.mesh("Board", substrate, board_triangles);
    scene.accepted_drills = accepted
        .iter()
        .filter(|(_, limits)| *limits == [-half, half])
        .map(|(bore, _)| (at(bore.a), at(bore.b), metres(bore.radius)))
        .collect();
    scene.omitted_drills = omitted_drills;
    if board_only {
        return Ok((scene, frame));
    }
    if !board.assembly_datums.is_empty() {
        let datum_material = scene.material("Assembly datums", [0.95, 0.62, 0.12, 1.0], 0.18);
        let half = board_half_m(board);
        for (name, origin) in &board.assembly_datums {
            let center = frame.position(*origin).map(metres);
            let axis = board
                .assembly_datum_x_axes_deg
                .get(name)
                .copied()
                .unwrap_or(0);
            let x_axis = match axis {
                0 => [1.0, 0.0],
                90 => [0.0, 1.0],
                180 => [-1.0, 0.0],
                270 => [0.0, -1.0],
                _ => unreachable!("saved datum axes are validated"),
            };
            let y_axis = [-x_axis[1], x_axis[0]];
            let origin_mark = rectangle(
                [center[0] - 0.00025, center[1] - 0.00025],
                [center[0] + 0.00025, center[1] + 0.00025],
            );
            scene.mesh(
                &format!("assembly-datum/{name}/origin"),
                datum_material,
                volume(origin_mark, Vec::new(), half + 0.0001, half + 0.0003)?,
            );
            for (axis_name, direction) in [("x-axis", x_axis), ("y-axis", y_axis)] {
                let end = [
                    center[0] + direction[0] * 0.0025,
                    center[1] + direction[1] * 0.0025,
                ];
                let perpendicular = [-direction[1] * 0.00012, direction[0] * 0.00012];
                let mark = vec![
                    [center[0] + perpendicular[0], center[1] + perpendicular[1]],
                    [center[0] - perpendicular[0], center[1] - perpendicular[1]],
                    [end[0] - perpendicular[0], end[1] - perpendicular[1]],
                    [end[0] + perpendicular[0], end[1] + perpendicular[1]],
                ];
                scene.mesh(
                    &format!("assembly-datum/{name}/{axis_name}"),
                    datum_material,
                    volume(mark, Vec::new(), half + 0.0001, half + 0.0003)?,
                );
            }
        }
    }
    let top = scene.material("Top copper", [0.9, 0.48, 0.13, 1.0], 0.42);
    let bottom = scene.material("Bottom copper", [0.15, 0.44, 0.83, 1.0], 0.42);
    let inner_material = (include_inner_copper && !board.inner_copper_layers.is_empty())
        .then(|| scene.material("Inner copper", [0.76, 0.46, 0.18, 1.0], 0.62));
    let mut omitted_copper = Vec::new();
    for item in items {
        if item.has_layer_overrides() {
            use geometry::CopperLayer;
            let holes: Vec<_> = item.bore().iter().map(bore_path).collect();
            let mut emit = |layer, name: &str, material, low, high| -> Result<()> {
                if let Some(copper) = item.copper_on_layer(layer) {
                    let contour = copper.contour().map_or_else(
                        || capsule(at(copper.a), at(copper.b), metres(copper.radius)),
                        |vertices| vertices.into_iter().map(at).collect(),
                    );
                    scene.mesh(
                        &format!("{name}/{}", item.id),
                        material,
                        volume(contour, holes.clone(), low, high)?,
                    );
                }
                Ok(())
            };
            emit(CopperLayer::Top, "top", top, half, half + COPPER)?;
            emit(CopperLayer::Bottom, "bottom", bottom, -half - COPPER, -half)?;
            if let Some(material) = inner_material {
                for (index, (name, center, thickness)) in inner_layers(board).enumerate() {
                    emit(
                        CopperLayer::Inner(index),
                        &format!("inner/{name}"),
                        material,
                        center - thickness / 2.0,
                        center + thickness / 2.0,
                    )?;
                }
            }
            continue;
        }
        let a = at(item.copper.a);
        let b = at(item.copper.b);
        let radius = metres(item.copper.radius);
        if (radius <= 0.0 && item.copper.land.is_none())
            || item
                .slot
                .is_some_and(|slot| !crate::pad_geometry::slot_surrounded(slot, &item.copper))
            || item.drill.is_some_and(|diameter| {
                diameter <= 0
                    || f64::from(diameter) / 2.0 >= -item.copper.signed_distance(item.copper.a)
                    || a != b
            })
        {
            omitted_copper.push(item.id);
            continue;
        }
        let outer = item.copper.contour().map_or_else(
            || capsule(a, b, radius),
            |vertices| vertices.into_iter().map(at).collect(),
        );
        let inner: Vec<_> = item.bore().iter().map(bore_path).collect();
        for (side, material, name, low, high) in [
            (Side::Top, top, "top", half, half + COPPER),
            (Side::Bottom, bottom, "bottom", -half - COPPER, -half),
        ] {
            if item.copper.layers.includes_face(side) {
                scene.mesh(
                    &format!("{name}/{}", item.id),
                    material,
                    volume(outer.clone(), inner.clone(), low, high)?,
                );
            }
        }
        if let Some(material) = inner_material {
            for (index, (name, center, thickness)) in inner_layers(board).enumerate() {
                if item
                    .copper
                    .layers
                    .includes(geometry::CopperLayer::Inner(index))
                {
                    scene.mesh(
                        &format!("inner/{name}/{}", item.id),
                        material,
                        volume(
                            outer.clone(),
                            inner.clone(),
                            center - thickness / 2.0,
                            center + thickness / 2.0,
                        )?,
                    );
                }
            }
        }
    }
    bodies::add(&mut scene, board, &frame, half + COPPER, catalogs)?;
    scene.omitted_copper = omitted_copper;
    Ok((scene, frame))
}

#[cfg(test)]
#[test]
fn stepped_copper_mesh_preserves_the_shared_plated_bore() {
    use crate::pad_geometry::{LayerLand, LayerLandOverride};
    let mut board = Board {
        inner_copper_layers: vec!["wide".into(), "bare".into()],
        ..Default::default()
    };
    for edit in [
        serde_json::json!({"op":"outline","min":[0,0],"max":[25,20]}),
        serde_json::json!({"op":"place","id":"J1","part":"POWER-2","library_revision":1,
                           "at":[10,10],"rotation":0,"side":"top"}),
    ] {
        crate::model::edit(
            &mut board,
            serde_json::from_value(edit).unwrap(),
            crate::parts::get,
        )
        .unwrap();
    }
    let pad = board
        .components
        .get_mut("J1")
        .unwrap()
        .pads
        .get_mut("POS")
        .unwrap();
    let point = pad.a;
    pad.layer_overrides.insert(
        "wide".into(),
        LayerLandOverride::Replace {
            geometry: LayerLand {
                diameter: 2600,
                ..LayerLand::from(&*pad)
            },
        },
    );
    pad.layer_overrides
        .insert("bare".into(), LayerLandOverride::Suppress);

    let (scene, frame) = build(&board, false, true, &[]).unwrap();
    let [x, z] = frame.position(point).map(metres);
    let bounds = |name: &str| {
        let mesh = scene.meshes.iter().find(|mesh| mesh.name == name).unwrap();
        mesh.triangles
            .iter()
            .flatten()
            .fold((f64::INFINITY, 0.0_f64), |(min, max), v| {
                let radius = (f64::from(v[0]) - x).hypot(f64::from(v[2]) - z);
                (min.min(radius), max.max(radius))
            })
    };
    let (front_hole, front_land) = bounds("top/J1.POS");
    let (inner_hole, inner_land) = bounds("inner/wide/J1.POS");
    let (bottom_hole, bottom_land) = bounds("bottom/J1.POS");
    let close = |a: f64, b: f64| assert!((a - b).abs() < 1e-6, "{a} differs from {b}");
    close(front_land, 0.0008);
    close(bottom_land, 0.0008);
    close(inner_land, 0.0013);
    for hole in [front_hole, inner_hole, bottom_hole] {
        close(hole, 0.00045);
    }
    assert!(
        scene
            .meshes
            .iter()
            .all(|mesh| mesh.name != "inner/bare/J1.POS")
    );
    assert_eq!(scene.accepted_drills.len(), 2);
}
