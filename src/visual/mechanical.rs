use crate::library::Catalog;
use crate::model::{Board, Result, Side};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub(super) struct Bounds {
    pub min_um: [f64; 3],
    pub max_um: [f64; 3],
}

impl Bounds {
    fn at(point: [f64; 3]) -> Self {
        Self {
            min_um: point,
            max_um: point,
        }
    }

    fn include(&mut self, point: [f64; 3]) {
        for (axis, value) in point.into_iter().enumerate() {
            self.min_um[axis] = self.min_um[axis].min(value);
            self.max_um[axis] = self.max_um[axis].max(value);
        }
    }
}

#[derive(Serialize)]
pub(super) struct ComponentEnvelope {
    pub side: Side,
    pub geometry: &'static str,
    pub bounds: Option<Bounds>,
    pub height_above_face_um: Option<f64>,
}

type Triangle = [[f64; 3]; 3];

#[derive(Debug)]
struct BodyTriangle {
    points: Triangle,
    bounds: Bounds,
}

#[derive(Default)]
struct Assembly {
    components: BTreeMap<String, ComponentEnvelope>,
    triangles: BTreeMap<String, Vec<BodyTriangle>>,
}

fn assembly(board: &Board, catalogs: &[Catalog]) -> Result<Assembly> {
    if board.components.is_empty() {
        return Ok(Assembly::default());
    }
    let (scene, frame) = super::scene::build(board, false, true, catalogs)?;
    let mut bounds = BTreeMap::<_, Bounds>::new();
    let mut triangles = BTreeMap::<String, Vec<BodyTriangle>>::new();
    let origin = frame.outline.min;
    for mesh in scene.meshes {
        let Some((_, part)) = mesh.name.split_once("/body/") else {
            continue;
        };
        let reference = part.split('/').next().expect("body reference");
        let entries = triangles.entry(reference.to_owned()).or_default();
        for triangle in mesh.triangles {
            let points = triangle.map(|[x, height, y]| {
                [
                    f64::from(x) * 1e6 + f64::from(origin[0]),
                    f64::from(y) * 1e6 + f64::from(origin[1]),
                    f64::from(height) * 1e6,
                ]
                .map(|value| (value * 1000.0).round() / 1000.0)
            });
            let mut local = Bounds::at(points[0]);
            for point in points {
                local.include(point);
                bounds
                    .entry(reference.to_owned())
                    .or_insert_with(|| Bounds::at(point))
                    .include(point);
            }
            entries.push(BodyTriangle {
                points,
                bounds: local,
            });
        }
    }
    let half = f64::from(board.thickness_um()) / 2.0;
    let components = board
        .components
        .iter()
        .map(|(reference, component)| {
            let bounds = bounds.remove(reference);
            let height_above_face_um = bounds.map(|bounds| match component.side {
                Side::Top => (bounds.max_um[2] - half).max(0.0),
                Side::Bottom => (-bounds.min_um[2] - half).max(0.0),
            });
            let geometry = if scene.exact.contains(reference) {
                "exact_model"
            } else if bounds.is_some() {
                "nominal_envelope"
            } else {
                "unavailable"
            };
            (
                reference.clone(),
                ComponentEnvelope {
                    side: component.side,
                    geometry,
                    bounds,
                    height_above_face_um,
                },
            )
        })
        .collect();
    Ok(Assembly {
        components,
        triangles,
    })
}

fn height_issues(board: &Board, components: &BTreeMap<String, ComponentEnvelope>) -> Vec<Value> {
    let mut issues = Vec::new();
    for (name, region) in &board.mechanical.height_regions {
        for (reference, component) in components {
            if component.side != region.side {
                continue;
            }
            let Some(bounds) = component.bounds else {
                continue;
            };
            let height = component.height_above_face_um.expect("bounded height");
            if (0..2).all(|axis| {
                bounds.min_um[axis] < f64::from(region.bounds.max[axis])
                    && bounds.max_um[axis] > f64::from(region.bounds.min[axis])
            }) && height > f64::from(region.max_height_um)
            {
                issues.push(json!({"id":format!("height_region/{name}/{reference}"),
                    "code":"height_region_exceeded","region":name,"reference":reference,
                    "side":component.side,"height_um":height,"allowed_um":region.max_height_um,
                    "excess_um":height-f64::from(region.max_height_um)}));
            }
        }
    }
    issues
}

fn overlaps(a: Bounds, b: Bounds) -> bool {
    (0..3).all(|axis| a.min_um[axis] < b.max_um[axis] && a.max_um[axis] > b.min_um[axis])
}

