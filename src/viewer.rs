pub mod accessible_review;
mod cache;
mod review;

use crate::engine::Engine;
use crate::model::Result;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const MAX_REQUEST_BYTES: usize = 8192;
const MAX_RESPONSE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    action: Action,
    port: Option<u16>,
    revision: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Start,
    Stop,
}

struct Active {
    url: String,
    revision: u64,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

fn servers() -> &'static Mutex<BTreeMap<PathBuf, Active>> {
    static SERVERS: OnceLock<Mutex<BTreeMap<PathBuf, Active>>> = OnceLock::new();
    SERVERS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

pub(crate) fn call(engine: &Engine, request: Request) -> Result<Value> {
    let key = engine.project_path().to_path_buf();
    match request.action {
        Action::Start => {
            let mut active = servers()
                .lock()
                .map_err(|_| "viewer registry is unavailable")?;
            if let Some(server) = active.get(&key) {
                if request
                    .revision
                    .is_some_and(|revision| revision != server.revision)
                {
                    return Err("viewer already pins a different revision".into());
                }
                return Ok(json!({"running":true,"url":server.url,"revision":server.revision}));
            }
            let revision = crate::project::with_project(engine.project_path(), false, |project| {
                let revision = request.revision.unwrap_or_else(|| project.head());
                project.board(revision)?;
                Ok(revision)
            })?;
            let server = start(engine.clone(), request.port.unwrap_or(0), revision)?;
            let url = server.url.clone();
            active.insert(key, server);
            Ok(json!({"running":true,"url":url,"host":"127.0.0.1","revision":revision}))
        }
        Action::Stop => {
            let server = servers()
                .lock()
                .map_err(|_| "viewer registry is unavailable")?
                .remove(&key);
            if let Some(server) = server {
                server.stop.store(true, Ordering::Release);
                let _ = server.thread.join();
                Ok(json!({"running":false,"stopped":true}))
            } else {
                Ok(json!({"running":false,"stopped":false}))
            }
        }
    }
}

fn start(engine: Engine, port: u16, revision: u64) -> Result<Active> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    listener.set_nonblocking(true)?;
    let address = listener.local_addr()?;
    let url = format!("http://127.0.0.1:{}", address.port());
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let thread = thread::Builder::new()
        .name("etchline-local-viewer".into())
        .spawn(move || {
            let mut cache = cache::Responses::default();
            while !thread_stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => serve(&engine, stream, address.port(), revision, &mut cache),
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(20));
                    }
                    Err(_) => break,
                }
            }
        })?;
    Ok(Active {
        url,
        revision,
        stop,
        thread,
    })
}

