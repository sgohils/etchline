use etchline::engine::Engine;
use serde_json::{Value, json};

#[test]
fn rounded_profile_persists_four_explicit_corner_arcs() {
    let profile = etchline::profile::Profile::rounded_rectangle(
        etchline::model::Rect {
            min: [0, 0],
            max: [10_000, 8_000],
        },
        1000,
    )
    .unwrap();
    let restored: etchline::profile::Profile =
        serde_json::from_value(serde_json::to_value(&profile).unwrap()).unwrap();
    let segments = restored.outer_segments.unwrap();
    assert_eq!(
        segments
            .iter()
            .filter(|segment| matches!(segment, etchline::profile::Segment::Arc { .. }))
            .count(),
        4
    );
    assert!(
        etchline::profile::Profile::rounded_rectangle(
            etchline::model::Rect {
                min: [0, 0],
                max: [10_000, 8_000]
            },
            4000,
        )
        .is_err()
    );
}

#[test]
fn tangent_join_reports_both_edges_when_discontinuous_or_not_smooth() {
    use etchline::profile::Segment;
    let line = Segment::Line {
        start: [0, 0],
        end: [1000, 0],
    };
    let tangent_arc = Segment::Arc {
        start: [1000, 0],
        mid: [1800, 400],
        end: [2000, 1000],
    };
    etchline::profile::validate_tangent_join("edge-bottom", line, "corner-br", tangent_arc)
        .unwrap();
    let broken = Segment::Arc {
        start: [1001, 0],
        mid: [1800, 400],
        end: [2001, 1000],
    };
    let error = etchline::profile::validate_tangent_join("edge-bottom", line, "corner-br", broken)
        .unwrap_err()
        .to_string();
    assert!(error.contains("edge-bottom") && error.contains("corner-br"));
}

#[test]
fn contour_ids_keep_manufacturing_associations_when_cutouts_reorder() {
    let mut profile: etchline::profile::Profile = serde_json::from_value(json!({
        "outer":[[0,0],[10000,0],[10000,10000],[0,10000],[0,0]],
        "cutouts":[[[1000,1000],[2000,1000],[2000,2000],[1000,2000],[1000,1000]],
                   [[7000,7000],[8000,7000],[8000,8000],[7000,8000],[7000,7000]]]
    }))
    .unwrap();
    profile
        .set_contour_ids(
            "main-board".into(),
            vec!["mounting-a".into(), "mounting-b".into()],
        )
        .unwrap();
    let before = profile
        .cutout_ids
        .iter()
        .cloned()
        .zip(profile.cutouts.iter().cloned())
        .collect::<std::collections::BTreeMap<_, _>>();
    profile.cutout_ids.swap(0, 1);
    profile.cutouts.swap(0, 1);
    let restored: etchline::profile::Profile =
        serde_json::from_value(serde_json::to_value(profile).unwrap()).unwrap();
    let after = restored
        .cutout_ids
        .iter()
        .cloned()
        .zip(restored.cutouts.iter().cloned())
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(before, after);
}

#[test]
fn arc_bounds_report_the_farthest_invalid_sweep_point() {
    let arc = etchline::profile::Segment::Arc {
        start: [-1000, 0],
        mid: [0, -1000],
        end: [1000, 0],
    };
    let violation = etchline::profile::arc_bounds_violation(
        arc,
        etchline::model::Rect {
            min: [-1000, -500],
            max: [1000, 500],
        },
    )
    .unwrap();
    assert_eq!(violation, Some([0, -1000]));
}

#[test]
fn curved_board_edge_clearance_uses_the_nearest_arc_point() {
    let corner = etchline::profile::Segment::Arc {
        start: [1000, 0],
        mid: [707, 707],
        end: [0, 1000],
    };
    let distance = etchline::profile::distance_to_segment_um([1500, 1500], corner).unwrap();
    assert!((distance - (1500.0_f64 * 2.0_f64.sqrt() - 1000.0)).abs() < 1.0);
}

#[test]
fn routed_contour_preflight_reports_arc_too_tight_for_selected_tool() {
    use etchline::profile::Segment;
    let segments = [
        Segment::Line {
            start: [0, 0],
            end: [10_000, 0],
        },
        Segment::Line {
            start: [10_000, 0],
            end: [10_000, 9_000],
        },
        Segment::Arc {
            start: [10_000, 9_000],
            mid: [9707, 9707],
            end: [9000, 10_000],
        },
        Segment::Line {
            start: [9000, 10_000],
            end: [0, 10_000],
        },
        Segment::Line {
            start: [0, 10_000],
            end: [0, 0],
        },
    ];
    assert!(
        etchline::profile::routed_contour_toolability(&segments, 1000)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        etchline::profile::routed_contour_toolability(&segments, 2200).unwrap(),
        [2]
    );
}

