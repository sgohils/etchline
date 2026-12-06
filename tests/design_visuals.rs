use serde_json::Value;
use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

fn command(binary: &OsStr, args: &[&OsStr]) -> Value {
    let result = Command::new(binary).args(args).output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}

#[test]
#[ignore = "requires the before and after stripped executables"]
fn compare_reference_board_renders() {
    let required = |name| std::env::var_os(name).unwrap_or_else(|| panic!("set {name}"));
    let before = required("ETCHLINE_VISUALS_BEFORE");
    let after = required("ETCHLINE_VISUALS_AFTER");
    let root = PathBuf::from(required("ETCHLINE_VISUALS_DIR"));
    fs::create_dir(&root).expect("use a fresh comparison directory");
    let inputs = root.join("inputs");
    fs::create_dir(&inputs).unwrap();
    let hub = std::env::var_os("ETCHLINE_VISUALS_HUB");
    let builds = [&before, &after];
    println!(
        "before stripped {} bytes; after stripped {} bytes",
        fs::metadata(&before).unwrap().len(),
        fs::metadata(&after).unwrap().len()
    );
    println!("board      format     before ms  after ms    (median of three CLI calls)");
    for board in ["usb-uart", "led", "hub"] {
        let input = inputs.join(format!("{board}.etch"));
        if board == "hub" {
            let Some(source) = &hub else { continue };
            fs::copy(source, &input).unwrap();
        } else {
            let fixture = format!("fixtures/{board}.json");
            command(
                &before,
                &[
                    OsStr::new("apply"),
                    input.as_os_str(),
                    OsStr::new("0"),
                    OsStr::new(&fixture),
                ],
            );
            let routed = command(
                &before,
                &[OsStr::new("route"), input.as_os_str(), OsStr::new("1")],
            );
            assert_eq!(routed["unresolved"], serde_json::json!([]));
        }
        let revision = command(
            &before,
            &[OsStr::new("tx"), input.as_os_str(), OsStr::new("status")],
        )["revision"]
            .to_string();
        let dirs = ["before", "after"].map(|build| root.join(build).join(board));
        let snapshot = fs::read(&input).unwrap();
        for (label, switch, key) in [
            ("schematic", Some("--schematic"), "svg"),
            ("preview", None, "png"),
            ("pcb-svg", Some("--svg"), "svg"),
            ("glb", Some("--glb"), "glb"),
            ("fab", Some("--fab"), "zip"),
        ] {
            let mut artifacts = [Vec::new(), Vec::new()];
            let mut timings = [Vec::new(), Vec::new()];
            for trial in 0..3 {
                for index in [trial % 2, 1 - trial % 2] {
                    let mut args = vec![
                        OsStr::new("export"),
                        input.as_os_str(),
                        OsStr::new(&revision),
                        dirs[index].as_os_str(),
                    ];
                    args.extend(switch.map(OsStr::new));
                    let start = Instant::now();
                    let reply = command(builds[index], &args);
                    timings[index].push(start.elapsed().as_secs_f64() * 1000.0);
                    let data = fs::read(reply[key].as_str().unwrap()).unwrap();
                    if trial == 0 {
                        artifacts[index] = data;
                    } else {
                        assert!(
                            artifacts[index] == data,
                            "{board} {label} changed across runs"
                        );
                    }
                }
            }
            if label == "fab" {
                assert!(
                    artifacts[0] == artifacts[1],
                    "{board} fabrication ZIP changed"
                );
            }
            for times in &mut timings {
                times.sort_by(f64::total_cmp);
            }
            println!(
                "{board:10} {label:10} {:9.2} {:9.2}",
                timings[0][1], timings[1][1]
            );
        }
        for (binary, dir) in builds.into_iter().zip(&dirs) {
            let inspect = |view| {
                command(
                    binary,
                    &[
                        OsStr::new("inspect"),
                        input.as_os_str(),
                        OsStr::new(&revision),
                        dir.as_os_str(),
                        OsStr::new(view),
                    ],
                )
            };
            assert_eq!(inspect("--schematic")["issue_count"], 0);
        }
        assert!(
            snapshot == fs::read(&input).unwrap(),
            "render commands changed {board}"
        );
        let report_file = dirs[1].join(format!("schematic-r{revision}.json"));
        let report: Value = serde_json::from_reader(fs::File::open(&report_file).unwrap()).unwrap();
        println!(
            "{board} saved-layout overlap count {}",
            report["layout_diagnostics"]["overlap_count"]
        );
        if board == "hub" {
            let comparison = root.join("after/hub-relayout");
            fs::create_dir(&comparison).unwrap();
            let copy = comparison.join("hub.etch");
            fs::copy(&input, &copy).unwrap();
            let edit = comparison.join("relayout.json");
            fs::write(&edit, r#"[{"op":"relayout_schematic"}]"#).unwrap();
            let edited = command(
                &after,
                &[
                    OsStr::new("apply"),
                    copy.as_os_str(),
                    OsStr::new(&revision),
                    edit.as_os_str(),
                ],
            );
            let next = edited["revision"].to_string();
            for (verb, flag) in [("export", "--schematic"), ("inspect", "--schematic")] {
                command(
                    &after,
                    &[
                        OsStr::new(verb),
                        copy.as_os_str(),
                        OsStr::new(&next),
                        comparison.as_os_str(),
                        OsStr::new(flag),
                    ],
                );
            }
            let report: Value = serde_json::from_reader(
                fs::File::open(comparison.join(format!("schematic-r{next}.json"))).unwrap(),
            )
            .unwrap();
            println!(
                "hub explicit relayout overlap count {}",
                report["layout_diagnostics"]["overlap_count"]
            );
        }
    }
    assert!(root.join("after").is_dir());
}
