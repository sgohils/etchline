#[path = "../tests/support/mcp.rs"]
mod mcp;

use etchline::model::Result;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const QUICK_START: &[u8] = include_bytes!("../docs/release-quick-start.md");
const VERSION: &str = env!("CARGO_PKG_VERSION");
const TARGETS: &[&str] = &[
    "x86_64-pc-windows-msvc",
    "x86_64-pc-windows-gnu",
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "x86_64-unknown-linux-gnu",
];

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [action, target, executable, output]
            if action == "pack" && TARGETS.contains(&target.as_str()) =>
        {
            pack(target, Path::new(executable), Path::new(output))
        }
        [action, archive] if action == "smoke" => smoke(Path::new(archive)),
        _ => Err(
            "usage: release pack TARGET EXECUTABLE OUTPUT_DIR | release smoke ARCHIVE.zip".into(),
        ),
    }
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn executable_name(target: &str) -> &str {
    if target.contains("-windows-") {
        "etchline.exe"
    } else {
        "etchline"
    }
}

fn toolchain_provenance(target: &str) -> Result<Vec<u8>> {
    let output = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .arg("-vV")
        .output()?;
    if !output.status.success() {
        return Err("rustc -vV failed while recording release provenance".into());
    }
    let source = std::env::var("ETCHLINE_SOURCE_REVISION")
        .ok()
        .or_else(|| std::env::var("GITHUB_SHA").ok())
        .or_else(|| {
            let git = Command::new("git")
                .args(["rev-parse", "HEAD"])
                .output()
                .ok()?;
            git.status
                .success()
                .then(|| String::from_utf8_lossy(&git.stdout).trim().to_owned())
        });
    if let Some(source) = &source
        && (source.len() != 40 || !source.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        return Err("expected a full hexadecimal source revision".into());
    }
    Ok(serde_json::to_vec_pretty(
        &json!({"version":VERSION,"target":target,
        "source_revision":source,"rustc":String::from_utf8(output.stdout)?.trim()}),
    )?)
}

const LOCKED_DEPENDENCIES: &[u8] = include_bytes!("../Cargo.lock");

fn dependency_inventory(target: &str) -> Result<Vec<u8>> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args([
            "tree",
            "--locked",
            "--offline",
            "--target",
            target,
            "--edges",
            "normal",
            "--prefix",
            "none",
            "--format",
            "{p}",
        ])
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "cannot list locked runtime dependencies: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    let tree = String::from_utf8(output.stdout)?;
    let packages = tree
        .lines()
        .skip(1)
        .map(|line| line.trim_end_matches(" (*)"))
        .collect::<std::collections::BTreeSet<_>>();
    Ok(serde_json::to_vec_pretty(
        &json!({"target":target,"lockfile_sha256":hash(LOCKED_DEPENDENCIES),"runtime_graph":packages}),
    )?)
}

fn pack(target: &str, binary: &Path, output: &Path) -> Result<()> {
    let executable = fs::read(binary)?;
    if executable.is_empty() {
        return Err("release executable is empty".into());
    }
    let name = executable_name(target);
    let provenance = toolchain_provenance(target)?;
    let dependencies = dependency_inventory(target)?;
    let sums = format!(
        "{}  {name}\n{}  QUICKSTART.md\n{}  BUILD.json\n{}  DEPENDENCIES.json\n",
        hash(&executable),
        hash(QUICK_START),
        hash(&provenance),
        hash(&dependencies)
    );
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (filename, bytes, mode) in [
        (name, executable.as_slice(), 0o755),
        ("QUICKSTART.md", QUICK_START, 0o644),
        ("BUILD.json", provenance.as_slice(), 0o644),
        ("DEPENDENCIES.json", dependencies.as_slice(), 0o644),
        ("SHA256SUMS", sums.as_bytes(), 0o644),
    ] {
        zip.start_file(
            filename,
            SimpleFileOptions::default().unix_permissions(mode),
        )?;
        zip.write_all(bytes)?;
    }
    let bytes = zip.finish()?.into_inner();
    fs::create_dir_all(output)?;
    let filename = format!("etchline-{VERSION}-{target}.zip");
    let archive = output.join(&filename);
    fs::write(&archive, &bytes)?;
    fs::write(
        archive.with_extension("zip.sha256"),
        format!("{}  {filename}\n", hash(&bytes)),
    )?;
    println!("{}", archive.display());
    Ok(())
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!(
                "failed to remove smoke directory {}. {error}",
                self.0.display()
            );
        }
    }
}

