use super::{Materials, MeshId, RenderScene, ShadedTriangle, Stack};
use crate::library::Catalog;
use crate::model::{Assembly, Board, Body, Component, Footprint, PadSpec, Result, Side};
use crate::visual::{
    Frame,
    mesh::{Detail, Plane, Triangle, Vertex, rectangle, volume},
    scene::metres,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

mod family;
mod shapes;
use family::{Connector, Package, package};
use shapes::{box_bevel, lathe, lead, ring};

#[derive(Default, Serialize)]
pub(super) struct Coverage {
    imported: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    imported_digests: BTreeMap<String, Vec<String>>,
    imported_provenance: BTreeMap<String, Value>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    imported_omissions: BTreeMap<String, Vec<String>>,
    parametric: BTreeMap<String, String>,
    envelope: Vec<String>,
    missing: Vec<String>,
    missing_assets: Vec<String>,
    bare_terminations: Vec<String>,
}

impl Coverage {
    pub(super) fn counts(&self) -> Value {
        json!({"imported":self.imported.len(),"parametric":self.parametric.len(),
            "envelope":self.envelope.len(),"missing":self.missing.len(),
            "missing_assets":self.missing_assets.len(),"bare_terminations":self.bare_terminations.len()})
    }
}

struct Placement<'a> {
    component: &'a Component,
    frame: &'a Frame,
    stack: Stack,
}

impl Placement<'_> {
    fn matrix(&self) -> [f32; 16] {
        let side = if self.component.side == Side::Top {
            1.0
        } else {
            -1.0
        };
        let (c, s) = if self.component.rotation_mdeg.is_none() {
            match self.component.rotation {
                90 => (0.0, 1.0),
                180 => (-1.0, 0.0),
                270 => (0.0, -1.0),
                _ => (1.0, 0.0),
            }
        } else {
            let radians = f64::from(self.component.pose_rotation_mdeg()).to_radians() / 1000.0;
            (radians.cos() as f32, radians.sin() as f32)
        };
        let [x, z] = self
            .frame
            .position(self.component.at)
            .map(|v| metres(v) as f32);
        [
            side * c,
            0.0,
            side * s,
            0.0,
            0.0,
            side,
            0.0,
            0.0,
            -s,
            0.0,
            c,
            0.0,
            x,
            side * self.stack.surface() as f32,
            z,
            1.0,
        ]
    }

    fn mesh(&self, scene: &mut RenderScene, name: &str, parts: Parts) -> Result<()> {
        if let Some(mesh) = scene.define(name, parts)? {
            scene.instance(name, mesh, Some(self.matrix()));
        }
        Ok(())
    }
}

fn mm(value: f64) -> f64 {
    value * 0.001
}
fn centre(pad: &PadSpec) -> Plane {
    std::array::from_fn(|i| metres((f64::from(pad.a[i]) + f64::from(pad.b[i])) / 2.0))
}

fn body_box(body: &Body) -> (Plane, Plane, f64) {
    let convert = |p: [i32; 2]| p.map(|v| metres(f64::from(v)));
    (
        convert(body.profile.min),
        convert(body.profile.max),
        metres(f64::from(body.height)),
    )
}

