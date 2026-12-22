use etchline::engine::Engine;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

struct Run(PathBuf);

impl Run {
    fn new(label: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("etchline-solid-{label}-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        Self(folder)
    }

    fn engine(&self) -> Engine {
        Engine::new(self.0.join("board.etch"), Some(self.0.join("artifacts")))
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn artifact(reply: &Value, kind: &str) -> PathBuf {
    reply[kind].as_str().unwrap().into()
}

type Vertex = [f32; 3];
type Triangle = [Vertex; 3];

fn stl(path: &Path) -> Vec<Triangle> {
    let bytes = fs::read(path).unwrap();
    let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
    assert_eq!(bytes.len(), 84 + count * 50);
    bytes[84..]
        .as_chunks::<50>()
        .0
        .iter()
        .map(|record| {
            let vector = |offset| {
                std::array::from_fn(|i| {
                    let start = offset + i * 4;
                    f32::from_le_bytes(record[start..start + 4].try_into().unwrap())
                })
            };
            let normal: Vertex = vector(0);
            assert!((normal.iter().map(|n| n * n).sum::<f32>() - 1.0).abs() < 1e-5);
            let [a, b, c] = [vector(12), vector(24), vector(36)];
            let [x, y, z]: Vertex = std::array::from_fn(|i| b[i] - a[i]);
            let [u, v, w]: Vertex = std::array::from_fn(|i| c[i] - a[i]);
            let dot = [y * w - z * v, z * u - x * w, x * v - y * u]
                .into_iter()
                .zip(normal)
                .map(|(a, b)| a * b)
                .sum::<f32>();
            assert!(dot > 0.0, "normal and facet winding disagree");
            assert_eq!(&record[48..], &[0, 0]);
            [a, b, c]
        })
        .collect()
}

fn bounds(triangles: &[Triangle]) -> [Vertex; 2] {
    let mut result = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];
    for vertex in triangles.iter().flatten() {
        for (axis, value) in vertex.iter().copied().enumerate() {
            result[0][axis] = result[0][axis].min(value);
            result[1][axis] = result[1][axis].max(value);
        }
    }
    result
}

fn closed(triangles: &[Triangle], expected_holes: i32) {
    let mut edges = BTreeMap::new();
    let mut vertices = std::collections::BTreeSet::new();
    let mut signed_volume = 0.0f64;
    for &triangle in triangles {
        let [a, b, c] = triangle.map(|point| point.map(f64::from));
        signed_volume += (a[0] * (b[1] * c[2] - b[2] * c[1])
            + a[1] * (b[2] * c[0] - b[0] * c[2])
            + a[2] * (b[0] * c[1] - b[1] * c[0]))
            / 6.0;
        let points = triangle.map(|v| v.map(|f| if f == 0.0 { 0 } else { f.to_bits() }));
        vertices.extend(points);
        for (a, b) in [
            (points[0], points[1]),
            (points[1], points[2]),
            (points[2], points[0]),
        ] {
            let entry = edges
                .entry(if a < b { [a, b] } else { [b, a] })
                .or_insert([0, 0]);
            entry[usize::from(a > b)] += 1;
        }
    }
    let bad = edges.values().filter(|count| **count != [1, 1]).count();
    assert_eq!(bad, 0, "open or inconsistently wound edges");
    assert!(signed_volume > 0.0, "board faces point inward");
    assert_eq!(
        vertices.len() as i32 - edges.len() as i32 + triangles.len() as i32,
        2 - 2 * expected_holes
    );
}

fn usb(engine: &Engine) {
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    engine
        .call("apply", json!({"revision":1,"route":"route"}))
        .unwrap();
    assert_eq!(
        engine.call("inspect", json!({"revision":2})).unwrap()["ok"],
        true
    );
}

#[test]
fn binary_stl_preserves_usb_board_and_history() {
    let run = Run::new("stl");
    let engine = run.engine();
    usb(&engine);
    let export = |revision, board_only| {
        engine
            .call(
                "export",
                json!({"format":"stl","revision":revision,"board_only":board_only}),
            )
            .unwrap()
    };
    let bare = artifact(&export(2, true), "stl");
    let mesh = stl(&bare);
    let [min, max] = bounds(&mesh);
    assert_eq!(min, [0.0; 3]);
    for (actual, expected) in max.into_iter().zip([38.0, 27.0, 1.6]) {
        assert!((actual - expected).abs() < 1e-5);
    }
    for (revision, triangles) in [
        (2, mesh.clone()),
        (1, stl(&artifact(&export(1, true), "stl"))),
    ] {
        etchline::project::with_project(&run.0.join("board.etch"), false, |project| {
            let board = project.board(revision)?;
            let drills: Vec<_> = etchline::geometry::items(board)
                .iter()
                .filter_map(|item| item.drill.map(|d| (item.copper.a, d)))
                .chain(board.holes.values().map(|hole| (hole.at, hole.diameter)))
                .collect();
            closed(&triangles, drills.len() as i32);
            for ([x, y], diameter) in drills {
                let center = [x as f32 / 1000.0, 27.0 - y as f32 / 1000.0];
                let radius = diameter as f32 / 2000.0;
                let walls = triangles
                    .iter()
                    .filter(|face| {
                        let levels = bounds(&[**face]);
                        levels[0][2] < 0.000_01
                            && (levels[1][2] - 1.6).abs() < 0.000_01
                            && face.iter().all(|v| {
                                ((v[0] - center[0]).hypot(v[1] - center[1]) - radius).abs()
                                    < 0.000_01
                            })
                    })
                    .count();
                assert_eq!(walls, 64, "drill at {center:?} with radius {radius}");
            }
            Ok(())
        })
        .unwrap();
    }
    let assembled = export(2, false);
    assert_eq!(assembled["missing_component_models"], json!(["J1", "J2"]));
    assert!(stl(&artifact(&assembled, "stl")).len() > mesh.len());
    let first = fs::read(&bare).unwrap();
    assert_eq!(bare, artifact(&export(2, true), "stl"));
    assert_eq!(first, fs::read(&bare).unwrap());
}

fn obj(path: &Path) -> Vec<(String, Vec<Triangle>)> {
    let (objects, materials) = tobj::load_obj(
        path,
        &tobj::LoadOptions {
            triangulate: true,
            single_index: true,
            ..Default::default()
        },
    )
    .unwrap();
    let materials = materials.unwrap();
    objects
        .into_iter()
        .map(|object| {
            let mesh = object.mesh;
            let material = &materials[mesh.material_id.unwrap()];
            assert!(material.diffuse.is_some());
            let points = mesh.positions.as_chunks::<3>().0;
            let triangles = mesh
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|face| face.map(|i| points[i as usize]))
                .collect();
            (object.name, triangles)
        })
        .collect()
}

fn three_mf(path: &Path) -> Vec<(String, Vec<Triangle>)> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    let part = |zip: &mut zip::ZipArchive<fs::File>, name| {
        let mut text = String::new();
        zip.by_name(name)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        text
    };
    assert_eq!(zip.len(), 3);
    let rels = part(&mut zip, "_rels/.rels");
    let rels = roxmltree::Document::parse(&rels).unwrap();
    let relationship = rels.root_element().first_element_child().unwrap();
    assert_eq!(
        relationship.attribute("Type"),
        Some("http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel")
    );
    let target = relationship
        .attribute("Target")
        .unwrap()
        .trim_start_matches('/');
    let content = part(&mut zip, "[Content_Types].xml");
    assert!(content.contains("application/vnd.ms-package.3dmanufacturing-3dmodel+xml"));
    let model = part(&mut zip, target);
    let doc = roxmltree::Document::parse(&model).unwrap();
    let model = doc.root_element();
    assert_eq!(
        model.tag_name().namespace(),
        Some("http://schemas.microsoft.com/3dmanufacturing/core/2015/02")
    );
    assert_eq!(model.attribute("unit"), Some("millimeter"));
    let child = |tag: &'static str| move |node: &roxmltree::Node<'_, '_>| node.has_tag_name(tag);
    let resources = model.children().find(child("resources")).unwrap();
    let materials = resources.children().find(child("basematerials")).unwrap();
    let colors: Vec<_> = materials
        .children()
        .filter(child("base"))
        .map(|item| {
            let color = item.attribute("displaycolor").unwrap();
            assert_eq!(color.len(), 9);
            u32::from_str_radix(&color[1..], 16).unwrap()
        })
        .collect();
    assert_eq!(colors[0], 0x357965ff);
    let build = model.children().find(child("build")).unwrap();
    let items: BTreeMap<_, _> = build
        .children()
        .filter(child("item"))
        .map(|item| {
            (
                item.attribute("objectid").unwrap(),
                item.attribute("transform"),
            )
        })
        .collect();
    let objects: Vec<_> = resources
        .children()
        .filter(child("object"))
        .map(|object| {
            assert_eq!(object.attribute("pid"), materials.attribute("id"));
            let color = object
                .attribute("pindex")
                .unwrap()
                .parse::<usize>()
                .unwrap();
            assert_ne!(colors[color] & 0xff, 0);
            let mesh = object.children().find(child("mesh")).unwrap();
            let points: Vec<Vertex> = mesh
                .children()
                .find(child("vertices"))
                .unwrap()
                .children()
                .filter(child("vertex"))
                .map(|point| {
                    ["x", "y", "z"].map(|key| point.attribute(key).unwrap().parse().unwrap())
                })
                .collect();
            let triangles = mesh
                .children()
                .find(child("triangles"))
                .unwrap()
                .children()
                .filter(child("triangle"))
                .map(|face| {
                    ["v1", "v2", "v3"]
                        .map(|key| points[face.attribute(key).unwrap().parse::<usize>().unwrap()])
                })
                .collect::<Vec<_>>();
            let transform = items[object.attribute("id").unwrap()];
            let lift = transform.map_or(0.0, |text| {
                let values: Vec<f32> = text
                    .split_whitespace()
                    .map(|v| v.parse().unwrap())
                    .collect();
                assert_eq!(values[..11], [1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0.]);
                values[11]
            });
            assert!(bounds(&triangles)[0][2] + lift >= 0.0);
            (object.attribute("name").unwrap().into(), triangles)
        })
        .collect();
    assert_eq!(objects.len(), items.len());
    objects
}