fn serve(
    engine: &Engine,
    mut stream: TcpStream,
    port: u16,
    pinned_revision: u64,
    cache: &mut cache::Responses,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let mut request = Vec::with_capacity(1024);
    let mut chunk = [0u8; 512];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => return,
            Ok(count) => {
                if request.len() + count > MAX_REQUEST_BYTES {
                    let _ = respond(&mut stream, 413, "text/plain", b"request too large");
                    let _ = stream.shutdown(std::net::Shutdown::Write);
                    // Drain queued bytes so a TCP reset does not truncate the rejection.
                    if stream.set_nonblocking(true).is_ok() {
                        let _ = std::io::copy(
                            &mut stream.take(MAX_REQUEST_BYTES as u64),
                            &mut std::io::sink(),
                        );
                    }
                    return;
                }
                request.extend_from_slice(&chunk[..count]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            Err(_) => return,
        }
    }
    let Ok(request) = std::str::from_utf8(&request) else {
        let _ = respond(&mut stream, 400, "text/plain", b"invalid request");
        return;
    };
    let mut lines = request.lines();
    let Some(first) = lines.next() else {
        let _ = respond(&mut stream, 400, "text/plain", b"invalid request");
        return;
    };
    let fields: Vec<_> = first.split_ascii_whitespace().collect();
    let mut host = None;
    let mut origin = None;
    let mut duplicate_host = false;
    let mut duplicate_origin = false;
    let mut duplicate_length = false;
    let mut content_length = false;
    let mut has_body = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if name.eq_ignore_ascii_case("host") {
            duplicate_host |= host.is_some();
            host = Some(value.trim());
        } else if name.eq_ignore_ascii_case("origin") {
            duplicate_origin |= origin.is_some();
            origin = Some(value.trim());
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            has_body = true;
        } else if name.eq_ignore_ascii_case("content-length") {
            duplicate_length |= content_length;
            content_length = true;
            has_body |= value.trim() != "0";
        }
    }
    let expected_host = format!("127.0.0.1:{port}");
    let expected_origin = format!("http://{expected_host}");
    if duplicate_host
        || duplicate_origin
        || duplicate_length
        || host != Some(expected_host.as_str())
        || origin.is_some_and(|origin| origin != expected_origin)
    {
        let _ = respond(&mut stream, 403, "text/plain", b"invalid host");
        return;
    }
    if fields.len() != 3 || fields[0] != "GET" || fields[2] != "HTTP/1.1" {
        let _ = respond(&mut stream, 405, "text/plain", b"GET only");
        return;
    }
    if has_body {
        let _ = respond(
            &mut stream,
            400,
            "text/plain",
            b"request bodies are not supported",
        );
        return;
    }
    let path = fields[1];
    let response = if path == "/cache-status.json" {
        let status = cache.debug_status().to_string();
        respond(
            &mut stream,
            200,
            "application/json; charset=utf-8",
            status.as_bytes(),
        )
    } else if path == "/"
        || path
            .strip_prefix("/?sheet=")
            .is_some_and(valid_sheet_address)
        || named_layer(path, "/?layer=").is_some()
    {
        let page = PAGE.replace("</header>", "<a href=\"/3d\">3D preview</a></header>");
        respond(
            &mut stream,
            200,
            "text/html; charset=utf-8",
            page.as_bytes(),
        )
    } else if path == "/3d" {
        respond(
            &mut stream,
            200,
            "text/html; charset=utf-8",
            GLB_PAGE.as_bytes(),
        )
    } else if path == "/scene.glb" {
        match cache.get(engine.project_path(), path, || {
            scene_glb(engine, pinned_revision)
        }) {
            Ok(glb) => respond(&mut stream, 200, "model/gltf-binary", &glb),
            Err(_) => respond(&mut stream, 500, "text/plain", b"GLB preview unavailable"),
        }
    } else if path == "/board.svg?side=top" || path == "/board.svg?side=bottom" {
        let side = if path.ends_with("bottom") {
            "bottom"
        } else {
            "top"
        };
        match cache.get(engine.project_path(), path, || {
            board_svg(engine, pinned_revision, side)
        }) {
            Ok(svg) => respond(&mut stream, 200, "image/svg+xml; charset=utf-8", &svg),
            Err(_) => respond(&mut stream, 500, "text/plain", b"viewer export failed"),
        }
    } else if let Some((revision, side)) = assembly_selection(path) {
        let key = snapshot_cache_key(engine, revision, &format!("assembly:{side}"));
        match key.and_then(|key| {
            cache.get(engine.project_path(), &key, || {
                assembly_svg(engine, revision, side)
            })
        }) {
            Ok(svg) => respond(&mut stream, 200, "image/svg+xml; charset=utf-8", &svg),
            Err(_) => respond(
                &mut stream,
                500,
                "text/plain",
                b"assembly comparison unavailable",
            ),
        }
    } else if let Some(query) = path.strip_prefix("/drill-snap.json?") {
        match review::drill_snap(engine, query) {
            Ok(bytes) => respond(&mut stream, 200, "application/json; charset=utf-8", &bytes),
            Err(_) => respond(&mut stream, 400, "text/plain", b"invalid drill snap query"),
        }
    } else if let Some(query) = path.strip_prefix("/copper-gap.json?") {
        match review::copper_gap(engine, query) {
            Ok(bytes) => respond(&mut stream, 200, "application/json; charset=utf-8", &bytes),
            Err(_) => respond(&mut stream, 400, "text/plain", b"invalid copper gap query"),
        }
    } else if let Some(query) = path.strip_prefix("/via-span.json?") {
        match review::via_span(engine, query) {
            Ok(bytes) => respond(&mut stream, 200, "application/json; charset=utf-8", &bytes),
            Err(_) => respond(&mut stream, 404, "text/plain", b"via unavailable"),
        }
    } else if let Some(query) = path.strip_prefix("/regional-rules.svg?") {
        match review::regional_rules_svg(engine, query) {
            Ok(bytes) => respond(&mut stream, 200, "image/svg+xml; charset=utf-8", &bytes),
            Err(_) => respond(
                &mut stream,
                400,
                "text/plain",
                b"invalid regional rules query",
            ),
        }
    } else if let Some(query) = path.strip_prefix("/review-findings.json?") {
        match review::findings(engine, query) {
            Ok(bytes) => respond(&mut stream, 200, "application/json; charset=utf-8", &bytes),
            Err(_) => respond(
                &mut stream,
                400,
                "text/plain",
                b"invalid review findings query",
            ),
        }
    } else if let Some(query) = path.strip_prefix("/review-ratsnest.json?") {
        match review::ratsnest(engine, query) {
            Ok(bytes) => respond(&mut stream, 200, "application/json; charset=utf-8", &bytes),
            Err(_) => respond(
                &mut stream,
                400,
                "text/plain",
                b"invalid ratsnest review query",
            ),
        }
    } else if let Some(query) = path.strip_prefix("/comparison.svg?") {
        match cache.get(engine.project_path(), path, || {
            review::comparison_svg(engine, query)
        }) {
            Ok(svg) => respond(&mut stream, 200, "image/svg+xml; charset=utf-8", &svg),
            Err(_) => respond(
                &mut stream,
                404,
                "text/plain",
                b"comparison drawing unavailable",
            ),
        }
    } else if path == "/review-project.json" {
        let identity = review::project_identity(engine);
        let bytes = serde_json::to_vec(&json!({"identity":identity})).unwrap_or_default();
        respond(&mut stream, 200, "application/json; charset=utf-8", &bytes)
    } else if let Some(query) = path.strip_prefix("/placement-compare.json?") {
        match review::placement_compare_frame(engine, query) {
            Ok(bytes) => respond(&mut stream, 200, "application/json; charset=utf-8", &bytes),
            Err(error) => respond(&mut stream, 400, "text/plain", error.to_string().as_bytes()),
        }
    } else if let Some(query) = path.strip_prefix("/fit-review.json?") {
        match review::selected_datum_fit(engine, query) {
            Ok(bytes) => respond(&mut stream, 200, "application/json; charset=utf-8", &bytes),
            Err(error) => respond(&mut stream, 400, "text/plain", error.to_string().as_bytes()),
        }
    } else if let Some(query) = path.strip_prefix("/placement-ghost.json?") {
        match review::ghost_placement(engine, query) {
            Ok(bytes) => respond(&mut stream, 200, "application/json; charset=utf-8", &bytes),
            Err(_) => respond(&mut stream, 400, "text/plain", b"invalid placement preview"),
        }
    } else if let Some(query) = path.strip_prefix("/review-target.json?") {
        match review::bookmark_target(engine, query) {
            Ok(bytes) => respond(&mut stream, 200, "application/json; charset=utf-8", &bytes),
            Err(_) => respond(
                &mut stream,
                400,
                "text/plain",
                b"invalid bookmark target query",
            ),
        }
    } else if let Some(query) = path.strip_prefix("/board-hits.json?") {
        match review::hits(engine, query) {
            Ok(bytes) => respond(&mut stream, 200, "application/json; charset=utf-8", &bytes),
            Err(_) => respond(
                &mut stream,
                400,
                "text/plain",
                b"invalid board inspection query",
            ),
        }
    } else if let Some(revision) = path
        .strip_prefix("/board-frame.json?revision=")
        .and_then(|revision| revision.parse().ok())
    {
        match board_frame(engine, revision) {
            Ok(frame) => respond(&mut stream, 200, "application/json; charset=utf-8", &frame),
            Err(_) => respond(&mut stream, 404, "text/plain", b"board frame unavailable"),
        }
    } else if let Some(revision) = layer_revision(path, pinned_revision) {
        match copper_layers(engine, revision) {
            Ok(layers) => respond(&mut stream, 200, "application/json; charset=utf-8", &layers),
            Err(_) => respond(&mut stream, 500, "text/plain", b"viewer export failed"),
        }
    } else if path == "/history.json" {
        match history(engine, pinned_revision) {
            Ok(revisions) => respond(
                &mut stream,
                200,
                "application/json; charset=utf-8",
                &revisions,
            ),
            Err(_) => respond(&mut stream, 500, "text/plain", b"viewer export failed"),
        }
    } else if let Some(revision) = path
        .strip_prefix("/erc-navigation.json?revision=")
        .and_then(|revision| revision.parse::<u64>().ok())
    {
        match erc_navigation(engine, revision) {
            Ok(document) => respond(
                &mut stream,
                200,
                "application/json; charset=utf-8",
                &document,
            ),
            Err(_) => respond(&mut stream, 404, "text/plain", b"schematic ERC unavailable"),
        }
    } else if let Some((revision, net)) =
        revision_selection(path, "/net-members.json?revision=", "&net=")
    {
        match crate::project::with_project(engine.project_path(), false, |project| {
            Ok(serde_json::to_vec(&crate::schematic::net_members(
                project.board(revision)?,
                net,
                revision,
            )?)?)
        }) {
            Ok(bytes) => respond(&mut stream, 200, "application/json; charset=utf-8", &bytes),
            Err(_) => respond(&mut stream, 404, "text/plain", b"schematic net unavailable"),
        }
    } else if let Some((revision, reference)) =
        revision_selection(path, "/symbol-pins.json?revision=", "&reference=")
    {
        match crate::project::with_project(engine.project_path(), false, |project| {
            let data =
                crate::schematic::cross_probe_pins(project.board(revision)?, reference, revision)?;
            Ok(serde_json::to_vec(&data)?)
        }) {
            Ok(bytes) => respond(&mut stream, 200, "application/json; charset=utf-8", &bytes),
            Err(_) => respond(&mut stream, 404, "text/plain", b"symbol pins unavailable"),
        }
    } else if let Some((revision, pad)) = revision_selection(path, "/pad.svg?revision=", "&pad=") {
        match pad_svg(engine, revision, pad) {
            Ok(svg) => respond(&mut stream, 200, "image/svg+xml; charset=utf-8", &svg),
            Err(_) => respond(&mut stream, 404, "text/plain", b"board pad unavailable"),
        }
    } else if let Some(revision) = path
        .strip_prefix("/references.json?revision=")
        .and_then(|revision| revision.parse::<u64>().ok())
    {
        match references(engine, revision) {
            Ok(document) => respond(
                &mut stream,
                200,
                "application/json; charset=utf-8",
                &document,
            ),
            Err(_) => respond(
                &mut stream,
                404,
                "text/plain",
                b"schematic references unavailable",
            ),
        }
    } else if let Some(revision) = path
        .strip_prefix("/hierarchy.json?revision=")
        .and_then(|revision| revision.parse::<u64>().ok())
    {
        match hierarchy(engine, revision) {
            Ok(json) => respond(&mut stream, 200, "application/json; charset=utf-8", &json),
            Err(_) => respond(
                &mut stream,
                404,
                "text/plain",
                b"schematic hierarchy unavailable",
            ),
        }
    } else if let Some(query) = path.strip_prefix("/template-diff.json?from=")
        && let Some((first, last)) = query.split_once("&to=")
        && let (Ok(first), Ok(last)) = (first.parse::<u64>(), last.parse::<u64>())
    {
        match crate::project::with_project(engine.project_path(), false, |project| {
            let changes = crate::schematic::template_definition_changes(
                project.board(first)?,
                project.board(last)?,
            )?;
            Ok(serde_json::to_vec(
                &json!({"from":first,"to":last,"definitions":changes}),
            )?)
        }) {
            Ok(document) => respond(
                &mut stream,
                200,
                "application/json; charset=utf-8",
                &document,
            ),
            Err(_) => respond(&mut stream, 404, "text/plain", b"template diff unavailable"),
        }
    } else if path.starts_with("/diff.svg?") {
        match cache.get(engine.project_path(), path, || diff_svg(engine, path)) {
            Ok(svg) => respond(&mut stream, 200, "image/svg+xml; charset=utf-8", &svg),
            Err(_) => respond(&mut stream, 404, "text/plain", b"revision diff unavailable"),
        }
    } else if let Some((layer, revision, net)) = copper_layer(path, pinned_revision) {
        let key = snapshot_cache_key(
            engine,
            revision,
            &format!("copper:{layer}:{}", net.as_deref().unwrap_or("")),
        );
        match key.and_then(|key| {
            cache.get(engine.project_path(), &key, || {
                copper_svg(engine, revision, &layer, net.as_deref())
            })
        }) {
            Ok(svg) => respond(&mut stream, 200, "image/svg+xml; charset=utf-8", &svg),
            Err(_) => respond(&mut stream, 404, "text/plain", b"copper layer unavailable"),
        }
    } else if let Some(selection) = schematic_sheet(path) {
        match cache.get(engine.project_path(), path, || {
            schematic_svg(engine, selection, pinned_revision)
        }) {
            Ok(svg) => respond(&mut stream, 200, "image/svg+xml; charset=utf-8", &svg),
            Err(_) => respond(
                &mut stream,
                404,
                "text/plain",
                b"schematic sheet unavailable",
            ),
        }
    } else {
        respond(&mut stream, 404, "text/plain", b"not found")
    };
    if response.is_err() {
        let _ = respond(&mut stream, 500, "text/plain", b"viewer export failed");
    }
}

