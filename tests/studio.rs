use etchline::engine::Engine;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

struct Workspace(PathBuf);

impl Workspace {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("etchline-studio-{name}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn project(&self, name: &str, fixture: &str) -> (Engine, PathBuf) {
        let path = self.0.join(format!("{name}.etch"));
        let engine = Engine::new(&path, Some(self.0.join(name)));
        let edits: Value = serde_json::from_str(fixture).unwrap();
        engine
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap();
        (engine, path)
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
}

fn get(reply: &Value, key: &str) -> Vec<u8> {
    fs::read(Path::new(reply[key].as_str().unwrap())).unwrap()
}

fn read(engine: &Engine, settings: Value) -> (Value, Value, gltf::Gltf) {
    let reply = engine
        .call(
            "export",
            json!({"revision":1,"format":"glb","render":settings}),
        )
        .unwrap();
    let report = serde_json::from_slice(&get(&reply, "report")).unwrap();
    let doc = gltf::Gltf::from_slice(&get(&reply, "glb")).unwrap();
    (reply, report, doc)
}

type Point = [f32; 3];

fn points(doc: &gltf::Gltf, name: &str, material: &str) -> Vec<Point> {
    let node = doc.nodes().find(|node| node.name() == Some(name)).unwrap();
    let mesh = node.mesh().unwrap();
    mesh.primitives()
        .filter(|p| p.material().name() == Some(material))
        .flat_map(|p| {
            p.reader(|_| doc.blob.as_deref())
                .read_positions()
                .unwrap()
                .map(|p| transform(node.transform().matrix(), p))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn transform(matrix: [[f32; 4]; 4], point: Point) -> Point {
    std::array::from_fn(|axis| {
        matrix[3][axis] + (0..3).map(|i| matrix[i][axis] * point[i]).sum::<f32>()
    })
}

fn bounds(vertices: &[Point]) -> (Point, Point) {
    (
        std::array::from_fn(|i| vertices.iter().map(|p| p[i]).reduce(f32::min).unwrap()),
        std::array::from_fn(|i| vertices.iter().map(|p| p[i]).reduce(f32::max).unwrap()),
    )
}

fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 2e-6, "{a} versus {b}");
}

fn validate_indexed(doc: &gltf::Gltf, report: &Value) -> Vec<Point> {
    let mut count = 0;
    let mut vertex_count = 0;
    for mesh in doc.meshes() {
        for primitive in mesh.primitives() {
            let reader = primitive.reader(|_| doc.blob.as_deref());
            let vertices = reader.read_positions().unwrap().collect::<Vec<_>>();
            let normals = reader.read_normals().unwrap().collect::<Vec<_>>();
            let indices = reader
                .read_indices()
                .unwrap()
                .into_u32()
                .collect::<Vec<_>>();
            assert_eq!(vertices.len(), normals.len());
            assert!(indices.len().is_multiple_of(3));
            assert!(vertices.iter().flatten().all(|v| v.is_finite()));
            for face in indices.as_chunks::<3>().0 {
                let [a, b, c] = face.map(|i| vertices[i as usize]);
                let u: Point = std::array::from_fn(|i| b[i] - a[i]);
                let v: Point = std::array::from_fn(|i| c[i] - a[i]);
                let n: Point = std::array::from_fn(|i| {
                    u[(i + 1) % 3] * v[(i + 2) % 3] - v[(i + 1) % 3] * u[(i + 2) % 3]
                });
                for i in face {
                    let normal = normals[*i as usize];
                    assert!((normal.into_iter().map(|s| s * s).sum::<f32>() - 1.0).abs() < 2e-3);
                    assert!(normal.into_iter().zip(n).map(|(a, b)| a * b).sum::<f32>() > 0.0);
                }
            }
            count += indices.len() / 3;
            vertex_count += vertices.len();
        }
    }
    assert_eq!(report["mesh"]["vertices"], vertex_count);
    assert_eq!(report["mesh"]["triangles"], count);
    assert!(vertex_count < count * 3);
    doc.nodes()
        .flat_map(|node| {
            let matrix = node.transform().matrix();
            node.mesh().into_iter().flat_map(move |mesh| {
                mesh.primitives().flat_map(move |primitive| {
                    primitive
                        .reader(|_| doc.blob.as_deref())
                        .read_positions()
                        .unwrap()
                        .map(move |point| transform(matrix, point))
                })
            })
        })
        .collect()
}

#[test]
fn ssop_leads_match_native_pads_and_camera_includes_assembly() {
    let workspace = Workspace::new("ssop");
    let (engine, path) = workspace.project("uart", include_str!("../fixtures/usb-uart.json"));
    let snapshot = fs::read(&path).unwrap();
    let (reply, report, doc) = read(&engine, json!({}));
    let all = validate_indexed(&doc, &report);
    assert_eq!(report["component_models"]["parametric"]["U1"], "SSOP-28");
    assert_eq!(
        report["component_models"]["bare_terminations"],
        json!(["J1", "J2"])
    );
    let body = points(&doc, "top/body/U1", "Molded epoxy");
    let (min, max) = bounds(&body);
    close(max[0] - min[0], 0.0053);
    close(max[2] - min[2], 0.0102);
    close(min[1], 0.000935);
    let terminals = points(&doc, "top/body/U1", "Tin plated terminals");
    let solder = points(&doc, "top/body/U1", "Reflow solder");
    for i in 0..14 {
        let z = 0.013 + (i as f32 - 6.5) * 0.00065;
        for sign in [-1.0, 1.0] {
            let x = 0.017 + sign * 0.002975;
            assert!(terminals.iter().any(|p| (p[0] - x).abs() < 0.00037
                && (p[2] - z).abs() < 0.00013
                && (p[1] - 0.000835).abs() < 1e-7));
            assert!(solder.iter().any(|p| (p[0] - x).abs() < 0.00017
                && (p[2] - z).abs() < 0.00017
                && p[1] > 0.00086));
        }
    }
    for node in doc
        .nodes()
        .filter(|n| matches!(n.name(), Some("Isometric" | "Top" | "Bottom" | "Low angle")))
    {
        let camera = node.camera().unwrap();
        let gltf::camera::Projection::Orthographic(view) = camera.projection() else {
            panic!("orthographic camera")
        };
        let [right, up, back, eye] = node.transform().matrix();
        let project =
            |p: Point, axis: [f32; 4]| (0..3).map(|i| (p[i] - eye[i]) * axis[i]).sum::<f32>();
        for &p in &all {
            assert!(project(p, right).abs() < view.xmag());
            assert!(project(p, up).abs() < view.ymag());
            assert!((view.znear()..view.zfar()).contains(&-project(p, back)));
        }
    }
    let glb = get(&reply, "glb");
    let report_bytes = get(&reply, "report");
    let (second, _, _) = read(&engine, json!({}));
    assert_eq!(glb, get(&second, "glb"));
    assert_eq!(report_bytes, get(&second, "report"));
    assert_eq!(fs::read(path).unwrap(), snapshot);
}

#[test]
fn board_profiles_drills_mask_and_bottom_legend_are_geometric() {
    let workspace = Workspace::new("layers");
    let (engine, _) = workspace.project("profile", include_str!("../fixtures/broader-render.json"));
    let (_, report, doc) = read(
        &engine,
        json!({"preset":"high","view":"bottom","solder_mask":"matte_black",
        "surface_finish":"hasl","board_thickness_mm":2.0,"copper_thickness_um":70}),
    );
    validate_indexed(&doc, &report);
    assert_eq!(report["layers"]["plated_barrels"], 4);
    let (min, max) = bounds(&points(&doc, "Board", "FR-4 glass epoxy"));
    close(max[1] - min[1], 0.002);
    let plating = points(&doc, "Board", "HASL finish");
    assert!(
        plating
            .iter()
            .any(|p| (p[0] - 0.031).abs() < 0.00045 && (p[2] - 0.007).abs() < 0.0011)
    );
    assert!(
        !plating
            .iter()
            .any(|p| (p[0] - 0.004).abs() < 0.00161 && (p[2] - 0.004).abs() < 0.00161)
    );
    let ink = points(&doc, "bottom/silk/underside", "Printed legend");
    assert!(ink.iter().all(|p| p[1] < -0.00107));
    let (min, max) = bounds(&ink);
    assert!(min[0] < 0.025 && max[0] < 0.0251);
    let (min, max) = bounds(&points(&doc, "top/body/D1", "Red LED epoxy lens"));
    close(max[1] - min[1], 0.0086);
    close(max[2] - min[2], 0.0059);
    let lens = doc
        .materials()
        .find(|m| m.name() == Some("Red LED epoxy lens"))
        .unwrap();
    assert!(lens.pbr_metallic_roughness().roughness_factor() < 0.3);
    assert!(
        doc.extensions_used()
            .any(|name| name == "KHR_materials_transmission")
    );
    let (_, draft, _) = read(&engine, json!({"preset":"draft","view":"bottom"}));
    assert!(report["mesh"]["triangles"].as_u64() > draft["mesh"]["triangles"].as_u64());
    let (_, bare, doc) = read(&engine, json!({"view":"substrate"}));
    assert_eq!(bare["model_coverage"]["parametric"], 0);
    assert_eq!(doc.meshes().count(), 1);
    assert!(
        engine
            .call("export", json!({"format":"glb","render":{"width":3840}}))
            .is_err()
    );
}

#[test]
fn passive_metallization_follows_bottom_mirroring_and_rotation() {
    let workspace = Workspace::new("sides");
    let (engine, _) = workspace.project(
        "board",
        include_str!("../fixtures/imports/visual-sides.json"),
    );
    let (_, report, doc) = read(&engine, json!({"view":"bottom"}));
    validate_indexed(&doc, &report);
    let instances = doc
        .nodes()
        .filter(|node| matches!(node.name(), Some("top/body/T1" | "bottom/body/B1")))
        .map(|node| node.mesh().unwrap().index())
        .collect::<Vec<_>>();
    assert_eq!(instances.len(), 2);
    assert_eq!(instances[0], instances[1]);
    for (name, x, z, sign) in [
        ("top/body/T1", 0.004, 0.005, 1.0),
        ("bottom/body/B1", 0.014, 0.009, -1.0),
    ] {
        let (min, max) = bounds(&points(&doc, name, "Capacitor ceramic"));
        close((min[0] + max[0]) * 0.5, x);
        close((min[2] + max[2]) * 0.5, z);
        assert!((sign * min[1]).min(sign * max[1]) >= 0.000835);
        let ends = points(&doc, name, "Tin plated terminals");
        for pin in [-1.0, 1.0] {
            assert!(
                ends.iter()
                    .any(|p| (p[2] - z - pin * 0.00095).abs() < 0.00011
                        && (p[1] - sign * 0.000835).abs() < 1e-7)
            );
        }
    }
}

#[test]
fn dimensional_package_keys_resolve_with_compatible_pad_patterns() {
    let workspace = Workspace::new("package-audit");
    let (engine, _) = workspace.project(
        "packages",
        include_str!("../fixtures/studio-package-audit.json"),
    );
    let (_, report, doc) = read(&engine, json!({}));
    validate_indexed(&doc, &report);
    let modeled = report["component_models"]["parametric"]
        .as_object()
        .unwrap();
    assert_eq!(modeled.len(), 36);
    let distinct: std::collections::BTreeSet<_> = modeled.values().map(Value::as_str).collect();
    assert_eq!(distinct.len(), 36);
    assert_eq!(report["component_models"]["missing"], json!(["X1"]));
}