fn glb(path: &Path, depth: f32, half_thickness: f32) -> Vec<(String, Vec<Triangle>)> {
    let glb = gltf::Gltf::open(path).unwrap();
    let blob = glb.blob.as_ref().unwrap();
    glb.default_scene()
        .unwrap()
        .nodes()
        .filter_map(|node| {
            let positions: Vec<_> = node
                .mesh()?
                .primitives()
                .flat_map(|primitive| {
                    primitive
                        .reader(|_| Some(blob))
                        .read_positions()
                        .unwrap()
                        .map(|[x, y, z]| {
                            [x * 1000.0, depth - z * 1000.0, y * 1000.0 + half_thickness]
                        })
                })
                .collect();
            Some((
                node.name().unwrap().into(),
                positions.as_chunks::<3>().0.to_vec(),
            ))
        })
        .collect()
}

fn compare_triangles(actual: &[Triangle], expected: &[Triangle]) {
    assert_eq!(actual.len(), expected.len());
    for (&actual, &expected) in actual.iter().zip(expected) {
        for (actual, expected) in actual
            .into_iter()
            .flatten()
            .zip(expected.into_iter().flatten())
        {
            assert!(
                (actual - expected).abs() < 0.000_01,
                "{actual} != {expected}"
            );
        }
    }
}

