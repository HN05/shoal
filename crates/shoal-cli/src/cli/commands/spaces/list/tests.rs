use std::path::Path;

use super::*;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::test_support;

/// The rows `shoal list` prints of space 0, hidden, and a chat beside it,
/// showing `hidden`.
fn rows(hidden: HiddenSpaces) -> Vec<String> {
    let mut zero = test_support::chat(SpaceId::ROOT, None, "root", Path::new("/root"));
    (zero.number, zero.name, zero.hidden) = (0.into(), "user".into(), true);
    let mut notes = test_support::chat("notes", None, "chat", Path::new("/root"));
    notes.number = 1.into();
    let (workspaces, chats) = shown_here(Spaces(vec![zero, notes]), hidden);
    let listing = ui::Listing {
        workspaces: &workspaces,
        chats: &chats,
        elsewhere: None,
    };
    let statuses = ui::Statuses::default();
    ui::space_tree_rows(listing, &statuses, &[], Palette::stdout(true), None)
}

#[test]
fn a_list_leaves_space_0_out_unless_it_shows_hidden_spaces() {
    let left = rows(HiddenSpaces::Left);
    assert!(
        !left.iter().any(|row| row.contains("user")),
        "{}",
        left.join("\n")
    );
    assert!(
        left.iter().any(|row| row.contains("notes")),
        "{}",
        left.join("\n")
    );
    let shown = rows(HiddenSpaces::Shown);
    assert!(
        shown.iter().any(|row| row.contains(" 0  user")),
        "{}",
        shown.join("\n")
    );
}
