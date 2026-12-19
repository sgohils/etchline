use crate::engine::Engine;
use crate::model::Result;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    action: Action,
    port: Option<u16>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Start,
    Stop,
}

struct Active {
    url: String,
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
                return Ok(json!({"running":true,"url":server.url}));
            }
            let server = start(engine.clone(), request.port.unwrap_or(0))?;
            let url = server.url.clone();
            active.insert(key, server);
            Ok(json!({"running":true,"url":url,"host":"127.0.0.1"}))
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

fn start(engine: Engine, port: u16) -> Result<Active> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    listener.set_nonblocking(true)?;
    let address = listener.local_addr()?;
    let url = format!("http://127.0.0.1:{}", address.port());
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let thread = thread::Builder::new()
        .name("etchline-local-viewer".into())
        .spawn(move || {
            while !thread_stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => serve(&engine, stream, address.port()),
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(20));
                    }
                    Err(_) => break,
                }
            }
        })?;
    Ok(Active { url, stop, thread })
}

fn serve(engine: &Engine, mut stream: TcpStream, port: u16) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let mut request = Vec::with_capacity(1024);
    let mut chunk = [0u8; 512];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => return,
            Ok(count) => {
                if request.len() + count > 8192 {
                    let _ = respond(&mut stream, 413, "text/plain", b"request too large");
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
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if name.eq_ignore_ascii_case("host") {
            host = Some(value.trim());
        } else if name.eq_ignore_ascii_case("origin") {
            origin = Some(value.trim());
        }
    }
    let expected_host = format!("127.0.0.1:{port}");
    let expected_origin = format!("http://{expected_host}");
    if host != Some(expected_host.as_str())
        || origin.is_some_and(|origin| origin != expected_origin)
    {
        let _ = respond(&mut stream, 403, "text/plain", b"invalid host");
        return;
    }
    if fields.len() != 3 || fields[0] != "GET" || fields[2] != "HTTP/1.1" {
        let _ = respond(&mut stream, 405, "text/plain", b"GET only");
        return;
    }
    let path = fields[1];
    let response = if path == "/" {
        respond(
            &mut stream,
            200,
            "text/html; charset=utf-8",
            PAGE.as_bytes(),
        )
    } else if path == "/board.svg?side=top" || path == "/board.svg?side=bottom" {
        let side = if path.ends_with("bottom") {
            "bottom"
        } else {
            "top"
        };
        match board_svg(engine, side) {
            Ok(svg) => respond(&mut stream, 200, "image/svg+xml; charset=utf-8", &svg),
            Err(_) => respond(&mut stream, 500, "text/plain", b"viewer export failed"),
        }
    } else if path == "/layers.json" {
        match copper_layers(engine) {
            Ok(layers) => respond(&mut stream, 200, "application/json; charset=utf-8", &layers),
            Err(_) => respond(&mut stream, 500, "text/plain", b"viewer export failed"),
        }
    } else if path == "/history.json" {
        match history(engine) {
            Ok(revisions) => respond(
                &mut stream,
                200,
                "application/json; charset=utf-8",
                &revisions,
            ),
            Err(_) => respond(&mut stream, 500, "text/plain", b"viewer export failed"),
        }
    } else if path.starts_with("/diff.svg?") {
        match diff_svg(engine, path) {
            Ok(svg) => respond(&mut stream, 200, "image/svg+xml; charset=utf-8", &svg),
            Err(_) => respond(&mut stream, 404, "text/plain", b"revision diff unavailable"),
        }
    } else if let Some(layer) = copper_layer(path) {
        match copper_svg(engine, layer) {
            Ok(svg) => respond(&mut stream, 200, "image/svg+xml; charset=utf-8", &svg),
            Err(_) => respond(&mut stream, 404, "text/plain", b"copper layer unavailable"),
        }
    } else if let Some(sheet) = schematic_sheet(path) {
        match schematic_svg(engine, sheet) {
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

fn board_svg(engine: &Engine, side: &str) -> Result<Vec<u8>> {
    let status = engine.call("tx", json!({"action":"status"}))?;
    let revision = status["revision"]
        .as_u64()
        .ok_or("project has no readable head revision")?;
    let output = engine.call(
        "export",
        json!({"revision":revision,"format":"svg","side":side}),
    )?;
    let path = output["svg"].as_str().ok_or("SVG export has no path")?;
    Ok(std::fs::read(path)?)
}

fn schematic_sheet(path: &str) -> Option<&str> {
    let sheet = if path == "/schematic.svg" {
        "root"
    } else {
        path.strip_prefix("/schematic.svg?sheet=")?
    };
    (!sheet.is_empty()
        && sheet.len() <= 64
        && sheet
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte)))
    .then_some(sheet)
}

fn schematic_svg(engine: &Engine, sheet: &str) -> Result<Vec<u8>> {
    let status = engine.call("tx", json!({"action":"status"}))?;
    let revision = status["revision"]
        .as_u64()
        .ok_or("project has no readable head revision")?;
    let output = engine.call(
        "export",
        json!({"revision":revision,"format":"schematic","sheet":sheet}),
    )?;
    let path = output["svg"]
        .as_str()
        .ok_or("schematic export has no path")?;
    Ok(std::fs::read(path)?)
}

fn copper_layer(path: &str) -> Option<&str> {
    let layer = path.strip_prefix("/copper.svg?layer=")?;
    (!layer.is_empty()
        && layer.len() <= 64
        && layer
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte)))
    .then_some(layer)
}

