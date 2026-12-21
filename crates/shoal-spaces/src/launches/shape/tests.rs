use shoal_protocol::launches::Launch;

use super::Shape;

fn shape(worktree: bool) -> Shape {
    Shape {
        worktree,
        branch: true,
        mode: "chat".parse().unwrap(),
        repository: true,
    }
}

#[test]
fn only_a_named_chat_takes_an_issue_it_cannot_read() {
    let named = Launch {
        name: Some("named".parse().unwrap()),
        ..Launch::default()
    };
    assert!(shape(false).takes_unread_issue(&named));
    assert!(!shape(true).takes_unread_issue(&named));
    assert!(!shape(false).takes_unread_issue(&Launch::default()));
}