fn body_candidates(components: &BTreeMap<String, ComponentEnvelope>) -> Result<Vec<(&str, &str)>> {
    let mut bounded: Vec<_> = components
        .iter()
        .filter_map(|(reference, component)| Some((reference.as_str(), component.bounds?)))
        .collect();
    bounded.sort_by(|a, b| {
        a.1.min_um[0]
            .total_cmp(&b.1.min_um[0])
            .then_with(|| a.0.cmp(b.0))
    });
    let mut pairs = Vec::new();
    for (index, &(a, first)) in bounded.iter().enumerate() {
        for &(b, second) in &bounded[index + 1..] {
            if second.min_um[0] >= first.max_um[0] {
                break;
            }
            if overlaps(first, second) {
                if pairs.len() >= 4096 {
                    return Err(
                        "mechanical review exceeds 4,096 overlapping body candidates".into(),
                    );
                }
                pairs.push((a.min(b), a.max(b)));
            }
        }
    }
    pairs.sort_unstable();
    Ok(pairs)
}

fn subtract(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| a[axis] - b[axis])
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| {
        let j = (axis + 1) % 3;
        let k = (axis + 2) % 3;
        a[j] * b[k] - a[k] * b[j]
    })
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}

fn triangles_intersect(a: Triangle, b: Triangle) -> bool {
    let edges = |[a, b, c]: Triangle| [subtract(b, a), subtract(c, b), subtract(a, c)];
    let a_edges = edges(a);
    let b_edges = edges(b);
    let normals = [cross(a_edges[0], a_edges[1]), cross(b_edges[0], b_edges[1])];
    let separates = |axis| {
        let length = dot(axis, axis).sqrt();
        if length < 1e-12 {
            return false;
        }
        let range = |triangle: Triangle| {
            let projections = triangle.map(|point| dot(subtract(point, a[0]), axis) / length);
            [
                projections.into_iter().fold(f64::INFINITY, f64::min),
                projections.into_iter().fold(f64::NEG_INFINITY, f64::max),
            ]
        };
        let [a_min, a_max] = range(a);
        let [b_min, b_max] = range(b);
        a_max + 1e-6 < b_min || b_max + 1e-6 < a_min
    };
    !normals.into_iter().any(separates)
        && !a_edges.into_iter().any(|first| {
            b_edges
                .into_iter()
                .any(|second| separates(cross(first, second)))
        })
        && !a_edges
            .into_iter()
            .any(|edge| separates(cross(normals[0], edge)))
        && !b_edges
            .into_iter()
            .any(|edge| separates(cross(normals[1], edge)))
}