fn compare_named(actual: &[(String, Vec<Triangle>)], expected: &[(String, Vec<Triangle>)]) {
    assert_eq!(actual.len(), expected.len());
    for ((name, triangles), (expected_name, expected)) in actual.iter().zip(expected) {
        assert_eq!(name, expected_name);
        compare_triangles(triangles, expected);
    }
}

fn verify_parity(artifacts: &[PathBuf], reference: &[(String, Vec<Triangle>)]) {
    let flattened: Vec<_> = reference
        .iter()
        .flat_map(|(_, triangles)| triangles.iter().copied())
        .collect();
    compare_triangles(&stl(&artifacts[0]), &flattened);
    compare_named(&obj(&artifacts[1]), reference);
    compare_named(&three_mf(&artifacts[2]), reference);
}

#[path = "support/mcp.rs"]
mod mcp;

#[test]
fn usb_uart_meshes_over_mcp_match_glb_and_cli() {
    let retained = std::env::var_os("ETCHLINE_MESH_DEMO_DIR").map(PathBuf::from);
    let temporary = retained.is_none().then(|| Run::new("mcp"));
    let root = retained
        .as_ref()
        .unwrap_or_else(|| &temporary.as_ref().unwrap().0);
    if retained.is_some() {
        fs::create_dir(root).expect("use a fresh demonstration directory");
    }
    let project = root.join("usb-uart.etch");
    let artifacts = root.join("artifacts");
    let binary = env!("CARGO_BIN_EXE_etchline");
    let transcript = fs::File::create(root.join("requests.jsonl")).unwrap();
    let mut server = mcp::Session::spawn(binary, &project, &artifacts, Some(transcript));
    let (discovery, size) = server.request("tools/list", json!({}));
    println!("tools/list {size} bytes");
    let tools = discovery.to_string();
    assert!(!tools.contains("\"step\"") && !tools.contains("\"blend\""));
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    let (apply, _) = server.tool("apply", json!({"revision":0,"edits":edits}));
    assert_eq!(apply["revision"], 1);
    let (routed, _) = server.tool("apply", json!({"revision":1,"route":"route"}));
    assert_eq!(routed, json!({"revision":2,"unresolved":[]}));
    let (check, _) = server.tool("inspect", json!({"revision":2}));
    assert_eq!(check["ok"], true);
    let (visual, _) = server.tool("export", json!({"format":"glb","revision":2}));
    let reference = glb(&artifact(&visual, "glb"), 27.0, 0.8);
    let mut meshes = Vec::new();
    for format in ["stl", "obj", "3mf"] {
        let (value, size) = server.tool("export", json!({"format":format,"revision":2}));
        println!("{format} {size} bytes {value}");
        assert_eq!(
            value["approximate_component_bodies"],
            json!(["C1", "C2", "C3", "U1"])
        );
        assert_eq!(value["missing_component_models"], json!(["J1", "J2"]));
        let path = artifact(&value, format);
        meshes.push(path.clone());
        let cli_dir = root.join("cli");
        let output = std::process::Command::new(binary)
            .arg("export")
            .arg(&project)
            .arg("2")
            .arg(cli_dir)
            .arg(format!("--{format}"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            fs::read(artifact(&result, format)).unwrap(),
            fs::read(&path).unwrap()
        );
        if format == "obj" {
            assert_eq!(
                fs::read(artifact(&result, "mtl")).unwrap(),
                fs::read(artifact(&value, "mtl")).unwrap()
            );
        }
    }
    let u1 = reference
        .iter()
        .find(|(name, _)| name == "top/body/U1")
        .unwrap();
    let [low, high] = bounds(&u1.1);
    for (actual, expected) in low
        .into_iter()
        .chain(high)
        .zip([14.35, 8.9, 1.635, 19.65, 19.1, 3.635])
    {
        assert!((actual - expected).abs() < 0.000_01);
    }
    verify_parity(&meshes, &reference);
    let bare = ["stl", "obj", "3mf"].map(|format| {
        let (reply, _) = server.tool(
            "export",
            json!({"format":format,"revision":2,"board_only":true}),
        );
        assert!(reply.get("approximate_component_bodies").is_none());
        artifact(&reply, format)
    });
    verify_parity(&bare, &reference[..1]);
    server.close();
}

#[test]
fn offset_bottom_fixture_preserves_orientation_and_build_lift() {
    let run = Run::new("bottom");
    let engine = run.engine();
    let edits: Value =
        serde_json::from_str(include_str!("../fixtures/imports/visual-sides.json")).unwrap();
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let export = |format| {
        let reply = engine
            .call("export", json!({"format":format,"revision":1}))
            .unwrap();
        artifact(&reply, format)
    };
    let reference = glb(&export("glb"), 15.0, 0.8);
    let bottom = |name| bounds(&reference.iter().find(|(mesh, _)| mesh == name).unwrap().1);
    let body = bottom("bottom/body/B1");
    let mark = bottom("bottom/orientation/B1");
    assert!(mark[1][2] <= body[0][2] && mark[0][2] < body[0][2]);
    assert!(mark[0][0] > (body[0][0] + body[1][0]) / 2.0);
    verify_parity(&["stl", "obj", "3mf"].map(export), &reference);
}

#[test]
fn substrate_mesh_formats_share_offsets_thickness_and_drill_geometry() {
    let run = Run::new("cross-format-board");
    let engine = run.engine();
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[1,2],"max":[11,10]},
                {"op":"set_board_thickness","thickness_mm":2.4},
                {"op":"hole","id":"mount","at":[3,4],"diameter":1.2}
            ]}),
        )
        .unwrap();
    let export = |format| {
        let mut request = json!({"revision":1,"format":format});
        if format != "glb" {
            request["board_only"] = json!(true);
        }
        let reply = engine.call("export", request).unwrap();
        artifact(&reply, format)
    };
    let glb_path = export("glb");
    let reference = glb(&glb_path, 8.0, 1.2);
    let (name, triangles) = reference.first().unwrap();
    assert_eq!(name, "Board");
    let [low, high] = bounds(triangles);
    for (actual, expected) in low
        .into_iter()
        .chain(high)
        .zip([0.0, 0.0, 0.0, 10.0, 8.0, 2.4])
    {
        assert!((actual - expected).abs() < 0.000_01);
    }
    let paths = ["stl", "obj", "3mf"].map(export);
    verify_parity(&paths, &reference);
    let triangles = stl(&paths[0]);
    assert_eq!(bounds(&triangles), [[0.0; 3], [10.0, 8.0, 2.4]]);
    closed(&triangles, 1);
    let center = [2.0, 6.0];
    let radius = 0.6;
    let walls = triangles
        .iter()
        .filter(|face| {
            let levels = bounds(&[**face]);
            levels[0][2] < 0.000_01
                && (levels[1][2] - 2.4).abs() < 0.000_01
                && face.iter().all(|point| {
                    ((point[0] - center[0]).hypot(point[1] - center[1]) - radius).abs() < 0.000_01
                })
        })
        .count();
    assert_eq!(walls, 64);
}

