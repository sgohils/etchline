use etchline::engine::Engine;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

struct Cases {
    dir: PathBuf,
    engine: Engine,
}

impl Cases {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("etchline-outline-{}-{name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let engine = Engine::new(dir.join("board.etch"), None);
        Self { dir, engine }
    }

    fn preview(&self, format: &str, document: &str) -> Value {
        let path = self.dir.join(format!("outline.{format}"));
        fs::write(&path, document).unwrap();
        self.engine
            .call(
                "import",
                json!({"revision":0,"format":format,"path":path,"preview":true}),
            )
            .unwrap()
    }

    fn reject(&self, format: &str, document: &str, reason: &str) {
        let preview = self.preview(format, document);
        assert_eq!(preview["ready"], false, "{preview}");
        assert!(preview["preview"].to_string().contains(reason), "{preview}");
        let path = self.dir.join(format!("outline.{format}"));
        assert!(
            self.engine
                .call("import", json!({"revision":0,"format":format,"path":path}))
                .is_err()
        );
        assert!(!self.dir.join("board.etch").exists());
    }
}

impl Drop for Cases {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn svg_resolves_viewport_alignment_mixed_units_and_transform_order() {
    let cases = Cases::new("svg-transform");
    let preview = cases.preview(
        "svg",
        r#"
        <svg width="4cm" height="20mm" viewBox="-10 -10 20 20">
          <g transform="translate(-5 -5) scale(0.5)">
            <polygon points="0,0 20,0 20,20 0,20"/>
          </g>
        </svg>"#,
    );
    assert_eq!(preview["ready"], true, "{preview}");
    assert_eq!(preview["preview"]["units"], "mixed");
    let outline = &preview["preview"]["objects"][0];
    assert_eq!(outline["min_mm"], json!([15.0, 5.0]));
    assert_eq!(outline["max_mm"], json!([25.0, 15.0]));