fn board_svg(engine: &Engine, revision: u64, side: &str) -> Result<Vec<u8>> {
    let output = engine.call(
        "export",
        json!({"revision":revision,"format":"svg","side":side}),
    )?;
    let path = crate::native_path::decode(&output["svg"]).ok_or("SVG export has no path")?;
    Ok(std::fs::read(path)?)
}

fn assembly_selection(path: &str) -> Option<(u64, &'static str)> {
    let query = path.strip_prefix("/assembly.svg?")?;
    let mut revision = None;
    let mut side = None;
    for field in query.split('&') {
        let (key, value) = field.split_once('=')?;
        match key {
            "revision" if revision.is_none() => revision = value.parse().ok(),
            "side" if side.is_none() => {
                side = Some(match value {
                    "top" => "top",
                    "bottom" => "bottom",
                    _ => return None,
                })
            }
            _ => return None,
        }
    }
    Some((revision?, side?))
}

fn snapshot_cache_key(engine: &Engine, revision: u64, render: &str) -> Result<String> {
    crate::project::with_project(engine.project_path(), false, |project| {
        let board = project.board(revision)?;
        let digest = crate::project::snapshot_digest(board)?;
        let rules = serde_json::to_vec(&(
            &board.dfm_preset,
            &board.dfm_rules,
            &board.net_classes,
            &board.rule_regions,
        ))?;
        let rules = format!("{:x}", Sha256::digest(rules));
        Ok(format!("snapshot:{revision}:{digest}:{rules}:{render}"))
    })
}

