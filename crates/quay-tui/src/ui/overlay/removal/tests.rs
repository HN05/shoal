use quay_core::{
    Msg,
    views::{Action, removal::RemovalView},
};

use super::lines;

fn asked(checked: bool) -> RemovalView {
    RemovalView {
        title: "Remove #1 fix?".to_owned(),
        losses: vec![
            "Deletes uncommitted changes or untracked files.".to_owned(),
            "Stops its agent. `shoal restore` brings the thread back.".to_owned(),
        ],
        changed_files: vec!["?? notes.md".to_owned()],
        confirm: checked.then(|| Action::new("Remove", Msg::ConfirmRemoval)),
        cancel: Action::new("Cancel", Msg::CancelRemoval),
    }
}

fn printed(removal: &RemovalView, columns: usize) -> Vec<String> {
    (lines(removal, columns).iter())
        .map(|line| line.to_string().trim_end().to_owned())
        .collect()
}

#[test]
fn a_checked_removal_lists_each_loss_wrapped_over_the_files_it_deletes() {
    assert_eq!(
        printed(&asked(true), 44),
        [
            "  Deletes uncommitted changes or untracked",
            "  files.",
            "  Stops its agent. `shoal restore` brings",
            "  the thread back.",
            "",
            "    ?? notes.md",
        ]
    );
}

#[test]
fn a_removal_the_daemon_still_checks_says_so() {
    assert_eq!(
        printed(&asked(false), 44),
        ["  Checking what this removes…"]
    );
}
