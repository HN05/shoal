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

/// A named chat takes an issue it cannot read by its URL, whether it starts
/// here or waits in the hub's pool. A workspace, or a chat named after its
/// issue, needs the issue's title.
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