fn assembly_svg(engine: &Engine, revision: u64, side: &str) -> Result<Vec<u8>> {
    use std::fmt::Write as _;
    crate::project::with_project(engine.project_path(), false, |project| {
        let board = project.board(revision)?;
        let outline = board
            .outline
            .ok_or("assembly comparison requires an outline")?;
        let [width_um, height_um] = [
            outline.max[0] - outline.min[0],
            outline.max[1] - outline.min[1],
        ];
        let mm = |value: i32| f64::from(value) / 1000.0;
        let point = |[x, y]: crate::model::Point| {
            let x = if side == "bottom" {
                outline.max[0] - x
            } else {
                x - outline.min[0]
            };
            [mm(x), mm(y - outline.min[1])]
        };
        let mut svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" role=\"img\" aria-label=\"{} assembly map with component references and physical pads\" width=\"{}mm\" height=\"{}mm\" viewBox=\"0 0 {} {}\"><title>{} assembly reference map</title><desc>Component designators and physical pad identities for copper side comparison.</desc><rect width=\"{}\" height=\"{}\" fill=\"white\" stroke=\"black\"/>\n",
            side,
            mm(width_um),
            mm(height_um),
            mm(width_um),
            mm(height_um),
            side,
            mm(width_um),
            mm(height_um)
        );
        for (reference, component) in &board.components {
            if (side == "bottom") != (component.side == crate::model::Side::Bottom) {
                continue;
            }
            let label = crate::visual::svg::escape(reference);
            let [x, y] = point(component.at);
            writeln!(
                svg,
                "<text data-component=\"{label}\" x=\"{x}\" y=\"{y}\" text-anchor=\"middle\" font-size=\"1.2\">{label}</text>"
            )?;
            for (pin, pad) in &component.pads {
                if (side == "bottom") != (pad.side == crate::model::Side::Bottom) {
                    continue;
                }
                let id = crate::visual::svg::escape(&format!("{reference}.{pin}"));
                let [x1, y1] = point(pad.a);
                let [x2, y2] = point(pad.b);
                let stroke = (f64::from(pad.diameter.max(1)) / 1000.0).max(0.25);
                writeln!(
                    svg,
                    "<line data-item=\"pad/{id}\" x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" stroke=\"#172637\" stroke-width=\"{stroke}\"/><title>{label}.{}</title>",
                    crate::visual::svg::escape(pin)
                )?;
            }
        }
        svg.push_str("</svg>");
        Ok(svg.into_bytes())
    })
}

