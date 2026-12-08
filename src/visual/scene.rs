use super::mesh::{Plane, Triangle, capsule, rectangle, volume};
use super::{Frame, drills};
use crate::geometry;
use crate::library::Catalog;
use crate::model::{Board, Result, Side};

pub(super) const BOARD_HALF: f64 = 0.0008;
pub(super) const COPPER: f64 = 0.000035;

pub(super) fn metres(um: f64) -> f64 {
    um / 1_000_000.0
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
    pub accepted_drills: Vec<(Plane, f64)>,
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
    catalogs: &[Catalog],
) -> Result<(Scene, Frame)> {
    let frame = Frame::new(board)?;
    let [width, depth] = frame.size().map(|um| metres(f64::from(um)));
    let at = |point| frame.position(point).map(metres);
    let items = geometry::items(board);
    let mut scene = Scene::default();

    let substrate = scene.material("Board substrate", [0.035, 0.19, 0.13, 1.0], 0.0);
    let mut omitted_drills = Vec::new();
    let mut accepted: Vec<(Plane, f64)> = Vec::new();

    for drill in drills(board, &items) {
        let center = at(drill.at);
        let r = metres(f64::from(drill.diameter) / 2.0);
        let [x, z] = center;
        if r <= 0.0
            || x - r <= 0.0
            || z - r <= 0.0
            || x + r >= width
            || z + r >= depth
            || board.profile.as_ref().is_some_and(|profile| {
                !geometry::clear_profile(
                    geometry::Copper {
                        a: drill.at,
                        b: drill.at,
                        radius: f64::from(drill.diameter) / 2.0,
                        side: None,
                    },
                    profile,
                    0.001,
                )
            })
            || accepted
                .iter()
                .any(|([ax, az], ar)| (x - ax).hypot(z - az) <= r + ar)
        {
            omitted_drills.push(drill.id);
            continue;
        }
        accepted.push((center, r));
    }
    let mut cutouts: Vec<_> = board
        .profile
        .iter()
        .flat_map(|profile| &profile.cutouts)
        .map(|contour| contour.iter().copied().map(at).collect())
        .collect();
    cutouts.extend(
        accepted
            .iter()
            .map(|&(center, r)| capsule(center, center, r)),
    );
    scene.mesh(
        "Board",
        substrate,
        volume(
            board.profile.as_ref().map_or_else(
                || rectangle([0.0, 0.0], [width, depth]),
                |profile| profile.outer.iter().copied().map(at).collect(),
            ),
            cutouts,
            -BOARD_HALF,
            BOARD_HALF,
        )?,
    );
    scene.accepted_drills = accepted;
    scene.omitted_drills = omitted_drills;
    if board_only {
        return Ok((scene, frame));
    }
    let top = scene.material("Top copper", [0.9, 0.48, 0.13, 1.0], 0.42);
    let bottom = scene.material("Bottom copper", [0.15, 0.44, 0.83, 1.0], 0.42);
    let mut omitted_copper = Vec::new();
    for item in items {
        let a = at(item.copper.a);
        let b = at(item.copper.b);
        let radius = metres(item.copper.radius);
        if radius <= 0.0
            || item.drill.is_some_and(|diameter| {
                diameter <= 0 || metres(f64::from(diameter) / 2.0) >= radius || a != b
            })
        {
            omitted_copper.push(item.id);
            continue;
        }
        let outer = capsule(a, b, radius);
        let inner: Vec<_> = item
            .drill
            .into_iter()
            .map(|diameter| capsule(a, a, metres(f64::from(diameter) / 2.0)))
            .collect();
        for (side, material, name, low, high) in [
            (Side::Top, top, "top", BOARD_HALF, BOARD_HALF + COPPER),
            (
                Side::Bottom,
                bottom,
                "bottom",
                -BOARD_HALF - COPPER,
                -BOARD_HALF,
            ),
        ] {
            if item
                .copper
                .side
                .is_none_or(|copper_side| copper_side == side)
            {
                scene.mesh(
                    &format!("{name}/{}", item.id),
                    material,
                    volume(outer.clone(), inner.clone(), low, high)?,
                );
            }
        }
    }
    bodies::add(&mut scene, board, &frame, catalogs)?;
    scene.omitted_copper = omitted_copper;
    Ok((scene, frame))
}
