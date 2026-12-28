use shoal_forge_types::ci::job_failure::FailedTests;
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
    let failed = failed_check(None);
    let candidate = CommitId::from("c".repeat(40));
    let text = comment(Removal::CandidateFailed { candidate }, Some(&failed));
    assert!(
        text.contains("`ci / rust` (https://forge.example/o/r/actions/runs/9).")
            && text.contains("again"),
        "{text}"
    );
}

#[test]
fn a_cancelled_check_of_a_candidate_is_not_called_failed() {
    let cancelled = FailedCheck {
        cancelled: true,
        ..failed_check(None)
    };
    let candidate = CommitId::from("c".repeat(40));
    let text = comment(
        Removal::CandidateFailed {
            candidate: candidate.clone(),
        },
        Some(&cancelled),
    );
    assert_eq!(
        text,
        format!(
            "The merge queue removed the `merge` label: this PR on `main` alone, as candidate \
             {candidate}, was not fully tested: the check `ci / rust` \
             (https://forge.example/o/r/actions/runs/9) was cancelled. Rerun the candidate's \
             cancelled checks, then add the `merge` label again to queue it.\n\n{MARKER}"
        )
    );
}

#[test]
fn files_the_default_branch_changed_too_are_named_with_how_to_fix_them() {
    let files = vec!["crates/version.rs".into(), "migrations/`7`.sql".into()];
    let ahead = Vec::new();
    let text = comment(Removal::ChangedOnBothSides { files, ahead }, None);
    assert_eq!(
        text,
        "The merge queue removed the `merge` label: this PR and `main` both changed \
         `crates/version.rs`, ``migrations/`7`.sql`` since they forked, and the repository lists \
         those files as holding a number each change picks; update this PR from `main` and pick \
         a number past theirs. Add the `merge` label again to queue it once that is fixed.\n\n\
         <!-- shoal:merge-queue -->"
    );
}

#[test]
fn files_prs_ahead_in_the_batch_changed_name_those_prs_to_wait_for() {
    let files = vec!["crates/version.rs".into()];
    let ahead = vec![41, 43];
    let text = comment(Removal::ChangedOnBothSides { files, ahead }, None);
    assert!(
        text.contains(
            "this PR changed `crates/version.rs`, which #41, #43, queued before it, changed too, \
             and the repository lists those files as holding a number each change picks; once \
             they land, update this PR from `main` and pick a number past theirs."
        ),
        "{text}"
    );
}

fn failed_check(failure: Option<JobFailure>) -> FailedCheck {
    FailedCheck {
        name: "ci / rust".into(),
        target: "https://forge.example/o/r/actions/runs/9".into(),
        cancelled: false,
        failure,
    }
}

fn candidate_failed(failure: JobFailure) -> String {
    let candidate = CommitId::from("c".repeat(40));
    let failed = failed_check(Some(failure));
    comment(Removal::CandidateFailed { candidate }, Some(&failed))
}

#[test]
fn a_failed_candidate_names_its_failed_step_and_tests() {
    let text = candidate_failed(JobFailure {
        step: Some("Test".into()),
        ending: None,
        failed_tests: FailedTests {
            names: vec!["queue::lands".into(), "queue::waits".into()],
            unlisted: 0,
        },
    });

    assert!(
        text.contains(
            "(https://forge.example/o/r/actions/runs/9); failed step: `Test`; failed tests: \
             `queue::lands`, `queue::waits`."
        ),
        "{text}"
    );
}

#[test]
fn a_comment_names_five_failed_tests_and_counts_the_rest() {
    let names = (1..=7).map(|test| format!("t{test}")).collect();
    let text = candidate_failed(JobFailure {
        step: None,
        ending: None,
        failed_tests: FailedTests { names, unlisted: 3 },
    });

    assert!(
        text.contains("failed tests: `t1`, `t2`, `t3`, `t4`, `t5`, 5 more."),
        "{text}"
    );
}

#[test]
fn a_job_the_runner_cut_off_says_why_it_ended() {
    let text = candidate_failed(JobFailure {
        step: Some("Test".into()),
        ending: Some(JobEnding::CutOff),
        failed_tests: FailedTests::default(),
    });
    let why = JobEnding::CutOff.explanation().unwrap();

    assert!(
        text.contains(&format!("failed step: `Test`; {why}.")),
        "{text}"
    );
}

#[test]
fn names_from_a_log_mention_no_one_and_keep_the_markdown() {
    assert_eq!(code("@team"), "`@team`");
    assert_eq!(code("a`b"), "``a`b``");
    assert_eq!(code("`edge`"), "`` `edge` ``");
    assert_eq!(code("two\nlines"), "`two lines`");
    assert_eq!(code(""), "`  `");
}

#[test]
fn every_comment_of_the_queue_ends_with_its_marker() {
    for reason in [
        Removal::Closed,
        Removal::Draft,
        Removal::EarlierHeadLanded {
            commit: CommitId::from("d".repeat(40)),
        },
    ] {
        let text = comment(reason, None);
        assert!(text.ends_with(&format!("\n\n{MARKER}")), "{text}");
    }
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
             is fixed.\n\n{MARKER}"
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
        format!(
            "The merge queue removed the `merge` label: it shares no history with `main`, so \
             a squash cannot replay it. Add the `merge` label again to queue it once that is \
             fixed.\n\n{MARKER}"
        )
    );
}

#[test]
fn the_space_hears_the_text_of_a_comment_the_queue_wrote() {
    let body = comment(Removal::Draft, None);

    assert!(carries_marker(&body));
    assert_eq!(
        notice("Owner", &body, "owner").as_deref(),
        Some(
            "The merge queue removed the `merge` label: it is a draft. Add the `merge` label again to queue it once that is fixed."
        )
    );
}

#[test]
fn a_marked_comment_by_anyone_else_is_no_notice() {
    let body = comment(Removal::Draft, None);

    assert_eq!(notice("someone", &body, "owner"), None);
    assert_eq!(notice("owner", "The merge queue removed it", "owner"), None);
    assert_eq!(
        notice("owner", &format!("{MARKER}\nand more"), "owner"),
        None
    );
}