pub(super) fn add(
    scene: &mut RenderScene,
    board: &Board,
    frame: &Frame,
    stack: Stack,
    catalogs: &[Catalog],
    detail: Detail,
    m: &Materials,
) -> Result<Coverage> {
    let mut coverage = Coverage {
        imported_omissions: board.imported_models.omissions.clone(),
        ..Coverage::default()
    };
    let mut cache = BTreeMap::<(&str, u32), (MeshId, &str, String)>::new();
    let mut model_meshes = BTreeMap::new();
    for (reference, component) in &board.components {
        let side = if component.side == Side::Top {
            "top"
        } else {
            "bottom"
        };
        let placement = Placement {
            component,
            frame,
            stack,
        };
        let mut digests = Vec::new();
        for (index, (model, transform, text)) in
            board.imported_models.for_component(reference).enumerate()
        {
            let mesh = if let Some(mesh) = model_meshes.get(&model.sha256) {
                *mesh
            } else {
                let parts = super::super::imported::parts(&mut scene.gltf, m.epoxy, model, text)?;
                let id = scene
                    .define(&model.sha256, parts)?
                    .ok_or("imported model has no mesh")?;
                model_meshes.insert(model.sha256.clone(), id);
                id
            };
            let postfix = if index == 0 {
                String::new()
            } else {
                format!("/{}", index + 1)
            };
            scene.instance(
                &format!("{side}/body/{reference}{postfix}"),
                mesh,
                Some(super::super::imported::matrix(
                    transform,
                    component,
                    frame,
                    board.thickness_um(),
                )),
            );
            digests.push(model.sha256.clone());
        }
        if !digests.is_empty() {
            coverage.imported.push(reference.clone());
            coverage.imported_digests.insert(reference.clone(), digests);
            continue;
        }
        let cache_key = (component.part.as_str(), component.library_revision);
        if let Some((mesh, group, key)) = cache.get(&cache_key) {
            scene.instance(
                &format!("{side}/{group}/{reference}"),
                *mesh,
                Some(placement.matrix()),
            );
            coverage.parametric.insert(reference.clone(), key.clone());
            continue;
        }
        let part = board.library_part(&component.part, component.library_revision);
        if let Some(part) = part.filter(|part| part.model.is_some()) {
            if let Some(model) = catalogs.iter().find_map(|catalog| {
                (catalog.get(&part.key) == Some(part))
                    .then(|| catalog.render_model(part))
                    .flatten()
            }) {
                let mut parts = model
                    .materials
                    .into_iter()
                    .map(|material| {
                        (
                            scene.gltf.material(
                                &material.name,
                                material.color,
                                material.metallic,
                                material.roughness,
                            ),
                            Vec::new(),
                        )
                    })
                    .collect::<Parts>();
                for face in model.faces {
                    let [a, b, c] = face.points;
                    let points =
                        [a, c, b].map(|[x, z, y]| [x, y, z].map(|v| metres(f64::from(v)) as f32));
                    let normals = face
                        .normals
                        .map(|[a, b, c]| [a, c, b].map(|[x, z, y]| [x, y, z]));
                    parts[face.material]
                        .1
                        .push(ShadedTriangle { points, normals });
                }
                placement.mesh(scene, &format!("{side}/body/{reference}"), parts)?;
                coverage.imported_provenance.insert(
                    reference.clone(),
                    json!({"source":model.source,"license":model.license}),
                );
                coverage.imported.push(reference.clone());
                continue;
            }
            let model = catalogs.iter().find_map(|catalog| {
                (catalog.get(&part.key) == Some(part))
                    .then(|| catalog.model(part))
                    .flatten()
            });
            if let Some(model) = model {
                let triangles = model
                    .into_iter()
                    .map(|[a, b, c]| {
                        let points = [a, c, b]
                            .map(|[x, z, y]| [x, y, z].map(|v| metres(f64::from(v)) as f32));
                        points.into()
                    })
                    .collect();
                placement.mesh(
                    scene,
                    &format!("{side}/body/{reference}"),
                    vec![(m.epoxy, triangles)],
                )?;
                coverage.imported.push(reference.clone());
                continue;
            }
            coverage.missing_assets.push(reference.clone());
        }
        let Ok(footprint) = board.footprint(
            &component.part,
            component.library_revision,
            crate::parts::get,
        ) else {
            coverage.missing.push(reference.clone());
            continue;
        };
        if matches!(
            footprint.assembly,
            Some(Assembly::WireTermination | Assembly::BareLand)
        ) {
            coverage.bare_terminations.push(reference.clone());
            continue;
        }
        let key = if footprint.id == "FT232RL" && footprint.revision == 1 && part.is_none() {
            "SSOP-28".to_owned()
        } else {
            part.map_or(footprint.id.as_str(), |part| part.metadata.package.as_str())
                .to_ascii_uppercase()
        };
        if let Some(kind) = package(&key)
            && let Some(parts) = generate(kind, &key, &footprint, &placement, detail, m)?
        {
            let group = if matches!(kind, Package::Connector { .. } | Package::Header { .. }) {
                "connector"
            } else {
                "body"
            };
            if let Some(mesh) = scene.define(&key, parts)? {
                scene.instance(
                    &format!("{side}/{group}/{reference}"),
                    mesh,
                    Some(placement.matrix()),
                );
                cache.insert(cache_key, (mesh, group, key.clone()));
            }
            coverage.parametric.insert(reference.clone(), key);
            continue;
        }
        if let Some(body) = &footprint.geometry.body {
            let (min, max, height) = body_box(body);
            placement.mesh(
                scene,
                &format!("{side}/body/{reference}"),
                vec![(
                    m.epoxy,
                    volume(rectangle(min, max), vec![], 0.0, height)?
                        .into_iter()
                        .map(Into::into)
                        .collect(),
                )],
            )?;
            coverage.envelope.push(reference.clone());
        } else {
            coverage.missing.push(reference.clone());
        }
    }
    Ok(coverage)
}

