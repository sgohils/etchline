use etchline::engine::Engine;
use serde_json::{Value, json};

#[test]
fn selected_revision_exports_valid_png_and_reopens_as_project() {
    let dir = std::env::temp_dir().join(format!(
        "etchline-export-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let engine = Engine::new(dir.join("led.etch"), Some(dir.join("out")));
    let edits: Value = serde_json::from_str(include_str!("../fixtures/led.json")).unwrap();
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    engine
        .call("apply", json!({"revision":1,"route":"route"}))
        .unwrap();
    let response = engine.call("inspect", json!({})).unwrap();
    assert_eq!(response["ok"], true);
    let report: Value =
        serde_json::from_slice(&std::fs::read(response["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(report["issues"], json!([]));

    let reply = engine.call("export", json!({"revision":1})).unwrap();
    let native = reply["native"].as_str().unwrap();
    let exported = Engine::new(native, None);
    assert_eq!(
        exported.call("tx", json!({"action":"status"})).unwrap()["revision"],
        1
    );
    assert_eq!(exported.call("inspect", json!({})).unwrap()["ok"], false);
    let decoder = png::Decoder::new(std::io::BufReader::new(
        std::fs::File::open(reply["png"].as_str().unwrap()).unwrap(),
    ));
    let mut image = decoder.read_info().unwrap();
    let mut pixels = vec![0; image.output_buffer_size().unwrap()];
    let frame = image.next_frame(&mut pixels).unwrap();
    assert!(frame.width > frame.height);
    assert!(pixels.as_chunks::<3>().0.contains(&[241, 209, 145]));
    std::fs::remove_dir_all(dir).unwrap();
}