fn revision_selection<'a>(path: &'a str, prefix: &str, field: &str) -> Option<(u64, &'a str)> {
    let (revision, value) = path.strip_prefix(prefix)?.split_once(field)?;
    (!value.is_empty() && !value.contains('&')).then_some((revision.parse().ok()?, value))
}

fn pad_svg(engine: &Engine, revision: u64, endpoint: &str) -> Result<Vec<u8>> {
    let side = crate::project::with_project(engine.project_path(), false, |project| {
        Ok(project.board(revision)?.pad(endpoint)?.side)
    })?;
    let reply = engine.call(
        "export",
        json!({"revision":revision,"format":"svg","side":side,"probe_pad":endpoint}),
    )?;
    Ok(std::fs::read(
        crate::native_path::decode(&reply["svg"]).ok_or("no selected pad preview")?,
    )?)
}

fn valid_sheet_address(sheet: &str) -> bool {
    let segments = sheet.split('/').collect::<Vec<_>>();
    segments.len() <= 17
        && (segments.len() == 1 || segments[0] == "root")
        && segments
            .into_iter()
            .all(|segment| crate::model::id(segment).is_ok())
}

struct SchematicSelection<'a> {
    sheet: &'a str,
    revision: Option<u64>,
    net: Option<&'a str>,
    pin: Option<&'a str>,
}

fn schematic_sheet(path: &str) -> Option<SchematicSelection<'_>> {
    let query = if path == "/schematic.svg" {
        "root"
    } else {
        path.strip_prefix("/schematic.svg?sheet=")?
    };
    let (query, pin) = query
        .split_once("&pin=")
        .map_or((query, None), |(rest, pin)| (rest, Some(pin)));
    let (query, net) = query
        .split_once("&net=")
        .map_or((query, None), |(rest, net)| (rest, Some(net)));
    let (sheet, revision) = if let Some((sheet, revision)) = query.split_once("&revision=") {
        (sheet, Some(revision.parse().ok()?))
    } else {
        (query, None)
    };
    valid_sheet_address(sheet).then_some(SchematicSelection {
        sheet,
        revision,
        net,
        pin,
    })
}

