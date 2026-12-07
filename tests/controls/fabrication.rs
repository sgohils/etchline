use super::*;

#[test]
fn usb_uart_fabrication_is_byte_identical_after_inspection() {
    let demo = Demo::new(
        "usb-uart",
        std::env::var_os("ETCHLINE_CONTROLS_USB_DEMO").map(PathBuf::from),
    );
    let mut session = demo.connect();
    let edits: Value = serde_json::from_str(include_str!("../../fixtures/usb-uart.json")).unwrap();
    apply(&mut session, 0, edits);
    assert_eq!(
        session
            .tool("apply", json!({"revision":1,"route":"route"}))
            .0["unresolved"],
        json!([])
    );
    let project = demo.bytes();
    let fabrication = json!({"format":"fab","revision":2});
    let before = session.tool("export", fabrication.clone()).0;
    assert_eq!(before["check_status"], "pass");
    let archive = fs::read(path(&before, "zip")).unwrap();

    assert_eq!(
        session
            .tool("inspect", json!({"view":"ratsnest","revision":2}))
            .0["connections"],
        0
    );
    session.tool(
        "inspect",
        json!({"view":"placement","revision":2,"movement":movement("J1",[34.,14.],0,"top")}),
    );
    session.tool(
        "inspect",
        json!({"view":"compare","against":1,"revision":2,"trial_route":true}),
    );
    session.tool("inspect", json!({"view":"copper","revision":2}));
    session.tool(
        "export",
        json!({"format":"svg","revision":2,"ratsnest":true}),
    );
    let after = session.tool("export", fabrication).0;
    assert_eq!(archive, fs::read(path(&after, "zip")).unwrap());
    assert_eq!(project, demo.bytes());
    session.close();

    if demo.keep {
        use sha2::{Digest, Sha256};
        println!(
            "USB-to-UART fabrication SHA-256 {:x}",
            Sha256::digest(&archive)
        );
    }
}