type Parts = Vec<(usize, Vec<ShadedTriangle>)>;

struct Build<'a> {
    parts: Parts,
    m: &'a Materials,
    detail: Detail,
}

impl Build<'_> {
    fn add(&mut self, material: usize, triangles: impl IntoIterator<Item = ShadedTriangle>) {
        if let Some((_, existing)) = self.parts.iter_mut().find(|(index, _)| *index == material) {
            existing.extend(triangles);
        } else {
            self.parts.push((material, triangles.into_iter().collect()));
        }
    }

    fn bevel(
        &mut self,
        material: usize,
        min: Plane,
        max: Plane,
        low: f64,
        high: f64,
        chamfer: f64,
    ) -> Result<()> {
        self.add(material, box_bevel(min, max, low, high, chamfer)?);
        Ok(())
    }

    fn drum(&mut self, material: usize, at: Plane, profile: &[[f64; 2]], flat: Option<f64>) {
        let max = profile.iter().map(|p| p[0]).fold(0.0, f64::max);
        self.add(
            material,
            lathe(at, profile, self.detail.segments(max), flat),
        );
    }

    fn toe_fillet(&mut self, at: Plane, radius: f64, height: f64, axis: usize, outward: f64) {
        let profile = [
            [0.0, 0.0],
            [radius, 0.0],
            [radius * 0.88, height * 0.10],
            [radius * 0.68, height * 0.24],
            [radius * 0.51, height * 0.48],
            [radius * 0.44, height * 0.74],
            [radius * 0.42, height],
            [0.0, height],
        ];
        let travel = axis * 2;
        let scale = 0.74_f32;
        let taper = (-outward * radius * 0.58 / height) as f32;
        let center = at[axis] as f32;
        let mut triangles = lathe(at, &profile, self.detail.segments(radius), None);
        for triangle in &mut triangles {
            for point in &mut triangle.points {
                point[travel] = center + (point[travel] - center) * scale + point[1] * taper;
            }
            if let Some(normals) = &mut triangle.normals {
                for normal in normals {
                    normal[travel] /= scale;
                    normal[1] -= taper * normal[travel];
                    let length = normal[0].hypot(normal[1]).hypot(normal[2]);
                    *normal = normal.map(|component| component / length);
                }
            }
        }
        self.add(self.m.solder, triangles);
    }

    fn fillet(&mut self, at: Plane, radius: f64, height: f64) {
        self.drum(
            self.m.solder,
            at,
            &[
                [radius, 0.0],
                [radius * 0.91, height * 0.13],
                [radius * 0.72, height * 0.28],
                [radius * 0.53, height * 0.52],
                [radius * 0.44, height],
                [0.0, height],
            ],
            None,
        );
    }
}

