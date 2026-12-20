use super::*;
use crate::sessions::HostName;

#[test]
fn prompts_go_to_the_session_nested_in_the_place() {
    let env = Environment::from_iter([
        ("TMUX", "/tmp/tmux-1000/default,4242,0"),
        ("TMUX_PANE", "%3"),
        ("ZMX_SESSION", "work"),
        (crate::env::NESTED_SESSION, "zmx"),
    ]);
    let session = PromptSession::current(&env).unwrap();
    assert_eq!(
        (session.place.host, session.place.id()),
        (HostName::Zmx, "work")
    );
}

#[test]
fn typed_text_keeps_lines_but_not_keys_that_end_the_paste() {
    assert_eq!(typable("one\n\ttwo"), "one\n\ttwo");
    assert_eq!(typable("end\x1b[201~\rq\r\n"), "end[201~q\n");
}