fn template_details(engine: &Engine, revision: u64) -> Result<Value> {
    let reply = engine.call(
        "inspect",
        json!({ "revision":revision,"view":"sheet_templates" }),
    )?;
    let file = std::fs::File::open(
        crate::native_path::decode(&reply["report"]).ok_or("no template report")?,
    )?;
    Ok(serde_json::from_reader(file)?)
}

fn hierarchy(engine: &Engine, revision: u64) -> Result<Vec<u8>> {
    let detail = template_details(engine, revision)?;
    Ok(serde_json::to_vec(
        &json!({"revision":revision,"targets":detail["navigation"]}),
    )?)
}

fn references(engine: &Engine, revision: u64) -> Result<Vec<u8>> {
    let detail = template_details(engine, revision)?;
    let symbols = detail["symbols"]
        .as_array()
        .ok_or("template symbol list unavailable")?;
    let records = symbols
        .iter()
        .map(|entry| {
            let path = entry["path"].as_str().expect("qualified sheet path");
            let local = entry["local_ref"]
                .as_str()
                .expect("template local reference");
            let key = format!("{path}/{local}");
            json!({"path":path,"qualified_reference":key,"local_reference":local,
               "reference":detail["references"][&key],"part":entry["part"]})
        })
        .collect::<Vec<_>>();
    Ok(serde_json::to_vec(
        &json!({"revision":revision,"references":records}),
    )?)
}

fn erc_navigation(engine: &Engine, revision: u64) -> Result<Vec<u8>> {
    let reply = engine.call("inspect", json!({"revision":revision,"view":"erc"}))?;
    let file =
        std::fs::File::open(crate::native_path::decode(&reply["report"]).ok_or("no ERC report")?)?;
    let detail: Value = serde_json::from_reader(file)?;
    let issues = detail["issues"]
        .as_array()
        .ok_or("no ERC findings")?
        .iter()
        .filter(|issue| issue["instance"].is_string() && issue["endpoint"].is_string())
        .collect::<Vec<_>>();
    Ok(serde_json::to_vec(
        &json!({"revision":revision,"issues":issues}),
    )?)
}

fn schematic_svg(
    engine: &Engine,
    selection: SchematicSelection<'_>,
    pinned_revision: u64,
) -> Result<Vec<u8>> {
    let SchematicSelection {
        sheet,
        revision,
        net,
        pin,
    } = selection;
    let output = engine.call(
        "export",
        json!({"revision":revision.unwrap_or(pinned_revision),"format":"schematic","sheet":sheet,"schematic_net":net,"erc_pin":pin}),
    )?;
    let path = output["svg"]
        .as_str()
        .ok_or("schematic export has no path")?;
    Ok(std::fs::read(path)?)
}

fn board_frame(engine: &Engine, revision: u64) -> Result<Vec<u8>> {
    crate::project::with_project(engine.project_path(), false, |project| {
        let outline = project
            .board(revision)?
            .outline
            .ok_or("board requires an outline")?;
        Ok(serde_json::to_vec(
            &json!({"revision":revision,"min_um":outline.min,"max_um":outline.max}),
        )?)
    })
}

fn layer_revision(path: &str, pinned: u64) -> Option<u64> {
    if path == "/layers.json" {
        return Some(pinned);
    }
    path.strip_prefix("/layers.json?revision=")?.parse().ok()
}

fn named_layer(path: &str, prefix: &str) -> Option<String> {
    let layer = decode_component(path.strip_prefix(prefix)?)?;
    crate::model::id(&layer).ok()?;
    Some(layer)
}

fn decode_component(value: &str) -> Option<String> {
    let mut bytes = value.bytes();
    let mut decoded = Vec::new();
    while let Some(byte) = bytes.next() {
        let byte = if byte == b'%' {
            let high = char::from(bytes.next()?).to_digit(16)?;
            let low = char::from(bytes.next()?).to_digit(16)?;
            (high * 16 + low) as u8
        } else {
            byte
        };
        decoded.push(byte);
    }
    String::from_utf8(decoded).ok()
}

fn copper_layer(path: &str, pinned: u64) -> Option<(String, u64, Option<String>)> {
    const PREFIX: &str = "/copper.svg?layer=";
    path.strip_prefix(PREFIX)?;
    let (path, net) = if let Some((path, name)) = path.split_once("&net=") {
        let net = decode_component(name)?;
        if net.is_empty() || net.len() > 256 || net.contains('&') {
            return None;
        }
        (path, Some(net))
    } else {
        (path, None)
    };
    let (layer_path, revision) = if let Some((path, revision)) = path.split_once("&revision=") {
        (path, revision.parse().ok()?)
    } else {
        (path, pinned)
    };
    Some((named_layer(layer_path, PREFIX)?, revision, net))
}

fn copper_layers(engine: &Engine, revision: u64) -> Result<Vec<u8>> {
    let stackup = engine.call("inspect", json!({"view":"stackup","revision":revision}))?;
    Ok(serde_json::to_vec(&stackup["copper_layers"])?)
}