#[test]
fn arc_area_and_centroid_include_interior_cutout_subtraction() {
    let mut profile = etchline::profile::Profile::rounded_rectangle(
        etchline::model::Rect {
            min: [0, 0],
            max: [10_000, 8_000],
        },
        1000,
    )
    .unwrap();
    let circle = (0..128)
        .map(|index| {
            let angle = std::f64::consts::TAU * index as f64 / 128.0;
            [
                (5000.0 + 1000.0 * angle.cos()).round() as i32,
                (4000.0 + 1000.0 * angle.sin()).round() as i32,
            ]
        })
        .collect::<Vec<_>>();
    profile.cutouts.push(circle);
    profile
        .set_contour_ids("outer".into(), vec!["circular-sector".into()])
        .unwrap();
    let result = profile.area_centroid().unwrap();
    assert!(
        (result.area_um2 - 76_000_000.0).abs() < 50_000.0,
        "{}",
        result.area_um2
    );
    assert!((result.centroid_um[0] - 5000.0).abs() < 1.0);
    assert!((result.centroid_um[1] - 4000.0).abs() < 1.0);
    assert_eq!(result.tolerance_um, etchline::profile::ARC_TOLERANCE_UM);
}

#[test]
fn legacy_profile_tessellation_respects_the_selected_error_bound() {
    let profile = etchline::profile::Profile::rounded_rectangle(
        etchline::model::Rect {
            min: [0, 0],
            max: [10_000, 8_000],
        },
        2000,
    )
    .unwrap();
    let fine = etchline::profile::tessellate_with_tolerance(&profile.segments(), 10.0).unwrap();
    let coarse = etchline::profile::tessellate_with_tolerance(&profile.segments(), 100.0).unwrap();
    assert!(fine.len() > coarse.len());
    assert!(etchline::profile::tessellate_with_tolerance(&profile.segments(), 0.0).is_err());
}

#[test]
fn polygonal_and_curved_profile_exports_keep_stable_prior_shapes() {
    let cases = Cases::new("historical-profile-shapes");
    let project = cases.dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &project, &cases.dir.join("mcp"), None);
    session.tool(
        "apply",
        json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
    );
    let polygon_svg = session
        .tool("export", json!({"revision":1,"format":"svg"}))
        .0;
    let polygon_bytes = fs::read(polygon_svg["svg"].as_str().unwrap()).unwrap();
    let polygon_again = session
        .tool("export", json!({"revision":1,"format":"svg"}))
        .0;
    assert_eq!(
        polygon_bytes,
        fs::read(polygon_again["svg"].as_str().unwrap()).unwrap()
    );
    let rounded = json!([{"op":"board_profile","outer_segments":[
        {"type":"line","start":[2,0],"end":[8,0]},
        {"type":"arc","start":[8,0],"mid":[9.2,0.4],"end":[10,2]},
        {"type":"line","start":[10,2],"end":[10,6]},
        {"type":"arc","start":[10,6],"mid":[9.2,7.6],"end":[8,8]},
        {"type":"line","start":[8,8],"end":[2,8]},
        {"type":"arc","start":[2,8],"mid":[0.8,7.6],"end":[0,6]},
        {"type":"line","start":[0,6],"end":[0,2]},
        {"type":"arc","start":[0,2],"mid":[0.8,0.4],"end":[2,0]}
    ]}]);
    session.tool("apply", json!({"revision":1,"edits":rounded}));
    let curved_svg = session
        .tool("export", json!({"revision":2,"format":"svg"}))
        .0;
    let curved_bytes = fs::read(curved_svg["svg"].as_str().unwrap()).unwrap();
    let curved_again = session
        .tool("export", json!({"revision":2,"format":"svg"}))
        .0;
    assert_eq!(
        curved_bytes,
        fs::read(curved_again["svg"].as_str().unwrap()).unwrap()
    );
    assert_ne!(polygon_bytes, curved_bytes);
    assert!(String::from_utf8(curved_bytes).unwrap().contains(" A "));
    session.close();
}

#[test]
fn native_svg_preserves_outer_profile_arcs_and_physical_extrema() {
    let cases = Cases::new("outer-arc-svg");
    let project = cases.dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &project, &cases.dir.join("mcp"), None);
    let segments = json!([
        {"type":"line","start":[1,0],"end":[9,0]},
        {"type":"arc","start":[9,0],"mid":[9.707,0.293],"end":[10,1]},
        {"type":"line","start":[10,1],"end":[10,7]},
        {"type":"arc","start":[10,7],"mid":[9.707,7.707],"end":[9,8]},
        {"type":"line","start":[9,8],"end":[1,8]},
        {"type":"arc","start":[1,8],"mid":[0.293,7.707],"end":[0,7]},
        {"type":"line","start":[0,7],"end":[0,1]},
        {"type":"arc","start":[0,1],"mid":[0.293,0.293],"end":[1,0]}
    ]);
    assert_eq!(
        session
            .tool(
                "apply",
                json!({"revision":0,"edits":[{"op":"board_profile","outer_segments":segments}]})
            )
            .0["revision"],
        1
    );
    let svg = session
        .tool("export", json!({"revision":1,"format":"svg"}))
        .0;
    let svg = fs::read_to_string(svg["svg"].as_str().unwrap()).unwrap();
    assert!(svg.contains(" A ") || svg.contains(" A"), "{svg}");
    assert!(svg.contains("viewBox"));
    session.close();
}
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "support/mcp.rs"]
mod mcp;
#[path = "support/report.rs"]
mod report;