struct ReadOnlyInstall(Vec<(PathBuf, fs::Permissions)>);

impl ReadOnlyInstall {
    fn freeze(path: &Path) -> Result<Self> {
        let mut frozen = Self(Vec::new());
        for entry in fs::read_dir(path)? {
            frozen.set_read_only(entry?.path())?;
        }
        frozen.set_read_only(path.to_owned())?;
        Ok(frozen)
    }

    fn set_read_only(&mut self, path: PathBuf) -> Result<()> {
        let permissions = fs::metadata(&path)?.permissions();
        let mut read_only = permissions.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&path, read_only)?;
        self.0.push((path, permissions));
        Ok(())
    }
}

impl Drop for ReadOnlyInstall {
    fn drop(&mut self) {
        for (path, permissions) in self.0.drain(..).rev() {
            if let Err(error) = fs::set_permissions(&path, permissions) {
                eprintln!("could not restore install permissions: {error}");
            }
        }
    }
}

fn smoke(path: &Path) -> Result<()> {
    let filename = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("expected archive filename")?;
    let target = TARGETS
        .iter()
        .copied()
        .find(|target| filename == format!("etchline-{VERSION}-{target}.zip"))
        .ok_or("unexpected release filename")?;
    let bytes = fs::read(path)?;
    let expected = fs::read_to_string(path.with_extension("zip.sha256"))?;
    if expected != format!("{}  {filename}\n", hash(&bytes)) {
        return Err("release archive checksum mismatch".into());
    }
    let id = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let work = std::env::temp_dir().join(format!("etchline-release-{}-{id}", std::process::id()));
    fs::create_dir(&work)?;
    let scratch = Scratch(work.canonicalize()?);
    let install = scratch.0.join("install");
    fs::create_dir(&install)?;
    let mut zip = ZipArchive::new(Cursor::new(bytes))?;
    let name = executable_name(target);
    let expected_members = [
        name,
        "QUICKSTART.md",
        "BUILD.json",
        "DEPENDENCIES.json",
        "SHA256SUMS",
    ];
    if zip.len() != expected_members.len()
        || expected_members
            .iter()
            .any(|member| zip.index_for_name(member).is_none())
    {
        return Err("release archive contains unexpected members".into());
    }
    zip.extract(&install)?;
    let binary = install.join(name);
    let quick_start = fs::read(install.join("QUICKSTART.md"))?;
    let provenance = fs::read(install.join("BUILD.json"))?;
    let record: Value = serde_json::from_slice(&provenance)?;
    let rustc = record["rustc"]
        .as_str()
        .ok_or("archive is missing rustc identity")?;
    let host = rustc
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .ok_or("archive rustc identity is missing its host")?;
    if record["target"] != target || record["version"] != VERSION || host != target {
        return Err("archive toolchain provenance does not match its target and version".into());
    }
    let dependencies = fs::read(install.join("DEPENDENCIES.json"))?;
    let inventory: Value = serde_json::from_slice(&dependencies)?;
    if inventory["target"] != target
        || inventory["lockfile_sha256"] != hash(LOCKED_DEPENDENCIES)
        || inventory["runtime_graph"]
            .as_array()
            .is_none_or(Vec::is_empty)
    {
        return Err("archive dependency inventory does not match its locked target".into());
    }
    let manifest = fs::read_to_string(install.join("SHA256SUMS"))?;
    if manifest
        != format!(
            "{}  {name}\n{}  QUICKSTART.md\n{}  BUILD.json\n{}  DEPENDENCIES.json\n",
            hash(&fs::read(&binary)?),
            hash(&quick_start),
            hash(&provenance),
            hash(&dependencies)
        )
    {
        return Err("release member checksum mismatch".into());
    }
    let _read_only = ReadOnlyInstall::freeze(&install)?;
    let version = Command::new(&binary)
        .current_dir(&install)
        .arg("--version")
        .output()?;
    if !version.status.success()
        || String::from_utf8(version.stdout)?.trim() != format!("etchline {VERSION}")
    {
        return Err("unpacked executable version disagrees with archive filename".into());
    }
    let unicode_root = scratch.0.join("Etchline – revisión Ω");
    fs::create_dir_all(&unicode_root)?;
    smoke_quickstart(&binary, &unicode_root)?;
    verify_historical_formats(&binary, &unicode_root)?;
    let project = unicode_root.join("démonstration.etch");
    let artifacts = unicode_root.join("sorties locales");
    fs::create_dir_all(&artifacts)?;
    let status = Command::new(&binary)
        .current_dir(&scratch.0)
        .arg("tx")
        .arg(&project)
        .arg("status")
        .output()?;
    if !status.status.success() || serde_json::from_slice::<Value>(&status.stdout)?["revision"] != 0
    {
        return Err("unpacked CLI status failed".into());
    }
    let mut server = mcp::Session::spawn(&binary, &project, &artifacts, None);
    let (tools, _) = server.request("tools/list", json!({}));
    let export = tools["tools"]
        .as_array()
        .and_then(|tools| tools.iter().find(|tool| tool["name"] == "export"))
        .ok_or("missing MCP export tool")?;
    let formats = export["inputSchema"]["properties"]["format"]["enum"]
        .as_array()
        .ok_or("missing MCP formats")?;
    assert!(
        ["stl", "obj", "3mf"]
            .iter()
            .all(|format| formats.contains(&json!(format)))
    );
    let edits: Value = serde_json::from_str(include_str!("../fixtures/led.json"))?;
    let (applied, _) = server.tool("apply", json!({"revision":0,"edits":edits}));
    assert_eq!(applied["revision"], 1);
    let original = fs::read(&project)?;
    let invalid = json!([
        {"op":"set_board_thickness","thickness_mm":2.2},
        {"op":"unknown_release_rollback_operation"}
    ]);
    let (failed, _) = server.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":1,"edits":invalid}}),
    );
    if failed["isError"] != true || fs::read(&project)? != original {
        return Err("packaged client failed to roll back an invalid batch".into());
    }
    let rollback = unicode_root.join("invalid-batch.json");
    fs::write(&rollback, serde_json::to_vec(&invalid)?)?;
    let status = Command::new(&binary)
        .arg("apply")
        .arg(&project)
        .arg("1")
        .arg(&rollback)
        .output()?;
    if status.status.success() || fs::read(&project)? != original {
        return Err("packaged CLI changed the project after an invalid batch".into());
    }
    let reserved_publication = unicode_root.join("reserved output");
    let reserved = Command::new(&binary)
        .arg("--json-errors")
        .arg("--publish-dir")
        .arg(&reserved_publication)
        .arg("--expect-member")
        .arg("CON.txt")
        .arg("export")
        .arg(&project)
        .arg("1")
        .output()?;
    if reserved.status.success()
        || !String::from_utf8_lossy(&reserved.stderr).contains("Invalid publication filename")
        || fs::read(&project)? != original
        || reserved_publication.exists()
    {
        return Err("packaged CLI did not reject a reserved output name atomically".into());
    }

    let (saved, _) = server.tool(
        "export",
        json!({"revision":1,"format":"stl","board_only":true}),
    );
    assert_eq!(saved["revision"], 1);
    assert_eq!(
        Path::new(saved["stl"].as_str().ok_or("missing STL path")?),
        artifacts.join("board-r1-bare.stl")
    );
    let stl = fs::read(artifacts.join("board-r1-bare.stl"))?;
    let count = stl
        .get(80..84)
        .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()) as usize)
        .unwrap_or(0);
    assert!(count > 0);
    assert_eq!(stl.len(), 84 + 50 * count);
    server.close();
    if let Some(path) = std::env::var_os("RELEASE_PRIOR_ARCHIVES_FILE") {
        let document: Value = serde_json::from_slice(&fs::read(path)?)?;
        let archives = document["archives"]
            .as_array()
            .ok_or("prior archive index is missing archives")?;
        if archives.len() < 2 {
            return Err("upgrade rehearsal needs at least two prior release boundaries".into());
        }
        for (index, prior) in archives.iter().enumerate() {
            verify_upgrade(
                &binary,
                name,
                &unicode_root,
                &PathBuf::from(
                    prior
                        .as_str()
                        .ok_or("prior archive path must be a string")?,
                ),
                index + 1,
            )?;
        }
    } else if let Some(prior) = std::env::var_os("RELEASE_PRIOR_ARCHIVE") {
        verify_upgrade(&binary, name, &unicode_root, &PathBuf::from(prior), 1)?;
    }
    if let Some(destination) = std::env::var_os("RELEASE_DEMO_DIR") {
        publish_demo(&binary, &unicode_root, &PathBuf::from(destination))?;
    }

    println!(
        "verified {filename} on native runner {host}, including checksum, archive contents, unpacked CLI and MCP STL export"
    );
    Ok(())
}

