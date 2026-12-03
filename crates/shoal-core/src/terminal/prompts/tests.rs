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