const BIN: &str = env!("CARGO_BIN_EXE_etchline");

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
fn svg_resolves_viewport_alignment_and_transform_order() {
    let cases = Cases::new("svg-transform");
    let preview = cases.preview(
        "svg",
        r#"
        <svg width="40mm" height="20mm" viewBox="-10 -10 20 20">
          <g transform="translate(-5 -5) scale(0.5)">
            <polygon points="0,0 20,0 20,20 0,20"/>
          </g>
        </svg>"#,
    );
    assert_eq!(preview["ready"], true, "{preview}");
    assert_eq!(preview["preview"]["units"], "mm");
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
fn svg_rejects_mixed_viewport_units_without_guessing_a_scale() {
    let cases = Cases::new("svg-mixed-units");
    cases.reject(
        "svg",
        r#"<svg width="4cm" height="20mm"><rect width="20mm" height="10mm"/></svg>"#,
        "mixed coordinate units",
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
fn dxf_rejects_open_paths_malformed_curves_and_ambiguous_units() {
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
        &valid.replace("20\n0\n", "20\n0\n42\nNaN\n"),
        "must be finite",
    );
    cases.reject(
        "dxf",
        &dxf("4", "0\nARC\n10\n0\n20\n0\n40\n1\n"),
        "missing DXF group 50",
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

fn svg(body: &str) -> String {
    format!(r#"<svg width="38mm" height="27mm" viewBox="0 0 38 27">{body}</svg>"#)
}

fn signed_area(points: &Value) -> i64 {
    let points: Vec<[i64; 2]> = points
        .as_array()
        .unwrap()
        .iter()
        .map(|p| [p[0].as_i64().unwrap(), p[1].as_i64().unwrap()])
        .collect();
    (0..points.len())
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % points.len()]);
            a[0] * b[1] - a[1] * b[0]
        })
        .sum()
}

#[test]
fn profile_topology_rejects_outside_touching_crossing_and_nested_contours() {
    let cases = Cases::new("topology");
    let valid = cases.preview(
        "svg",
        &svg(r#"<path d="M2 2 H34 V25 H2 Z M10 8 H16 V14 H10 Z"/>"#),
    );
    assert_eq!(valid["ready"], true, "{valid}");
    assert_eq!(
        valid["preview"]["objects"][0]["cutouts_mm"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    for (body, reason) in [
        (
            r#"<path d="M2 2 H34 V25 H2 Z M30 5 H37 V10 H30 Z"/>"#,
            "cutout must be strictly inside the outer contour without touching it",
        ),
        (
            r#"<path d="M2 2 H34 V25 H2 Z M35 5 H37 V10 H35 Z"/>"#,
            "cutout must be strictly inside the outer contour without touching it",
        ),
        (
            r#"<path d="M2 2 H34 V25 H2 Z M30 12 H34 V16 H30 Z"/>"#,
            "cutout must be strictly inside the outer contour without touching it",
        ),
        (
            r#"<path d="M2 2 H34 V25 H2 Z M30 20 L34 25 L30 25 Z"/>"#,
            "open, branched, or touching profile contours",
        ),
        (
            r#"<path d="M0 0 H38 V27 H0 Z M5 5 H15 V15 H5 Z M10 10 H20 V20 H10 Z"/>"#,
            "cutouts must not touch or overlap",
        ),
        (
            r#"<path d="M0 0 H38 V27 H0 Z M4 4 H24 V24 H4 Z M10 10 H15 V15 H10 Z"/>"#,
            "cutouts must not touch or overlap",
        ),
    ] {
        cases.reject("svg", &svg(body), reason);
    }
}

#[test]
fn profile_import_normalizes_contour_winding_and_closure() {
    let cases = Cases::new("winding");
    let canonical = cases.preview(
        "svg",
        &fs::read_to_string("fixtures/imports/broader-board.svg").unwrap(),
    );
    assert_eq!(canonical["ready"], true, "{canonical}");
    let expected = canonical["preview"]["objects"][0].clone();
    for contour in
        std::iter::once(&expected["outer_mm"]).chain(expected["cutouts_mm"].as_array().unwrap())
    {
        let points = contour.as_array().unwrap();
        assert_eq!(points.first(), points.last(), "{contour}");
    }

    let preview = cases.preview(
        "svg",
        &svg(
            r#"<path d="M29 27 V17 H38 V0 H19 H0 V27 Z M12 7 V14 H17 V7 Z M21 18 V22 H25 V18 Z"/>"#,
        ),
    );
    assert_eq!(preview["ready"], true, "{preview}");
    assert_eq!(preview["preview"]["objects"][0], expected);

    let path = cases.dir.join("outline.svg");
    cases
        .engine
        .call("import", json!({"revision":0,"format":"svg","path":path}))
        .unwrap();
    let project: Value =
        serde_json::from_slice(&fs::read(cases.dir.join("board.etch")).unwrap()).unwrap();
    let profile = &project["revisions"][1]["board"]["profile"];
    assert_eq!(
        profile["outer"],
        json!([
            [0, 0],
            [38000, 0],
            [38000, 17000],
            [29000, 17000],
            [29000, 27000],
            [0, 27000]
        ])
    );
    assert_eq!(
        profile["cutouts"],
        json!([
            [[12000, 7000], [17000, 7000], [17000, 14000], [12000, 14000]],
            [
                [21000, 18000],
                [25000, 18000],
                [25000, 22000],
                [21000, 22000]
            ]
        ])
    );
    let outer = profile["outer"].as_array().unwrap();
    assert!(outer.first() != outer.last());
    assert!(signed_area(&profile["outer"]) > 0);
    for cutout in profile["cutouts"].as_array().unwrap() {
        let points = cutout.as_array().unwrap();
        assert!(points.first() != points.last());
        assert!(signed_area(cutout) > 0, "{cutout}");
    }

    let original = fs::read(cases.dir.join("board.etch")).unwrap();
    for edits in [
        json!([{"op":"board_profile","outer":[[0,0],[12,0],[12,12],[0,12]]}]),
        json!([{
            "op":"board_profile",
            "outer":[[0,0],[12,0],[12,12],[0,12],[0,0]],
            "cutouts":[[[2,2],[5,2],[5,5],[2,5]]]
        }]),
    ] {
        let error = cases
            .engine
            .call("apply", json!({"revision":1,"edits":edits}))
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("profile contour must be closed with at least three vertices"),
            "{error}"
        );
        assert_eq!(fs::read(cases.dir.join("board.etch")).unwrap(), original);
    }
    assert_eq!(
        cases.engine.call("tx", json!({"action":"status"})).unwrap()["revision"],
        1
    );
}

#[test]
fn profile_topology_failures_are_atomic_through_cli_and_mcp() {
    let cases = Cases::new("atomicity");
    let project = cases.dir.join("board.etch");
    let seed = Command::new(BIN)
        .arg("import")
        .arg(&project)
        .args(["0", "svg", "fixtures/imports/broader-board.svg"])
        .output()
        .unwrap();
    assert!(
        seed.status.success(),
        "{}",
        String::from_utf8_lossy(&seed.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&seed.stdout).unwrap()["revision"],
        1
    );
    let baseline = fs::read(&project).unwrap();

    let bad = cases.dir.join("crossing.svg");
    fs::write(
        &bad,
        svg(r#"<path d="M0 0 H38 V27 H0 Z M5 5 H15 V15 H5 Z M10 10 H20 V20 H10 Z"/>"#),
    )
    .unwrap();
    let edits = json!([{
        "op":"board_profile",
        "outer":[[0,0],[20,0],[20,20],[0,20],[0,0]],
        "cutouts":[
            [[10,10],[15,10],[15,15],[10,15],[10,10]],
            [[12,12],[17,12],[17,17],[12,17],[12,12]]
        ]
    }]);

    let mut session = mcp::Session::spawn(BIN, &project, &cases.dir.join("artifacts"), None);
    let preview = report::read(
        session
            .tool(
                "import",
                json!({"revision":1,"format":"svg","path":bad,"preview":true}),
            )
            .0,
    );
    assert_eq!(preview["ready"], false, "{preview}");
    assert!(
        preview["preview"]
            .to_string()
            .contains("cutouts must not touch or overlap"),
        "{preview}"
    );
    let (reply, _) = session.request(
        "tools/call",
        json!({"name":"import","arguments":{"revision":1,"format":"svg","path":bad}}),
    );
    assert_eq!(reply["isError"], true, "{reply}");
    let error: Value = serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(error["code"], "import_blocked");
    assert_eq!(error["current_revision"], 1);
    let blocked = report::read(error);
    assert_eq!(blocked["ready"], false, "{blocked}");
    assert!(
        blocked["preview"]
            .to_string()
            .contains("cutouts must not touch or overlap"),
        "{blocked}"
    );
    assert_eq!(fs::read(&project).unwrap(), baseline);
    assert_eq!(
        session.tool("tx", json!({"action":"status"})).0["revision"],
        1
    );

    let (reply, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":1,"edits":edits}}),
    );
    assert_eq!(reply["isError"], true, "{reply}");
    let diagnostic: Value =
        serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(diagnostic["code"], "invalid_edit");
    assert_eq!(diagnostic["edit_index"], 0);
    assert_eq!(diagnostic["current_revision"], 1);
    assert!(
        diagnostic["message"]
            .to_string()
            .contains("cutouts must not touch or overlap"),
        "{diagnostic}"
    );
    assert_eq!(fs::read(&project).unwrap(), baseline);
    session.close();

    let preview = Command::new(BIN)
        .arg("import")
        .arg(&project)
        .args(["1", "svg"])
        .arg(&bad)
        .arg("--preview")
        .output()
        .unwrap();
    assert!(
        preview.status.success(),
        "{}",
        String::from_utf8_lossy(&preview.stderr)
    );
    let preview = report::read(serde_json::from_slice(&preview.stdout).unwrap());
    assert_eq!(preview["ready"], false, "{preview}");
    assert!(
        preview["preview"]
            .to_string()
            .contains("cutouts must not touch or overlap"),
        "{preview}"
    );

    let failed = Command::new(BIN)
        .arg("import")
        .arg(&project)
        .args(["1", "svg"])
        .arg(&bad)
        .output()
        .unwrap();
    assert!(!failed.status.success());
    assert!(
        String::from_utf8_lossy(&failed.stderr).contains("import_blocked"),
        "{}",
        String::from_utf8_lossy(&failed.stderr)
    );
    assert_eq!(fs::read(&project).unwrap(), baseline);

    let batch = cases.dir.join("invalid-profile.json");
    fs::write(&batch, edits.to_string()).unwrap();
    let failed = Command::new(BIN)
        .arg("apply")
        .arg(&project)
        .args(["1"])
        .arg(&batch)
        .output()
        .unwrap();
    assert!(!failed.status.success());
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(stderr.contains("invalid_edit"), "{stderr}");
    assert!(
        stderr.contains("cutouts must not touch or overlap"),
        "{stderr}"
    );
    assert_eq!(fs::read(&project).unwrap(), baseline);
    assert_eq!(
        cases.engine.call("tx", json!({"action":"status"})).unwrap()["revision"],
        1
    );
}

#[test]
fn native_outer_arc_survives_revision_and_exports_as_svg_curve() {
    let cases = Cases::new("native-arc");
    let project = cases.dir.join("board.etch");
    let edits = json!([{"op":"board_profile","outer_segments":[
        {"type":"arc","start":[0,5],"mid":[5,0],"end":[10,5]},
        {"type":"line","start":[10,5],"end":[10,10]},
        {"type":"line","start":[10,10],"end":[0,10]},
        {"type":"line","start":[0,10],"end":[0,5]}
    ]}]);
    let batch = cases.dir.join("arc.json");
    fs::write(&batch, edits.to_string()).unwrap();
    let result = Command::new(BIN)
        .arg("apply")
        .arg(&project)
        .arg("0")
        .arg(&batch)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let before = fs::read(&project).unwrap();
    let mut session = mcp::Session::spawn(BIN, &project, &cases.dir.join("mcp"), None);
    let summary = session
        .tool("inspect", json!({"revision":1,"view":"profile"}))
        .0;
    assert_eq!(summary["arc_count"], 1);
    let detail = report::read(summary);
    assert_eq!(
        detail["bounds_um"],
        json!({"min":[0,0],"max":[10000,10000]})
    );
    assert_eq!(
        detail["outer_segments_um"][0],
        json!({"type":"arc","start":[0,5000],"mid":[5000,0],"end":[10000,5000]})
    );
    assert!(detail["profile_um"]["outer"].as_array().unwrap().len() > 6);
    for (side, path) in [("top", "A 5 5 0 0 1 10 5"), ("bottom", "A 5 5 0 0 0 0 5")] {
        let reply = session
            .tool("export", json!({"revision":1,"format":"svg","side":side}))
            .0;
        let svg = fs::read_to_string(reply["svg"].as_str().unwrap()).unwrap();
        assert!(svg.contains(path), "{path}");
    }
    let png = session.tool("export", json!({"revision":1})).0;
    assert!(Path::new(png["png"].as_str().unwrap()).is_file());
    let mesh = session
        .tool("export", json!({"revision":1,"format":"glb"}))
        .0;
    assert!(Path::new(mesh["glb"].as_str().unwrap()).is_file());

    let fab = session
        .tool("export", json!({"revision":1,"format":"fab"}))
        .0;
    let mut zip =
        zip::ZipArchive::new(fs::File::open(fab["zip"].as_str().unwrap()).unwrap()).unwrap();
    let parsed =
        gerber_parser::parse(std::io::BufReader::new(zip.by_name("outline.gbr").unwrap())).unwrap();
    use gerber_parser::gerber_types::{
        Command as Gerber, DCode, FunctionCode, GCode, InterpolationMode, Operation,
    };
    assert!(parsed.errors().is_empty(), "{:?}", parsed.errors());
    let arcs: Vec<_> = parsed
        .commands()
        .iter()
        .filter_map(|command| {
            let Gerber::FunctionCode(FunctionCode::DCode(DCode::Operation(
                Operation::Interpolate(Some(end), Some(offset)),
            ))) = command
            else {
                return None;
            };
            Some((
                f64::from(end.x.unwrap()),
                f64::from(end.y.unwrap()),
                f64::from(offset.x.unwrap()),
                f64::from(offset.y.unwrap()),
            ))
        })
        .collect();
    assert_eq!(arcs, [(10.0, 5.0, 5.0, 0.0)]);
    assert!(
        parsed
            .commands()
            .contains(&&Gerber::FunctionCode(FunctionCode::GCode(
                GCode::InterpolationMode(InterpolationMode::ClockwiseCircular),
            )))
    );
    let cli_fab = Command::new(BIN)
        .arg("export")
        .arg(&project)
        .arg("1")
        .arg(cases.dir.join("cli-fab"))
        .arg("--fab")
        .output()
        .unwrap();
    assert!(
        cli_fab.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_fab.stderr)
    );
    let cli_fab: Value = serde_json::from_slice(&cli_fab.stdout).unwrap();
    assert_eq!(
        fs::read(fab["zip"].as_str().unwrap()).unwrap(),
        fs::read(cli_fab["zip"].as_str().unwrap()).unwrap()
    );

    let kicad = session
        .tool("export", json!({"revision":1,"format":"kicad_pcb"}))
        .0;
    let path = kicad["kicad_pcb"].as_str().unwrap();
    let text = fs::read_to_string(path).unwrap();
    assert!(text.contains("(gr_arc (start 0 5) (mid 5 0) (end 10 5)"));
    let imported_project = cases.dir.join("imported.etch");
    let mut imported =
        mcp::Session::spawn(BIN, &imported_project, &cases.dir.join("imported"), None);
    let import_request = json!({"revision":0,"format":"kicad_pcb","path":path});
    let mut preview = import_request.clone();
    preview["preview"] = json!(true);
    assert_eq!(imported.tool("import", preview).0["ready"], true);
    assert_eq!(imported.tool("import", import_request).0["revision"], 1);
    let actual = report::read(
        imported
            .tool("inspect", json!({"revision":1,"view":"profile"}))
            .0,
    );
    assert_eq!(actual["profile_um"], detail["profile_um"]);
    imported.close();

    let (reply, _) = session.request("tools/call", json!({
        "name":"export","arguments":{"revision":1,"format":"step","experimental":true,"board_only":true}
    }));
    assert_ne!(reply["isError"], true, "{reply}");
    let step: Value = serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(step["tessellated_board_arcs"]["count"], 1);
    assert_eq!(step["tessellated_board_arcs"]["tolerance_um"], 10.0);
    let step_bytes = fs::read(step["step"].as_str().unwrap()).unwrap();
    assert!(step_bytes.starts_with(b"ISO-10303-21;"));
    let mut invalid = edits;
    invalid[0]["outer_segments"][0]["mid"] = json!([5, 5]);
    let (reply, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":1,"edits":invalid.clone()}}),
    );
    assert_eq!(reply["isError"], true, "{reply}");
    assert!(reply.to_string().contains("non-collinear"), "{reply}");
    assert_eq!(fs::read(&project).unwrap(), before);
    invalid[0]["outer_segments"][0]["mid"] = json!([4, -2]);
    assert_eq!(
        session
            .tool("apply", json!({"revision":1,"edits":invalid}))
            .0["revision"],
        2
    );
    let artifacts = cases.dir.join("unsupported-fab");
    let failed = Command::new(BIN)
        .arg("export")
        .arg(&project)
        .arg("2")
        .arg(&artifacts)
        .arg("--fab")
        .output()
        .unwrap();
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("cannot be faithfully quantized"));
    assert!(!artifacts.exists() || fs::read_dir(artifacts).unwrap().next().is_none());
    session.close();
}

#[test]
fn svg_circular_arcs_preserve_native_geometry_and_reject_lossy_inputs() {
    let cases = Cases::new("svg-arc");
    let project = cases.dir.join("board.etch");
    let source = cases.dir.join("outer.svg");
    fs::write(
        &source,
        svg(r#"<g transform="translate(2 1)"><path d="M0 5 a5 5 0 0 1 10 0 V10 H0 Z"/></g>"#),
    )
    .unwrap();
    let mut session = mcp::Session::spawn(BIN, &project, &cases.dir.join("mcp"), None);
    let preview = report::read(
        session
            .tool(
                "import",
                json!({
                    "revision":0,"format":"svg","path":source,"preview":true
                }),
            )
            .0,
    );
    assert_eq!(preview["ready"], true, "{preview}");
    let expected = json!({"type":"arc","start":[2000,6000],"mid":[7000,1000],"end":[12000,6000]});
    assert_eq!(
        preview["preview"]["objects"][0]["outer_segments_um"][0],
        expected
    );
    assert!(!project.exists());
    let output = Command::new(BIN)
        .arg("import")
        .arg(&project)
        .args(["0", "svg"])
        .arg(&source)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let saved = report::read(
        session
            .tool("inspect", json!({"view":"profile","revision":1}))
            .0,
    );
    assert_eq!(saved["outer_segments_um"][0], expected);
    assert_eq!(
        saved["bounds_um"],
        json!({"min":[2000,1000],"max":[12000,11000]})
    );
    let revision = fs::read(&project).unwrap();

    for (body, error) in [
        (
            r#"<path d="M2 5 A5 4 0 0 1 12 5 V10 H2 Z"/>"#,
            "equal positive radii",
        ),
        (
            r#"<g transform="scale(2 1)"><path d="M2 5 A5 5 0 0 1 12 5 V10 H2 Z"/></g>"#,
            "does not preserve circular arc geometry",
        ),
        (
            r#"<path d="M2 5 A5 5 0 2 1 12 5 V10 H2 Z"/>"#,
            "flag must be 0 or 1",
        ),
        (
            r#"<path d="M2 5 A5 5 0 0 1 11 5 V10 H2 Z"/>"#,
            "not representable on the micrometer grid",
        ),
    ] {
        fs::write(&source, svg(body)).unwrap();
        let preview = report::read(
            session
                .tool(
                    "import",
                    json!({
                        "revision":1,"format":"svg","path":source,"preview":true
                    }),
                )
                .0,
        );
        assert_eq!(preview["ready"], false, "{preview}");
        assert!(preview["preview"].to_string().contains(error), "{preview}");
        assert_eq!(fs::read(&project).unwrap(), revision);
    }
    session.close();
}

#[test]
fn dxf_arc_entities_and_polyline_bulges_preserve_the_same_outer_curve() {
    let cases = Cases::new("dxf-native-arc");
    let linear = lines(&[
        ([0, -5], [0, -10]),
        ([0, -10], [10, -10]),
        ([10, -10], [10, -5]),
    ]);
    let arc = format!("0\nARC\n10\n5\n20\n-5\n40\n5\n50\n0\n51\n180\n{linear}");
    let lightweight = "0\nLWPOLYLINE\n90\n4\n70\n1\n10\n10\n20\n-5\n42\n1\n10\n0\n20\n-5\n10\n0\n20\n-10\n10\n10\n20\n-10\n";
    let classic = "0\nPOLYLINE\n70\n1\n0\nVERTEX\n10\n10\n20\n-5\n42\n1\n0\nVERTEX\n10\n0\n20\n-5\n0\nVERTEX\n10\n0\n20\n-10\n0\nVERTEX\n10\n10\n20\n-10\n0\nSEQEND\n";
    let expected = json!({"type":"arc","start":[10000,5000],"mid":[5000,0],"end":[0,5000]});
    for entities in [&arc, lightweight, classic] {
        let preview = report::read(cases.preview("dxf", &dxf("4", entities)));
        assert_eq!(preview["ready"], true, "{preview}");
        let shape = &preview["preview"]["objects"][0];
        assert_eq!(
            shape["outer_segments_um"][0], expected,
            "{entities:?}: {shape}"
        );
        assert_eq!(shape["max_mm"], json!([10.0, 10.0]));
    }

    let project = cases.dir.join("board.etch");
    let source = cases.dir.join("outline.dxf");
    let mut session = mcp::Session::spawn(BIN, &project, &cases.dir.join("mcp"), None);
    assert_eq!(
        session
            .tool(
                "import",
                json!({
                    "revision":0,"format":"dxf","path":source
                })
            )
            .0["revision"],
        1
    );
    let baseline = fs::read(&project).unwrap();
    let view = report::read(
        session
            .tool("inspect", json!({"view":"profile","revision":1}))
            .0,
    );
    assert_eq!(view["outer_segments_um"][0], expected);

    fs::write(
        &source,
        dxf("4", &lightweight.replace("42\n1\n", "42\n0.3333333\n")),
    )
    .unwrap();
    let failure = Command::new(BIN)
        .arg("import")
        .arg(&project)
        .args(["1", "dxf"])
        .arg(&source)
        .output()
        .unwrap();
    assert!(!failure.status.success());
    assert!(String::from_utf8_lossy(&failure.stderr).contains("import_blocked"));
    assert_eq!(fs::read(&project).unwrap(), baseline);
    session.close();
}

#[test]
fn curved_cutout_remains_native_and_blocks_copper_crossing_the_opening() {
    let cases = Cases::new("curved-cutout");
    let project = cases.dir.join("board.etch");
    let mut mcp = mcp::Session::spawn(BIN, &project, &cases.dir.join("mcp"), None);
    let cutout = json!([
        {"type":"arc","start":[8,6],"mid":[10,4],"end":[12,6]},
        {"type":"arc","start":[12,6],"mid":[10,8],"end":[8,6]}
    ]);
    assert_eq!(mcp.tool("apply", json!({"revision":0,"edits":[
        {"op":"board_profile","outer":[[0,0],[20,0],[20,15],[0,15],[0,0]],"cutout_segments":[cutout]},
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[4,6],"rotation":0,"side":"top"},
        {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[16,6],"rotation":0,"side":"top"},
        {"op":"connect","net":"TEST","pads":["R1.2","R2.1"]},
        {"op":"track","id":"crossing","net":"TEST","side":"top","from":[5,6],"to":[15,6],"width":0.2},
        {"op":"track","id":"near-curve","net":"TEST","side":"top","from":[9,8.1],"to":[11,8.1],"width":0.2}
    ]})).0["revision"], 1);
    let detail = report::read(
        mcp.tool("inspect", json!({"revision":1,"view":"profile"}))
            .0,
    );
    assert_eq!(detail["arc_count"], 2);
    assert_eq!(
        detail["cutout_manufacturing_roles"][0]["role"],
        "routed_profile_contour"
    );
    assert_eq!(
        detail["cutout_manufacturing_roles"][0]["conventional_drill"],
        false
    );
    assert_eq!(
        detail["cutout_segments_um"]["0"],
        json!([
            {"type":"arc","start":[8000,6000],"mid":[10000,4000],"end":[12000,6000]},
            {"type":"arc","start":[12000,6000],"mid":[10000,8000],"end":[8000,6000]}
        ])
    );
    let drc = report::read(mcp.tool("inspect", json!({"revision":1})).0);
    assert!(drc["issues"].as_array().unwrap().iter().any(|issue| {
        issue["code"] == "board_edge" && issue["items"] == json!(["track/crossing"])
    }));
    assert!(drc["issues"].as_array().unwrap().iter().any(|issue| {
        issue["code"] == "board_edge" && issue["items"] == json!(["track/near-curve"])
    }));
    let svg = mcp.tool("export", json!({"revision":1,"format":"svg"})).0;
    let svg = fs::read_to_string(svg["svg"].as_str().unwrap()).unwrap();
    assert!(svg.contains("M 8 6 A 2 2 0 0 1 12 6 A 2 2 0 0 1 8 6 Z"));
    let fab = mcp.tool("export", json!({"revision":1,"format":"fab"})).0;
    let mut archive =
        zip::ZipArchive::new(fs::File::open(fab["zip"].as_str().unwrap()).unwrap()).unwrap();
    let parser = gerber_parser::parse(std::io::BufReader::new(
        archive.by_name("outline.gbr").unwrap(),
    ))
    .unwrap();
    assert!(parser.errors().is_empty(), "{:?}", parser.errors());
    assert_eq!(
        parser
            .commands()
            .iter()
            .filter(|command| {
                use gerber_parser::gerber_types::{Command, DCode, FunctionCode, Operation};
                matches!(
                    command,
                    Command::FunctionCode(FunctionCode::DCode(DCode::Operation(
                        Operation::Interpolate(_, Some(_))
                    )))
                )
            })
            .count(),
        2
    );
    let before = fs::read(&project).unwrap();
    let (failed, _) = mcp.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":1,"edits":[
            {"op":"board_profile","outer":[[0,0],[20,0],[20,15],[0,15],[0,0]],
                "cutouts":[[[9,5],[11,5],[11,7],[9,7],[9,5]]],"cutout_segments":[cutout]}
        ]}}),
    );
    assert_eq!(failed["isError"], true, "{failed}");
    assert!(
        failed
            .to_string()
            .contains("cutouts must not touch or overlap"),
        "{failed}"
    );
    assert_eq!(fs::read(&project).unwrap(), before);
    mcp.close();
    let mut reopened = mcp::Session::spawn(BIN, &project, &cases.dir.join("mcp-reopened"), None);
    let restored = report::read(
        reopened
            .tool("inspect", json!({"revision":1,"view":"profile"}))
            .0,
    );
    assert_eq!(restored["arc_count"], 2);
    assert_eq!(
        restored["cutout_segments_um"]["0"][0]["start"],
        json!([8000, 6000])
    );
    assert_eq!(
        restored["cutout_segments_um"]["0"][1]["end"],
        json!([8000, 6000])
    );
    let kicad = reopened
        .tool("export", json!({"revision":1,"format":"kicad_pcb"}))
        .0;
    let mut imported = mcp::Session::spawn(
        BIN,
        &cases.dir.join("kicad-roundtrip.etch"),
        &cases.dir.join("kicad-import"),
        None,
    );
    let result = imported
        .tool(
            "import",
            json!({"revision":0,"format":"kicad_pcb","path":kicad["kicad_pcb"]}),
        )
        .0;
    assert_eq!(result["revision"], 1);
    let roundtrip = report::read(
        imported
            .tool("inspect", json!({"revision":1,"view":"profile"}))
            .0,
    );
    assert_eq!(
        roundtrip["cutout_segments_um"]["0"],
        restored["cutout_segments_um"]["0"]
    );
    imported.close();
    reopened.close();
}

