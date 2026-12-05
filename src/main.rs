use etchline::model::{Edit, Result, edit};
use etchline::project::with_project;
use etchline::{geometry, parts, router};
use serde_json::{Value, json};
use std::path::Path;

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let output: Value = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["find", path, query] => with_project(Path::new(path), false, |p| {
            Ok(json!({"parts": parts::find(p.board(p.head())?, query)}))
        })?,
        ["apply", path, revision, batch] => {
            let edits: Vec<Edit> = serde_json::from_reader(std::fs::File::open(batch)?)?;
            with_project(Path::new(path), true, |p| {
                p.apply(revision.parse()?, |board| {
                    for change in edits {
                        edit(board, change, parts::get)?;
                    }
                    Ok(())
                })?;
                Ok(json!({"revision": p.head()}))
            })?
        }
        ["route", path, revision, selector @ ..] => with_project(Path::new(path), true, |p| {
            let command = ["route"].into_iter().chain(selector.iter().copied()).collect::<Vec<_>>().join(" ");
            let unresolved = p.apply(revision.parse()?, |board| router::route(board, &command))?;
            Ok(json!({"revision": p.head(), "unresolved": unresolved}))
        })?,
        ["inspect", path] => with_project(Path::new(path), false, |p| {
            Ok(json!({"revision": p.head(), "issues": geometry::check(p.board(p.head())?), "checkpoints": p.checkpoints()}))
        })?,
        ["tx", path, "undo", revision] => with_project(Path::new(path), true, |p| {
            p.undo(revision.parse()?)?;
            Ok(json!({"revision": p.head()}))
        })?,
        ["tx", path, action @ ("checkpoint" | "restore"), revision, name] => {
            with_project(Path::new(path), true, |p| {
                if *action == "checkpoint" {
                    p.checkpoint(revision.parse()?, name.to_string())?;
                } else {
                    p.restore(revision.parse()?, name)?;
                }
                Ok(json!({"revision": p.head()}))
            })?
        }
        _ => return Err("usage: etchline find PROJECT QUERY | apply PROJECT REVISION BATCH.json | route PROJECT REVISION [NET [through X,Y]] | inspect PROJECT | tx PROJECT (checkpoint|restore|undo) REVISION [NAME]".into()),
    };
    println!("{output}");
    Ok(())
}
