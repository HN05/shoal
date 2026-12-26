use shoal_forge_types::{
    ci::{JobState, checks::CommitCheck},
    items::item::ItemState,
};
use shoal_protocol::time::UnixTime;

use shoal_refs::{BranchName, CommitId};

use super::{Landing, Reads, finished_label, own_checks, squash_message};
use crate::merge_queue::snapshot::{OwnChecks, PrState, QueueLabel, QueuePr, RecordedPr};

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

fn commit(name: &str) -> CommitId {
    CommitId::from(format!("{name:0>40}"))
}

fn read(number: u64, state: PrState, labelled: bool) -> QueuePr {
    QueuePr {
        number,
        state,
        head: commit(&format!("a{number}")),
        base: BranchName::from("main"),
        draft: false,
        label: labelled.then_some(QueueLabel {
            added_at: UnixTime::EPOCH,
            head: None,
        }),
        checks: OwnChecks::Passed,
        message: String::new(),
        gates_hold: true,
    }
}

fn recorded(number: u64) -> RecordedPr {
    RecordedPr {
        number,
        head: commit(&format!("b{number}")),
        last: commit(&format!("c{number}")),
        message: String::new(),
    }
}

fn reads(prs: Vec<QueuePr>, unread: &[u64]) -> Reads {
    let mut reads = Reads {
        prs,
        ..Reads::default()
    };
    for number in unread {
        reads.fail(*number, true, &anyhow::anyhow!("HTTP 404"));
    }
    reads
}

#[test]
fn the_heads_to_fetch_are_those_read_and_those_the_record_names_of_unread_prs() {
    let reads = reads(vec![read(1, PrState::Open, true)], &[2, 4]);
    let record = [recorded(1), recorded(2), recorded(3)];

    let heads: Vec<(u64, &CommitId)> = reads.heads(&record).collect();

    assert_eq!(heads, [(1, &commit("a1")), (2, &commit("b2"))]);
}

#[test]
fn a_waiting_landing_names_the_record_and_the_open_labelled_prs_it_still_has_to_finish() {
    let prs = vec![
        read(1, PrState::Open, true),
        read(2, PrState::Open, false),
        read(3, PrState::Merged, true),
        read(5, PrState::Open, true),
    ];
    let mut reads = reads(prs, &[4, 6]);
    let record = [recorded(1), recorded(2), recorded(3), recorded(4)];

    reads.landed(&record, "refs/shoal/queue/main");

    let landing = Landing {
        record: "refs/shoal/queue/main".to_owned(),
        open: vec![1],
    };
    let landings: Vec<_> = (reads.failed.iter())
        .map(|read| (read.number, read.landing.clone()))
        .collect();
    assert_eq!(landings, [(4, Some(landing)), (6, None)]);
}
