use shoal_forge_types::{
    ci::{JobState, checks::CommitCheck},
    items::item::ItemState,
};
use shoal_protocol::time::UnixTime;

use super::{finished_label, own_checks, squash_message};
use crate::merge_queue::snapshot::{OwnChecks, QueueLabel};

fn check(state: JobState) -> CommitCheck {
    CommitCheck {
        name: format!("ci / {state:?}"),
        state,
        target: String::new(),
    }
}

#[test]
fn a_head_without_checks_passes_and_any_failure_outweighs_a_pending_check() {
    assert_eq!(own_checks(&[]), OwnChecks::Passed);
    assert_eq!(own_checks(&[check(JobState::Finished)]), OwnChecks::Passed);
    let pending = [check(JobState::Finished), check(JobState::Running)];
    assert_eq!(own_checks(&pending), OwnChecks::Pending);
    assert_eq!(own_checks(&[check(JobState::Waiting)]), OwnChecks::Pending);
    for other in [JobState::Running, JobState::Cancelled] {
        let checks = [check(other), check(JobState::Failed)];
        assert_eq!(own_checks(&checks), OwnChecks::Failed, "{other:?}");
    }
}

#[test]
fn a_cancelled_check_keeps_the_head_pending() {
    let checks = [check(JobState::Finished), check(JobState::Cancelled)];
    assert_eq!(own_checks(&checks), OwnChecks::Pending);
}

#[test]
fn a_squash_message_is_the_title_with_the_number_then_the_description() {
    assert_eq!(squash_message(7, "Fix it", ""), "Fix it (#7)");
    assert_eq!(squash_message(7, "Fix it", " \n"), "Fix it (#7)");
    assert_eq!(
        squash_message(7, "Fix it", "\nIt broke.\n"),
        "Fix it (#7)\n\nIt broke."
    );
}

#[test]
fn only_a_finished_pr_that_carries_the_label_has_one_to_remove() {
    let labels = ["bug".to_owned(), "merge-queue".to_owned()];
    let removable = Some(QueueLabel {
        added_at: UnixTime::EPOCH,
        head: None,
    });
    for state in [ItemState::Merged, ItemState::Closed] {
        assert_eq!(finished_label(state, &labels, "merge-queue"), removable);
        assert_eq!(finished_label(state, &labels[..1], "merge-queue"), None);
    }
    assert_eq!(
        finished_label(ItemState::Open, &labels, "merge-queue"),
        None
    );
}