#[test]
fn rounded_cutout_edit_appends_exact_circles_and_capsules() {
    let cases = Cases::new("rounded-cutouts");
    let project = cases.dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &project, &cases.dir.join("mcp"), None);
    let first = session
        .tool(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[20,20]},
                {"op":"add_rounded_cutout","center":[5,5],"width":2}
            ]}),
        )
        .0;
    assert_eq!(first["revision"], 1);
    let batch = cases.dir.join("capsule.json");
    fs::write(
        &batch,
        br#"[{"op":"add_rounded_cutout","center":[14,12],"width":2,"length":6,"rotation":90}]"#,
    )
    .unwrap();
    let output = Command::new(BIN)
        .arg("apply")
        .arg(&project)
        .arg("1")
        .arg(&batch)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let profile = |session: &mut mcp::Session, revision| {
        report::read(
            session
                .tool("inspect", json!({"view":"profile","revision":revision}))
                .0,
        )
    };
    let before_cutouts = profile(&mut session, 1);
    let after_cutouts = profile(&mut session, 2);
    assert_eq!(before_cutouts["arc_count"], 2);
    assert_eq!(after_cutouts["arc_count"], 4);
    assert_eq!(
        after_cutouts["cutout_segments_um"]["0"],
        before_cutouts["cutout_segments_um"]["0"]
    );
    assert_eq!(
        after_cutouts["cutout_segments_um"]["1"],
        json!([
            {"type":"line","start":[15000,10000],"end":[15000,14000]},
            {"type":"arc","start":[15000,14000],"mid":[14000,15000],"end":[13000,14000]},
            {"type":"line","start":[13000,14000],"end":[13000,10000]},
            {"type":"arc","start":[13000,10000],"mid":[14000,9000],"end":[15000,10000]}
        ])
    );
    let baseline = fs::read(&project).unwrap();
    for (center, width, length, error) in [
        ([5, 5], 2, 2, "touch or overlap"),
        ([1, 1], 4, 4, "strictly inside"),
        ([10, 10], 4, 2, "at least its width"),
    ] {
        let (reply, _) = session.request(
            "tools/call",
            json!({
                "name":"apply","arguments":{"revision":2,"edits":[
                    {"op":"add_rounded_cutout","center":center,"width":width,"length":length}
                ]}
            }),
        );
        assert_eq!(reply["isError"], true, "{reply}");
        assert!(reply.to_string().contains(error), "{reply}");
        assert_eq!(fs::read(&project).unwrap(), baseline);
    }
    session.close();
}