fn copper_svg(engine: &Engine, revision: u64, layer: &str, net: Option<&str>) -> Result<Vec<u8>> {
    if let Some(net) = net {
        return review::isolated_svg(engine, revision, layer, net);
    }
    let mut request = json!({"revision":revision,"format":"svg"});
    if layer.eq_ignore_ascii_case("top") {
        request["side"] = json!("top");
    } else if layer.eq_ignore_ascii_case("bottom") {
        request["side"] = json!("bottom");
    } else {
        request["inner_layer"] = json!(layer);
    }
    let output = engine.call("export", request)?;
    let path = crate::native_path::decode(&output["svg"]).ok_or("copper export has no path")?;
    Ok(std::fs::read(path)?)
}

fn history(engine: &Engine, pinned_revision: u64) -> Result<Vec<u8>> {
    const MAX_REVISIONS: u64 = 100;
    let status = engine.call("tx", json!({"action":"status"}))?;
    let head = status["revision"]
        .as_u64()
        .ok_or("project has no readable head revision")?;
    let first = head.saturating_sub(MAX_REVISIONS - 1);
    let mut revisions: Vec<_> = (first..=head).collect();
    if pinned_revision < first {
        revisions.insert(0, pinned_revision);
    }
    Ok(serde_json::to_vec(
        &json!({"head":head,"pinned_revision":pinned_revision,"revisions":revisions}),
    )?)
}

fn scene_glb(engine: &Engine, revision: u64) -> Result<Vec<u8>> {
    const MAX_GLB_BYTES: u64 = 64 * 1024 * 1024;
    let output = engine.call("export", json!({"revision":revision,"format":"glb"}))?;
    let path = crate::native_path::decode(&output["glb"]).ok_or("GLB export has no path")?;
    let metadata = std::fs::metadata(&path)?;
    if metadata.len() > MAX_GLB_BYTES {
        return Err("GLB exceeds the local viewer response limit".into());
    }
    Ok(std::fs::read(path)?)
}

fn diff_svg(engine: &Engine, path: &str) -> Result<Vec<u8>> {
    let query = path
        .strip_prefix("/diff.svg?")
        .ok_or("invalid diff route")?;
    let mut params = BTreeMap::new();
    for part in query.split('&') {
        let (key, value) = part.split_once('=').ok_or("invalid diff parameter")?;
        if params.insert(key, value).is_some() {
            return Err("duplicate diff parameter".into());
        }
    }
    let from = params
        .get("from")
        .ok_or("diff requires from revision")?
        .parse::<u64>()?;
    let to = params
        .get("to")
        .ok_or("diff requires to revision")?
        .parse::<u64>()?;
    let kind = *params.get("kind").ok_or("diff requires kind")?;
    let (request, response_key) = match kind {
        "copper" => {
            if params.len() != 4 {
                return Err("copper diff requires one layer".into());
            }
            let layer = *params.get("layer").ok_or("copper diff requires layer")?;
            validate_identifier(layer)?;
            (
                json!({"view":"compare","against":from,"revision":to,"copper_diff":layer}),
                "copper_diff_svg",
            )
        }
        "schematic" => {
            if params.len() != 3 {
                return Err("schematic diff has unexpected parameters".into());
            }
            (
                json!({"view":"compare","against":from,"revision":to,"schematic_diff":true}),
                "schematic_diff_svg",
            )
        }
        "silkscreen" => {
            if params.len() != 4 {
                return Err("silkscreen diff requires one side".into());
            }
            let side = *params.get("side").ok_or("silkscreen diff requires side")?;
            if !matches!(side, "top" | "bottom") {
                return Err("invalid silkscreen side".into());
            }
            (
                json!({"view":"compare","against":from,"revision":to,"silk_diff":side}),
                "silk_diff_svg",
            )
        }
        _ => return Err("unsupported diff kind".into()),
    };
    let result = engine.call("inspect", request)?;
    let svg_path = result[response_key]
        .as_str()
        .ok_or("comparison did not produce an SVG")?;
    Ok(std::fs::read(svg_path)?)
}

fn validate_identifier(value: &str) -> Result<()> {
    if value.is_empty()
        || value.len() > 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
    {
        return Err("invalid viewer identifier".into());
    }
    Ok(())
}

fn respond(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    if body.len() > MAX_RESPONSE_BYTES {
        return Err(std::io::Error::other("viewer response exceeds limit"));
    }
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        _ => "Internal Server Error",
    };
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; img-src 'self'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)?;
    stream.flush()
}

const PAGE: &str = include_str!("viewer/page.html");