    let preview = cases.preview(
        "svg",
        r#"
        <svg width="96" height="96px">
          <rect width="0.5in" height="72pt" />
        </svg>"#,
    );
    assert_eq!(preview["ready"], true, "{preview}");
    assert_eq!(preview["preview"]["units"], "px");
    assert_eq!(
        preview["preview"]["objects"][0]["max_mm"],
        json!([12.7, 25.4])
    );
}

#[test]
fn svg_rejects_open_curved_crossing_and_touching_contours() {
    let cases = Cases::new("svg-reject");
    for (body, reason) in [
        (r#"<path d="M0 0 H38 V27 H0"/>"#, "open"),
        (r#"<path d="M0 0 Q10 0 38 0 V27 H0 Z"/>"#, "curved"),
        (
            r#"<path d="M0 0 L38 27 L0 27 L38 0 Z"/>"#,
            "self-intersecting",
        ),
        (
            r#"<path d="M0 0 H38 V27 H0 Z M0 5 h5 v5 h-5z"/>"#,
            "touching",
        ),
        (
            r#"<path d="M0 0 H38 V27 H0 Z M5 5 h5 v5 h-5z M10 7 h4 v5 h-4z"/>"#,
            "touch",
        ),
        (r#"<rect width="38" height="27" rx="1"/>"#, "rounded"),
        (
            r#"<defs><style>rect{width:1px}</style></defs><rect width="38" height="27"/>"#,
            "stylesheet",
        ),
        (
            r#"<g transform="translate(1 0)"><rect width="38" height="27"/></g>"#,
            "outside",
        ),
    ] {
        let document =
            format!(r#"<svg width="38mm" height="27mm" viewBox="0 0 38 27">{body}</svg>"#);
        cases.reject("svg", &document, reason);
    }
}

fn dxf(units: &str, entities: &str) -> String {
    format!(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n{units}\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n{entities}0\nENDSEC\n0\nEOF\n"
    )
}

fn lines(edges: &[([i32; 2], [i32; 2])]) -> String {
    use std::fmt::Write;
    let mut output = String::new();
    for &(a, b) in edges {
        writeln!(
            output,
            "0\nLINE\n10\n{}\n20\n{}\n11\n{}\n21\n{}",
            a[0], a[1], b[0], b[1]
        )
        .unwrap();
    }
    output
}

#[test]
fn dxf_stitches_unordered_inch_lines_without_losing_the_offset() {
    let cases = Cases::new("dxf-lines");
    let segments = [
        ([1, 2], [3, 2]),
        ([3, 3], [1, 3]),
        ([1, 3], [1, 2]),
        ([3, 2], [3, 3]),
    ];
    let preview = cases.preview("dxf", &dxf("1", &lines(&segments)));
    assert_eq!(preview["ready"], true, "{preview}");
    assert_eq!(preview["preview"]["units"], "in");
    let outline = &preview["preview"]["objects"][0];
    assert_eq!(outline["min_mm"], json!([25.4, -76.2]));
    assert_eq!(outline["max_mm"], json!([76.2, -50.8]));
}

#[test]
fn dxf_rejects_open_paths_arcs_bulges_and_ambiguous_units() {
    let cases = Cases::new("dxf-reject");
    let path = Path::new("fixtures/imports/usb-uart-outline.dxf");
    let valid = fs::read_to_string(path).unwrap();
    cases.reject("dxf", &valid.replace("70\n5\n", "70\n0\n"), "$INSUNITS");
    cases.reject(
        "dxf",
        &valid.replace("70\n1\n", "70\n0\n"),
        "open DXF polyline",
    );
    cases.reject(
        "dxf",
        &valid.replace("20\n0\n", "20\n0\n42\n0.5\n"),
        "curved polyline bulge",
    );
    cases.reject(
        "dxf",
        &dxf("4", "0\nARC\n10\n0\n20\n0\n40\n1\n"),
        "unsupported DXF outline entity",
    );
    let incomplete = lines(&[([1, 2], [3, 2]), ([3, 2], [3, 3]), ([3, 3], [1, 3])]);
    cases.reject("dxf", &dxf("4", &incomplete), "open");
}

#[test]
fn dxf_legacy_polyline_requires_planar_vertices_and_a_terminator() {
    let cases = Cases::new("dxf-legacy");
    let poly = "0\nPOLYLINE\n70\n1\n0\nVERTEX\n10\n0\n20\n0\n0\nVERTEX\n10\n38\n20\n0\n0\nVERTEX\n10\n38\n20\n-27\n0\nVERTEX\n10\n0\n20\n-27\n0\nSEQEND\n";
    let preview = cases.preview("dxf", &dxf("4", poly));
    assert_eq!(preview["ready"], true, "{preview}");
    assert_eq!(
        preview["preview"]["objects"][0]["max_mm"],
        json!([38.0, 27.0])
    );
    cases.reject(
        "dxf",
        &dxf("4", &poly.replace("0\nSEQEND\n", "")),
        "missing SEQEND",
    );
    cases.reject(
        "dxf",
        &dxf("4", &poly.replace("20\n-27\n", "20\n-27\n30\n1\n")),
        "elevated",
    );
}

#[test]
fn svg_and_dxf_import_the_same_profile_with_two_cutouts() {
    let svg = Cases::new("profile-svg");
    let dxf = Cases::new("profile-dxf");
    let mut profiles = Vec::new();
    for (cases, format) in [(&svg, "svg"), (&dxf, "dxf")] {
        let path = Path::new("fixtures/imports").join(format!("broader-board.{format}"));
        let preview = cases.preview(format, &fs::read_to_string(&path).unwrap());
        assert_eq!(preview["ready"], true, "{preview}");
        let geometry = &preview["preview"]["objects"][0];
        assert_eq!(geometry["outer_mm"].as_array().unwrap().len(), 7);
        assert_eq!(geometry["cutouts_mm"].as_array().unwrap().len(), 2);
        profiles.push(geometry.clone());
        cases
            .engine
            .call("import", json!({"revision":0,"format":format,"path":path}))
            .unwrap();
        let project: Value =
            serde_json::from_slice(&fs::read(cases.dir.join("board.etch")).unwrap()).unwrap();
        assert_eq!(
            project["revisions"][1]["board"]["profile"]["cutouts"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }
    assert_eq!(profiles[0], profiles[1]);
}