#[test]
fn glb_board_with_curved_cutout_is_open_inside_and_watertight() {
    let run = Run::new("curved-cutout-solid");
    let engine = run.engine();
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{
                "op":"board_profile","outer":[[0,0],[20,0],[20,15],[0,15],[0,0]],
                "cutout_segments":[[
                    {"type":"arc","start":[8,6],"mid":[10,4],"end":[12,6]},
                    {"type":"arc","start":[12,6],"mid":[10,8],"end":[8,6]}
                ]]
            }]}),
        )
        .unwrap();
    let reply = engine
        .call("export", json!({"format":"glb","revision":1}))
        .unwrap();
    let meshes = glb(&artifact(&reply, "glb"), 15.0, 0.8);
    let (name, triangles) = meshes.first().unwrap();
    assert_eq!(name, "Board");
    closed(triangles, 1);
    let center = [10_000.0_f32, 9_000.0_f32];
    let contains_center = |triangle: &Triangle| {
        let [a, b, c] = triangle.map(|point| [point[0] * 1000.0, point[1] * 1000.0]);
        let cross = |p: [f32; 2], q: [f32; 2]| {
            (q[0] - p[0]) * (center[1] - p[1]) - (q[1] - p[1]) * (center[0] - p[0])
        };
        let values = [cross(a, b), cross(b, c), cross(c, a)];
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        area.abs() > 1.0
            && (values.iter().all(|v| *v >= -0.01) || values.iter().all(|v| *v <= 0.01))
    };
    assert!(!triangles.iter().any(contains_center));
}

