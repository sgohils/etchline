use serde_json::{Value, json};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

pub struct Session {
    process: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next_id: u64,
    transcript: Option<File>,
}

impl Session {
    pub fn spawn(
        bin: impl AsRef<OsStr>,
        project: &Path,
        artifacts: &Path,
        transcript: Option<File>,
    ) -> Self {
        let mut process = Command::new(bin)
            .arg("mcp")
            .arg(project)
            .arg(artifacts)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = process.stdin.take().unwrap();
        let output = BufReader::new(process.stdout.take().unwrap());
        let mut session = Self {
            process,
            input,
            output,
            next_id: 0,
            transcript,
        };
        let (init, _) = session.request(
            "initialize",
            json!({"protocolVersion":"2025-11-25",
            "capabilities":{},"clientInfo":{"name":"etchline-verification","version":"1"}}),
        );
        assert_eq!(init["protocolVersion"], "2025-11-25");
        session.send(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        session
    }

    fn send(&mut self, value: &Value) {
        writeln!(self.input, "{value}").unwrap();
        self.input.flush().unwrap();
        if let Some(transcript) = &mut self.transcript {
            writeln!(transcript, "{value}").unwrap();
        }
    }

    pub fn request(&mut self, method: &str, params: Value) -> (Value, usize) {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}));
        let mut line = String::new();
        let size = self.output.read_line(&mut line).unwrap();
        let response: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(response["id"], id);
        assert_eq!(response["jsonrpc"], "2.0");
        assert!(response.get("error").is_none(), "{response}");
        (response["result"].clone(), size)
    }

    pub fn tool(&mut self, name: &str, arguments: Value) -> (Value, usize) {
        let (result, size) = self.request("tools/call", json!({"name":name,"arguments":arguments}));
        assert_ne!(result["isError"], true, "{result}");
        let value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        (value, size)
    }

    pub fn close(self) {
        drop(self.input);
        assert!(self.process.wait_with_output().unwrap().status.success());
    }
}
