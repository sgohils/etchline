use etchline::engine::Engine;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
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
        .chunks_exact(50)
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
    let holes = |revision| {
        etchline::project::with_project(&run.0.join("board.etch"), false, |project| {
            let board = project.board(revision)?;
            Ok((etchline::geometry::items(board)
                .iter()
                .filter(|item| item.drill.is_some())
                .count()
                + board.holes.len()) as i32)
        })
        .unwrap()
    };
    closed(&mesh, holes(2));
    closed(&stl(&artifact(&export(1, true), "stl")), holes(1));
    let assembled = export(2, false);
    assert_eq!(assembled["missing_component_models"], json!(["J1", "J2"]));
    assert!(stl(&artifact(&assembled, "stl")).len() > mesh.len());
    let first = fs::read(&bare).unwrap();
    assert_eq!(bare, artifact(&export(2, true), "stl"));
    assert_eq!(first, fs::read(&bare).unwrap());
}