#[test]
fn curved_profile_offset_slot_frame_replays_preview_fabrication_and_solid() {
    let run = Run::new("curved-profile-offset-slot");
    let engine = run.engine();
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"board_profile","outer_segments":[
                    {"type":"line","start":[2,0],"end":[8,0]},
                    {"type":"arc","start":[8,0],"mid":[9.2,0.4],"end":[10,2]},
                    {"type":"line","start":[10,2],"end":[10,6]},
                    {"type":"arc","start":[10,6],"mid":[9.2,7.6],"end":[8,8]},
                    {"type":"line","start":[8,8],"end":[2,8]},
                    {"type":"arc","start":[2,8],"mid":[0.8,7.6],"end":[0,6]},
                    {"type":"line","start":[0,6],"end":[0,2]},
                    {"type":"arc","start":[0,2],"mid":[0.8,0.4],"end":[2,0]}]},
                {"op":"hole","id":"offset-slot","at":[5,4],"diameter":1,"drill_offset":[0.5,0]}
            ]}),
        )
        .unwrap();
    let preview = engine
        .call("export", json!({"format":"preview","revision":1}))
        .unwrap();
    assert!(
        fs::read(artifact(&preview, "png"))
            .unwrap()
            .starts_with(b"\x89PNG\r\n\x1a\n")
    );
    let fabrication = engine
        .call("export", json!({"format":"fab","revision":1}))
        .unwrap();
    let mut archive =
        zip::ZipArchive::new(fs::File::open(artifact(&fabrication, "zip")).unwrap()).unwrap();
    let mut outline = String::new();
    archive
        .by_name("outline.gbr")
        .unwrap()
        .read_to_string(&mut outline)
        .unwrap();
    assert!(outline.contains("G02*") || outline.contains("G03*"));
    let drill_name = (0..archive.len())
        .map(|index| archive.by_index(index).unwrap().name().to_owned())
        .find(|name| name.ends_with(".drl"))
        .unwrap();
    let mut drill = String::new();
    archive
        .by_name(&drill_name)
        .unwrap()
        .read_to_string(&mut drill)
        .unwrap();
    assert!(drill.contains("X5.500Y4.000"), "{drill}");
    let solid = engine
        .call("export", json!({"format":"glb","revision":1}))
        .unwrap();
    let meshes = glb(&artifact(&solid, "glb"), 8.0, 0.8);
    let (_, triangles) = meshes.first().unwrap();
    closed(triangles, 1);
}

