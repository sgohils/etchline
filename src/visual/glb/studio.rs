mod board;
mod packages;

use super::{
    container::{Scene, ShadedTriangle},
    fit_camera, publish,
};
use crate::library::Catalog;
use crate::model::{Board, Result};
use crate::visual::{
    Frame,
    mesh::{Detail, Vertex},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use std::time::Instant;

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Settings {
    pub preset: Detail,
    pub view: View,
    pub solder_mask: Mask,
    pub surface_finish: Finish,
    pub board_thickness_mm: Option<f64>,
    pub copper_thickness_um: Option<f64>,
    pub transparent: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

impl Settings {
    pub(crate) fn dimensions(&self, default_thickness: f64) -> Result<(f64, f64)> {
        let thickness = self.board_thickness_mm.unwrap_or(default_thickness);
        let copper = self.copper_thickness_um.unwrap_or(35.0);
        if !(0.1..=10.0).contains(&thickness) || !(5.0..=350.0).contains(&copper) {
            return Err("render board thickness must be 0.1–10 mm and copper 5–350 µm".into());
        }
        if !matches!(
            (self.width, self.height),
            (None, None) | (Some(64..=7680), Some(64..=7680))
        ) {
            return Err("render resolution requires width and height between 64 and 7680".into());
        }
        Ok((thickness, copper))
    }
}

#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum View {
    #[default]
    Isometric,
    Top,
    Bottom,
    Front,
    Rear,
    Low,
    Connector,
    Macro,
    Substrate,
    Copper,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mask {
    #[default]
    Green,
    Black,
    Blue,
    Red,
    White,
    Purple,
    MatteGreen,
    MatteBlack,
    MatteBlue,
    MatteRed,
    MatteWhite,
    MattePurple,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Finish {
    #[default]
    Enig,
    Hasl,
}

struct Materials {
    laminate: usize,
    mask: usize,
    mask_over_copper: usize,
    exposed: usize,
    top: usize,
    bottom: usize,
    legend: usize,
    epoxy: usize,
    ceramic: usize,
    resistor: usize,
    terminal: usize,
    solder: usize,
    gold: usize,
    lens: usize,
    lens_interior: usize,
    plastic: usize,
    nickel: usize,
}

impl Materials {
    fn new(scene: &mut Scene, settings: &Settings) -> Self {
        let (color, matte) = match settings.solder_mask {
            Mask::Green | Mask::MatteGreen => (
                [0.014, 0.089, 0.046],
                matches!(settings.solder_mask, Mask::MatteGreen),
            ),
            Mask::Black | Mask::MatteBlack => (
                [0.010, 0.012, 0.014],
                matches!(settings.solder_mask, Mask::MatteBlack),
            ),
            Mask::Blue | Mask::MatteBlue => (
                [0.012, 0.032, 0.19],
                matches!(settings.solder_mask, Mask::MatteBlue),
            ),
            Mask::Red | Mask::MatteRed => (
                [0.25, 0.017, 0.019],
                matches!(settings.solder_mask, Mask::MatteRed),
            ),
            Mask::White | Mask::MatteWhite => (
                [0.72, 0.73, 0.70],
                matches!(settings.solder_mask, Mask::MatteWhite),
            ),
            Mask::Purple | Mask::MattePurple => (
                [0.096, 0.024, 0.145],
                matches!(settings.solder_mask, Mask::MattePurple),
            ),
        };
        let [r, g, b] = color;
        let roughness = if matte { 0.67 } else { 0.34 };
        let (finish_name, finish_color, finish_roughness) = match settings.surface_finish {
            Finish::Enig => ("ENIG finish", [0.80, 0.57, 0.27, 1.0], 0.31),
            Finish::Hasl => ("HASL finish", [0.66, 0.67, 0.68, 1.0], 0.37),
        };
        let lens = scene.material("Red LED epoxy lens", [0.63, 0.032, 0.019, 1.0], 0.0, 0.25);
        scene.transmissive(lens, 0.59);
        Self {
            laminate: scene.material("FR-4 glass epoxy", [0.27, 0.20, 0.097, 1.0], 0.0, 0.77),
            mask: scene.material("Solder mask", [r, g, b, 1.0], 0.0, roughness),
            mask_over_copper: scene.material(
                "Solder mask over copper",
                [r * 1.09, g * 1.09, b * 1.09, 1.0],
                0.0,
                roughness,
            ),
            exposed: scene.material(finish_name, finish_color, 0.97, finish_roughness),
            top: scene.material("Top copper inspection", [0.86, 0.38, 0.10, 1.0], 0.42, 0.46),
            bottom: scene.material(
                "Bottom copper inspection",
                [0.08, 0.27, 0.72, 1.0],
                0.35,
                0.45,
            ),
            legend: scene.material("Printed legend", [0.84, 0.83, 0.77, 1.0], 0.0, 0.74),
            epoxy: scene.material("Molded epoxy", [0.022, 0.023, 0.025, 1.0], 0.0, 0.65),
            ceramic: scene.material("Capacitor ceramic", [0.30, 0.17, 0.087, 1.0], 0.0, 0.56),
            resistor: scene.material("Resistor film", [0.023, 0.026, 0.031, 1.0], 0.0, 0.60),
            terminal: scene.material("Tin plated terminals", [0.60, 0.62, 0.65, 1.0], 0.96, 0.28),
            solder: scene.material("Reflow solder", [0.60, 0.61, 0.64, 1.0], 0.94, 0.36),
            gold: scene.material("Gold plated contacts", [0.82, 0.62, 0.31, 1.0], 0.96, 0.29),
            lens,
            lens_interior: scene.material("LED reflector", [0.70, 0.72, 0.75, 1.0], 0.92, 0.28),
            plastic: scene.material("Connector plastic", [0.035, 0.037, 0.042, 1.0], 0.0, 0.61),
            nickel: scene.material("Nickel shield", [0.60, 0.60, 0.57, 1.0], 0.96, 0.36),
        }
    }
}

#[derive(Clone, Copy)]
struct Stack {
    half: f64,
    copper: f64,
}
impl Stack {
    fn surface(self) -> f64 {
        self.half + self.copper
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    low: Vertex,
    high: Vertex,
}
impl Default for Bounds {
    fn default() -> Self {
        Self {
            low: [f32::INFINITY; 3],
            high: [f32::NEG_INFINITY; 3],
        }
    }
}

struct RenderScene {
    gltf: Scene,
    all: Bounds,
    connector: Bounds,
    component: Bounds,
}

impl Bounds {
    fn include(&mut self, point: Vertex) {
        for (axis, value) in point.into_iter().enumerate() {
            self.low[axis] = self.low[axis].min(value);
            self.high[axis] = self.high[axis].max(value);
        }
    }

    fn corners(self) -> [Vertex; 8] {
        std::array::from_fn(|corner| {
            std::array::from_fn(|axis| {
                if corner & (1 << axis) == 0 {
                    self.low[axis]
                } else {
                    self.high[axis]
                }
            })
        })
    }
}

#[derive(Clone, Copy)]
struct MeshId {
    index: usize,
    bounds: Bounds,
}

impl RenderScene {
    fn mesh(&mut self, name: &str, parts: Vec<(usize, Vec<ShadedTriangle>)>) -> Result<()> {
        if let Some(mesh) = self.define(name, parts)? {
            self.instance(name, mesh, None);
        }
        Ok(())
    }

    fn define(
        &mut self,
        name: &str,
        parts: Vec<(usize, Vec<ShadedTriangle>)>,
    ) -> Result<Option<MeshId>> {
        let mut bounds = Bounds::default();
        for point in parts
            .iter()
            .flat_map(|(_, triangles)| triangles.iter().flat_map(|t| t.points))
        {
            bounds.include(point);
        }
        Ok(self
            .gltf
            .indexed_mesh(name, parts)?
            .map(|index| MeshId { index, bounds }))
    }

    fn instance(&mut self, name: &str, mesh: MeshId, matrix: Option<[f32; 16]>) {
        let first_body = name.contains("/body/") && !self.component.low[0].is_finite();
        for corner in mesh.bounds.corners() {
            let point = matrix.map_or(corner, |matrix| {
                std::array::from_fn(|axis| {
                    matrix[12 + axis]
                        + (0..3)
                            .map(|i| matrix[i * 4 + axis] * corner[i])
                            .sum::<f32>()
                })
            });
            self.all.include(point);
            if first_body {
                self.component.include(point);
            }
            if name.contains("/connector/") {
                self.connector.include(point);
            }
        }
        self.gltf.instance(name, mesh.index, matrix);
    }
}

pub(crate) fn save(
    board: &Board,
    revision: u64,
    path: &Path,
    report: &Path,
    catalogs: &[Catalog],
    settings: &Settings,
) -> Result<Value> {
    if board.vias.values().any(|via| via.span.is_some()) {
        return Err("3D export does not yet support blind or buried vias".into());
    }
    let start = Instant::now();
    let (thickness, copper) = settings.dimensions(f64::from(board.thickness_um()) / 1000.0)?;
    let stack = Stack {
        half: thickness * 0.0005,
        copper: copper * 0.000_001,
    };
    let frame = Frame::new(board)?;
    let mut scene = RenderScene {
        gltf: Scene::default(),
        all: Bounds::default(),
        connector: Bounds::default(),
        component: Bounds::default(),
    };
    let materials = Materials::new(&mut scene.gltf, settings);
    let layers = board::add(&mut scene, board, &frame, stack, settings, &materials)?;
    let coverage = if matches!(settings.view, View::Substrate | View::Copper) {
        packages::Coverage::default()
    } else {
        packages::add(
            &mut scene,
            board,
            &frame,
            stack,
            catalogs,
            settings.preset,
            &materials,
        )?
    };
    let views = [
        ("Isometric", [0.52, 1.0, 0.76], View::Isometric),
        ("Top", [0.0, 1.0, f32::EPSILON], View::Top),
        ("Bottom", [0.0, -1.0, -f32::EPSILON], View::Bottom),
        ("Front oblique", [0.0, 0.56, 1.0], View::Front),
        ("Rear oblique", [0.0, 0.56, -1.0], View::Rear),
        ("Low angle", [0.24, 0.23, 1.0], View::Low),
        ("Connector", [0.68, 0.72, 1.0], View::Connector),
        ("Macro", [0.46, 0.85, 1.0], View::Macro),
        ("Substrate", [0.52, 1.0, 0.76], View::Substrate),
        ("Copper inspection", [0.0, 1.0, f32::EPSILON], View::Copper),
    ];
    let selected = views
        .iter()
        .find(|(_, _, view)| std::mem::discriminant(view) == std::mem::discriminant(&settings.view))
        .unwrap()
        .0;
    for (name, angle, view) in views {
        let target = match view {
            View::Connector => scene.connector,
            View::Macro => scene.component,
            _ => scene.all,
        };
        let bounds = if target.low[0].is_finite() {
            target
        } else {
            scene.all
        };
        fit_camera(&mut scene.gltf, name, angle, bounds.low, bounds.high);
    }
    let counts = json!({"triangles":scene.gltf.triangles,"vertices":scene.gltf.vertices});
    let bytes = scene.gltf.encode()?;
    publish(path, &bytes)?;
    let elapsed = start.elapsed().as_secs_f64() * 1000.0;
    let response = json!({"revision":revision,"glb":crate::native_path::encode(path),"report":crate::native_path::encode(report),"mesh":counts,"camera":selected,
        "export_ms":elapsed,"model_coverage":coverage.counts()});
    let mut metadata = response.clone();
    metadata.as_object_mut().unwrap().remove("export_ms");
    metadata["settings"] = json!(settings);
    metadata["thickness_m"] = json!({"board":stack.half * 2.0, "copper":stack.copper});
    metadata["frame"] =
        json!({"unit":"m", "origin_native_um": frame.outline.min, "y_zero":"board midplane"});
    metadata["component_models"] = serde_json::to_value(coverage)?;
    metadata["layers"] = layers;
    metadata["approximations"] = json!([
        "Package and solder shapes model nominal assembly",
        "Mask relief is scaled for visual presentation",
        "Curved edges are tessellated"
    ]);
    publish(report, &serde_json::to_vec_pretty(&metadata)?)?;
    Ok(response)
}