fn generate(
    kind: Package,
    key: &str,
    footprint: &Footprint,
    placement: &Placement<'_>,
    detail: Detail,
    m: &Materials,
) -> Result<Option<Parts>> {
    let pads = footprint.pads.values().collect::<Vec<_>>();
    let smd = pads
        .iter()
        .all(|p| p.drill.is_none() && p.slot.is_none() && p.opposite != Some(true));
    let through = pads.iter().all(|p| p.drill.is_some() && p.slot.is_none());
    let mut b = Build {
        parts: Vec::new(),
        m,
        detail,
    };
    let extents = |size: [f64; 2]| (size.map(|v| -mm(v) * 0.5), size.map(|v| mm(v) * 0.5));
    match kind {
        Package::Passive { size, resistor } if smd && pads.len() == 2 => {
            let (mut first, mut second) = (pads[0], pads[1]);
            let [mut a, mut c] = [centre(first), centre(second)];
            let axis = usize::from((c[1] - a[1]).abs() > (c[0] - a[0]).abs());
            if a[axis] > c[axis] {
                std::mem::swap(&mut a, &mut c);
                std::mem::swap(&mut first, &mut second);
            }
            let pitch = c[axis] - a[axis];
            if !(mm(size[0]) * 0.55..=mm(size[0]) * 1.35).contains(&pitch)
                || (a[1 - axis] - c[1 - axis]).abs() > mm(0.04)
            {
                return Ok(None);
            }
            let middle: Plane = std::array::from_fn(|i| (a[i] + c[i]) * 0.5);
            let height = mm(size[1] * if resistor { 0.42 } else { 0.65 });
            let mut half = [mm(size[1]) * 0.5; 2];
            half[axis] = mm(size[0]) * 0.5;
            let min = std::array::from_fn(|i| middle[i] - half[i]);
            let max = std::array::from_fn(|i| middle[i] + half[i]);
            let cap = mm(size[0]) * 0.19;
            let mut core_min = min;
            let mut core_max = max;
            core_min[axis] += cap * 0.9;
            core_max[axis] -= cap * 0.9;
            b.bevel(
                if resistor { m.resistor } else { m.ceramic },
                core_min,
                core_max,
                mm(0.045),
                height,
                mm(0.045),
            )?;
            let mut left = max;
            left[axis] = min[axis] + cap;
            let mut right = min;
            right[axis] = max[axis] - cap;
            for (lo, hi, p, dir, pad) in [(min, left, a, -1.0, first), (right, max, c, 1.0, second)]
            {
                b.bevel(m.terminal, lo, hi, 0.0, height + mm(0.015), mm(0.045))?;
                let mut toe = p;
                toe[axis] = if dir < 0.0 { lo[axis] } else { hi[axis] };
                let radius = metres(f64::from(pad.diameter)) * 0.5 - (toe[axis] - p[axis]).abs();
                if radius > mm(0.065) {
                    b.toe_fillet(
                        toe,
                        radius.min(mm(size[1]) * 0.43),
                        height * 0.32,
                        axis,
                        dir,
                    );
                }
            }
        }
        Package::Gullwing {
            mut size,
            pins,
            sides,
        } if smd && pads.len() == pins => {
            let ft232 = footprint.id == "FT232RL" && footprint.revision == 1;
            if ft232 {
                size = [5.3, 10.2, 1.75];
            }
            let (min, max) = extents([size[0], size[1]]);
            let height = mm(size[2]);
            let standoff = if ft232 { mm(0.1) } else { mm(0.08) };
            let mut terminals = Vec::new();
            let mut side_counts = [0; 4];
            for pad in &pads {
                let p = centre(pad);
                let axis = usize::from(sides == 4 && p[1].abs() / max[1] > p[0].abs() / max[0]);
                let reach = p[axis].abs() - max[axis] + mm(0.15);
                if reach < mm(0.12) || reach > mm(2.3) || p[1 - axis].abs() > max[1 - axis] {
                    return Ok(None);
                }
                side_counts[axis * 2 + usize::from(p[axis] > 0.0)] += 1;
                let width = (metres(f64::from(pad.diameter)) * 0.69).clamp(mm(0.11), mm(0.46));
                terminals.push((p, axis, reach, width, pad));
            }
            if side_counts[..sides].contains(&0) {
                return Ok(None);
            }
            b.bevel(m.epoxy, min, max, standoff, standoff + height, mm(0.14))?;
            for (p, axis, reach, width, pad) in terminals {
                let sign = p[axis].signum();
                b.add(
                    m.terminal,
                    lead(
                        p,
                        axis,
                        sign,
                        reach,
                        width,
                        standoff + height * 0.37,
                        mm(0.13),
                    ),
                );
                let limit = metres(f64::from(pad.diameter)) * 0.45;
                if limit >= mm(0.07) {
                    let mut toe = p;
                    let shift = width * 0.57;
                    toe[axis] += sign * shift;
                    b.toe_fillet(toe, limit, mm(0.11), axis, sign);
                }
            }
            if ft232 {
                b.drum(
                    m.plastic,
                    [min[0] + mm(0.57), min[1] + mm(0.66)],
                    &[
                        [mm(0.33), standoff + height + mm(0.001)],
                        [0.0, standoff + height + mm(0.001)],
                    ],
                    None,
                );
            }
        }
        Package::Leadless { size, pins, balls }
            if smd && (pins..=pins + 1).contains(&pads.len()) =>
        {
            let (min, max) = extents([size[0], size[1]]);
            if pads.iter().any(|p| {
                let c = centre(p);
                (0..2).any(|i| c[i].abs() > max[i] + mm(0.5))
            }) {
                return Ok(None);
            }
            let standoff = if balls { mm(0.25) } else { mm(0.055) };
            b.bevel(
                m.epoxy,
                min,
                max,
                standoff,
                standoff + mm(size[2]),
                mm(0.09),
            )?;
            for pad in pads {
                let p = centre(pad);
                let r = metres(f64::from(pad.diameter)) * 0.43;
                if balls {
                    b.drum(
                        m.solder,
                        p,
                        &[
                            [0.0, 0.0],
                            [r * 0.65, 0.0],
                            [r, standoff * 0.50],
                            [r * 0.66, standoff],
                            [0.0, standoff],
                        ],
                        None,
                    );
                } else {
                    b.bevel(
                        m.terminal,
                        p.map(|v| v - r),
                        p.map(|v| v + r),
                        0.0,
                        standoff + mm(0.015),
                        mm(0.015),
                    )?;
                }
            }
        }
        Package::Dip { pins } if through && pads.len() == pins => {
            let (min, max) = extents([6.4, pins as f64 * 1.27 + 0.5]);
            if pads.iter().any(|p| {
                let [x, z] = centre(p);
                x.abs() < max[0] || x.abs() > max[0] + mm(2.0) || z.abs() > max[1]
            }) {
                return Ok(None);
            }
            b.bevel(m.epoxy, min, max, mm(0.35), mm(3.4), mm(0.23))?;
            for pad in pads {
                let p = centre(pad);
                let mut tip = p;
                tip[0] = p[0].signum() * max[0] * 0.98;
                let r = mm(0.23).min(metres(f64::from(pad.drill.unwrap_or_default())) * 0.32);
                through_pin(&mut b, p, r, mm(1.4), pad, placement.stack)?;
                b.bevel(
                    m.terminal,
                    [tip[0].min(p[0]) - r, p[1] - r],
                    [tip[0].max(p[0]) + r, p[1] + r],
                    mm(1.1),
                    mm(1.4),
                    mm(0.035),
                )?;
            }
        }
        Package::Header { female, rows, pins } if through && pads.len() == rows * pins => {
            let centres = pads.iter().map(|p| centre(p)).collect::<Vec<_>>();
            let min: Plane =
                std::array::from_fn(|i| centres.iter().map(|p| p[i]).fold(f64::INFINITY, f64::min));
            let max: Plane = std::array::from_fn(|i| {
                centres
                    .iter()
                    .map(|p| p[i])
                    .fold(f64::NEG_INFINITY, f64::max)
            });
            if centres.iter().enumerate().any(|(i, p)| {
                centres[..i]
                    .iter()
                    .any(|q| (p[0] - q[0]).hypot(p[1] - q[1]) < mm(1.55))
            }) {
                return Ok(None);
            }
            let half = mm(1.15);
            let high = if female { mm(6.5) } else { mm(2.5) };
            let holes = if female {
                centres
                    .iter()
                    .map(|p| rectangle(p.map(|v| v - mm(0.44)), p.map(|v| v + mm(0.44))))
                    .collect()
            } else {
                vec![]
            };
            b.add(
                m.plastic,
                volume(
                    rectangle(min.map(|v| v - half), max.map(|v| v + half)),
                    holes,
                    mm(0.16),
                    high,
                )?
                .into_iter()
                .map(Into::into),
            );
            for (p, pad) in centres.into_iter().zip(pads) {
                let r = mm(0.31).min(metres(f64::from(pad.drill.unwrap_or_default())) * 0.31);
                through_pin(
                    &mut b,
                    p,
                    r,
                    if female { mm(1.25) } else { high },
                    pad,
                    placement.stack,
                )?;
                if !female {
                    b.bevel(
                        m.gold,
                        p.map(|v| v - r),
                        p.map(|v| v + r),
                        high,
                        high + mm(5.5),
                        mm(0.10),
                    )?;
                }
            }
        }
        Package::Led if through && pads.len() == 2 => {
            let a = footprint.pads.get("A").map(centre);
            let k = footprint.pads.get("K").map(centre);
            let (Some(a), Some(k)) = (a, k) else {
                return Ok(None);
            };
            if (k[0] - a[0] - mm(2.54)).abs() > mm(0.06) || (k[1] - a[1]).abs() > mm(0.06) {
                return Ok(None);
            }
            let middle = [(a[0] + k[0]) * 0.5, a[1]];
            // Kingbright WP7113ID, package drawing: 8.6 mm tall, 5 mm lens,
            // 5.9 mm flange, 1 mm flange thickness, 0.5 mm square leads.
            let base = mm(1.0);
            let radius = mm(2.50);
            let dome_base = base + mm(8.6) - radius;
            let mut lens = vec![
                [0.0, base],
                [mm(2.95), base],
                [mm(2.95), base + mm(0.94)],
                [radius, base + mm(1.0)],
                [radius, dome_base],
            ];
            let bands = detail.segments(radius) / 4;
            for i in 1..=bands {
                let theta = i as f64 * std::f64::consts::FRAC_PI_2 / bands as f64;
                lens.push([
                    if i == bands {
                        0.0
                    } else {
                        radius * theta.cos()
                    },
                    dome_base + radius * theta.sin(),
                ]);
            }
            b.drum(m.lens, middle, &lens, Some(mm(2.6)));
            for (p, pad) in [(a, &footprint.pads["A"]), (k, &footprint.pads["K"])] {
                through_pin(&mut b, p, mm(0.25), base + mm(1.62), pad, placement.stack)?;
            }
            b.drum(
                m.lens_interior,
                k,
                &[
                    [0.0, base + mm(1.52)],
                    [mm(0.33), base + mm(1.52)],
                    [mm(0.58), base + mm(2.12)],
                    [mm(0.36), base + mm(2.12)],
                    [mm(0.18), base + mm(1.68)],
                    [0.0, base + mm(1.68)],
                ],
                None,
            );
        }
        Package::Power { size, through: th }
            if (th && through || !th && smd) && (2..=5).contains(&pads.len()) =>
        {
            let (min, max) = extents([size[0], size[1]]);
            b.bevel(m.epoxy, min, max, mm(0.14), mm(size[2]), mm(0.12))?;
            b.bevel(
                m.nickel,
                [max[0] - mm(0.5), min[1] + mm(0.45)],
                [max[0] + mm(0.08), max[1] - mm(0.45)],
                mm(0.08),
                mm(size[2] * 0.91),
                mm(0.04),
            )?;
            for pad in pads {
                let p = centre(pad);
                if th {
                    let r = mm(0.24).min(metres(f64::from(pad.drill.unwrap_or_default())) * 0.32);
                    through_pin(&mut b, p, r, mm(2.2), pad, placement.stack)?;
                } else {
                    let axis = usize::from(p[1].abs() / max[1] > p[0].abs() / max[0]);
                    let reach = p[axis].abs() - max[axis] + mm(0.1);
                    if reach < mm(0.16) {
                        continue;
                    }
                    b.add(
                        m.terminal,
                        lead(
                            p,
                            axis,
                            p[axis].signum(),
                            reach,
                            mm(0.32),
                            mm(0.56),
                            mm(0.13),
                        ),
                    );
                    b.fillet(p, metres(f64::from(pad.diameter)) * 0.39, mm(0.13));
                }
            }
        }
        Package::Connector { kind } => {
            let Some(body) = &footprint.geometry.body else {
                return Ok(None);
            };
            if pads.len() < 2 {
                return Ok(None);
            }
            connector(&mut b, kind, body, &pads, placement.stack)?;
        }
        Package::MetalCan | Package::Inductor | Package::Diode | Package::SmdLed => {
            let dimensions = footprint.geometry.body.as_ref().map(body_box).or_else(|| {
                let size = match key {
                    "CRYSTAL-3225" | "OSCILLATOR-3225" => [3.2, 2.5, 0.82],
                    "SOD-123" => [2.75, 1.6, 1.05],
                    "SOD-323" => [1.7, 1.23, 0.9],
                    "SMA" => [4.5, 2.65, 2.0],
                    "SMB" => [4.6, 3.6, 2.2],
                    "SMC" => [7.0, 6.0, 2.5],
                    "LED-0603" => [1.6, 0.8, 0.58],
                    "LED-0805" => [2.0, 1.25, 0.75],
                    "LED-1206" => [3.2, 1.6, 1.08],
                    _ => return None,
                };
                let (min, max) = extents([size[0], size[1]]);
                Some((min, max, mm(size[2])))
            });
            let Some((min, max, h)) = dimensions else {
                return Ok(None);
            };
            if !(2..=8).contains(&pads.len()) {
                return Ok(None);
            }
            let centre_body: Plane = std::array::from_fn(|i| (min[i] + max[i]) * 0.5);
            if key == "ELECTROLYTIC-RADIAL" && through {
                let r = (max[0] - min[0]).min(max[1] - min[1]) * 0.5;
                b.drum(
                    m.epoxy,
                    centre_body,
                    &[[0.0, mm(0.1)], [r, mm(0.1)], [r, h * 0.93], [r * 0.96, h]],
                    None,
                );
                b.drum(
                    m.nickel,
                    centre_body,
                    &[
                        [r * 0.96, h],
                        [r * 0.91, h + mm(0.025)],
                        [0.0, h + mm(0.025)],
                    ],
                    None,
                );
            } else {
                let material = match kind {
                    Package::MetalCan => m.nickel,
                    Package::SmdLed => m.ceramic,
                    _ => m.epoxy,
                };
                let top = if matches!(kind, Package::SmdLed) {
                    h * 0.36
                } else {
                    h
                };
                b.bevel(material, min, max, mm(0.065), top, mm(0.08))?;
                if matches!(kind, Package::SmdLed) {
                    let r = (max[0] - min[0]).min(max[1] - min[1]) * 0.44;
                    b.drum(
                        m.lens,
                        centre_body,
                        &[
                            [0.0, top],
                            [r, top],
                            [r * 0.9, h * 0.65],
                            [r * 0.62, h * 0.9],
                            [0.0, h],
                        ],
                        None,
                    );
                }
            }
            for pad in pads {
                let p = centre(pad);
                if let Some(drill) = pad.drill {
                    through_pin(
                        &mut b,
                        p,
                        mm(0.30).min(metres(f64::from(drill)) * 0.31),
                        mm(0.4),
                        pad,
                        placement.stack,
                    )?;
                } else {
                    let r = mm(0.26).min(metres(f64::from(pad.diameter)) * 0.34);
                    if r > 0.0 {
                        b.bevel(
                            m.terminal,
                            p.map(|v| v - r),
                            p.map(|v| v + r),
                            0.0,
                            mm(0.15),
                            mm(0.023),
                        )?;
                    }
                }
            }
        }
        _ => return Ok(None),
    }
    Ok(Some(b.parts))
}