#[test]
fn failed_export_preserves_destination_and_corrupt_revision_writes_nothing() {
    let run = Run::new("failure");
    let engine = run.engine();
    let project = run.0.join("board.etch");
    let artifacts = run.0.join("artifacts");
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[20,12]}]}),
        )
        .unwrap();
    let blocked = artifacts.join("board-r1-bare.stl");
    fs::create_dir_all(&blocked).unwrap();
    fs::write(blocked.join("sentinel"), b"keep").unwrap();
    let call = |format, revision| {
        engine.call(
            "export",
            json!({"format":format,"revision":revision,"board_only":true}),
        )
    };
    assert!(call("stl", 1).is_err());
    assert_eq!(fs::read(blocked.join("sentinel")).unwrap(), b"keep");
    assert_eq!(fs::read_dir(&artifacts).unwrap().count(), 1);
    assert!(call("obj", 88).is_err());
    let mut snapshot: Value = serde_json::from_slice(&fs::read(&project).unwrap()).unwrap();
    snapshot["revisions"][1]["board"]["outline"]["min"] = json!([-2147483648i64, 0]);
    snapshot["revisions"][1]["board"]["outline"]["max"] = json!([2147483647, 12000]);
    fs::write(&project, serde_json::to_vec(&snapshot).unwrap()).unwrap();
    for format in ["stl", "obj", "3mf"] {
        let error = call(format, 1).unwrap_err();
        assert_eq!(error.to_string(), "invalid outline for visual export");
    }
    assert_eq!(fs::read_dir(artifacts).unwrap().count(), 1);
}

#[test]
fn prototype_exports_require_opt_in_and_are_deterministic() {
    let run = Run::new("experimental");
    let engine = run.engine();
    engine.call("apply", json!({"revision":0,"edits":[{"op":"outline","min":[2,3],"max":[22,15]},{"op":"hole","id":"H1","at":[6,7],"diameter":1}]})).unwrap();
    for (format, signature) in [
        ("step", b"ISO-10303-21;".as_slice()),
        ("blend", b"BLENDER-v303".as_slice()),
    ] {
        let args = json!({"format":format,"revision":1,"board_only":true});
        assert!(engine.call("export", args.clone()).is_err());
        assert!(!run.0.join("artifacts").exists());
        let mut requested = args;
        requested["experimental"] = json!(true);
        let published = engine.call("export", requested).unwrap();
        let path = artifact(&published, format);
        let bytes = fs::read(&path).unwrap();
        assert!(bytes.starts_with(signature));
        fs::remove_file(&path).unwrap();
        let again = engine
            .call(
                "export",
                json!({"format":format,"revision":1,"board_only":true,"experimental":true}),
            )
            .unwrap();
        assert_eq!(path, artifact(&again, format));
        assert_eq!(fs::read(&path).unwrap(), bytes);
        fs::remove_file(path).unwrap();
        fs::remove_dir(run.0.join("artifacts")).unwrap();
    }
    let assembled = engine
        .call(
            "export",
            json!({"format":"step","revision":1,"experimental":true}),
        )
        .unwrap();
    assert!(
        fs::read(assembled["step"].as_str().unwrap())
            .unwrap()
            .starts_with(b"ISO-10303-21;")
    );
    fs::remove_file(assembled["step"].as_str().unwrap()).unwrap();
    assert!(
        engine
            .call(
                "export",
                json!({"format":"stl","revision":1,"experimental":true})
            )
            .is_err()
    );
}