fn surfaces_intersect(a: &[BodyTriangle], b: &[BodyTriangle], budget: &mut usize) -> Result<bool> {
    for first in a {
        for second in b {
            *budget = budget
                .checked_sub(1)
                .ok_or("mechanical review exceeds the triangle comparison budget")?;
            if (0..3).all(|axis| {
                first.bounds.min_um[axis] <= second.bounds.max_um[axis]
                    && first.bounds.max_um[axis] >= second.bounds.min_um[axis]
            }) && triangles_intersect(first.points, second.points)
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn inside_shell(point: [f64; 3], triangles: &[BodyTriangle]) -> bool {
    if triangles.len() < 4 {
        return false;
    }
    let sum: f64 = triangles
        .iter()
        .map(|triangle| {
            let [a, b, c] = triangle.points.map(|vertex| subtract(vertex, point));
            let [la, lb, lc] = [a, b, c].map(|v| dot(v, v).sqrt());
            let determinant = dot(a, cross(b, c));
            let divisor = la * lb * lc + dot(a, b) * lc + dot(b, c) * la + dot(c, a) * lb;
            2.0 * determinant.atan2(divisor)
        })
        .sum();
    (sum.abs() - 4.0 * std::f64::consts::PI).abs() < 1e-6
}

fn body_issues(assembly: &Assembly, candidates: &[(&str, &str)]) -> Result<Vec<Value>> {
    let mut issues = Vec::new();
    let mut budget = 2_000_000;
    for &(a, b) in candidates {
        let first = &assembly.triangles[a];
        let second = &assembly.triangles[b];
        if surfaces_intersect(first, second, &mut budget)? {
            issues.push(json!({"id":format!("body_intersection/{a}/{b}"),
                "code":"body_intersection","components":[a,b],"mode":"surface"}));
        } else if inside_shell(first[0].points[0], second)
            || inside_shell(second[0].points[0], first)
        {
            issues.push(json!({"id":format!("body_intersection/{a}/{b}"),
                "code":"body_intersection","components":[a,b],"mode":"containment"}));
        }
    }
    Ok(issues)
}

fn clip_polygon(contour: &[[f64; 3]], axis: usize, limit: f64, keep_above: bool) -> Vec<[f64; 3]> {
    let distance = |p: [f64; 3]| {
        let offset = p[axis] - limit;
        if keep_above { offset } else { -offset }
    };
    let mut clipped = Vec::new();
    for (&a, &b) in contour.iter().zip(contour.iter().cycle().skip(1)) {
        let first = distance(a);
        let second = distance(b);
        if first >= 0.0 {
            clipped.push(a);
        }
        if (first < 0.0) != (second < 0.0) {
            let fraction = first / (first - second);
            clipped.push(std::array::from_fn(|axis| {
                a[axis] + fraction * (b[axis] - a[axis])
            }));
        }
    }
    clipped
}

fn substrate_issues(board: &Board, assembly: &Assembly) -> Vec<Value> {
    let half = f64::from(board.thickness_um()) * 0.5;
    let Some(outline) = board.outline else {
        return Vec::new();
    };
    let mut bores = BTreeMap::<_, Vec<_>>::new();
    let items = crate::geometry::items(board);
    for item in &items {
        if let Some((reference, _)) = item.id.split_once('.')
            && let Some(bore) = item.bore()
        {
            bores.entry(reference).or_default().push(bore);
        }
    }
    let contains = |point: [i32; 2]| {
        board.profile.as_ref().map_or_else(
            || (0..2).all(|axis| (outline.min[axis]..=outline.max[axis]).contains(&point[axis])),
            |profile| profile.contains(point),
        )
    };
    let mut issues = Vec::new();
    for (reference, body) in &assembly.triangles {
        let mut housing = false;
        let mut lead = false;
        for triangle in body {
            if triangle.bounds.min_um[2] >= half || triangle.bounds.max_um[2] <= -half {
                continue;
            }
            let slab = clip_polygon(
                &clip_polygon(&triangle.points, 2, -half, true),
                2,
                half,
                false,
            );
            if slab.len() < 3 {
                continue;
            }
            let projected: Vec<_> = slab
                .iter()
                .map(|&[x, y, _]| [x.round() as i32, y.round() as i32])
                .collect();
            let center = std::array::from_fn(|axis| {
                (slab.iter().map(|point| point[axis]).sum::<f64>() / slab.len() as f64).round()
                    as i32
            });
            if !projected.iter().copied().any(contains) && !contains(center) {
                continue;
            }
            if bores.get(reference.as_str()).is_some_and(|bores| {
                bores
                    .iter()
                    .any(|bore| projected.iter().all(|&at| bore.signed_distance(at) <= 0.0))
            }) {
                lead = true;
            } else {
                housing = true;
                break;
            }
        }
        if housing {
            issues.push(json!({"id":format!("substrate_intrusion/{reference}"),
                "code":"substrate_intrusion","reference":reference,"classification":"body"}));
        } else if lead {
            issues.push(json!({"id":format!("substrate_lead/{reference}"),
                "code":"substrate_lead","reference":reference,"classification":"plated_pad_bore"}));
        }
    }
    issues
}

fn mating_bounds(board: &Board) -> BTreeMap<&str, Bounds> {
    board
        .mechanical
        .mating_clearances
        .iter()
        .filter_map(|(id, clearance)| {
            let component = board.components.get(&clearance.component)?;
            let transform = crate::model::ComponentTransform::from_component(component);
            let face = if component.side == Side::Top {
                1.0
            } else {
                -1.0
            };
            let half = f64::from(board.thickness_um()) * 0.5;
            let points = (0..8).map(|index| {
                let local: [i32; 3] = std::array::from_fn(|axis| {
                    if index & (1 << axis) == 0 {
                        clearance.min_um[axis]
                    } else {
                        clearance.max_um[axis]
                    }
                });
                let [x, y] = transform.point([local[0], local[1]]);
                [
                    f64::from(x),
                    f64::from(y),
                    face * (half + f64::from(local[2])),
                ]
            });
            let mut points = points.peekable();
            let mut bounds = Bounds::at(*points.peek()?);
            for point in points {
                bounds.include(point);
            }
            Some((id.as_str(), bounds))
        })
        .collect()
}

fn blocked_mating_volumes(
    board: &Board,
    assembly: &Assembly,
    envelopes: &BTreeMap<&str, Bounds>,
) -> Vec<Value> {
    let mut issues = Vec::new();
    let half = f64::from(board.thickness_um()) * 0.5;
    for (name, volume) in &board.mechanical.mating_clearances {
        let Some(owner) = board.components.get(&volume.component) else {
            continue;
        };
        let Some(&world) = envelopes.get(name.as_str()) else {
            continue;
        };
        let face = if owner.side == Side::Top { 1.0 } else { -1.0 };
        let world_center =
            std::array::from_fn(|axis| (world.min_um[axis] + world.max_um[axis]) * 0.5);
        let local = |[x, y, z]: [f64; 3]| {
            let [x, y] = crate::pad_geometry::rotated(
                [x - f64::from(owner.at[0]), y - f64::from(owner.at[1])],
                -owner.pose_rotation_mdeg(),
            );
            [face * x, y, face * z - half]
        };
        for (reference, body) in &assembly.triangles {
            if reference == &volume.component
                || !assembly.components[reference]
                    .bounds
                    .is_some_and(|bounds| overlaps(world, bounds))
            {
                continue;
            }
            let intersects = body.iter().any(|triangle| {
                let mut contour = Vec::from(triangle.points.map(local));
                for axis in 0..3 {
                    contour = clip_polygon(&contour, axis, f64::from(volume.min_um[axis]), true);
                    contour = clip_polygon(&contour, axis, f64::from(volume.max_um[axis]), false);
                    if contour.is_empty() {
                        return false;
                    }
                }
                true
            }) || inside_shell(world_center, body);
            if intersects {
                issues.push(json!({"id":format!("mating_clearance/{name}/{reference}"),
                    "code":"mating_clearance_blocked","clearance":name,"components":[volume.component,reference]}));
            }
        }
    }
    issues
}

fn insertion_approach_issues(
    board: &Board,
    assembly: &Assembly,
    envelopes: &BTreeMap<&str, Bounds>,
) -> Vec<Value> {
    let mut issues = Vec::new();
    for (path, approach) in &board.mechanical.mating_approaches {
        let Some(volume) = board.mechanical.mating_clearances.get(&approach.clearance) else {
            continue;
        };
        let Some(owner) = board.components.get(&volume.component) else {
            continue;
        };
        let Some(&base) = envelopes.get(approach.clearance.as_str()) else {
            continue;
        };
        let face = if owner.side == Side::Top { 1.0 } else { -1.0 };
        for (step, offset) in approach.offsets_um.iter().enumerate() {
            let [dx, dy] = crate::model::ComponentTransform::from_component(owner)
                .vector([offset[0], offset[1]]);
            let shift = [f64::from(dx), f64::from(dy), face * f64::from(offset[2])];
            let world = Bounds {
                min_um: std::array::from_fn(|axis| base.min_um[axis] + shift[axis]),
                max_um: std::array::from_fn(|axis| base.max_um[axis] + shift[axis]),
            };
            let local = |[x, y, z]: [f64; 3]| {
                let [x, y] = crate::pad_geometry::rotated(
                    [x - f64::from(owner.at[0]), y - f64::from(owner.at[1])],
                    -owner.pose_rotation_mdeg(),
                );
                [
                    face * x - f64::from(offset[0]),
                    y - f64::from(offset[1]),
                    face * z - f64::from(offset[2]) - f64::from(board.thickness_um()) * 0.5,
                ]
            };
            let mut blockers = Vec::new();
            for (reference, body) in &assembly.triangles {
                if reference == &volume.component
                    || !assembly.components[reference]
                        .bounds
                        .is_some_and(|bounds| overlaps(world, bounds))
                {
                    continue;
                }
                let intersects = body.iter().any(|triangle| {
                    let mut contour = Vec::from(triangle.points.map(local));
                    for axis in 0..3 {
                        contour =
                            clip_polygon(&contour, axis, f64::from(volume.min_um[axis]), true);
                        contour =
                            clip_polygon(&contour, axis, f64::from(volume.max_um[axis]), false);
                        if contour.is_empty() {
                            return false;
                        }
                    }
                    true
                });
                if intersects {
                    blockers.push(reference.clone());
                }
            }
            if !blockers.is_empty() {
                issues.push(json!({"id":format!("mating_approach/{path}"),"code":"mating_approach_blocked",
                    "approach":path,"clearance":approach.clearance,"step":step,"offset_um":offset,"components":[volume.component],"blockers":blockers}));
                break;
            }
        }
    }
    issues
}

fn assembly_dimensions(
    board: &Board,
    components: &BTreeMap<String, ComponentEnvelope>,
) -> Option<Value> {
    let outline = board.outline?;
    let half = f64::from(board.thickness_um()) / 2.0;
    let mut bounds = Bounds {
        min_um: [f64::from(outline.min[0]), f64::from(outline.min[1]), -half],
        max_um: [f64::from(outline.max[0]), f64::from(outline.max[1]), half],
    };
    for component in components.values() {
        if let Some(body) = component.bounds {
            bounds.include(body.min_um);
            bounds.include(body.max_um);
        }
    }
    let dimensions: [f64; 3] =
        std::array::from_fn(|axis| bounds.max_um[axis] - bounds.min_um[axis]);
    Some(json!({"bounds":bounds,"dimensions_um":dimensions,
        "above_top_face_um":bounds.max_um[2]-half,"below_bottom_face_um":-bounds.min_um[2]-half}))
}

fn mounting_fastener_clearances(
    board: &Board,
    components: &BTreeMap<String, ComponentEnvelope>,
) -> Value {
    let clearances: Vec<_> = board
        .holes
        .iter()
        .filter_map(|(hole_id, hole)| {
            let center = hole.center();
            components
                .iter()
                .filter_map(|(reference, component)| {
                    let body = component.bounds?;
                    let closest = [
                        f64::from(center[0]).clamp(body.min_um[0], body.max_um[0]),
                        f64::from(center[1]).clamp(body.min_um[1], body.max_um[1]),
                    ];
                    let center_distance_um = (f64::from(center[0]) - closest[0])
                        .hypot(f64::from(center[1]) - closest[1]);
                    let surface_clearance_um = center_distance_um - f64::from(hole.diameter) / 2.0;
                    Some((
                        surface_clearance_um,
                        json!({"hole":hole_id,"component":reference,
                "hole_center_um":center,"hole_diameter_um":hole.diameter,
                "nearest_body_point_um":closest,"center_distance_um":center_distance_um,
                "surface_clearance_um":surface_clearance_um}),
                    ))
                })
                .min_by(|first, second| first.0.total_cmp(&second.0))
                .map(|(_, result)| result)
        })
        .collect();
    json!(clearances)
}

fn cable_board_bounds(board: &Board, approach: &crate::mechanical::CableApproach) -> Bounds {
    let datum = board.assembly_datums[&approach.datum];
    let rotation = board
        .assembly_datum_x_axes_deg
        .get(&approach.datum)
        .copied()
        .unwrap_or(0);
    let half_width = approach.width_um / 2;
    let local_min = [
        approach.start_um[0].min(approach.end_um[0]) - half_width,
        approach.start_um[1].min(approach.end_um[1]) - half_width,
        approach.start_um[2],
    ];
    let local_max = [
        approach.start_um[0].max(approach.end_um[0]) + half_width,
        approach.start_um[1].max(approach.end_um[1]) + half_width,
        approach.start_um[2] + approach.height_um,
    ];
    let mut points = Vec::with_capacity(8);
    for x in [local_min[0], local_max[0]] {
        for y in [local_min[1], local_max[1]] {
            for z in [local_min[2], local_max[2]] {
                let [x, y] = match rotation {
                    0 => [x, y],
                    90 => [-y, x],
                    180 => [-x, -y],
                    270 => [y, -x],
                    _ => unreachable!("saved datum axes are validated"),
                };
                points.push([datum[0] + x, datum[1] + y, z]);
            }
        }
    }
    Bounds {
        min_um: std::array::from_fn(|axis| {
            f64::from(points.iter().map(|point| point[axis]).min().unwrap())
        }),
        max_um: std::array::from_fn(|axis| {
            f64::from(points.iter().map(|point| point[axis]).max().unwrap())
        }),
    }
}

fn cable_approach_report(board: &Board, components: &BTreeMap<String, ComponentEnvelope>) -> Value {
    let approaches = board.mechanical.cable_approaches.iter().map(|(name, approach)| {
        let bounds=cable_board_bounds(board,approach);
        let blocked_by: Vec<_> = components.iter().filter_map(|(reference, component)| {
            component.bounds.filter(|body| overlaps(bounds, *body)).map(|_| reference)
        }).collect();
        json!({"id":name,"datum":approach.datum,"local_start_um":approach.start_um,
            "local_end_um":approach.end_um,"width_um":approach.width_um,"height_um":approach.height_um,
            "board_bounds":bounds,"blocked_by":blocked_by,"status":if blocked_by.is_empty() {"clear"} else {"blocked"}})
    }).collect::<Vec<_>>();
    json!(approaches)
}

fn first_contact(moving: Bounds, obstacle: Bounds, from: [f64; 3], to: [f64; 3]) -> Option<f64> {
    let mut enter = 0.0_f64;
    let mut exit = 1.0_f64;
    for axis in 0..3 {
        let a = moving.min_um[axis] + from[axis];
        let b = moving.max_um[axis] + from[axis];
        let delta = to[axis] - from[axis];
        let min = obstacle.min_um[axis];
        let max = obstacle.max_um[axis];
        if delta == 0.0 {
            if b < min || a > max {
                return None;
            }
        } else {
            let edge1 = (min - b) / delta;
            let edge2 = (max - a) / delta;
            enter = enter.max(edge1.min(edge2));
            exit = exit.min(edge1.max(edge2));
        }
        if enter > exit {
            return None;
        }
    }
    Some(enter)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConnectorSweepRequest {
    path: String,
    #[serde(default)]
    reverse: bool,
    #[serde(default)]
    pub(crate) evidence: bool,
}

fn connector_sweeps(
    board: &Board,
    clearances: &BTreeMap<&str, Bounds>,
    selected: Option<&ConnectorSweepRequest>,
) -> Vec<Value> {
    let walls = board
        .mechanical
        .enclosure_envelopes
        .iter()
        .filter(|(_, wall)| wall.enabled)
        .map(|(id, wall)| {
            let [min, max] = crate::mechanical::enclosure_board_bounds(board, wall);
            (
                id,
                Bounds {
                    min_um: min.map(f64::from),
                    max_um: max.map(f64::from),
                },
            )
        })
        .collect::<Vec<_>>();
    board.mechanical.mating_approaches.iter()
        .filter(|(id,_)|selected.is_none_or(|request| request.path.as_str() == id.as_str()))
        .filter_map(|(id,path)| {
            let reverse=selected.is_some_and(|request| request.reverse);
            let mut offsets=path.offsets_um.clone();
            if reverse {
                offsets.reverse();
            }
            let base = *clearances.get(path.clearance.as_str())?;
            let volume = &board.mechanical.mating_clearances[&path.clearance];
            let owner = &board.components[&volume.component];
            let transform = crate::model::ComponentTransform::from_component(owner);
            let direction = if owner.side == Side::Top { 1.0 } else { -1.0 };
            let origin = transform.point([0, 0]);
            let mut shifts = offsets.iter()
                .map(|[x, y, z]| {
                    let xy = transform.point([*x, *y]);
                    [
                        f64::from(xy[0] - origin[0]),
                        f64::from(xy[1] - origin[1]),
                        f64::from(*z) * direction,
                    ]
                })
                .collect::<Vec<_>>();
            if shifts.len() == 1 {
                shifts.push(shifts[0]);
            }
            let mut hit = None;
            let mut distance = 0.0;
            for (index, step) in shifts.windows(2).enumerate() {
                let [from, to] = [step[0], step[1]];
                let length = (0..3)
                    .map(|axis| (to[axis] - from[axis]).powi(2))
                    .sum::<f64>()
                    .sqrt();
                if hit.is_none() {
                    let contact = walls
                        .iter()
                        .filter_map(|(wall, bounds)| {
                            first_contact(base, *bounds, from, to)
                                .map(|fraction| (*wall, *bounds, fraction))
                        })
                        .min_by(|a, b| a.2.total_cmp(&b.2).then_with(|| a.0.cmp(b.0)));
                    if let Some((wall, obstacle, fraction)) = contact {
                        let offset: [f64; 3] = std::array::from_fn(|axis| {
                            from[axis] + (to[axis] - from[axis]) * fraction
                        });
                        let witness: [f64; 3] = std::array::from_fn(|axis| {
                            (base.min_um[axis] + offset[axis]).max(obstacle.min_um[axis])
                        });
                        hit = Some(json!({"obstacle":wall,"segment_index":index,
                        "travel_um":distance+length*fraction,"fraction":fraction,
                        "wall_board_bounds":obstacle,"offset_um":offset,"witness_um":witness}));
                    }
                }
                distance += length;
            }
            Some(
                json!({"path":id,"clearance":path.clearance,"component":volume.component,
            "rule":"continuous_axis_aligned_envelope_contact","clearance_board_bounds":base,
            "local_offsets_um":offsets,"board_offsets_um":shifts,"direction":if reverse {"reverse"} else {"forward"},
            "status":if hit.is_some() {"blocked"} else {"clear"},"travel_um":distance,"hit":hit}),
            )
        })
        .collect()
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FastenerAccessRequest {
    feature: String,
    width_mm: f64,
    travel_mm: f64,
    poses: BTreeMap<String, [f64; 2]>,
    #[serde(default)]
    pub(crate) evidence: bool,
}

fn fastener_sweep(
    board: &Board,
    components: &BTreeMap<String, ComponentEnvelope>,
    request: &FastenerAccessRequest,
) -> Result<Value> {
    let feature = board
        .mechanical
        .mounting_features
        .get(&request.feature)
        .ok_or_else(|| format!("unknown mounting feature {}", request.feature))?;
    if request.poses.is_empty() || request.poses.len() > 64 {
        return Err("fastener access requires 1 to 64 identified poses".into());
    }
    let width = crate::model::size(request.width_mm)?;
    let travel = crate::model::size(request.travel_mm)?;
    let target = crate::mechanical::mounting_feature_board_position(board, feature);
    let radius = f64::from(width) * 0.5;
    let start_z = f64::from(target[2] + travel);
    let mut rows = Vec::new();
    for (id, offset) in &request.poses {
        crate::model::id(id)?;
        let delta = crate::model::point(*offset)?;
        let target_radius = f64::from(feature.diameter_um) * 0.5;
        if f64::from(delta[0]).hypot(f64::from(delta[1])) > target_radius {
            return Err(format!("fastener pose {id} is outside the mounting head").into());
        }
        let axis = [
            f64::from(target[0] + delta[0]),
            f64::from(target[1] + delta[1]),
        ];
        let mut blockers = Vec::new();
        for (reference, component) in components {
            let Some(body) = component.bounds else {
                continue;
            };
            let x = axis[0].clamp(body.min_um[0], body.max_um[0]);
            let y = axis[1].clamp(body.min_um[1], body.max_um[1]);
            let distance = (axis[0] - x).hypot(axis[1] - y);
            if distance <= radius
                && body.min_um[2] <= start_z
                && body.max_um[2] >= f64::from(target[2])
            {
                let z = body.max_um[2].min(start_z);
                blockers.push(json!({"component":reference,"travel_um":start_z-z,
                    "witness_um":[x,y,z],"body_bounds":body,"geometry":component.geometry,
                    "axis_distance_um":distance}));
            }
        }
        rows.push(
            json!({"pose":id,"status":if blockers.is_empty() {"clear"} else {"blocked"},
            "offset_um":delta,"axis_start_um":[axis[0],axis[1],start_z],
            "axis_end_um":[axis[0],axis[1],f64::from(target[2])],"blockers":blockers}),
        );
    }
    Ok(
        json!({"feature":request.feature,"datum":feature.datum,"mounting_point_um":target,
        "tool_width_um":width,"travel_um":travel,"poses":rows,
        "approach_axis":"+Z","rule":"vertical_cylindrical_approach_vs_native_body_envelopes"}),
    )
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CableAccessRequest {
    approach: String,
    #[serde(default)]
    pub(crate) evidence: bool,
}

fn overlap_lengths(a: Bounds, b: Bounds) -> [f64; 3] {
    std::array::from_fn(|axis| {
        (a.max_um[axis].min(b.max_um[axis]) - a.min_um[axis].max(b.min_um[axis])).max(0.0)
    })
}

fn cable_access_roles(
    board: &Board,
    components: &BTreeMap<String, ComponentEnvelope>,
    variant: Option<&str>,
    request: &CableAccessRequest,
) -> Result<Value> {
    use crate::pour::polygon::{boolean, corners};
    use i_overlay::core::overlay_rule::OverlayRule;
    let approach = board
        .mechanical
        .cable_approaches
        .get(&request.approach)
        .ok_or_else(|| format!("unknown cable approach {}", request.approach))?;
    let bounds = cable_board_bounds(board, approach);
    let projection = corners(crate::model::Rect {
        min: [bounds.min_um[0] as i32, bounds.min_um[1] as i32],
        max: [bounds.max_um[0] as i32, bounds.max_um[1] as i32],
    })
    .to_vec();
    let ignored = board
        .keepouts
        .iter()
        .filter_map(|(id, keepout)| {
            let restrictions = keepout.restrictions();
            let copper =
                restrictions.pads || restrictions.tracks || restrictions.vias || restrictions.pours;
            if !copper {
                return None;
            }
            let contours=keepout.contours();
        let intersection=boolean([&projection], &contours, OverlayRule::Intersect);
        (!intersection.is_empty()).then(|| {
            let area2=intersection.iter().map(crate::pour::polygon::shape_area2).sum::<i64>();
            json!({"id":id,"role":"copper_keepout","policy":"electrical_only","bounds_um":keepout.bounds(),
                "projected_overlap_um2":area2 as f64*0.5,"restrictions":restrictions})
        })
        })
        .collect::<Vec<_>>();
    let mut blockers = components
        .iter()
        .filter_map(|(id, component)| {
            component
                .bounds
                .filter(|body| overlaps(bounds, *body))
                .map(|body| {
                    json!({"id":id,"role":"component_body","bounds_um":body,
                    "overlap_um":overlap_lengths(bounds,body),"geometry":component.geometry})
                })
        })
        .collect::<Vec<_>>();
    blockers.extend(
        board
            .mechanical
            .enclosure_envelopes
            .iter()
            .filter_map(|(id, wall)| {
                if !wall.enabled {
                    return None;
                }
                let polygon=crate::mechanical::enclosure_board_polygon(board,wall);
            let [min,max]=crate::mechanical::enclosure_board_bounds(board,wall);
            let bounds_wall=Bounds{min_um:min.map(f64::from),max_um:max.map(f64::from)};
            if !overlaps(bounds,bounds_wall) {return None}
            let projected_area=polygon.map(|polygon|boolean([&projection],[&polygon],OverlayRule::Intersect)
                .iter().map(crate::pour::polygon::shape_area2).sum::<i64>() as f64*0.5);
            if projected_area==Some(0.0) {return None}
            Some(json!({"id":id,"role":"physical_enclosure","bounds_um":bounds_wall,
                "overlap_um":overlap_lengths(bounds,bounds_wall),"projected_overlap_um2":projected_area,
                "geometry":if projected_area.is_some() {"polygon_prism"} else {"box"}}))
            }),
    );
    use sha2::Digest;
    let source = serde_json::to_vec(&json!({"variant":variant,"geometry":bounds,
        "component_envelopes":components,"enclosures":board.mechanical.enclosure_envelopes,
        "copper_keepouts":board.keepouts,"approach":approach}))?;
    let input_identity = format!("{:x}", sha2::Sha256::digest(source));
    let component_ids = components.keys().collect::<Vec<_>>();
    Ok(
        json!({ "approach":request.approach,"variant":variant,"input_identity":input_identity,
            "evaluated_component_ids":component_ids,"status":if blockers.is_empty() {"clear"} else {"blocked"},
         "physical_blockers":blockers,"ignored_copper_overlaps":ignored,
            "volume_bounds_um":bounds,"datum":approach.datum,"width_um":approach.width_um,
            "height_um":approach.height_um,"rule":"physical_volume_overlap_with_copper_roles_reported_separately"}),
    )
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EnclosureReviewRequest {
    approach: String,
    proposed: crate::mechanical::EnclosureEnvelopeEdit,
    #[serde(default)]
    pub(crate) evidence: bool,
}

pub(crate) fn enclosure_review(
    board: &Board,
    catalogs: &[Catalog],
    request: &EnclosureReviewRequest,
) -> Result<Value> {
    let assembly = assembly(board, catalogs)?;
    let access = CableAccessRequest {
        approach: request.approach.clone(),
        evidence: false,
    };
    let current = cable_access_roles(board, &assembly.components, None, &access)?;
    let mut candidate = board.clone();
    let result = request.proposed.clone().put(&mut candidate);
    let current_enclosure = board
        .mechanical
        .enclosure_envelopes
        .get(&request.proposed.id);
    let outcome = match result {
        Ok(()) => {
            json!({"status":"validated","evaluation":cable_access_roles(&candidate,&assembly.components,None,&access)?})
        }
        Err(error) => json!({"status":"rejected","reason":error.to_string()}),
    };
    Ok(
        json!({"enclosure":request.proposed.id,"approach":request.approach,
        "rule":"validate_simple_polygon_before_evaluating_clearance",
        "current_enclosure":current_enclosure,"current_clearance":current,
        "proposed":request.proposed,"outcome":outcome}),
    )
}

pub(crate) fn report(
    board: &Board,
    catalogs: &[Catalog],
    variant: Option<&str>,
    connector_sweep: Option<&ConnectorSweepRequest>,
    fastener_access: Option<&FastenerAccessRequest>,
    cable_access: Option<&CableAccessRequest>,
) -> Result<Value> {
    let selected = crate::fab::assembly::Variant::select(board, variant)?;
    let mut selected_board = board.clone();
    if let Some(selected) = selected {
        selected_board.components.retain(|reference, _| {
            crate::fab::assembly::Variant::populated(Some(selected), reference)
        });
    }
    let board = &selected_board;
    let half = f64::from(board.thickness_um()) / 2.0;
    let assembly = assembly(board, catalogs)?;
    let components = &assembly.components;
    let candidates = body_candidates(components)?;
    let mut issues = height_issues(board, components);
    issues.extend(body_issues(&assembly, &candidates)?);
    issues.extend(substrate_issues(board, &assembly));
    let clearances = mating_bounds(board);
    let connector_sweeps = connector_sweeps(board, &clearances, connector_sweep);
    if connector_sweep.is_some() && connector_sweeps.is_empty() {
        return Err("unknown connector sweep path on the selected board".into());
    }
    issues.extend(blocked_mating_volumes(board, &assembly, &clearances));
    let insertion_approach_blocks = insertion_approach_issues(board, &assembly, &clearances);
    issues.extend(insertion_approach_blocks.iter().cloned());
    let body_interferences: Vec<_> = issues
        .iter()
        .filter(|issue| {
            matches!(
                issue["code"].as_str(),
                Some("body_intersection" | "substrate_intrusion" | "substrate_lead")
            )
        })
        .cloned()
        .collect();
    let body_overlap_assessments: Vec<_> = candidates
        .iter()
        .map(|(first, second)| {
            let components = vec![*first, *second];
            let collision = body_interferences
                .iter()
                .find(|issue| issue["components"] == json!(components));
            let quality = [*first, *second]
                .map(|reference| assembly.components[reference].geometry)
                .into_iter()
                .all(|geometry| geometry == "exact_model");
            json!({"components":components,
                "result":if collision.is_some() {"contour_intersection"} else {"aabb_only"},
                "mode":collision.and_then(|issue| issue["mode"].as_str()),
                "geometry_evidence":if quality {"certified_model_mesh"} else {"nominal_body_envelope"}})
        })
        .collect();
    let service_access_blocks: Vec<_> = issues
        .iter()
        .filter(|issue| issue["code"] == "mating_clearance_blocked")
        .cloned()
        .collect();
    let assembly_datums: Vec<_> = board
        .assembly_datums
        .iter()
        .map(|(name, origin)| {
            json!({"name":name,"origin_um":origin,
                "x_axis_deg":board.assembly_datum_x_axes_deg.get(name).copied().unwrap_or(0)})
        })
        .collect();
    Ok(json!({
        "board_thickness_um":board.thickness_um(),
        "variant":variant,
        "assembly_datums":assembly_datums,
        "face_elevations_um":{"top":half,"bottom":-half},
        "assembly_dimensions":assembly_dimensions(board,components),
        "components":components,
        "issues":issues,
        "body_interferences":body_interferences,
        "body_overlap_assessments":body_overlap_assessments,
        "service_access_blocks":service_access_blocks,
        "insertion_approach_blocks":insertion_approach_blocks,
        "body_overlap_candidates":candidates,
        "height_regions":board.mechanical.height_regions,
        "connector_sweeps":connector_sweeps,
        "fastener_access":fastener_access.map(|request|fastener_sweep(board,components,request)).transpose()?,
        "mating_clearances":clearances,
        "mounting_fastener_clearances":mounting_fastener_clearances(board, components),
        "cable_approaches":cable_approach_report(board, components),
        "cable_access":cable_access.map(|request|cable_access_roles(board,components,variant,request)).transpose()?,
    }))
}
