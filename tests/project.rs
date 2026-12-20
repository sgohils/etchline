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

#[test]
fn concurrent_revision_writers_with_same_head_only_save_the_winner() {
    use std::sync::{Arc, Barrier};
    use std::thread;

    let dir = std::env::temp_dir().join(format!(
        "etchline-race-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let file = Arc::new(dir.join("board.etch"));
    with_project(&file, true, |_| Ok(())).unwrap();

    let barrier = Arc::new(Barrier::new(3));
    let writers: Vec<_> = ["winner-a", "winner-b"]
        .into_iter()
        .map(|label| {
            let file = Arc::clone(&file);
            let barrier = Arc::clone(&barrier);
            thread::spawn(move || {
                barrier.wait();
                let result = with_project(&file, true, |project| {
                    project.checkpoint(0, label.to_string())?;
                    project.apply(0, |board| {
                        board.thickness_um = if label == "winner-a" {
                            Some(1300)
                        } else {
                            Some(1700)
                        };
                        Ok(())
                    })?;
                    Ok(project.board(1)?.thickness_um())
                });
                (label, result.map_err(|error| error.to_string()))
            })
        })
        .collect();
    barrier.wait();
    let results: Vec<_> = writers
        .into_iter()
        .map(|writer| writer.join().unwrap())
        .collect();

    let winners: Vec<_> = results
        .iter()
        .filter(|(_, result)| result.is_ok())
        .collect();
    let losers: Vec<_> = results
        .iter()
        .filter(|(_, result)| result.is_err())
        .collect();
    assert_eq!(winners.len(), 1);
    assert_eq!(losers.len(), 1);
    assert!(
        losers[0]
            .1
            .as_ref()
            .unwrap_err()
            .to_string()
            .contains("stale_revision")
    );
    let winner = winners[0].0;
    with_project(&file, false, |project| {
        assert_eq!(project.head(), 1);
        assert_eq!(project.checkpoints().get(winner), Some(&0));
        assert_eq!(
            project.board(1)?.thickness_um(),
            if winner == "winner-a" { 1300 } else { 1700 }
        );
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}