const GLB_PAGE: &str = r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Etchline offline 3D</title><style>body{font:15px system-ui;margin:0;color:#182532;background:#edf1f4}header{padding:1rem;background:#172637;color:white}a{color:#b8e1ff}main{max-width:1200px;margin:1rem auto;padding:0 1rem}canvas{width:100%;height:calc(100vh - 90px);background:white;border:1px solid #c8d1d8}</style><header><a href="/">Etchline local viewer</a> · Offline GLB preview</header><main><canvas id="scene" aria-label="Three dimensional board preview"></canvas><p id="status">Loading current revision scene…</p></main><script>async function draw(){const canvas=document.getElementById('scene'),status=document.getElementById('status'),ctx=canvas.getContext('2d');try{const response=await fetch('/scene.glb',{cache:'no-store'});if(!response.ok)throw Error('GLB export failed');const buffer=await response.arrayBuffer(),header=new DataView(buffer);if(buffer.byteLength<20||header.getUint32(0,true)!==0x46546c67||header.getUint32(4,true)!==2)throw Error('Unsupported GLB header');let cursor=12,doc=null,bin=null;while(cursor+8<=buffer.byteLength){const length=header.getUint32(cursor,true),type=header.getUint32(cursor+4,true);cursor+=8;if(cursor+length>buffer.byteLength)throw Error('Invalid GLB chunk');if(type===0x4e4f534a)doc=JSON.parse(new TextDecoder().decode(buffer.slice(cursor,cursor+length)));if(type===0x004e4942)bin=buffer.slice(cursor,cursor+length);cursor+=length}if(!doc||!bin)throw Error('GLB is missing scene data');const data=new DataView(bin),triangles=[],bounds=[Infinity,Infinity,Infinity,-Infinity,-Infinity,-Infinity];for(const node of doc.nodes||[]){if(node.mesh===undefined)continue;if(node.matrix)throw Error('Transformed GLB nodes are not supported');for(const primitive of doc.meshes[node.mesh].primitives){if(primitive.mode!==undefined&&primitive.mode!==4)throw Error('Non-triangle GLB mesh is not supported');const a=doc.accessors[primitive.attributes.POSITION],v=doc.bufferViews[a.bufferView],stride=v.byteStride||12,start=(v.byteOffset||0)+(a.byteOffset||0),points=[];if(a.componentType!==5126||a.type!=='VEC3')throw Error('Unsupported GLB position format');for(let i=0;i<a.count;i++){const at=start+i*stride,p=[data.getFloat32(at,true),data.getFloat32(at+4,true),data.getFloat32(at+8,true)];for(let k=0;k<3;k++){bounds[k]=Math.min(bounds[k],p[k]);bounds[k+3]=Math.max(bounds[k+3],p[k])}points.push(p)}const color=doc.materials?.[primitive.material]?.pbrMetallicRoughness?.baseColorFactor||[.4,.45,.5,1];for(let i=0;i+2<points.length;i+=3)triangles.push({p:[points[i],points[i+1],points[i+2]],c:color,d:points[i][0]+points[i][1]+points[i][2]+points[i+1][0]+points[i+1][1]+points[i+1][2]+points[i+2][0]+points[i+2][1]+points[i+2][2]})}}if(!triangles.length)throw Error('GLB has no supported triangle meshes');const box=canvas.getBoundingClientRect(),ratio=window.devicePixelRatio||1;canvas.width=Math.max(1,box.width*ratio);canvas.height=Math.max(1,box.height*ratio);const center=[0,1,2].map(k=>(bounds[k]+bounds[k+3])/2),project=p=>[(p[0]-p[2])*.7071,(p[0]+p[2])*.4082-(p[1])*.8165],corners=[];for(const x of [bounds[0],bounds[3]])for(const y of [bounds[1],bounds[4]])for(const z of [bounds[2],bounds[5]])corners.push(project([x-center[0],y-center[1],z-center[2]]));const low=[Math.min(...corners.map(p=>p[0])),Math.min(...corners.map(p=>p[1]))],high=[Math.max(...corners.map(p=>p[0])),Math.max(...corners.map(p=>p[1]))],scale=Math.min(canvas.width/(high[0]-low[0]||1),canvas.height/(high[1]-low[1]||1))*.9;triangles.sort((a,b)=>a.d-b.d);for(const t of triangles){ctx.beginPath();for(let i=0;i<3;i++){const q=project(t.p[i].map((n,k)=>n-center[k])),x=(q[0]-(low[0]+high[0])/2)*scale+canvas.width/2,y=canvas.height/2-(q[1]-(low[1]+high[1])/2)*scale;i?ctx.lineTo(x,y):ctx.moveTo(x,y)}ctx.closePath();ctx.fillStyle='rgba('+t.c.slice(0,3).map(n=>Math.round(n*255)).join(',')+','+(t.c[3]??1)+')';ctx.fill();ctx.strokeStyle='rgba(20,30,40,.2)';ctx.stroke()}status.textContent='Current revision GLB preview. Flat shaded isometric view; external model extensions and transformed nodes are not supported.'}catch(error){status.textContent='Preview unavailable: '+error.message}}draw()</script></html>"#;