fn copper_layers(engine: &Engine) -> Result<Vec<u8>> {
    let stackup = engine.call("inspect", json!({"view":"stackup"}))?;
    Ok(serde_json::to_vec(&stackup["copper_layers"])?)
}

fn copper_svg(engine: &Engine, layer: &str) -> Result<Vec<u8>> {
    let status = engine.call("tx", json!({"action":"status"}))?;
    let revision = status["revision"]
        .as_u64()
        .ok_or("project has no readable head revision")?;
    let mut request = json!({"revision":revision,"format":"svg"});
    if layer.eq_ignore_ascii_case("top") {
        request["side"] = json!("top");
    } else if layer.eq_ignore_ascii_case("bottom") {
        request["side"] = json!("bottom");
    } else {
        request["inner_layer"] = json!(layer);
    }
    let output = engine.call("export", request)?;
    let path = output["svg"].as_str().ok_or("copper export has no path")?;
    Ok(std::fs::read(path)?)
}

fn history(engine: &Engine) -> Result<Vec<u8>> {
    const MAX_REVISIONS: u64 = 100;
    let status = engine.call("tx", json!({"action":"status"}))?;
    let head = status["revision"]
        .as_u64()
        .ok_or("project has no readable head revision")?;
    let first = head.saturating_sub(MAX_REVISIONS - 1);
    let revisions: Vec<_> = (first..=head).collect();
    Ok(serde_json::to_vec(
        &json!({"head":head,"revisions":revisions}),
    )?)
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

const PAGE: &str = r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Etchline local viewer</title><style>body{font:15px system-ui;margin:0;color:#182532;background:#edf1f4}header{display:flex;align-items:center;gap:1rem;padding:.8rem 1.2rem;background:#172637;color:white;flex-wrap:wrap}button,input,select{border:1px solid #91a2af;border-radius:4px;padding:.45rem .8rem;background:white;color:#172637}button{cursor:pointer}main{max-width:1200px;margin:1rem auto;padding:0 1rem}img{width:100%;height:calc(100vh - 145px);object-fit:contain;background:white;border:1px solid #c8d1d8}</style><header><strong>Etchline</strong><span>Local viewer</span><label>Copper <select id="layer"></select></label><label>Sheet ID <input id="sheet" value="root" maxlength="64"></label><button onclick="schematic()">Schematic</button><label>From <select id="from"></select></label><label>To <select id="to"></select></label><label>Diff <select id="kind"><option value="copper">Copper</option><option value="silkscreen">Silkscreen</option><option value="schematic">Schematic</option></select></label><button onclick="showDiff()">Show diff</button></header><main><img id="view" alt="Etchline local project view"></main><script>const view=document.getElementById('view'),layer=document.getElementById('layer'),from=document.getElementById('from'),to=document.getElementById('to');let mode='copper',head=null,polling=false;function copper(){mode='copper';render()}function schematic(){const id=document.getElementById('sheet').value;if(!/^[A-Za-z0-9_-]{1,64}$/.test(id))return;mode='schematic';render()}function showDiff(){mode='diff';render()}function render(){if(mode==='copper'){view.src='/copper.svg?layer='+encodeURIComponent(layer.value);return}if(mode==='schematic'){const id=document.getElementById('sheet').value;if(/^[A-Za-z0-9_-]{1,64}$/.test(id))view.src='/schematic.svg?sheet='+id;return}const kind=document.getElementById('kind').value,params=new URLSearchParams({from:from.value,to:to.value,kind});if(kind==='copper')params.set('layer',layer.value);if(kind==='silkscreen')params.set('side','top');view.src='/diff.svg?'+params}function setHistory(history,changed){const oldFrom=from.value,oldTo=to.value;for(const select of [from,to]){select.replaceChildren();for(const revision of history.revisions){const option=document.createElement('option');option.value=revision;option.textContent='r'+revision;select.append(option)}}from.value=changed?Math.max(history.revisions[0],history.head-1):oldFrom;to.value=changed?history.head:oldTo;if(!from.value)from.value=history.revisions[0];if(!to.value)to.value=history.head}async function refreshHistory(){if(polling)return;polling=true;try{const response=await fetch('/history.json',{cache:'no-store'});if(!response.ok)return;const history=await response.json(),changed=head!==null&&history.head!==head;setHistory(history,changed);head=history.head;if(changed)render()}finally{polling=false}}fetch('/layers.json',{cache:'no-store'}).then(r=>r.json()).then(names=>{for(const name of names){const option=document.createElement('option');option.value=name;option.textContent=name;layer.append(option)}layer.addEventListener('change',copper);return refreshHistory()}).then(copper);setInterval(refreshHistory,2000)</script></html>"#;
