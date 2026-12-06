use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;

const READER: &str = r#"
import json, sys, lib3mf
wrapper = lib3mf.get_wrapper()
model = wrapper.CreateModel()
reader = model.QueryReader("3mf")
reader.SetStrictModeActive(True)
reader.ReadFromFile(sys.argv[1])
meshes = model.GetMeshObjects()
objects = {}
while meshes.MoveNext():
    obj = meshes.GetCurrentMeshObject()
    vertices = obj.GetVertices()
    objects[obj.GetName()] = dict(
        vertices=obj.GetVertexCount(), triangles=obj.GetTriangleCount(),
        manifold=obj.IsManifoldAndOriented(),
        bounds=[[extreme(p.Coordinates[i] for p in vertices) for i in range(3)]
                for extreme in (min, max)],
    )
groups = model.GetBaseMaterialGroups()
materials = {}
while groups.MoveNext():
    group = groups.GetCurrentBaseMaterialGroup()
    for key in group.GetAllPropertyIDs():
        color = group.GetDisplayColor(key)
        materials[group.GetName(key)] = [color.Red, color.Green, color.Blue, color.Alpha]
print(json.dumps(dict(version=wrapper.GetLibraryVersion(), unit=model.GetUnit().value,
                      warnings=reader.GetWarningCount(), objects=objects, materials=materials)))
"#;

fn close(value: &Value, expected: &[f64]) {
    let actual: Vec<f64> = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(actual.len(), expected.len());
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!((actual - expected).abs() < 0.000_01);
    }
}

#[test]
#[ignore = "requires Lib3MF 2.5.0 and the retained USB-to-UART export"]
fn lib3mf_reads_usb_meshes_in_strict_mode() {
    let python = std::env::var_os("ETCHLINE_LIB3MF_PYTHON").expect("set ETCHLINE_LIB3MF_PYTHON");
    let demo = PathBuf::from(
        std::env::var_os("ETCHLINE_MESH_DEMO_DIR").expect("set ETCHLINE_MESH_DEMO_DIR"),
    );
    for (name, count) in [("board-r2.3mf", 134), ("board-r2-bare.3mf", 1)] {
        let output = Command::new(&python)
            .args(["-c", READER])
            .arg(demo.join("artifacts").join(name))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["version"], serde_json::json!([2, 5, 0]));
        assert_eq!(report["unit"], 1); // Lib3MF's millimeter enum.
        assert_eq!(report["warnings"], 0);
        let objects = report["objects"].as_object().unwrap();
        assert_eq!(objects.len(), count);
        println!(
            "Lib3MF {} {name}, {} objects, {} warnings",
            report["version"],
            objects.len(),
            report["warnings"]
        );
        let board = &objects["Board"];
        assert_eq!(board["vertices"], 1096);
        assert_eq!(board["triangles"], 2256);
        assert_eq!(board["manifold"], true);
        close(&board["bounds"][0], &[0.0, 0.0, 0.0]);
        close(&board["bounds"][1], &[38.0, 27.0, 1.6]);
        assert_eq!(
            report["materials"]["Board substrate"],
            serde_json::json!([53, 121, 101, 255])
        );
        if count > 1 {
            close(&objects["top/body/U1"]["bounds"][0], &[14.35, 8.9, 1.635]);
            assert!(objects.contains_key("bottom/J2.GND"));
        }
    }
}
