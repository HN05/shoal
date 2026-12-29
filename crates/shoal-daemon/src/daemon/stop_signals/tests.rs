use super::*;

#[test]
fn a_stop_signal_names_its_sender_while_one_is_known() {
    let shown = |sender| {
        StopSignal {
            name: "SIGTERM",
            sender,
        }
        .to_string()
    };
    assert_eq!(shown(None), "SIGTERM");
    assert_eq!(
        shown(Some(Sender {
            pid: 42,
            program: None
        })),
        "SIGTERM from PID 42, whose program is unknown"
    );
    assert_eq!(
        shown(Some(Sender {
            pid: 42,
            program: Some("/usr/bin/pkill".into())
        })),
        "SIGTERM from PID 42 (/usr/bin/pkill)"
    );
}
