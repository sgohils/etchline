mod container;
mod imported;
pub(crate) mod studio;

use super::{
    mesh::Vertex,
    publish,
    scene::{self, COPPER},
};
use crate::library::Catalog;
use crate::model::{Board, Result};
use serde_json::json;
use std::path::Path;

pub(crate) fn save(
    board: &Board,
    revision: u64,
    path: &Path,
    report: &Path,
    catalogs: &[Catalog],
    mechanical_review: bool,
) -> Result<()> {
    let (geometry, frame) = scene::build(board, false, true, catalogs)?;
    let mut scene = container::Scene::default();
    let laminate = scene.material(
        "Laminate edges and drill walls",
        [0.20, 0.135, 0.067, 1.0],
        0.0,
        0.8,
    );
    let mask = scene.material("Solder mask", [0.023, 0.117, 0.088, 1.0], 0.0, 0.52);
    let tracks = scene.material("Copper under mask", [0.036, 0.155, 0.113, 1.0], 0.0, 0.52);
    let copper = scene.material("Exposed lands", [0.76, 0.46, 0.18, 1.0], 0.62, 0.38);
    let package = scene.material(
        "Molded package envelope",
        [0.049, 0.055, 0.065, 1.0],
        0.0,
        0.72,
    );
    let ceramic = scene.material(
        "Ceramic package envelope",
        [0.38, 0.24, 0.14, 1.0],
        0.0,
        0.64,
    );
    let red = scene.material("LED package envelope", [0.48, 0.045, 0.037, 1.0], 0.0, 0.42);
    let orientation = scene.material("Orientation mark", [0.72, 0.69, 0.60, 1.0], 0.0, 0.82);
    let mut low = [f32::INFINITY; 3];
    let mut high = [f32::NEG_INFINITY; 3];
    let mut model_meshes = std::collections::BTreeMap::new();
    for mesh in geometry.meshes {
        for point in mesh.triangles.iter().flatten() {
            for axis in 0..3 {
                low[axis] = low[axis].min(point[axis]);
                high[axis] = high[axis].max(point[axis]);
            }
        }
        if mesh.name == "Board" {
            // Reuse the exact substrate geometry and give its horizontal faces a mask finish.
            let half = scene::board_half_m(board) as f32;
            let (faces, walls) = mesh
                .triangles
                .into_iter()
                .partition(|[a, b, c]| a[1].abs() == half && a[1] == b[1] && a[1] == c[1]);
            scene.mesh_parts(&mesh.name, [(mask, faces), (laminate, walls)])?;
        } else {
            let (face, item) = mesh
                .name
                .split_once('/')
                .expect("a populated mesh has a side");
            if let Some(path) = item.strip_prefix("body/") {
                let (reference, index) =
                    path.split_once('/')
                        .map_or((path, 0), |(reference, index)| {
                            (
                                reference,
                                index.parse::<usize>().unwrap_or(1).saturating_sub(1),
                            )
                        });
                if let Some((model, transform, text)) =
                    board.imported_models.for_component(reference).nth(index)
                {
                    let id = if let Some(id) = model_meshes.get(&model.sha256) {
                        *id
                    } else {
                        let parts = imported::parts(&mut scene, package, model, text)?;
                        let id = scene
                            .indexed_mesh(&model.sha256, parts)?
                            .ok_or("imported model has no mesh")?;
                        model_meshes.insert(model.sha256.clone(), id);
                        id
                    };
                    scene.instance(
                        &mesh.name,
                        id,
                        Some(imported::matrix(
                            transform,
                            &board.components[reference],
                            &frame,
                            board.thickness_um(),
                        )),
                    );
                    continue;
                }
            }
            let material = if face == "inner" {
                copper
            } else if let Some(reference) = item.strip_prefix("body/") {
                let reference = reference.split('/').next().expect("component reference");
                match board.components[reference].part.as_str() {
                    "C-0805" => ceramic,
                    "LED-5MM" => red,
                    _ => package,
                }
            } else if item.starts_with("orientation/") {
                orientation
            } else if item.starts_with("track/") || item.starts_with("via/") {
                tracks
            } else {
                copper
            };
            scene.mesh(&mesh.name, material, mesh.triangles)?;
        }
    }
    fit_camera(&mut scene, "Assembled top", [0.46, 1.0, 0.74], low, high);
    fit_camera(
        &mut scene,
        "Assembled bottom",
        [0.46, -1.0, 0.74],
        low,
        high,
    );
    let thickness_mm = f64::from(board.thickness_um()) / 1000.0;
    let mut report_json = json!({
        "revision":revision,
        "frame":{
            "unit":"m","x":"native +X","y":"toward top","z":"native +Y",
            "origin_native_um":[frame.outline.min[0],frame.outline.min[1]],
            "y_zero":"board midplane"
        },
        "thickness_m":{"board":scene::board_half_m(board)*2.0,"copper":COPPER},
        "approximations":[format!("{thickness_mm} mm board and 35 um copper thickness are nominal"),
            "circular copper and bores are tessellated; drill plating and legend are omitted",
            "solder mask is represented by materials on the board faces and trace surfaces",
            "component envelopes and orientation marks are schematic"],
        "views":["Assembled top","Assembled bottom"],
        "approximate_component_bodies":geometry.approximate,
        "missing_component_models":geometry.missing,
        "omitted_board_drills":geometry.omitted_drills,
        "omitted_copper":geometry.omitted_copper
    });
    let has_physical_depths = board
        .physical_stackup
        .as_ref()
        .is_some_and(|stack| !stack.dielectrics.is_empty());
    if !board.inner_copper_layers.is_empty() {
        report_json["inner_copper_layers"] = json!(scene::inner_layers(board)
            .map(|(name, center, thickness)| json!({"name":name,"center_y_m":center,"thickness_m":thickness}))
            .collect::<Vec<_>>());
        report_json["inner_copper_depth_source"] = json!(if has_physical_depths {
            "physical_stackup"
        } else {
            "nominal_spacing"
        });
        if !has_physical_depths {
            report_json["approximations"]
                .as_array_mut()
                .expect("approximation list")
                .push(json!(
                    "inner copper depths are evenly spaced between the substrate faces"
                ));
        }
    }
    if board.vias.values().any(|via| via.span.is_some()) {
        let description = if has_physical_depths {
            "blind and buried bores use physical inner endpoint elevations"
        } else {
            "blind and buried bores terminate at the outer edges of their nominal endpoint copper foils"
        };
        report_json["approximations"]
            .as_array_mut()
            .expect("approximation list")
            .push(json!(description));
    }
    if !board.imported_models.omissions.is_empty() {
        report_json["imported_model_omissions"] = json!(board.imported_models.omissions);
    }
    if !geometry.imported_models.is_empty() {
        report_json["imported_component_models"] = json!(geometry.imported_models);
    }
    if !geometry.exact.is_empty() {
        report_json["exact_component_models"] = json!(geometry.exact);
    }
    if mechanical_review {
        let review = super::mechanical::report(board, catalogs, None, None, None, None)?;
        let marked = add_mechanical_highlights(&mut scene, &frame, &review)?;
        report_json["mechanical_nodes"] = json!(marked);
        report_json["mechanical_issues"] = review["issues"].clone();
        report_json["assembly_dimensions"] = review["assembly_dimensions"].clone();
        report_json["assembly_datums"] = json!(board.assembly_datums.iter().map(|(name, origin)| {
            json!({"name":name,"origin_um":origin,
                "x_axis_deg":board.assembly_datum_x_axes_deg.get(name).copied().unwrap_or(0),
                "nodes":[format!("assembly-datum/{name}/origin"),format!("assembly-datum/{name}/x-axis"),format!("assembly-datum/{name}/y-axis")]})
        }).collect::<Vec<_>>());
    }
    let bytes = scene.encode()?;
    publish(path, &bytes)?;
    publish(report, &serde_json::to_vec_pretty(&report_json)?)
}