fn smoke_quickstart(binary: &Path, workspace: &Path) -> Result<()> {
    let input = workspace.join("exemple.json");
    let project = workspace.join("exemple.etch");
    let artifacts = workspace.join("exemple-sorties");
    fs::write(
        &input,
        serde_json::to_vec(&json!([
            {"op":"outline","min":[0,0],"max":[20,12]},
            {"op":"hole","id":"H1","at":[3,4],"diameter":1,"drill_offset":[0.2,-0.1]}
        ]))?,
    )?;
    let apply = Command::new(binary)
        .current_dir(workspace)
        .arg("apply")
        .arg(&project)
        .arg("0")
        .arg(&input)
        .output()?;
    if !apply.status.success() {
        return Err(format!(
            "packaged quickstart apply failed: {}",
            String::from_utf8_lossy(&apply.stderr)
        )
        .into());
    }
    let export = Command::new(binary)
        .current_dir(workspace)
        .arg("export")
        .arg(&project)
        .arg("1")
        .arg(&artifacts)
        .args(["--3mf", "--board-only"])
        .output()?;
    if !export.status.success() || !artifacts.join("board-r1-bare.3mf").is_file() {
        return Err(format!(
            "packaged quickstart 3MF export failed: {}",
            String::from_utf8_lossy(&export.stderr)
        )
        .into());
    }
    Ok(())
}

