use super::{Materials, RenderScene, Settings, ShadedTriangle, Stack, View};
use crate::geometry::{self, Copper};
use crate::model::{Board, Result, Side};
use crate::pour::polygon::{Path, Shape, boolean};
use crate::visual::{
    Frame, drills,
    mesh::{Detail, Plane, Vertex, normal, volume},
    scene::metres,
};
use i_overlay::core::overlay_rule::OverlayRule::{Difference, Intersect, Subject};
use serde_json::{Value, json};

fn path(shape: Copper, detail: Detail) -> Path {
    shape.contour().unwrap_or_else(|| {
        detail
            .capsule(
                shape.a.map(|v| metres(f64::from(v))),
                shape.b.map(|v| metres(f64::from(v))),
                metres(shape.radius),
            )
            .into_iter()
            .map(|p| p.map(|v| (v * 1e6).round() as i32))
            .collect()
    })
}

fn winding(contour: &mut Path, positive: bool) {
    let area = contour
        .iter()
        .zip(contour.iter().cycle().skip(1))
        .map(|(a, b)| i64::from(a[0]) * i64::from(b[1]) - i64::from(b[0]) * i64::from(a[1]))
        .sum::<i64>();
    if (area > 0) != positive {
        contour.reverse();
    }
}

fn planar(shapes: &[Shape], frame: &Frame, y: f64, side: Side) -> Result<Vec<ShadedTriangle>> {
    let mut triangles = Vec::new();
    for shape in shapes {
        let mut flat = Vec::new();
        let mut holes = Vec::new();
        for contour in shape {
            if !flat.is_empty() {
                holes.push(flat.len() / 2);
            }
            flat.extend(
                contour
                    .iter()
                    .copied()
                    .flat_map(|point| frame.position(point).map(metres)),
            );
        }
        for indices in earcutr::earcut(&flat, &holes, 2)?.as_chunks::<3>().0 {
            let mut points =
                indices.map(|i| [flat[i * 2] as f32, y as f32, flat[i * 2 + 1] as f32]);
            if let Some(n) = normal(points) {
                if (n[1] > 0.0) != (side == Side::Top) {
                    points.swap(1, 2);
                }
                triangles.push(points.into());
            }
        }
    }
    Ok(triangles)
}

