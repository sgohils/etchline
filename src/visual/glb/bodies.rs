use super::{BOARD_HALF, COPPER, Frame, Scene, metres, rectangle, volume};
use crate::model::{Board, Result, Side, placed_point};
use crate::parts;

pub(super) fn add(
    scene: &mut Scene,
    board: &Board,
    frame: &Frame,
) -> Result<(Vec<String>, Vec<String>)> {
    let material = scene.material("Component body", [0.08, 0.085, 0.10, 1.0], 0.0);
    let marker = scene.material("Body orientation", [0.8, 0.78, 0.65, 1.0], 0.0);
    let mut approximate = Vec::new();
    let mut missing = Vec::new();
    for (reference, component) in &board.components {
        let model = board
            .custom
            .get(&component.part)
            .and_then(|versions| versions.get(&component.library_revision))
            .and_then(|footprint| footprint.geometry.body.clone())
            .or_else(|| parts::body(&component.part, component.library_revision));
        let Some(body) = model else {
            missing.push(reference.clone());
            continue;
        };
        let surface = BOARD_HALF + COPPER;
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
        let (side, low, high, marker_low, marker_high) = match component.side {
            Side::Top => (
                "top",
                surface,
                surface + height,
                surface + height,
                surface + height + 0.00001,
            ),
            Side::Bottom => (
                "bottom",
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
        )?;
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
            )?;
        }
        approximate.push(reference.clone());
    }
    Ok((approximate, missing))
}
