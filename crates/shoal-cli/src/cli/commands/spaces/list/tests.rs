use std::path::Path;

use super::*;
use crate::cli::list_status::ListStatus;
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
        shown.iter().any(|row| row.contains(" s0  user")),
        "{}",
        shown.join("\n")
    );
}

/// A waiting seed build's task space, `task`, and its queue entry.
fn waiting_seed_build() -> (Space, QueueEntry) {
    let mut task = test_support::chat("task", Some("repo"), "chat", Path::new("/repo"));
    (task.number, task.name, task.hidden) = (9.into(), "seed build".into(), true);
    let entry = serde_json::from_value(serde_json::json!({
        "id": "seed", "kind": "seed_build", "repository_id": "repo", "name": "seed build",
        "agent": "", "state": "queued", "position": 1, "created_at": 0, "space_id": "task",
    }))
    .unwrap();
    (task, entry)
}

#[test]
fn a_status_filter_keeps_a_space_by_the_entry_queued_in_it() {
    let (task, entry) = waiting_seed_build();
    let queued = listing::ListFilter::of_statuses(vec![ListStatus::Queued]);
    let (_, kept, statuses) = kept_here((vec![], vec![task]), vec![entry], &queued, false);
    let ids: Vec<_> = kept.iter().map(|space| space.id.to_string()).collect();
    assert_eq!(ids, ["task"]);
    assert_eq!(statuses.queued.len(), 1);
}

#[test]
fn a_list_of_chats_keeps_only_the_entries_queued_in_its_spaces() {
    let (task, entry) = waiting_seed_build();
    let mut other = entry.clone();
    (other.id, other.space_id) = ("other".into(), None);
    let all = listing::ListFilter::of_statuses(vec![]);
    let (_, kept, statuses) = kept_here((vec![], vec![task]), vec![entry, other], &all, true);
    assert_eq!(kept.len(), 1);
    let entries: Vec<_> = statuses
        .queued
        .iter()
        .map(|entry| entry.id.clone())
        .collect();
    assert_eq!(entries, ["seed"]);
}
