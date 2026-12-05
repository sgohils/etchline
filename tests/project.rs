use etchline::model::{Edit, edit};
use etchline::project::with_project;

#[test]
fn revisions_survive_reopen_and_failed_batches_leave_no_edits() {
    let dir = std::env::temp_dir().join(format!(
        "etchline-core-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("board.etch");
    let outline =
        || serde_json::from_str::<Edit>(r#"{"op":"outline","min":[0,0],"max":[20,12]}"#).unwrap();
    assert!(
        serde_json::from_str::<Vec<Edit>>(
            r#"[{"op":"outline","min":[0,0],"max":[20,12]},{"op":"place"}]"#
        )
        .is_err()
    );
    let result = with_project(&file, true, |p| {
        p.apply(0, |board| {
            edit(board, outline(), |_, _| None)?;
            let bad = serde_json::from_str(r#"{"op":"connect","net":"LED","pads":["D1.A"]}"#)?;
            edit(board, bad, |_, _| None)
        })
    });
    assert!(result.is_err());
    assert!(!file.exists());

    with_project(&file, true, |p| {
        p.checkpoint(0, "blank".into())?;
        p.apply(0, |board| edit(board, outline(), |_, _| None))
    })
    .unwrap();
    let previous = std::fs::read(&file).unwrap();
    assert!(
        with_project(&file, true, |p| p.apply(0, |_| Ok(())))
            .unwrap_err()
            .to_string()
            .contains("stale_revision")
    );
    assert_eq!(std::fs::read(&file).unwrap(), previous);
    with_project(&file, true, |p| p.restore(1, "blank")).unwrap();
    with_project(&file, true, |p| {
        assert!(p.board(2)?.outline.is_none());
        p.undo(2)
    })
    .unwrap();
    with_project(&file, false, |p| {
        assert_eq!(p.head(), 3);
        assert_eq!(p.board(3)?, p.board(1)?);
        assert_eq!(p.checkpoints()["blank"], 0);
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}
