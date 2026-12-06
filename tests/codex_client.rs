use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct AppServer {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Drop for AppServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl AppServer {
    fn send(&mut self, value: Value) {
        writeln!(self.input, "{value}").unwrap();
        self.input.flush().unwrap();
    }

    fn request(&mut self, id: u8, method: &str, params: Value) -> Value {
        self.send(json!({"id":id,"method":method,"params":params}));
        for line in (&mut self.output).lines() {
            let line: Value = serde_json::from_str(&line.unwrap()).unwrap();
            if line["id"] == id {
                assert!(line.get("error").is_none(), "{line}");
                return line["result"].clone();
            }
        }
        panic!("Codex app-server closed before answering {method}");
    }
}

#[test]
#[ignore = "requires Codex CLI, the unpacked release executable, and the retained USB-to-UART project"]
fn codex_discovers_etchline_and_calls_a_local_export() {
    let required = |name| std::env::var_os(name).unwrap_or_else(|| panic!("set {name}"));
    let codex = required("ETCHLINE_CODEX");
    let exe = required("ETCHLINE_UNPACKED_BIN");
    let project = required("ETCHLINE_PROTOTYPE_PROJECT");
    let root = PathBuf::from(required("ETCHLINE_CODEX_DEMO_DIR"));
    std::fs::create_dir_all(&root).unwrap();
    let artifacts = root.join("artifacts");
    let config = format!(
        "mcp_servers.etchline_m4={{command={},args={}}}",
        json!(exe.to_str().unwrap()),
        json!([
            "mcp",
            project.to_str().unwrap(),
            artifacts.to_str().unwrap()
        ]),
    );
    let mut child = Command::new(codex)
        .args(["-c", &config, "app-server"])
        .current_dir(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let input = child.stdin.take().unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    let mut server = AppServer {
        child,
        input,
        output,
    };
    server.request(
        0,
        "initialize",
        json!({"clientInfo":{"name":"etchline-release-probe","version":"1"}}),
    );
    server.send(json!({"method":"initialized"}));
    let statuses = server.request(
        1,
        "mcpServerStatus/list",
        json!({"serverName":"etchline_m4","detail":"toolsAndAuthOnly"}),
    );
    let data = statuses["data"].as_array().unwrap();
    assert_eq!(data.len(), 1);
    let tools = data[0]["tools"].as_object().unwrap();
    assert_eq!(
        tools.keys().collect::<Vec<_>>(),
        ["apply", "export", "find", "import", "inspect", "tx"]
    );
    let thread = server.request(2, "thread/start", json!({"cwd":root,"ephemeral":true}));
    let mut export_id = 3;
    if tools["inspect"]["inputSchema"]["properties"]
        .get("topic")
        .is_some()
    {
        assert_eq!(
            tools["apply"]["inputSchema"]["properties"]["edits"]["items"],
            json!({"type":"object"})
        );
        let help = server.request(
            3,
            "mcpServer/tool/call",
            json!({"threadId":thread["thread"]["id"],"server":"etchline_m4","tool":"inspect",
                "arguments":{"topic":"edit:place"}}),
        );
        let reply: Value =
            serde_json::from_str(help["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(
            reply["help"]["schema"]["properties"]["op"]["const"],
            "place"
        );
        println!("Codex called inspect and retrieved the place edit schema");
        export_id += 1;
    }
    let export = server.request(
        export_id,
        "mcpServer/tool/call",
        json!({
            "threadId":thread["thread"]["id"],"server":"etchline_m4","tool":"export",
            "arguments":{"format":"stl","revision":2,"board_only":true}
        }),
    );
    let reply: Value =
        serde_json::from_str(export["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(reply["revision"], 2);
    let stl = artifacts.join("board-r2-bare.stl");
    assert_eq!(PathBuf::from(reply["stl"].as_str().unwrap()), stl);
    assert_eq!(std::fs::metadata(stl).unwrap().len(), 112_884);
    println!(
        "Codex discovered {} tools and exported the USB-to-UART substrate",
        tools.len()
    );
}