pub(super) fn add(
    scene: &mut RenderScene,
    board: &Board,
    frame: &Frame,
    stack: Stack,
    settings: &Settings,
    materials: &Materials,
) -> Result<Value> {
    let detail = settings.preset;
    let items = geometry::items(board);
    let bounds = frame.outline;
    let [left, near] = bounds.min;
    let [right, far] = bounds.max;
    let mut outer = board.profile.as_ref().map_or_else(
        || vec![bounds.min, [right, near], bounds.max, [left, far]],
        |profile| profile.outer.clone(),
    );
    winding(&mut outer, true);
    let mut cutouts = board
        .profile
        .as_ref()
        .map_or_else(Vec::new, |profile| profile.cutouts.clone());
    let mut accepted = Vec::new();
    let mut omitted = Vec::new();
    for drill in drills(board, &items) {
        let shape = drill.shape;
        if shape.radius <= 0.0
            || ![shape.a, shape.b].into_iter().all(|p| {
                (0..2).all(|i| {
                    f64::from(p[i] - bounds.min[i]).min(f64::from(bounds.max[i] - p[i]))
                        > shape.radius
                })
            })
            || board
                .profile
                .as_ref()
                .is_some_and(|profile| !geometry::clear_profile(shape.clone(), profile, 0.001))
            || accepted
                .iter()
                .any(|(_, previous, _)| shape.gap(previous) <= 0.0)
        {
            omitted.push(drill.id);
        } else {
            cutouts.push(path(shape.clone(), detail));
            accepted.push((drill.id, shape, drill.plated));
        }
    }
    for hole in &mut cutouts {
        winding(hole, false);
    }
    let at = |p| frame.position(p).map(metres);
    let base = volume(
        outer.iter().copied().map(at).collect(),
        cutouts
            .iter()
            .map(|points| points.iter().copied().map(at).collect())
            .collect(),
        -stack.half,
        stack.half,
    )?;
    let mut base = base.into_iter();
    let drill_faces: usize = cutouts
        .iter()
        .rev()
        .take(accepted.len())
        .map(|p| p.len() * 2)
        .sum();
    let structural = base.len() - drill_faces;
    let mut laminate = base
        .by_ref()
        .take(structural)
        .map(Into::into)
        .collect::<Vec<_>>();
    let mut plated = Vec::new();
    for ((_, shape, is_plated), contour) in accepted
        .iter()
        .zip(&cutouts[cutouts.len() - accepted.len()..])
    {
        let [a, b] = [at(shape.a), at(shape.b)];
        let axis: Plane = std::array::from_fn(|i| b[i] - a[i]);
        let length = axis[0].powi(2) + axis[1].powi(2);
        let normal_at = |[x, _, z]: Vertex| {
            let p = [f64::from(x), f64::from(z)];
            let t = if length == 0.0 {
                0.0
            } else {
                ((0..2).map(|i| (p[i] - a[i]) * axis[i]).sum::<f64>() / length).clamp(0.0, 1.0)
            };
            let [dx, dz]: Plane = std::array::from_fn(|i| a[i] + t * axis[i] - p[i]);
            let size = dx.hypot(dz);
            [(dx / size) as f32, 0.0, (dz / size) as f32]
        };
        let destination = if *is_plated && !matches!(settings.view, View::Substrate) {
            &mut plated
        } else {
            &mut laminate
        };
        destination.extend(
            base.by_ref()
                .take(contour.len() * 2)
                .map(|points| ShadedTriangle {
                    points,
                    normals: Some(points.map(normal_at)),
                }),
        );
    }
    scene.mesh(
        "Board",
        vec![(materials.laminate, laminate), (materials.exposed, plated)],
    )?;
    let mut results = json!({"omitted_drills":omitted,"plated_barrels":accepted.iter().filter(|(_,_,plated)| *plated).count()});
    if matches!(settings.view, View::Substrate) {
        return Ok(results);
    }

    let substrate = [vec![outer], cutouts].concat();
    let fills = crate::pour::FillSnapshot::evaluate(board, &items);
    results["omitted_copper_pour"] = json!(fills.primary().and_then(|fill| fill.failure));
    // With only default pad lands, the copper is wholly inside the mask
    // apertures. Skip the three redundant clipping operations on this case.
    let only_exposed_lands = board.tracks.is_empty()
        && board.vias.is_empty()
        && board.pour.is_none()
        && board.pours.is_empty()
        && !crate::apertures::has_mask_settings(board);
    let copper_view = matches!(settings.view, View::Copper);
    let artwork = crate::silk::artwork(board);
    for (side, label, sign, inspection) in [
        (Side::Top, "top", 1.0, materials.top),
        (Side::Bottom, "bottom", -1.0, materials.bottom),
    ] {
        let mut copper = items
            .iter()
            .filter(|item| item.copper.layers.includes_face(side))
            .filter(|item| item.copper.radius > 0.0 || item.copper.land.is_some())
            .map(|item| path(item.copper.clone(), detail))
            .collect::<Vec<_>>();
        for contour in &mut copper {
            winding(contour, true);
        }
        let pour = fills
            .on_layer(side)
            .into_iter()
            .flat_map(|fill| &fill.regions)
            .flat_map(|region| &region.contours_um);
        let copper = boolean(copper.iter().chain(pour), &substrate, Intersect);
        let copper_y = sign * stack.surface();
        if copper_view {
            scene.mesh(
                &format!("{label}/copper"),
                vec![(inspection, planar(&copper, frame, copper_y, side)?)],
            )?;
            continue;
        }
        let openings = crate::apertures::mask(board, side)
            .map(|opening| {
                let mut contour = path(opening.shape.clone(), detail);
                winding(&mut contour, true);
                contour
            })
            .collect::<Vec<_>>();
        let base_mask = boolean(&substrate, &openings, Difference);
        let (uncoated, raised_mask, plain_mask) = if only_exposed_lands {
            (copper, Vec::new(), None)
        } else {
            let uncoated = boolean(copper.iter().flatten(), &openings, Intersect);
            let raised = boolean(
                copper.iter().flatten(),
                base_mask.iter().flatten(),
                Intersect,
            );
            let plain = boolean(
                base_mask.iter().flatten(),
                copper.iter().flatten(),
                Difference,
            );
            (uncoated, raised, Some(plain))
        };
        let base_y = sign * (stack.half + 0.000018);
        let raised_y = base_y + sign * stack.copper * 0.40;
        scene.mesh(
            &format!("{label}/surface"),
            vec![
                (materials.exposed, planar(&uncoated, frame, copper_y, side)?),
                (
                    materials.mask,
                    planar(
                        plain_mask.as_deref().unwrap_or(&base_mask),
                        frame,
                        base_y,
                        side,
                    )?,
                ),
                (
                    materials.mask_over_copper,
                    planar(&raised_mask, frame, raised_y, side)?,
                ),
            ],
        )?;
        let silk_y = sign * (copper_y.abs().max(raised_y.abs()) + 0.000008);
        for marking in &artwork {
            let strokes = marking
                .lines
                .iter()
                .filter(|line| line.side == side && line.width > 0)
                .map(|line| {
                    let mut contour = path(
                        Copper {
                            a: line.a,
                            b: line.b,
                            radius: f64::from(line.width) / 2.0,
                            land: None,
                            layers: crate::geometry::LayerSet::on_face(side),
                        },
                        detail,
                    );
                    winding(&mut contour, true);
                    contour
                })
                .collect::<Vec<_>>();
            if !strokes.is_empty() {
                let merged = boolean(&strokes, [], Subject);
                let ink = boolean(
                    merged.iter().flatten(),
                    base_mask.iter().flatten(),
                    Intersect,
                );
                scene.mesh(
                    &format!("{label}/silk/{}", marking.id),
                    vec![(materials.legend, planar(&ink, frame, silk_y, side)?)],
                )?;
            }
        }
    }
    Ok(results)
}
