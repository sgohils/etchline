mod bodies;
mod container;
mod mesh;

use self::container::Scene;
use self::mesh::{Plane, capsule, rectangle, volume};
use super::{Frame, drills, publish};
use crate::geometry;
use crate::model::{Board, Result, Side};
use serde_json::json;
use std::path::Path;

const BOARD_HALF: f64 = 0.0008;
const COPPER: f64 = 0.000035;

fn metres(um: f64) -> f64 {
    um / 1_000_000.0
}

pub(crate) fn save(board: &Board, revision: u64, path: &Path, report: &Path) -> Result<()> {
    let frame = Frame::new(board)?;
    let [width, depth] = frame.size().map(|um| metres(f64::from(um)));
    let at = |point| frame.position(point).map(metres);
    let items = geometry::items(board);
    let mut scene = Scene::default();
    let substrate = scene.material("Board substrate", [0.035, 0.19, 0.13, 1.0], 0.0);
    let top = scene.material("Top copper", [0.9, 0.48, 0.13, 1.0], 0.42);
    let bottom = scene.material("Bottom copper", [0.15, 0.44, 0.83, 1.0], 0.42);
    let mut omitted_drills = Vec::new();
    let mut accepted: Vec<(Plane, f64)> = Vec::new();
    let mut openings = Vec::new();
    for drill in drills(board, &items) {
        let center = at(drill.at);
        let r = metres(f64::from(drill.diameter) / 2.0);
        let [x, z] = center;
        if r <= 0.0
            || x - r <= 0.0
            || z - r <= 0.0
            || x + r >= width
            || z + r >= depth
            || accepted
                .iter()
                .any(|([ax, az], ar)| (x - ax).hypot(z - az) <= r + ar)
        {
            omitted_drills.push(drill.id);
            continue;
        }
        accepted.push((center, r));
        openings.push(capsule(center, center, r));
    }
    scene.mesh(
        "Board",
        substrate,
        volume(
            rectangle([0.0, 0.0], [width, depth]),
            openings,
            -BOARD_HALF,
            BOARD_HALF,
        )?,
    )?;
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
                )?;
            }
        }
    }
    let (approximate, missing) = bodies::add(&mut scene, board, &frame)?;
    let report_json = json!({
        "revision":revision,
        "frame":{
            "unit":"m","x":"native +X","y":"toward top","z":"native +Y",
            "origin_native_um":[frame.outline.min[0],frame.outline.min[1]],
            "y_zero":"board midplane"
        },
        "thickness_m":{"board":2.0*BOARD_HALF,"copper":COPPER},
        "approximations":["1.6 mm board and 35 um copper thickness are nominal",
            "circular copper and bores are tessellated; drill plating, mask, and legend are omitted",
            "component envelopes and orientation marks are schematic"],
        "approximate_component_bodies":approximate,
        "missing_component_models":missing,
        "omitted_board_drills":omitted_drills,
        "omitted_copper":omitted_copper
    });
    let bytes = scene.encode()?;
    publish(path, &bytes)?;
    publish(report, &serde_json::to_vec_pretty(&report_json)?)
}