fn verify_historical_formats(binary: &Path, root: &Path) -> Result<()> {
    for format in 1..=8 {
        let project = root.join(format!("format-{format}.etch"));
        let history = json!({"format":format,"head":0,"checkpoints":{},
            "revisions":[{"parent":null,"board":etchline::model::Board::default()}]});
        let bytes = serde_json::to_vec(&history)?;
        fs::write(&project, &bytes)?;
        let output = Command::new(binary)
            .arg("tx")
            .arg(&project)
            .arg("format")
            .output()?;
        if !output.status.success() {
            return Err(format!(
                "format {format} failed to open: {}",
                String::from_utf8_lossy(&output.stderr)
            )
            .into());
        }
        let details: Value = serde_json::from_slice(&output.stdout)?;
        if details["format"] != json!(format) || fs::read(&project)? != bytes {
            return Err(
                format!("opening format {format} changed or misidentified its history").into(),
            );
        }
    }
    Ok(())
}

fn verify_upgrade(
    binary: &Path,
    name: &str,
    workspace_root: &Path,
    prior: &Path,
    sequence: usize,
) -> Result<()> {
    let bytes = fs::read(prior)?;
    let filename = prior
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("invalid prior release archive name")?;
    let expected = fs::read_to_string(prior.with_extension("zip.sha256"))?;
    if expected.trim() != format!("{}  {filename}", hash(&bytes)) {
        return Err("prior release archive checksum mismatch".into());
    }
    let workspace = workspace_root.join(format!("upgrade-boundary-{sequence}"));
    fs::create_dir(&workspace)?;
    let mut zip = ZipArchive::new(Cursor::new(bytes))?;
    let old_dir = workspace.join("prior");
    fs::create_dir(&old_dir)?;
    let old = old_dir.join(name);
    std::io::copy(&mut zip.by_name(name)?, &mut fs::File::create(&old)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&old, fs::Permissions::from_mode(0o755))?;
    }
    let old_project = workspace.join("original.etch");
    let edits = workspace.join("prior-input.json");
    fs::write(&edits, include_bytes!("../fixtures/led.json"))?;
    let result = Command::new(&old)
        .arg("apply")
        .arg(&old_project)
        .arg("0")
        .arg(&edits)
        .output()?;
    if !result.status.success() {
        return Err(format!(
            "prior release could not create a project: {}",
            String::from_utf8_lossy(&result.stderr)
        )
        .into());
    }
    let before = fs::read(&old_project)?;
    let copy = workspace.join("upgrade-copy.etch");
    fs::copy(&old_project, &copy)?;
    let before_upgrade = fs::read(&copy)?;
    let interrupted = workspace.join("interrupted-upgrade.json");
    fs::write(
        &interrupted,
        serde_json::to_vec(&json!([
            {"op":"set_board_thickness","thickness_mm":2.0},
            {"op":"unknown_upgrade_fault"}
        ]))?,
    )?;
    let failed = Command::new(binary)
        .arg("apply")
        .arg(&copy)
        .arg("1")
        .arg(&interrupted)
        .output()?;
    if failed.status.success() || fs::read(&copy)? != before_upgrade {
        return Err("interrupted upgrade changed the authoritative design copy".into());
    }
    fs::write(
        &edits,
        serde_json::to_vec(&json!([{"op":"set_board_thickness","thickness_mm":2.0}]))?,
    )?;
    let result = Command::new(binary)
        .arg("apply")
        .arg(&copy)
        .arg("1")
        .arg(&edits)
        .output()?;
    if !result.status.success() || serde_json::from_slice::<Value>(&result.stdout)?["revision"] != 2
    {
        return Err(format!(
            "current release failed to edit a copy of the prior project: {}",
            String::from_utf8_lossy(&result.stderr)
        )
        .into());
    }
    let original = etchline::project::with_project(&old_project, false, |project| {
        let board = project.board(1)?;
        Ok((board.outline, board.nets.clone(), board.components.len()))
    })?;
    let upgraded = etchline::project::with_project(&copy, false, |project| {
        let board = project.board(2)?;
        if board.thickness_um() != 2000 {
            return Err("upgraded project lost the planned edit".into());
        }
        Ok((board.outline, board.nets.clone(), board.components.len()))
    })?;
    if original != upgraded || fs::read(&old_project)? != before {
        return Err("upgrade changed unrelated design data or the original project".into());
    }
    let compatibility = Command::new(binary)
        .arg("tx")
        .arg(&old_project)
        .arg("compatibility-preview")
        .output()?;
    let compatibility: Value = serde_json::from_slice(&compatibility.stdout)?;
    if compatibility["compatible"] != true || compatibility["format_gap"] != 0 {
        return Err(
            "current release reports an unsupported format for the retained candidate".into(),
        );
    }
    let svg =
        |executable: &Path, project: &Path, revision: &str, artifacts: &Path| -> Result<Vec<u8>> {
            let output = Command::new(executable)
                .arg("export")
                .arg(project)
                .arg(revision)
                .arg(artifacts)
                .arg("--svg")
                .output()?;
            if !output.status.success() {
                return Err(format!(
                    "upgrade SVG export failed: {}",
                    String::from_utf8_lossy(&output.stderr)
                )
                .into());
            }
            let reply: Value = serde_json::from_slice(&output.stdout)?;
            Ok(fs::read(
                reply["svg"].as_str().ok_or("missing upgrade SVG")?,
            )?)
        };
    let old_svg = svg(&old, &old_project, "1", &workspace.join("prior-artifacts"))?;
    let new_svg = svg(binary, &copy, "2", &workspace.join("upgrade-artifacts"))?;
    let svg_signature = |bytes: &[u8]| -> Result<(String, Vec<String>)> {
        let doc = roxmltree::Document::parse(std::str::from_utf8(bytes)?)?;
        let frame = doc
            .root_element()
            .attribute("viewBox")
            .ok_or("upgrade SVG has no viewBox")?
            .to_owned();
        let mut objects = doc
            .descendants()
            .filter_map(|element| {
                let id = element.attribute("data-item")?;
                element
                    .ancestors()
                    .any(|ancestor| {
                        ancestor
                            .attribute("id")
                            .is_some_and(|group| group.starts_with("copper-") || group == "drills")
                    })
                    .then(|| id.to_owned())
            })
            .collect::<Vec<_>>();
        objects.sort_unstable();
        Ok((frame, objects))
    };
    if svg_signature(&old_svg)? != svg_signature(&new_svg)? {
        return Err("thickness-only upgrade changed the SVG frame or board objects".into());
    }
    let fab =
        |executable: &Path, project: &Path, revision: &str, artifacts: &Path| -> Result<PathBuf> {
            let output = Command::new(executable)
                .arg("export")
                .arg(project)
                .arg(revision)
                .arg(artifacts)
                .arg("--fab")
                .output()?;
            if !output.status.success() {
                return Err(format!(
                    "candidate fabrication export failed: {}",
                    String::from_utf8_lossy(&output.stderr)
                )
                .into());
            }
            let reply: Value = serde_json::from_slice(&output.stdout)?;
            Ok(PathBuf::from(
                reply["zip"]
                    .as_str()
                    .ok_or("missing candidate fabrication archive")?,
            ))
        };
    let old_fab = fab(&old, &old_project, "1", &workspace.join("prior-fab"))?;
    let new_fab = fab(binary, &copy, "2", &workspace.join("upgraded-fab"))?;
    let comparison = Command::new(binary)
        .arg("fab-compare")
        .arg(&old_fab)
        .arg(&new_fab)
        .output()?;
    if !comparison.status.success() {
        return Err(format!(
            "candidate fabrication comparison failed: {}",
            String::from_utf8_lossy(&comparison.stderr)
        )
        .into());
    }
    let comparison: Value = serde_json::from_slice(&comparison.stdout)?;
    if comparison["physical_matches"] != true || comparison["member_checksums"].as_array().is_none()
    {
        return Err(
            "candidate replay changed physical fabrication output or omitted checksum identities"
                .into(),
        );
    }
    println!(
        "verified copied project upgrade from {filename}; prior/current fabrication SHA-256 {} / {}",
        hash(&fs::read(old_fab)?),
        hash(&fs::read(new_fab)?)
    );
    Ok(())
}

