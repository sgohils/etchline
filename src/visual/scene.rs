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
    let top = scene.material("Top copper", [0.9, 0.48, 0.13, 1.0], 0.42);
    let bottom = scene.material("Bottom copper", [0.15, 0.44, 0.83, 1.0], 0.42);
    let inner_material = (include_inner_copper && !board.inner_copper_layers.is_empty())
        .then(|| scene.material("Inner copper", [0.76, 0.46, 0.18, 1.0], 0.62));
    let mut omitted_copper = Vec::new();
    for item in items {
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
