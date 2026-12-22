#[path = "support/mcp.rs"]
mod mcp;

use etchline::engine::Engine;
use serde_json::{Value, json};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_etchline");

struct Workspace(PathBuf);

impl Workspace {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "etchline-viewer-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn project(&self) -> PathBuf {
        self.0.join("board.etch")
    }

    fn initialize(&self) {
        let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
        let engine = Engine::new(self.project(), None);
        engine
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap();
        engine
            .call(
                "apply",
                json!({"revision":1,"edits":[
                    {"op":"add_schematic_sheet","id":"power","name":"Power"},
                    {"op":"assign_symbol_sheet","id":"U1","sheet":"power"}
                ]}),
            )
            .unwrap();
        engine
            .call(
                "apply",
                json!({"revision":2,"edits":[{"op":"set_copper_layers","inner":["plane"]}]}),
            )
            .unwrap();
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
}

fn request(url: &str, request: &str) -> String {
    String::from_utf8(request_bytes(url, request)).unwrap()
}

fn request_bytes(url: &str, request: &str) -> Vec<u8> {
    let address = url.strip_prefix("http://").unwrap();
    let mut stream = TcpStream::connect(address).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    stream.shutdown(std::net::Shutdown::Write).unwrap();
    let mut response = Vec::new();
    if let Err(error) = stream.read_to_end(&mut response) {
        assert_eq!(error.kind(), std::io::ErrorKind::ConnectionReset);
        assert!(!response.is_empty());
    }
    response
}

