use shoal_git::candidate::Unreplayable;

use super::*;

fn comment(reason: Removal, failed: Option<&FailedCheck>) -> String {
    let default = BranchName::from("main");
    let queue = Queue {
        label: "merge",
        default_branch: &default,
    };
    removal_comment(&queue, &reason, failed)
}

#[test]
fn a_failed_candidate_names_the_check_and_its_run() {
    let failed = FailedCheck {
        name: "ci / rust".into(),
        target: "https://forge.example/o/r/actions/runs/9".into(),
    };
    let candidate = CommitId::from("c".repeat(40));
    let text = comment(Removal::CandidateFailed { candidate }, Some(&failed));
    assert!(
        text.contains("ci / rust (https://forge.example/o/r/actions/runs/9)"),
        "{text}"
    );
    assert!(text.contains("again"), "{text}");
}

#[test]
fn a_closed_pr_is_not_told_to_queue_again() {
    let text = comment(Removal::Closed, None);
    assert!(!text.contains("again"), "{text}");
}

#[test]
fn a_head_that_moved_after_its_land_names_the_landed_commit() {
    let commit = CommitId::from("d".repeat(40));
    let text = comment(
        Removal::EarlierHeadLanded {
            commit: commit.clone(),
        },
        None,
    );
    assert!(text.contains(commit.as_str()), "{text}");
    assert!(text.contains("new PR"), "{text}");
}

#[test]
fn a_parentless_commit_is_named() {
    let commit = CommitId::from("e".repeat(40));
    let text = comment(
        Removal::Unreplayable {
            cause: Unreplayable::Parentless(commit.clone()),
        },
        None,
    );
    assert_eq!(
        text,
        format!(
            "The merge queue removed the `merge` label: a rebase cannot replay its commit \
             {commit}, which has no parent. Add the `merge` label again to queue it once that \
             is fixed."
        )
    );
}

#[test]
fn a_pr_without_shared_history_is_told_so() {
    let text = comment(
        Removal::Unreplayable {
            cause: Unreplayable::Unrelated,
        },
        None,
    );
    assert_eq!(
        text,
        "The merge queue removed the `merge` label: it shares no history with `main`, so a \
         squash cannot replay it. Add the `merge` label again to queue it once that is fixed."
    );
}
