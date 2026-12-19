use super::{Frame, Scene, metres, rectangle, volume};
use crate::library::Catalog;
use crate::model::{Board, Component, Result, Side, placed_point};
use crate::parts;

pub(super) fn add(
    scene: &mut Scene,
    board: &Board,
    frame: &Frame,
    surface: f64,
    catalogs: &[Catalog],
) -> Result<()> {
    let material = scene.material("Component body", [0.08, 0.085, 0.10, 1.0], 0.0);
    let marker = scene.material("Body orientation", [0.8, 0.78, 0.65, 1.0], 0.0);
    for (reference, component) in &board.components {
        let side = match component.side {
            Side::Top => "top",
            Side::Bottom => "bottom",
        };
        let saved = board.library_part(&component.part, component.library_revision);
        if let Some(part) = saved.filter(|part| part.model.is_some()) {
            let mesh = catalogs.iter().find_map(|catalog| {
                (catalog.get(&part.key) == Some(part))
                    .then(|| catalog.model(part))
                    .flatten()
            });
            if let Some(mesh) = mesh {
                let triangles = mesh
                    .into_iter()
                    .map(|[a, b, c]| {
                        [a, c, b].map(|vertex| model_vertex(vertex, component, frame, surface))
                    })
                    .collect();
                scene.mesh(&format!("{side}/body/{reference}"), material, triangles);
                scene.exact.push(reference.clone());
                continue;
            }
            scene.missing.push(reference.clone());
        }
        let model = board
            .local_footprint(&component.part, component.library_revision)
            .and_then(|footprint| footprint.geometry.body.clone())
            .or_else(|| parts::body(&component.part, component.library_revision));
        let Some(body) = model else {
            if saved.is_none_or(|part| part.model.is_none()) {
                scene.missing.push(reference.clone());
            }
            continue;
        };
        let height = metres(f64::from(body.height));
        let [x, z] = body.profile.min.map(f64::from);
        let [right, far] = body.profile.max.map(f64::from);
        let transform = |points: Vec<[f64; 2]>| {
            points
                .into_iter()
                .map(|[x, z]| {
                    frame
                        .position(placed_point(
                            [x as i32, z as i32],
                            component.at,
                            component.rotation,
                            component.side,
                        ))
                        .map(metres)
                })
                .collect()
        };
        let (low, high, marker_low, marker_high) = match component.side {
            Side::Top => (
                surface,
                surface + height,
                surface + height,
                surface + height + 0.00001,
            ),
            Side::Bottom => (
                -surface - height,
                -surface,
                -surface - height - 0.00001,
                -surface - height,
            ),
        };
        scene.mesh(
            &format!("{side}/body/{reference}"),
            material,
            volume(
                transform(rectangle([x, z], [right, far])),
                Vec::new(),
                low,
                high,
            )?,
        );
        let mark = ((right - x).min(far - z) / 5.0).floor();
        if mark > 0.0 {
            scene.mesh(
                &format!("{side}/orientation/{reference}"),
                marker,
                volume(
                    transform(rectangle(
                        [x + mark, z + mark],
                        [x + 2.0 * mark, z + 2.0 * mark],
                    )),
                    Vec::new(),
                    marker_low,
                    marker_high,
                )?,
            );
        }
        scene.approximate.push(reference.clone());
    }
    Ok(())
}

fn model_vertex(
    [x, y, height]: [i32; 3],
    component: &Component,
    frame: &Frame,
    surface: f64,
) -> [f32; 3] {
    let [x, z] = frame
        .position(placed_point(
            [x, y],
            component.at,
            component.rotation,
            component.side,
        ))
        .map(metres);
    let above = surface + metres(f64::from(height));
    let y = if component.side == Side::Top {
        above
    } else {
        -above
    };
    [x as f32, y as f32, z as f32]
}