#[test]
fn loopback_viewer_serves_current_board_and_rejects_untrusted_requests() {
    let work = Workspace::new();
    work.initialize();
    let mut server = mcp::Session::spawn(BIN, &work.project(), &work.0.join("artifacts"), None);
    let started = server.tool("viewer", json!({"action":"start","port":0})).0;
    let url = started["url"].as_str().unwrap();
    assert_eq!(started["host"], "127.0.0.1");
    let page = request(
        url,
        &format!(
            "GET / HTTP/1.1\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    assert!(page.starts_with("HTTP/1.1 200 OK"));
    assert!(page.contains("Content-Security-Policy:"));
    assert!(page.contains("setInterval(refreshHistory, 2000)"));
    assert!(page.contains("href=\"/3d\""));

    let glb_page = request(
        url,
        &format!(
            "GET /3d HTTP/1.1\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    assert!(glb_page.starts_with("HTTP/1.1 200 OK"));
    assert!(glb_page.contains("Flat shaded isometric view"));
    let glb = request_bytes(
        url,
        &format!(
            "GET /scene.glb HTTP/1.1\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    let header_end = glb
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .unwrap()
        + 4;
    assert!(glb.starts_with(b"HTTP/1.1 200 OK"));
    assert_eq!(&glb[header_end..header_end + 4], b"glTF");
    assert!(page.contains("Local viewer"));

    let svg = request(
        url,
        &format!(
            "GET /board.svg?side=bottom HTTP/1.1\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    assert!(svg.starts_with("HTTP/1.1 200 OK"));
    assert!(svg.contains("<svg"));

    let schematic = request(
        url,
        &format!(
            "GET /schematic.svg?sheet=power HTTP/1.1\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    assert!(schematic.starts_with("HTTP/1.1 200 OK"));
    assert!(schematic.contains("<svg"));
    assert!(schematic.contains("U1"));
    let unknown_sheet = request(
        url,
        &format!(
            "GET /schematic.svg?sheet=unknown HTTP/1.1\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    assert!(unknown_sheet.starts_with("HTTP/1.1 404 Not Found"));

    let layers = request(
        url,
        &format!(
            "GET /layers.json HTTP/1.1\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    assert!(layers.contains("[\"top\",\"plane\",\"bottom\"]"));
    let inner_copper = request(
        url,
        &format!(
            "GET /copper.svg?layer=plane HTTP/1.1\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    assert!(inner_copper.starts_with("HTTP/1.1 200 OK"));
    assert!(inner_copper.contains("data-view=\"plane\""));
    let invalid_layer = request(
        url,
        &format!(
            "GET /copper.svg?layer=../secret HTTP/1.1\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    assert!(invalid_layer.starts_with("HTTP/1.1 404 Not Found"));

    let history = request(
        url,
        &format!(
            "GET /history.json HTTP/1.1\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    assert!(history.starts_with("HTTP/1.1 200 OK"));
    assert!(history.contains("\"head\":3"));
    Engine::new(work.project(), None)
        .call(
            "apply",
            json!({"revision":3,"edits":[{"op":"set_board_thickness","thickness_mm":2.0}]}),
        )
        .unwrap();
    let updated_history = request(
        url,
        &format!(
            "GET /history.json HTTP/1.1\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    assert!(updated_history.contains("Cache-Control: no-store"));
    assert!(updated_history.contains("\"head\":4"));
    let copper_diff = request(
        url,
        &format!(
            "GET /diff.svg?from=1&to=3&kind=copper&layer=top HTTP/1.1\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    assert!(copper_diff.starts_with("HTTP/1.1 200 OK"), "{copper_diff}");
    assert!(copper_diff.contains("<svg"));
    let schematic_diff = request(
        url,
        &format!(
            "GET /diff.svg?from=1&to=2&kind=schematic HTTP/1.1\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    assert!(schematic_diff.starts_with("HTTP/1.1 200 OK"));
    assert!(schematic_diff.contains("<svg"));
    let unknown_revision = request(
        url,
        &format!(
            "GET /diff.svg?from=0&to=999&kind=copper&layer=top HTTP/1.1\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    assert!(unknown_revision.starts_with("HTTP/1.1 404 Not Found"));

    let bad_host = request(url, "GET / HTTP/1.1\r\nHost: example.com\r\n\r\n");
    assert!(bad_host.starts_with("HTTP/1.1 403 Forbidden"));
    let bad_origin = request(
        url,
        &format!(
            "GET / HTTP/1.1\r\nHost: {}\r\nOrigin: http://example.com\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    assert!(bad_origin.starts_with("HTTP/1.1 403 Forbidden"));
    let post = request(
        url,
        &format!(
            "POST / HTTP/1.1\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    assert!(post.starts_with("HTTP/1.1 405 Method Not Allowed"));
    let body_request = request(
        url,
        &format!(
            "GET / HTTP/1.1\r\nHost: {}\r\nContent-Length: 1\r\n\r\nx",
            url.trim_start_matches("http://")
        ),
    );
    assert!(body_request.starts_with("HTTP/1.1 400 Bad Request"));
    let duplicate_host = request(
        url,
        &format!(
            "GET / HTTP/1.1\r\nHost: {}\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://"),
            url.trim_start_matches("http://")
        ),
    );
    assert!(duplicate_host.starts_with("HTTP/1.1 403 Forbidden"));
    let old_protocol = request(
        url,
        &format!(
            "GET / HTTP/1.0\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    assert!(old_protocol.starts_with("HTTP/1.1 405 Method Not Allowed"));
    let unknown_route = request(
        url,
        &format!(
            "GET /unlisted HTTP/1.1\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    assert!(unknown_route.starts_with("HTTP/1.1 404 Not Found"));
    let oversized = request(
        url,
        &format!(
            "GET / HTTP/1.1\r\nHost: {}\r\nX-Pad: {}\r\n\r\n",
            url.trim_start_matches("http://"),
            "x".repeat(9000)
        ),
    );
    assert!(oversized.starts_with("HTTP/1.1 413 Payload Too Large"));
    let stopped = server.tool("viewer", json!({"action":"stop"})).0;
    assert_eq!(stopped["stopped"], true);
    server.close();

    let cli = Command::new(BIN)
        .args(["view", work.project().to_str().unwrap(), "0"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    assert!(String::from_utf8_lossy(&cli.stdout).contains("http://127.0.0.1:"));
}

#[test]
fn hierarchy_viewer_navigates_three_levels_at_an_explicit_revision() {
    let work = Workspace::new();
    work.initialize();
    let mut client = mcp::Session::spawn(BIN, &work.project(), &work.0.join("hierarchy"), None);
    client.tool("apply",json!({"revision":3,"edits":[
        {"op":"define_sheet_template","id":"outer","name":"Outer"},
        {"op":"define_sheet_template","id":"inner","name":"Inner"},
        {"op":"set_sheet_template_children","id":"outer","children":[{"name":"inner","template":"inner"}]},
        {"op":"instantiate_sheet_template","path":"root/U","template":"outer"}
    ]}));
    let started = client.tool("viewer", json!({"action":"start","port":0})).0;
    let url = started["url"].as_str().unwrap();
    let get = |path: &str| {
        request(
            url,
            &format!(
                "GET {path} HTTP/1.1\r\nHost: {}\r\n\r\n",
                url.trim_start_matches("http://")
            ),
        )
    };
    let tree = get("/hierarchy.json?revision=4");
    let data: Value = serde_json::from_str(tree.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(data["targets"]["root/U/inner"]["parent"], "root/U");
    assert_eq!(data["targets"]["root/U"]["parent"], "root");
    let child = get("/schematic.svg?sheet=root/U/inner&revision=4");
    assert!(child.starts_with("HTTP/1.1 200 OK"), "{child}");
    assert!(child.contains("schematic.svg?sheet=root/U"));
    assert!(get("/schematic.svg?sheet=root/U/inner&revision=3").starts_with("HTTP/1.1 404"));
    assert!(get("/?sheet=root/U/inner").contains("Schematic hierarchy"));
    client.tool("viewer", json!({"action":"stop"}));
    client.close();
}

#[test]
fn schematic_page_keys_zoom_and_pan_by_revision_and_instance() {
    let work = Workspace::new();
    work.initialize();
    let mut client = mcp::Session::spawn(BIN, &work.project(), &work.0.join("pan"), None);
    let started = client.tool("viewer", json!({"action":"start","port":0})).0;
    let url = started["url"].as_str().unwrap();
    let page = request(
        url,
        &format!(
            "GET / HTTP/1.1\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    assert!(page.contains("viewportKey(revision, path)"));
    assert!(page.contains("sessionStorage.getItem(key)"));
    assert!(page.contains("restoreViewport(selectedRevision,path)"));
    assert!(page.contains("aria-label=\"Zoom in\""));
    assert!(page.contains("etchline-review-high-contrast"));
    assert!(page.contains("reviewContrast.setAttribute(\"aria-pressed\", String(enabled))"));
    assert!(page.contains("aria-relevant=\"text\""));
    assert!(page.contains("if (element.textContent !== message) element.textContent = message"));
    assert!(page.contains("aria-valuetext=\"Divider at 50 percent\""));
    assert!(
        page.contains("ArrowLeft:comparisonAmount-5,ArrowRight:comparisonAmount+5,Home:0,End:100")
    );
    assert!(page.contains("comparisonDivider.setAttribute(\"aria-valuetext\", \"Divider at \" + percent + \" percent\")"));
    assert!(page.contains("Non-color layer and selection key"));
    assert!(page.contains("Top copper: solid marker, layer label Top"));
    assert!(page.contains("Bottom copper: dashed marker, layer label Bottom"));
    assert!(page.contains("Adjacent-layer overlay: diagonal hatch and selected layer name"));
    assert!(
        page.contains("Selected object: double outline; identity appears in the object status")
    );
    assert!(page.contains("id=\"measure-unit\""));
    assert!(page.contains("const settings = {mm:[1000,3],in:[25400,4],mil:[25.4,1]}"));
    assert!(
        page.contains("distanceOutput.dataset.distanceUm = String(lastMeasurement.distanceUm)")
    );
    assert!(page.contains("lastMeasurement.first.join(\", \")"));
    assert!(page.contains("lastMeasurement.layer"));
    assert!(page.contains("lastMeasurement.revision"));
    assert!(page.contains("id=\"queue-export\""));
    assert!(page.contains("function escapeReportText(value)"));
    assert!(page.contains("Ordered review entries"));
    assert!(page.contains("entry.note || \"\""));
    assert!(page.contains("id=\"show-assembly-comparison\""));
    assert!(page.contains("view.src = \"/assembly.svg?revision=\" + selectedRevision"));
    assert!(page.contains("Saved revision unavailable: r"));
    assert!(page.contains("Saved layer unavailable: \" + entry.layer"));
    assert!(page.contains("Saved object unavailable: \" + entry.target"));
    assert!(page.contains("id=\"export-review-scene\""));
    assert!(
        page.contains("selected_variant:new URLSearchParams(location.search).get(\"variant\")")
    );
    assert!(page.contains("selected_object:boardHits[hitIndex]?.id ?? null"));
    assert!(page.contains("review-metadata.json"));
    assert!(page.contains("Selectable \" + hit.kind + \" \" + hit.id + \" on \" + layer.value"));
    assert!(page.contains("hitOutput.setAttribute(\"aria-label\", description)"));
    assert!(page.contains("<output id=\"object-hit\" aria-live=\"polite\" tabindex=\"-1\">"));
    assert!(page.contains("hitOutput.focus({preventScroll:true})"));
    assert!(page.contains("button.textContent = \"Go to finding at \" + issue.at_um.join(\", \")"));
    assert!(page.contains("button.setAttribute(\"aria-label\", \"Go to \" + issue.code"));
    client.tool("viewer", json!({"action":"stop"}));
    client.close();
}

#[test]
fn keyboard_review_path_reaches_layers_findings_and_back_navigation() {
    let page = include_str!("../src/viewer/page.html");
    assert!(page.contains("<div id=\"viewport\" tabindex=\"0\""));
    assert!(page.contains("id=\"board-keyboard-help\""));
    assert!(page.contains("key === \"[\" || key === \"]\""));
    assert!(page.contains("key === \"f\" || key === \"F\""));
    assert!(page.contains("button.textContent = \"Go to finding at \""));
    assert!(page.contains("viewport.focus()"));
    assert!(page.contains("event.key === \"Escape\" && mode === \"probe\""));
}

#[test]
fn same_named_projects_keep_review_queues_isolated_by_project_identity() {
    let first = Workspace::new();
    let second = Workspace::new();
    first.initialize();
    second.initialize();
    let mut first_client =
        mcp::Session::spawn(BIN, &first.project(), &first.0.join("viewer"), None);
    let mut second_client =
        mcp::Session::spawn(BIN, &second.project(), &second.0.join("viewer"), None);
    let first_url = first_client
        .tool("viewer", json!({"action":"start","port":0}))
        .0["url"]
        .as_str()
        .unwrap()
        .to_owned();
    let second_url = second_client
        .tool("viewer", json!({"action":"start","port":0}))
        .0["url"]
        .as_str()
        .unwrap()
        .to_owned();
    let identity = |url: &str| {
        serde_json::from_str::<Value>(
            request(
                url,
                &format!(
                    "GET /review-project.json HTTP/1.1\r\nHost: {}\r\n\r\n",
                    url.trim_start_matches("http://")
                ),
            )
            .split_once("\r\n\r\n")
            .unwrap()
            .1,
        )
        .unwrap()["identity"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(first.project().file_name(), second.project().file_name());
    assert_ne!(identity(&first_url), identity(&second_url));
    let page = include_str!("../src/viewer/page.html");
    assert!(page.contains("localStorage.getItem(\"etchline-review-queue:\" + identity)"));
    first_client.tool("viewer", json!({"action":"stop"}));
    second_client.tool("viewer", json!({"action":"stop"}));
    first_client.close();
    second_client.close();
}

#[test]
fn repeated_symbols_are_searchable_by_distinct_qualified_references() {
    let work = Workspace::new();
    work.initialize();
    let mut client = mcp::Session::spawn(BIN, &work.project(), &work.0.join("search"), None);
    client.tool(
        "apply",
        json!({"revision":3,"edits":[
            {"op":"define_sheet_template","id":"cell","name":"Cell"},
            {"op":"set_sheet_template_symbols","id":"cell","symbols":[
                {"local_ref":"C1","part":"C-0805","library_revision":1}
            ]},
            {"op":"instantiate_sheet_template","path":"root/U1","template":"cell"},
            {"op":"instantiate_sheet_template","path":"root/U10","template":"cell"}
        ]}),
    );
    let started = client.tool("viewer", json!({"action":"start","port":0})).0;
    let url = started["url"].as_str().unwrap();
    let response = request(
        url,
        &format!(
            "GET /references.json?revision=4 HTTP/1.1\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    let payload: Value = serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap();
    let refs = payload["references"].as_array().unwrap();
    assert_eq!(refs[0]["qualified_reference"], "root/U1/C1");
    assert_eq!(refs[1]["qualified_reference"], "root/U10/C1");
    assert_ne!(refs[0]["reference"], refs[1]["reference"]);
    assert_eq!(payload["revision"], 4);
    client.tool("viewer", json!({"action":"stop"}));
    client.close();
}

#[test]
fn repeated_template_pins_cross_probe_their_own_placed_pads() {
    let page = include_str!("../src/viewer/page.html");
    assert!(page.contains("resolveReviewAssociation(entry.revision, entry.target)"));
    assert!(page.contains("openQueuedSymbolPin(entry)"));
    let work = Workspace::new();
    let mut client = mcp::Session::spawn(BIN, &work.project(), &work.0.join("probe"), None);
    client.tool(
        "apply",
        json!({"revision":0,"edits":[
            {"op":"outline","min":[0,0],"max":[26,20]},
            {"op":"define_sheet_template","id":"cell","name":"Cell"},
            {"op":"set_sheet_template_symbols","id":"cell","symbols":[
                {"local_ref":"J1","part":"POWER-2","library_revision":1}
            ]},
            {"op":"instantiate_sheet_template","path":"root/A","template":"cell"},
            {"op":"instantiate_sheet_template","path":"root/B","template":"cell"},
            {"op":"project_sheet_templates"},
            {"op":"place_component","id":"J1","at":[13,15],"rotation":0,"side":"top"},
            {"op":"place_component","id":"J2","at":[18,15],"rotation":0,"side":"bottom"}
        ]}),
    );
    let started = client.tool("viewer", json!({"action":"start","port":0})).0;
    let url = started["url"].as_str().unwrap();
    let get = |path: &str| {
        request(
            url,
            &format!(
                "GET {path} HTTP/1.1\r\nHost: {}\r\n\r\n",
                url.trim_start_matches("http://")
            ),
        )
    };
    let top_assembly = get("/assembly.svg?revision=1&side=top");
    let bottom_assembly = get("/assembly.svg?revision=1&side=bottom");
    assert!(
        top_assembly.contains("data-component=\"J1\""),
        "{top_assembly}"
    );
    assert!(
        top_assembly.contains("data-item=\"pad/J1.POS\""),
        "{top_assembly}"
    );
    assert!(
        !top_assembly.contains("data-component=\"J2\""),
        "{top_assembly}"
    );
    assert!(
        bottom_assembly.contains("data-component=\"J2\""),
        "{bottom_assembly}"
    );
    assert!(
        bottom_assembly.contains("data-item=\"pad/J2.POS\""),
        "{bottom_assembly}"
    );
    assert!(
        !bottom_assembly.contains("data-component=\"J1\""),
        "{bottom_assembly}"
    );
    for (instance, pad) in [("A", "J1.POS"), ("B", "J2.POS")] {
        let response = get(&format!(
            "/symbol-pins.json?revision=1&reference=root/{instance}/J1"
        ));
        let result: Value =
            serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap();
        let pins = result["pins"].as_array().unwrap();
        assert!(
            pins.iter()
                .any(|pin| pin["pin"] == "POS" && pin["board_pad"] == pad)
        );
        let view = get(&format!("/pad.svg?revision=1&pad={pad}"));
        assert!(
            view.contains(&format!("data-probed-pad=\"{pad}\"")),
            "{view}"
        );
        assert_eq!(view.matches("data-probed-pad=").count(), 1);
    }
    client.tool("viewer", json!({"action":"stop"}));
    client.close();
}

#[test]
fn a_template_net_highlight_follows_bindings_and_excludes_an_unbound_sibling() {
    let work = Workspace::new();
    let mut client = mcp::Session::spawn(BIN, &work.project(), &work.0.join("resolved"), None);
    client.tool("apply",json!({"revision":0,"edits":[
        {"op":"define_sheet_template","id":"cell","name":"Cell","ports":[{"name":"IN","net":"LOCAL","direction":"input"}]},
        {"op":"set_sheet_template_symbols","id":"cell","symbols":[{"local_ref":"J1","part":"POWER-2","library_revision":1}]},
        {"op":"set_sheet_template_pins","id":"cell","connections":[{"pin":"J1.POS","net":"LOCAL"}]},
        {"op":"define_sheet_template","id":"parent","name":"Parent"},
        {"op":"set_sheet_template_nets","id":"parent","nets":["POWER"]},
        {"op":"set_sheet_template_children","id":"parent","children":[
            {"name":"A","template":"cell"},{"name":"B","template":"cell"},{"name":"C","template":"cell"}
        ]},
        {"op":"set_sheet_template_bindings","id":"parent","bindings":[
            {"child":"A","port":"IN","parent_net":"POWER"},{"child":"B","port":"IN","parent_net":"POWER"}
        ]},
        {"op":"instantiate_sheet_template","path":"root/U","template":"parent"}
    ]}));
    let started = client.tool("viewer", json!({"action":"start","port":0})).0;
    let url = started["url"].as_str().unwrap();
    let get = |path: &str| {
        request(
            url,
            &format!(
                "GET {path} HTTP/1.1\r\nHost: {}\r\n\r\n",
                url.trim_start_matches("http://")
            ),
        )
    };
    let reply = get("/net-members.json?revision=1&net=root/U/A/LOCAL");
    let result: Value = serde_json::from_str(reply.split_once("\r\n\r\n").unwrap().1).unwrap();
    let paths = result["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pin| pin["path"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(paths, ["root/U/A", "root/U/B"]);
    for (instance, expected) in [("A", 1), ("B", 1), ("C", 0)] {
        let svg = get(&format!(
            "/schematic.svg?sheet=root/U/{instance}&revision=1&net=root/U/A/LOCAL"
        ));
        assert!(svg.starts_with("HTTP/1.1 200"), "{svg}");
        assert_eq!(
            svg.matches("class=\"resolved-net-highlight\"").count(),
            expected
        );
    }
    client.tool("viewer", json!({"action":"stop"}));
    client.close();
}

#[test]
fn instance_erc_navigation_marks_the_exact_repeated_symbol_pin() {
    let work = Workspace::new();
    let mut client =
        mcp::Session::spawn(BIN, &work.project(), &work.0.join("erc-navigation"), None);
    client.tool(
        "apply",
        json!({"revision":0,"edits":[
            {"op":"define_sheet_template","id":"cell","name":"Cell"},
            {"op":"set_sheet_template_symbols","id":"cell","symbols":[
                {"local_ref":"U1","part":"FT232RL","library_revision":1}
            ]},
            {"op":"instantiate_sheet_template","path":"root/A","template":"cell"},
            {"op":"instantiate_sheet_template","path":"root/B","template":"cell"}
        ]}),
    );
    let started = client.tool("viewer", json!({"action":"start","port":0})).0;
    let url = started["url"].as_str().unwrap();
    let get = |path: &str| {
        request(
            url,
            &format!(
                "GET {path} HTTP/1.1\r\nHost: {}\r\n\r\n",
                url.trim_start_matches("http://")
            ),
        )
    };
    let reply = get("/erc-navigation.json?revision=1");
    let result: Value = serde_json::from_str(reply.split_once("\r\n\r\n").unwrap().1).unwrap();
    let issue = result["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|issue| issue["endpoint"] == "root/B/U1.26")
        .unwrap();
    assert_eq!(issue["instance"], "root/B");
    let target = get("/schematic.svg?sheet=root/B&revision=1&pin=root/B/U1.26");
    assert_eq!(
        target.matches("class=\"erc-pin-focus\"").count(),
        1,
        "{target}"
    );
    let mismatch = get("/schematic.svg?sheet=root/A&revision=1&pin=root/B/U1.26");
    assert!(mismatch.starts_with("HTTP/1.1 404"), "{mismatch}");
    client.tool("viewer", json!({"action":"stop"}));
    client.close();
}

#[test]
fn a_removed_instance_leaves_the_remaining_sibling_navigable() {
    let work = Workspace::new();
    let mut client = mcp::Session::spawn(BIN, &work.project(), &work.0.join("missing"), None);
    client.tool(
        "apply",
        json!({"revision":0,"edits":[
            {"op":"define_sheet_template","id":"cell","name":"Cell"},
            {"op":"instantiate_sheet_template","path":"root/U1","template":"cell"},
            {"op":"instantiate_sheet_template","path":"root/U10","template":"cell"}
        ]}),
    );
    client.tool(
        "apply",
        json!({"revision":1,"edits":[
            {"op":"delete_sheet_template_instance","path":"root/U1"}
        ]}),
    );
    let started = client.tool("viewer", json!({"action":"start","port":0})).0;
    let url = started["url"].as_str().unwrap();
    let get = |path: &str| {
        request(
            url,
            &format!(
                "GET {path} HTTP/1.1\r\nHost: {}\r\n\r\n",
                url.trim_start_matches("http://")
            ),
        )
    };
    let page = get("/?sheet=root/U1");
    assert!(page.contains("id=\"missing-instance\" role=\"status\""));
    assert!(page.contains("address = address.slice(0,address.lastIndexOf"));
    assert!(get("/schematic.svg?sheet=root/U1&revision=2").starts_with("HTTP/1.1 404"));
    assert!(get("/schematic.svg?sheet=root/U10&revision=2").starts_with("HTTP/1.1 200"));
    assert!(get("/hierarchy.json?revision=2").contains("\"children\":[\"root/U10\"]"));
    client.tool("viewer", json!({"action":"stop"}));
    client.close();
}

#[test]
fn viewer_groups_repeated_instance_changes_under_their_definition() {
    let work = Workspace::new();
    let mut client = mcp::Session::spawn(BIN, &work.project(), &work.0.join("template-diff"), None);
    client.tool(
        "apply",
        json!({"revision":0,"edits":[
            {"op":"define_sheet_template","id":"cell","name":"Cell"},
            {"op":"instantiate_sheet_template","path":"root/A","template":"cell"},
            {"op":"instantiate_sheet_template","path":"root/B","template":"cell"}
        ]}),
    );
    client.tool(
        "apply",
        json!({"revision":1,"edits":[{"op":"rename_sheet_template","id":"cell","name":"Renamed"}]}),
    );
    let started = client.tool("viewer", json!({"action":"start","port":0})).0;
    let url = started["url"].as_str().unwrap();
    let response = request(
        url,
        &format!(
            "GET /template-diff.json?from=1&to=2 HTTP/1.1\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    );
    let payload: Value = serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(
        payload["definitions"],
        json!([
            {"id":"cell","name":"Renamed","fields":["name"],"instances":["root/A","root/B"]}
        ])
    );
    client.tool("viewer", json!({"action":"stop"}));
    client.close();
}

#[test]
#[ignore = "requires Node.js to execute the shipped hierarchy keyboard handler"]
fn keyboard_only_hierarchy_traversal_visits_each_child_and_returns_to_root() {
    let page = include_str!("../src/viewer/page.html");
    let start = page.find("function hierarchyKeyTarget").unwrap();
    let end = page[start..].find("hierarchy.addEventListener").unwrap() + start;
    let mut node = Command::new("node")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut script = String::from(&page[start..end]);
    script.push_str(
        r#"
const assert = require("node:assert/strict");
const targets = {
  root: {parent:null, children:["root/U1","root/U10"]},
  "root/U1": {parent:"root", children:["root/U1/leaf"]},
  "root/U1/leaf": {parent:"root/U1", children:[]},
  "root/U10": {parent:"root", children:["root/U10/leaf"]},
  "root/U10/leaf": {parent:"root/U10", children:[]}
};
let path = "root";
for (const [key, expected] of [
  ["ArrowRight","root/U1"],["ArrowRight","root/U1/leaf"],["ArrowLeft","root/U1"],
  ["ArrowDown","root/U10"],["ArrowRight","root/U10/leaf"],["ArrowLeft","root/U10"],
  ["ArrowLeft","root"]
]) {
  path = hierarchyKeyTarget(targets,path,key);
  assert.equal(path,expected);
}
assert.equal(hierarchyKeyTarget(targets,"root/U1/leaf","Home"),"root");
assert.equal(hierarchyKeyTarget(targets,"root/U10/leaf","ArrowRight"),null);
"#,
    );
    node.stdin
        .take()
        .unwrap()
        .write_all(script.as_bytes())
        .unwrap();
    let result = node.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn viewer_keeps_the_started_revision_across_external_edits() {
    let work = Workspace::new();
    work.initialize();
    let engine = Engine::new(work.project(), None);
    let started = engine
        .call("viewer", json!({"action":"start","revision":2}))
        .unwrap();
    let url = started["url"].as_str().unwrap();
    assert_eq!(started["revision"], 2);
    let get = |path: &str| {
        request(
            url,
            &format!(
                "GET {path} HTTP/1.1\r\nHost: {}\r\n\r\n",
                url.trim_start_matches("http://")
            ),
        )
    };
    let original = get("/copper.svg?layer=top");
    assert!(original.starts_with("HTTP/1.1 200 OK"));
    engine
        .call(
            "apply",
            json!({"revision":3,"edits":[{"op":"set_copper_layers","inner":["anotherPlane"]}]}),
        )
        .unwrap();
    assert_eq!(get("/copper.svg?layer=top"), original);
    let layers = get("/layers.json");
    assert!(layers.ends_with("[\"top\",\"bottom\"]"));
    let newer = get("/layers.json?revision=4");
    assert!(newer.contains("anotherPlane"));
    assert!(get("/copper.svg?layer=anotherPlane&revision=4").starts_with("HTTP/1.1 200 OK"));
    assert!(get("/copper.svg?layer=anotherPlane").starts_with("HTTP/1.1 404 Not Found"));
    assert!(get("/?layer=%61notherPlane").starts_with("HTTP/1.1 200 OK"));
    assert!(get("/copper.svg?layer=%61notherPlane&revision=4").starts_with("HTTP/1.1 200 OK"));
    assert!(get("/?layer=bad%26layer").starts_with("HTTP/1.1 404 Not Found"));
    let frame = get("/board-frame.json?revision=2");
    assert!(frame.contains("\"min_um\":[0,0]"), "{frame}");
    assert!(frame.contains("\"max_um\":[38000,27000]"), "{frame}");
    let page = get("/");
    assert!(page.contains("id=\"newer-revision\""));
    let history = get("/history.json");
    assert!(history.contains("\"head\":4"));
    assert!(history.contains("\"pinned_revision\":2"));
    engine.call("viewer", json!({"action":"stop"})).unwrap();
}

fn get_viewer(url: &str, path: &str) -> String {
    request(
        url,
        &format!(
            "GET {path} HTTP/1.1\r\nHost: {}\r\n\r\n",
            url.trim_start_matches("http://")
        ),
    )
}

fn viewer_json(url: &str, path: &str) -> Value {
    let response = get_viewer(url, path);
    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
}

#[test]
fn board_cursor_returns_overlapping_copper_in_stable_order() {
    let work = Workspace::new();
    let engine = Engine::new(work.project(), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,16]},
        {"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[3,10],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["R.1"]},
        {"op":"track","id":"path","net":"N","side":"top","from":[2,5],"to":[12,5],"width":0.3},
        {"op":"via","id":"joint","net":"N","at":[7,5],"diameter":0.8,"drill":0.4}
    ]})).unwrap();
    let reply = engine.call("viewer", json!({"action":"start"})).unwrap();
    let url = reply["url"].as_str().unwrap();
    let top = viewer_json(url, "/board-hits.json?revision=1&layer=top&x=7000&y=5000");
    assert_eq!(top["hits"].as_array().unwrap().len(), 2);
    assert_eq!(top["hits"][0]["id"], "via/joint");
    assert_eq!(top["hits"][1]["id"], "track/path");
    let bottom = viewer_json(
        url,
        "/board-hits.json?revision=1&layer=bottom&x=7000&y=5000",
    );
    assert_eq!(bottom["hits"].as_array().unwrap().len(), 1);
    engine.call("viewer", json!({"action":"stop"})).unwrap();
}

#[test]
fn viewer_draws_scoped_regional_width_and_clearance_overlays() {
    let work = Workspace::new();
    work.initialize();
    let engine = Engine::new(work.project(), None);
    engine
        .call(
            "apply",
            json!({"revision":3,"edits":[
                {"op":"rule_region","id":"fast-edge","polygon":[[3,3],[8,3],[8,8],[3,8]],
                    "layers":["top"],"minimum_trace_width_mm":0.45,"clearance_mm":0.6}
            ]}),
        )
        .unwrap();
    let started = engine.call("viewer", json!({"action":"start"})).unwrap();
    let url = started["url"].as_str().unwrap();
    let top = get_viewer(url, "/regional-rules.svg?revision=4&layer=top");
    assert!(top.starts_with("HTTP/1.1 200 OK"), "{top}");
    assert!(top.contains("data-region=\"fast-edge\""), "{top}");
    assert!(top.contains("data-minimum-width-um=\"450\""), "{top}");
    assert!(top.contains("data-clearance-um=\"600\""), "{top}");
    let inner = get_viewer(url, "/regional-rules.svg?revision=4&layer=plane");
    assert!(inner.starts_with("HTTP/1.1 200 OK"), "{inner}");
    assert!(!inner.contains("data-region=\"fast-edge\""), "{inner}");
    engine.call("viewer", json!({"action":"stop"})).unwrap();
}

#[test]
#[ignore = "requires Node.js to execute the shipped board coordinate transform"]
fn ruler_distance_agrees_across_mirrored_board_faces() {
    let page = include_str!("../src/viewer/page.html");
    let start = page.find("function nativePoint").unwrap();
    let end = page.find("function measurePoint").unwrap();
    let script = format!(
        r#"{}
const assert = require("node:assert/strict");
const center = [9000, 22000];
for (const mirrored of [false,true]) {{
  const sign = mirrored ? -1 : 1;
  const first = nativePoint(center, [30 * sign,40], .02, mirrored);
  const last = nativePoint(center, [90 * sign,120], .02, mirrored);
  assert.deepEqual(first,[10500,24000]);
  assert.equal(distanceMillimeters(first,last),5);
}}
"#,
        &page[start..end]
    );
    let result = Command::new("node").args(["-e", &script]).output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn ruler_drill_snap_resolves_offsets_and_ties() {
    let work = Workspace::new();
    let engine = Engine::new(work.project(), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[16,16]},
                {"op":"hole","id":"left","at":[3,5],"diameter":0.5,"drill_offset":[1,0]},
                {"op":"hole","id":"right","at":[6,5],"diameter":0.5}
            ]}),
        )
        .unwrap();
    let reply = engine.call("viewer", json!({"action":"start"})).unwrap();
    let url = reply["url"].as_str().unwrap();
    let snap = viewer_json(
        url,
        "/drill-snap.json?revision=1&layer=top&x=5000&y=5000&radius_um=1000",
    );
    assert_eq!(snap["snap"]["id"], "hole/left");
    assert_eq!(snap["snap"]["center_um"], json!([4000, 5000]));
    let miss = viewer_json(
        url,
        "/drill-snap.json?revision=1&layer=bottom&x=5000&y=5000&radius_um=999",
    );
    assert!(miss["snap"].is_null());
    engine.call("viewer", json!({"action":"stop"})).unwrap();
}

#[test]
fn picked_copper_gap_matches_the_engine_clearance_finding() {
    let work = Workspace::new();
    let engine = Engine::new(work.project(), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,16]},
        {"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[3,10],"rotation":0,"side":"top"},
        {"op":"connect","net":"A","pads":["R.1"]},
        {"op":"connect","net":"B","pads":["R.2"]},
        {"op":"track","id":"a","net":"A","side":"top","from":[2,5],"to":[12,5],"width":0.2},
        {"op":"track","id":"b","net":"B","side":"top","from":[2,5.3],"to":[12,5.3],"width":0.2}
    ]})).unwrap();
    let reply = engine.call("viewer", json!({"action":"start"})).unwrap();
    let url = reply["url"].as_str().unwrap();
    let gap = viewer_json(
        url,
        "/copper-gap.json?revision=1&layer=top&first=track%2Fa&second=track%2Fb",
    );
    let report = engine.call("inspect", json!({"revision":1})).unwrap();
    let report: Value =
        serde_json::from_reader(fs::File::open(report["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let issue = report["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|issue| issue["code"] == "clearance")
        .unwrap();
    let mut issue_ids = issue["items"].as_array().unwrap().clone();
    issue_ids.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
    assert_eq!(issue_ids, vec![json!("track/a"), json!("track/b")]);
    assert_eq!(gap["gap_um"], 100.0);
    assert_eq!(gap["clearance_um"], etchline::model::CLEARANCE);
    assert_eq!(gap["below_clearance"], true);
    engine.call("viewer", json!({"action":"stop"})).unwrap();
}

#[test]
fn isolated_copper_retains_a_net_through_its_vias() {
    let work = Workspace::new();
    let engine = Engine::new(work.project(), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,16]},
        {"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[3,10],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["R.1"]},
        {"op":"connect","net":"M","pads":["R.2"]},
        {"op":"track","id":"visible","net":"N","side":"top","from":[2,5],"to":[12,5],"width":0.3},
        {"op":"via","id":"joint","net":"N","at":[7,5],"diameter":0.8,"drill":0.4},
        {"op":"track","id":"hidden","net":"M","side":"bottom","from":[2,6],"to":[12,6],"width":0.3}
    ]})).unwrap();
    let reply = engine.call("viewer", json!({"action":"start"})).unwrap();
    let url = reply["url"].as_str().unwrap();
    let bottom = get_viewer(url, "/copper.svg?layer=bottom&revision=1&net=N");
    assert!(bottom.contains("data-item=\"via/joint\""), "{bottom}");
    assert!(!bottom.contains("track/hidden"));
    let top = get_viewer(url, "/copper.svg?layer=top&revision=1&net=N");
    assert!(top.contains("data-item=\"track/visible\""), "{top}");
    engine.call("viewer", json!({"action":"stop"})).unwrap();
}

#[test]
fn via_navigation_lists_only_the_blind_span() {
    let work = Workspace::new();
    let engine = Engine::new(work.project(), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,16]},
        {"op":"set_copper_layers","inner":["plane","power"]},
        {"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[3,10],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["R.1"]},
        {"op":"via","id":"blind","net":"N","at":[7,5],"diameter":0.8,"drill":0.4,"span":{"from":"top","to":"plane"}}
    ]})).unwrap();
    let reply = engine.call("viewer", json!({"action":"start"})).unwrap();
    let url = reply["url"].as_str().unwrap();
    let via = viewer_json(url, "/via-span.json?revision=1&id=via%2Fblind");
    assert_eq!(via["layers"], json!(["top", "plane"]));
    engine.call("viewer", json!({"action":"stop"})).unwrap();
}

#[test]
fn review_findings_counts_reconcile_with_board_and_fabrication_reports() {
    let page = include_str!("../src/viewer/page.html");
    assert!(page.contains("<table id=\"finding-results\">"));
    assert!(page.contains("Location (µm)"));
    assert!(page.contains("issue.at_um ? issue.at_um.join(\", \") : \"Not localized\""));
    assert!(page.contains(
        "candidate.kind === selectedObject.kind && candidate.net === selectedObject.net"
    ));
    assert!(page.contains("Selection cleared: object identity is unavailable or changed"));
    let work = Workspace::new();
    let engine = Engine::new(work.project(), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,16]},
        {"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[3,10],"rotation":0,"side":"top"},
        {"op":"connect","net":"A","pads":["R.1"]},
        {"op":"connect","net":"B","pads":["R.2"]},
        {"op":"track","id":"a","net":"A","side":"top","from":[2,5],"to":[12,5],"width":0.1},
        {"op":"track","id":"b","net":"B","side":"top","from":[2,5.17],"to":[12,5.17],"width":0.1}
    ]})).unwrap();
    let drc = engine.call("inspect", json!({"revision":1})).unwrap();
    let dfm = engine
        .call("inspect", json!({"revision":1,"view":"dfm"}))
        .unwrap();
    let reply = engine.call("viewer", json!({"action":"start"})).unwrap();
    let url = reply["url"].as_str().unwrap();
    let all = viewer_json(url, "/review-findings.json?revision=1");
    assert_eq!(all["source_counts"]["error"], drc["issue_count"]);
    assert_eq!(all["source_counts"]["warning"], dfm["issue_count"]);
    let top = viewer_json(
        url,
        "/review-findings.json?revision=1&layer=top&severity=error",
    );
    assert!(top["visible_count"].as_u64().unwrap() > 0);
    assert_eq!(top["source_counts"], all["source_counts"]);
    engine.call("viewer", json!({"action":"stop"})).unwrap();
}

#[test]
fn ratsnest_group_navigation_lists_each_disconnected_group_once() {
    let work = Workspace::new();
    let engine = Engine::new(work.project(), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,16]},
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[3,5],"rotation":0,"side":"top"},
        {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[9,5],"rotation":0,"side":"bottom"},
        {"op":"place","id":"R3","part":"R-0805","library_revision":1,"at":[15,5],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["R1.1","R2.1","R3.1"]}
    ]})).unwrap();
    let started = engine.call("viewer", json!({"action":"start"})).unwrap();
    let url = started["url"].as_str().unwrap();
    let result = viewer_json(url, "/review-ratsnest.json?revision=1");
    let groups = result["groups"].as_array().unwrap();
    let targets = groups
        .iter()
        .map(|group| group["representative"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(targets, ["R1.1", "R2.1", "R3.1"]);
    assert_eq!(groups[1]["layer"], "bottom");
    assert_eq!(viewer_json(url, "/review-ratsnest.json?revision=1"), result);
    engine.call("viewer", json!({"action":"stop"})).unwrap();
}

#[test]
fn divider_revisions_share_one_frame_for_different_extents() {
    let work = Workspace::new();
    let engine = Engine::new(work.project(), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[1,2],"max":[11,12]}]}),
        )
        .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"outline","min":[-1,-2],"max":[9,14]}]}),
        )
        .unwrap();
    let reply = engine.call("viewer", json!({"action":"start"})).unwrap();
    let url = reply["url"].as_str().unwrap();
    for layer in ["top", "bottom"] {
        for (revision, against) in [(1, 2), (2, 1)] {
            let drawing = get_viewer(
                url,
                &format!("/comparison.svg?revision={revision}&against={against}&layer={layer}"),
            );
            assert!(drawing.contains("viewBox=\"0 0 12 16\""), "{drawing}");
        }
    }
    engine.call("viewer", json!({"action":"stop"})).unwrap();
}

#[test]
fn bookmark_target_is_reported_missing_at_a_revised_board() {
    let work = Workspace::new();
    let engine = Engine::new(work.project(), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,16]},
        {"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[3,10],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["R.1"]},
        {"op":"via","id":"marked","net":"N","at":[7,5],"diameter":0.8,"drill":0.4}
    ]})).unwrap();
    let started = engine.call("viewer", json!({"action":"start"})).unwrap();
    let url = started["url"].as_str().unwrap();
    assert_eq!(
        viewer_json(
            url,
            "/review-target.json?revision=1&layer=top&id=via%2Fmarked"
        )["target"]["id"],
        "via/marked"
    );
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"delete_copper","id":"via/marked"}]}),
        )
        .unwrap();
    assert!(
        viewer_json(
            url,
            "/review-target.json?revision=2&layer=top&id=via%2Fmarked"
        )["target"]
            .is_null()
    );
    engine.call("viewer", json!({"action":"stop"})).unwrap();
}

#[test]
fn identical_revision_numbers_keep_project_drawings_and_bookmarks_separate() {
    let work = Workspace::new();
    let first = Engine::new(work.0.join("first.etch"), Some(work.0.join("shared")));
    let second = Engine::new(work.0.join("second.etch"), Some(work.0.join("shared")));
    for (engine, extent) in [(&first, 10), (&second, 20)] {
        engine
            .call(
                "apply",
                json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[extent,extent]}]}),
            )
            .unwrap();
    }
    let start = |engine: &Engine| {
        let session = engine.call("viewer", json!({"action":"start"})).unwrap();
        assert_eq!(session["revision"], 1);
        session["url"].as_str().unwrap().to_owned()
    };
    let first_url = start(&first);
    let second_url = start(&second);
    assert_ne!(first_url, second_url);
    let first_id = viewer_json(&first_url, "/review-project.json");
    let second_id = viewer_json(&second_url, "/review-project.json");
    assert_ne!(first_id, second_id);
    for (url, size) in [(&first_url, 10), (&second_url, 20), (&first_url, 10)] {
        let svg = get_viewer(url, "/copper.svg?layer=top");
        assert!(
            svg.contains(&format!("viewBox=\"0 0 {size} {size}\"")),
            "{svg}"
        );
    }
    first.call("viewer", json!({"action":"stop"})).unwrap();
    let restarted = start(&first);
    assert_eq!(viewer_json(&restarted, "/review-project.json"), first_id);
    first.call("viewer", json!({"action":"stop"})).unwrap();
    second.call("viewer", json!({"action":"stop"})).unwrap();
}

#[test]
fn cached_viewer_discards_a_replaced_project_with_the_same_revision() {
    let work = Workspace::new();
    let original = Engine::new(work.project(), None);
    let replacement_path = work.0.join("replacement.etch");
    let replacement = Engine::new(&replacement_path, None);
    for (engine, size) in [(&original, 10), (&replacement, 20)] {
        engine
            .call(
                "apply",
                json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[size,size]}]}),
            )
            .unwrap();
    }
    let reply = original.call("viewer", json!({"action":"start"})).unwrap();
    let url = reply["url"].as_str().unwrap();
    let get = || get_viewer(url, "/copper.svg?layer=top&revision=1");
    assert!(get().contains("viewBox=\"0 0 10 10\""));
    assert!(get().contains("viewBox=\"0 0 10 10\""));
    fs::remove_file(work.project()).unwrap();
    fs::rename(replacement_path, work.project()).unwrap();
    assert!(get().contains("viewBox=\"0 0 20 20\""));
    original.call("viewer", json!({"action":"stop"})).unwrap();
}