fn add_mechanical_highlights(
    scene: &mut container::Scene,
    frame: &super::Frame,
    review: &serde_json::Value,
) -> Result<Vec<String>> {
    let material = scene.material(
        "Mechanical interference",
        [0.9, 0.16, 0.035, 0.28],
        0.0,
        0.7,
    );
    scene.blend_material(material);
    let bounds = |reference: &str| -> Option<[[f64; 3]; 2]> {
        let entry = &review["components"][reference]["bounds"];
        Some([
            serde_json::from_value(entry["min_um"].clone()).ok()?,
            serde_json::from_value(entry["max_um"].clone()).ok()?,
        ])
    };
    let mut names = Vec::new();
    for issue in review["issues"].as_array().into_iter().flatten() {
        if issue["code"] == "substrate_lead" {
            continue;
        }
        let Some(id) = issue["id"].as_str() else {
            continue;
        };
        let reference = issue["reference"].as_str().or_else(|| {
            issue["components"]
                .as_array()
                .and_then(|components| components.last())
                .and_then(serde_json::Value::as_str)
        });
        let Some([low, high]) = reference.and_then(bounds) else {
            continue;
        };
        let min = frame
            .precise_position([low[0] - 25.0, low[1] - 25.0])
            .map(scene::metres);
        let max = frame
            .precise_position([high[0] + 25.0, high[1] + 25.0])
            .map(scene::metres);
        let volume = super::mesh::volume(
            super::mesh::rectangle(min, max),
            Vec::new(),
            scene::metres(low[2] - 25.0),
            scene::metres(high[2] + 25.0),
        )?;
        let name = format!("mechanical/{id}");
        scene.mesh(&name, material, volume)?;
        names.push(name);
    }
    Ok(names)
}

fn unit(v: Vertex) -> Vertex {
    let length = v[0].hypot(v[1]).hypot(v[2]);
    v.map(|axis| axis / length)
}

fn dot(a: Vertex, b: Vertex) -> f32 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn fit_camera(scene: &mut container::Scene, name: &str, angle: Vertex, low: Vertex, high: Vertex) {
    // glTF cameras look down local -Z and use local +Y as screen up.
    let back = unit(angle);
    let right = unit([back[2], 0.0, -back[0]]);
    let up = [
        back[1] * right[2],
        back[2] * right[0] - back[0] * right[2],
        -back[1] * right[0],
    ];
    let center: Vertex = std::array::from_fn(|i| (low[i] + high[i]) * 0.5);
    let radius: Vertex = std::array::from_fn(|i| (high[i] - low[i]) * 0.5);
    let extent = |axis: Vertex| dot(axis.map(f32::abs), radius);
    let half_width = 1.14 * extent(right).max(extent(up) / 0.75);
    let distance = extent(back) + 2.0 * half_width;
    let [x, y, z] = std::array::from_fn(|i| center[i] + back[i] * distance);
    scene.camera(
        name,
        [
            right[0], right[1], right[2], 0.0, up[0], up[1], up[2], 0.0, back[0], back[1], back[2],
            0.0, x, y, z, 1.0,
        ],
        half_width,
        2.0 * distance,
    );
}
