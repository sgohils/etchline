use etchline::model::Board;
use serde_json::Value;
use std::path::PathBuf;
use std::process::{Command, Output};

pub fn reference_export(format: &str, board_only: bool) -> (PathBuf, Board) {
    let project = PathBuf::from(
        std::env::var_os("ETCHLINE_PROTOTYPE_PROJECT")
            .expect("set ETCHLINE_PROTOTYPE_PROJECT to the retained USB-to-UART project"),
    );
    let revision = std::env::var("ETCHLINE_PROTOTYPE_REVISION").unwrap_or_else(|_| "2".into());
    let artifacts = if let Some(path) = std::env::var_os("ETCHLINE_PROTOTYPE_ARTIFACTS") {
        PathBuf::from(path)
    } else {
        project.parent().unwrap().join("prototype-artifacts")
    };
    let mut command = Command::new(env!("CARGO_BIN_EXE_etchline"));
    command
        .arg("export")
        .arg(&project)
        .arg(&revision)
        .arg(artifacts)
        .arg("--experimental")
        .arg(format!("--{format}"));
    if board_only {
        command.arg("--board-only");
    }
    let reply = read_process(command.output().unwrap());
    let artifact: Value = serde_json::from_str(&reply).unwrap();
    let board = etchline::project::with_project(&project, false, |p| {
        Ok(p.board(revision.parse()?)?.clone())
    })
    .unwrap();
    assert!(etchline::geometry::check(&board).is_empty());
    (PathBuf::from(artifact[format].as_str().unwrap()), board)
}

pub fn read_process(output: Output) -> String {
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}