fn publish_demo(binary: &Path, workspace: &Path, destination: &Path) -> Result<()> {
    let project = workspace.join("usb-uart.etch");
    let artifacts = workspace.join("usb-artifacts");
    let mut server = mcp::Session::spawn(binary, &project, &artifacts, None);
    let (found, _) = server.tool(
        "find",
        json!({"queries":["FT232RL","USB-CABLE","C-0805"],"limit":1}),
    );
    if found["results"].as_array().is_none_or(|results| {
        results.len() != 3
            || results
                .iter()
                .any(|entry| entry["parts"].as_array().is_none_or(Vec::is_empty))
    }) {
        return Err("portable demo part lookup failed".into());
    }
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json"))?;
    server.tool("apply", json!({"revision":0,"edits":edits}));
    let (route, _) = server.tool("apply", json!({"revision":1,"route":"route"}));
    if route["unresolved"] != json!([]) {
        return Err("release demonstration route is unresolved".into());
    }
    let (reply, _) = server.tool("export", json!({"revision":2,"format":"fab"}));
    if reply["check_status"] != "pass" {
        return Err("release demonstration fabrication checks failed".into());
    }
    let (release, _) = server.tool(
        "inspect",
        json!({"view":"fabrication_bundle","revision":2,"bundle":reply["zip"]}),
    );
    let checked = if let Some(report) = release["report"].as_str() {
        serde_json::from_reader::<_, Value>(fs::File::open(report)?)?
    } else {
        release
    };
    if checked["source_revision"] != 2
        || checked["project_revision"] != 2
        || checked["checks"]["status"] != "pass"
        || checked["inventory"]["matches"] != true
        || checked["board_provenance"]["matches"] != true
    {
        return Err("portable fabrication archive failed its offline inspection".into());
    }
    server.close();
    fs::create_dir_all(destination)?;
    fs::copy(
        reply["zip"]
            .as_str()
            .ok_or("missing demonstration archive")?,
        destination.join("demo-fab.zip"),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_the_known_abc_vector() {
        assert_eq!(
            hash(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}

#[cfg(test)]
#[test]
fn release_inventory_records_why_environment_gated_checks_skip() {
    let inventory = include_str!("../docs/release-check-inventory.md");
    for capability in [
        "KiCad CLI",
        "Blender 3.3.21",
        "Lib3MF 2.5.0",
        "Open CASCADE",
        "Node.js",
        "Codex CLI",
        "Retained sensor-board",
    ] {
        let row = inventory
            .lines()
            .find(|line| line.starts_with('|') && line.contains(capability))
            .unwrap_or_else(|| panic!("missing environment-gated prerequisite {capability}"));
        assert!(
            row.contains("unavailable") || row.contains("not_run"),
            "{row}"
        );
    }
}
