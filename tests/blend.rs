#[path = "support/experimental.rs"]
mod experimental;

use serde_json::Value;
use std::process::Command;

const READER: &str = r#"
import bpy, json
scene = bpy.context.scene
board = scene.objects["Board"]
unit = scene.unit_settings
objects = {obj.name: {
    "type": obj.type,
    "dimensions": list(obj.dimensions),
    "materials": [material.name for material in obj.data.materials],
    "min": [min(vertex.co[axis] for vertex in obj.data.vertices) for axis in range(3)],
    "max": [max(vertex.co[axis] for vertex in obj.data.vertices) for axis in range(3)],
} for obj in scene.objects}
print("ETCHLINE " + json.dumps({
    "version": bpy.app.version_string,
    "scene": scene.name,
    "view_layers": [layer.name for layer in scene.view_layers],
    "unit": unit.system,
    "length_unit": unit.length_unit,
    "scale": unit.scale_length,
    "objects": objects,
    "material_color": list(board.data.materials[0].diffuse_color),
    "board_vertices": len(board.data.vertices),
    "board_polygons": len(board.data.polygons),
    "board_repaired": board.data.validate(verbose=True),
}))
"#;

fn check_vec(value: &Value, expected: &[f64]) {
    let actual: Vec<f64> = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(actual.len(), expected.len());
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!((actual - expected).abs() < 1e-7, "{actual} != {expected}");
    }
}

#[test]
#[ignore = "requires Blender 3.3.21 and the retained USB-to-UART project"]
fn blender_opens_native_scene_at_metric_scale() {
    let blender = std::env::var_os("ETCHLINE_BLENDER").expect("set ETCHLINE_BLENDER");
    for board_only in [true, false] {
        let (path, _) = experimental::reference_export("blend", board_only);
        let output = experimental::read_process(
            Command::new(&blender)
                .args(["--factory-startup", "-b"])
                .arg(path)
                .args([
                    "-t",
                    "2",
                    "--python-exit-code",
                    "7",
                    "--python-expr",
                    READER,
                ])
                .output()
                .unwrap(),
        );
        let json = output
            .lines()
            .find_map(|line| line.strip_prefix("ETCHLINE "))
            .unwrap();
        let report: Value = serde_json::from_str(json).unwrap();
        let objects = report["objects"].as_object().unwrap();
        println!(
            "Blender {} scene {}, {} objects, metric scale {}, Board {} vertices / {} triangles",
            report["version"],
            report["scene"],
            objects.len(),
            report["scale"],
            report["board_vertices"],
            report["board_polygons"]
        );
        assert_eq!(report["version"], "3.3.21");
        assert_eq!(report["scene"], "Etchline");
        assert_eq!(report["view_layers"], serde_json::json!(["ViewLayer"]));
        assert_eq!(report["unit"], "METRIC");
        assert_eq!(report["length_unit"], "MILLIMETERS");
        assert_eq!(report["scale"], 1.0);
        assert_eq!(report["board_vertices"], 1096);
        assert_eq!(report["board_polygons"], 2256);
        assert_eq!(report["board_repaired"], false);
        check_vec(&report["material_color"], &[0.035, 0.19, 0.13, 1.0]);
        let board = &objects["Board"];
        assert_eq!(board["type"], "MESH");
        assert_eq!(board["materials"], serde_json::json!(["Board substrate"]));
        check_vec(&board["dimensions"], &[0.038, 0.027, 0.0016]);
        if board_only {
            assert_eq!(objects.len(), 1);
        } else {
            assert_eq!(objects.len(), 134);
            let body = &objects["top/body/U1"];
            assert_eq!(body["materials"], serde_json::json!(["Component body"]));
            check_vec(&body["min"], &[0.01435, 0.0089, 0.001635]);
            check_vec(&body["max"], &[0.01965, 0.0191, 0.003635]);
            assert!(objects.contains_key("bottom/J2.GND"));
        }
    }
}