fn through_pin(
    b: &mut Build<'_>,
    at: Plane,
    r: f64,
    high: f64,
    pad: &PadSpec,
    stack: Stack,
) -> Result<()> {
    let opposite = -2.0 * stack.surface();
    b.bevel(
        b.m.terminal,
        at.map(|v| v - r),
        at.map(|v| v + r),
        opposite - mm(0.80),
        high,
        mm(0.05),
    )?;
    if let Some(drill) = pad.drill {
        let bore = metres(f64::from(drill)) * 0.5;
        let outer = metres(f64::from(pad.diameter)) * 0.46;
        if pad.shape.is_none() && pad.a == pad.b && outer > bore + mm(0.035) {
            let mut solder = ring(at, r * 1.45, outer, 0.0, mm(0.19), b.detail.segments(outer));
            for triangle in &mut solder {
                triangle
                    .points
                    .iter_mut()
                    .for_each(|p| p[1] = opposite as f32 - p[1]);
                triangle.points.swap(1, 2);
                if let Some(normals) = &mut triangle.normals {
                    normals.iter_mut().for_each(|n| n[1] = -n[1]);
                    normals.swap(1, 2);
                }
            }
            b.add(b.m.solder, solder);
        }
    }
    Ok(())
}

fn connector(
    b: &mut Build<'_>,
    kind: Connector,
    body: &Body,
    pads: &[&PadSpec],
    stack: Stack,
) -> Result<()> {
    let (min, max, h) = body_box(body);
    let center: Plane = std::array::from_fn(|i| (min[i] + max[i]) * 0.5);
    let floor = mm(0.08);
    let wall = ((max[0] - min[0]).min(max[1] - min[1]) * 0.11).min(mm(0.48));
    let metal = matches!(kind, Connector::UsbC | Connector::MicroUsb | Connector::Sd);
    if matches!(kind, Connector::Switch | Connector::Encoder) {
        let base = h * 0.57;
        b.bevel(b.m.plastic, min, max, floor, base, wall * 0.45)?;
        let radius = (max[0] - min[0]).min(max[1] - min[1]) * 0.28;
        b.drum(
            if matches!(kind, Connector::Encoder) {
                b.m.nickel
            } else {
                b.m.plastic
            },
            center,
            &[
                [0.0, base],
                [radius, base],
                [radius, h - wall * 0.35],
                [radius * 0.9, h],
                [0.0, h],
            ],
            None,
        );
    } else if matches!(kind, Connector::Barrel) {
        let r = (max[0] - min[0]).min(max[1] - min[1]) * 0.44;
        b.drum(
            b.m.plastic,
            center,
            &[
                [0.0, floor],
                [r, floor],
                [r, h],
                [r * 0.70, h],
                [r * 0.70, h * 0.35],
                [0.0, h * 0.35],
            ],
            None,
        );
        b.drum(
            b.m.nickel,
            center,
            &[
                [0.0, h * 0.35],
                [r * 0.18, h * 0.35],
                [r * 0.18, h * 0.81],
                [0.0, h * 0.81],
            ],
            None,
        );
    } else {
        let mat = if metal { b.m.nickel } else { b.m.plastic };
        let [x, z] = min;
        let [r, f] = max;
        let roof = matches!(kind, Connector::UsbC | Connector::MicroUsb | Connector::Sd);
        // The footprint's local -Y edge is the opening.
        for (lo, hi) in [
            (min, [x + wall, f]),
            ([r - wall, z], max),
            ([x + wall, f - wall], [r - wall, f]),
        ] {
            b.bevel(mat, lo, hi, floor, h, wall * 0.23)?;
        }
        if roof {
            for (lo, hi) in [(floor, floor + wall), (h - wall, h)] {
                b.bevel(
                    mat,
                    [x + wall, z],
                    [r - wall, f - wall],
                    lo,
                    hi,
                    wall * 0.15,
                )?;
            }
            if !matches!(kind, Connector::Sd) {
                b.bevel(
                    b.m.plastic,
                    [x + wall * 1.9, z + wall],
                    [r - wall * 1.9, f - wall],
                    h * 0.40,
                    h * 0.60,
                    wall * 0.15,
                )?;
            }
        }
    }
    for pad in pads {
        let p = centre(pad);
        if let Some(drill) = pad.drill {
            through_pin(
                b,
                p,
                mm(0.29).min(metres(f64::from(drill)) * 0.31),
                h * 0.70,
                pad,
                stack,
            )?;
        } else if pad.slot.is_none() {
            let radius = mm(0.32).min(metres(f64::from(pad.diameter)) * 0.35);
            if radius > 0.0 {
                b.bevel(
                    b.m.gold,
                    p.map(|v| v - radius),
                    p.map(|v| v + radius),
                    0.0,
                    floor + mm(0.04),
                    mm(0.02),
                )?;
                b.fillet(p, radius, mm(0.075));
            }
        }
    }
    Ok(())
}
