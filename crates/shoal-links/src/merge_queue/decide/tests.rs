use std::collections::BTreeMap;

use shoal_forge_types::items::action::MergeMethod;
use shoal_git::candidate::Unreplayable;
use shoal_protocol::time::UnixTime;
use shoal_refs::{BranchName, CommitId};

use super::*;
use crate::merge_queue::snapshot::{Candidate, QueueLabel, QueueRun, UnreadPr};

const CHECK: &str = "ci / test (push)";

fn commit(name: &str) -> CommitId {
    CommitId::from(format!("{name:0>40}"))
}

fn main() -> BranchName {
    BranchName::from("main")
}

type Change = fn(&mut QueuePr);

fn settings() -> Settings {
    Settings {
        batch_size: 5,
        method: MergeMethod::Squash,
        checks: vec![CHECK.to_owned()],
    }
}

fn pr(number: u64) -> QueuePr {
    QueuePr {
        number,
        state: PrState::Open,
        head: commit(&format!("h{number}")),
        base: main(),
        draft: false,
        label: Some(QueueLabel {
            added_at: UnixTime::from_seconds(1_800_000_000 + number as i64),
            head: Some(commit(&format!("h{number}"))),
        }),
        checks: OwnChecks::Passed,
        message: format!("PR {number} (#{number})"),
        gates_hold: true,
    }
}

fn snapshot(prs: Vec<QueuePr>) -> Snapshot {
    Snapshot {
        default_branch: main(),
        default_head: commit("base"),
        prs,
        unread: Vec::new(),
        queue_branch: None,
        record: None,
        record_landed: false,
        unfinished_runs: Vec::new(),
        newest_run: None,
        candidates: Vec::new(),
    }
}

fn inputs(base: &CommitId, numbers: &[u64]) -> CandidateInputs {
    CandidateInputs {
        base: base.clone(),
        method: MergeMethod::Squash,
        prs: (numbers.iter())
            .map(|&number| PrHead {
                number,
                head: commit(&format!("h{number}")),
                message: format!("PR {number} (#{number})"),
            })
            .collect(),
    }
}

fn tip_of(base: &CommitId, numbers: &[u64]) -> CommitId {
    let names: Vec<_> = numbers.iter().map(u64::to_string).collect();
    commit(&format!("{}c{}", &base.as_str()[36..], names.join("")))
}

fn lasts(base: &CommitId, numbers: &[u64]) -> Vec<CommitId> {
    (1..=numbers.len())
        .map(|count| tip_of(base, &numbers[..count]))
        .collect()
}

fn check(state: Option<CandidateCheck>) -> BTreeMap<String, CandidateCheck> {
    state
        .map(|state| (CHECK.to_owned(), state))
        .into_iter()
        .collect()
}

impl Snapshot {
    fn built(mut self, numbers: &[u64], state: Option<CandidateCheck>) -> Self {
        let base = self.default_head.clone();
        self.candidates.push(Candidate {
            inputs: inputs(&base, numbers),
            replay: Replay::Built {
                tip: tip_of(&base, numbers),
                lasts: lasts(&base, numbers),
                checks: check(state),
            },
        });
        self
    }

    fn conflicting(self, numbers: &[u64], at: u64) -> Self {
        self.replayed(numbers, Replay::Conflicts { number: at })
    }

    fn replayed(mut self, numbers: &[u64], replay: Replay) -> Self {
        let base = self.default_head.clone();
        self.candidates.push(Candidate {
            inputs: inputs(&base, numbers),
            replay,
        });
        self
    }

    /// A queue branch at the candidate of `numbers`, with a true record.
    fn in_flight(mut self, numbers: &[u64]) -> Self {
        let base = self.default_head.clone();
        self.queue_branch = Some(tip_of(&base, numbers));
        self.record = Some(batch(&base, numbers).record);
        self
    }

    fn landed(mut self) -> Self {
        self.record_landed = true;
        self.default_head = self.record.as_ref().unwrap().tip.clone();
        self
    }

    /// The round could not read PR `number`, which the list of queued PRs
    /// names or not as `queued` says.
    fn unread_pr(mut self, number: u64, queued: bool) -> Self {
        self.prs.retain(|pr| pr.number != number);
        self.unread.push(UnreadPr { number, queued });
        self
    }

    fn with_pr(mut self, number: u64, change: impl FnOnce(&mut QueuePr)) -> Self {
        let pr = self.prs.iter_mut().find(|pr| pr.number == number).unwrap();
        change(pr);
        self
    }
}

fn batch(base: &CommitId, numbers: &[u64]) -> Batch {
    Batch {
        record: record(
            inputs(base, numbers),
            &tip_of(base, numbers),
            &lasts(base, numbers),
            None,
        ),
    }
}

#[test]
fn an_empty_queue_waits() {
    assert_eq!(decide(&snapshot(vec![]), &settings()), Step::Wait);
}

#[test]
fn a_new_batch_asks_for_the_candidate_of_the_first_admitted_prs() {
    let state = snapshot(vec![pr(2), pr(1), pr(3)]);
    let settings = Settings {
        batch_size: 2,
        ..settings()
    };
    assert_eq!(
        decide(&state, &settings),
        Step::Build(inputs(&commit("base"), &[1, 2]))
    );
}

#[test]
fn a_built_candidate_starts_the_batch() {
    let state = snapshot(vec![pr(1), pr(2)]).built(&[1, 2], None);
    assert_eq!(
        decide(&state, &settings()),
        Step::Start(batch(&commit("base"), &[1, 2]))
    );
}

#[test]
fn queue_order_follows_the_label_then_the_number() {
    let same_time = |pr: &mut QueuePr| {
        pr.label.as_mut().unwrap().added_at = UnixTime::from_seconds(1_800_000_000);
    };
    let state = snapshot(vec![pr(3), pr(1), pr(2)])
        .with_pr(3, |pr| {
            pr.label.as_mut().unwrap().added_at = UnixTime::from_seconds(1)
        })
        .with_pr(1, same_time)
        .with_pr(2, same_time);
    assert_eq!(
        decide(&state, &settings()),
        Step::Build(inputs(&commit("base"), &[3, 1, 2]))
    );
}

#[test]
fn later_prs_pass_one_whose_checks_are_pending_or_whose_gates_fail() {
    let state = snapshot(vec![pr(1), pr(2), pr(3)])
        .with_pr(1, |pr| pr.checks = OwnChecks::Pending)
        .with_pr(2, |pr| pr.gates_hold = false);
    assert_eq!(
        decide(&state, &settings()),
        Step::Build(inputs(&commit("base"), &[3]))
    );
    let waiting = snapshot(vec![pr(1)]).with_pr(1, |pr| pr.checks = OwnChecks::Pending);
    assert_eq!(decide(&waiting, &settings()), Step::Wait);
}

#[test]
fn a_label_that_does_not_count_is_not_queued() {
    let state = snapshot(vec![pr(1)]).with_pr(1, |pr| pr.label = None);
    assert_eq!(decide(&state, &settings()), Step::Wait);
}

#[test]
fn each_removal_reason_removes_the_label() {
    let cases: [(Change, Removal); 6] = [
        (|pr| pr.state = PrState::Closed, Removal::Closed),
        (|pr| pr.head = commit("moved"), Removal::HeadMoved),
        (
            |pr| pr.label.as_mut().unwrap().head = None,
            Removal::HeadMoved,
        ),
        (|pr| pr.checks = OwnChecks::Failed, Removal::OwnChecksFailed),
        (|pr| pr.draft = true, Removal::Draft),
        (
            |pr| pr.base = BranchName::from("release"),
            Removal::OtherBase,
        ),
    ];
    for (change, reason) in cases {
        let state = snapshot(vec![pr(1), pr(2)]).with_pr(2, change);
        assert_eq!(
            decide(&state, &settings()),
            Step::RemoveLabel { number: 2, reason }
        );
    }
}

#[test]
fn a_pr_merged_outside_the_queue_loses_its_label_silently() {
    let state = snapshot(vec![pr(1)]).with_pr(1, |pr| pr.state = PrState::Merged);
    assert_eq!(decide(&state, &settings()), Step::Unlabel { number: 1 });
}

#[test]
fn a_pr_whose_replay_conflicts_leaves_the_queue() {
    let state = snapshot(vec![pr(1), pr(2)]).conflicting(&[1, 2], 2);
    assert_eq!(
        decide(&state, &settings()),
        Step::RemoveLabel {
            number: 2,
            reason: Removal::Conflicts
        }
    );
}

#[test]
fn a_pr_that_changes_a_sensitive_file_the_prs_before_it_changed_leaves_the_queue() {
    let files = vec!["version.rs".to_owned()];
    let changed = Replay::ChangedOnBothSides {
        number: 2,
        files: files.clone(),
        ahead: vec![1],
    };
    let state = snapshot(vec![pr(1), pr(2)]).replayed(&[1, 2], changed);
    assert_eq!(
        decide(&state, &settings()),
        Step::RemoveLabel {
            number: 2,
            reason: Removal::ChangedOnBothSides {
                files,
                ahead: vec![1]
            }
        }
    );
}

#[test]
fn a_pr_the_method_cannot_replay_leaves_the_queue() {
    let unrelated = Replay::Unreplayable {
        number: 2,
        cause: Unreplayable::Unrelated,
    };
    let state = snapshot(vec![pr(1), pr(2)]).replayed(&[1, 2], unrelated);
    assert_eq!(
        decide(&state, &settings()),
        Step::RemoveLabel {
            number: 2,
            reason: Removal::Unreplayable {
                cause: Unreplayable::Unrelated
            }
        }
    );
}

#[test]
fn a_failed_candidate_is_never_pushed_again_and_its_front_half_is() {
    let state = snapshot(vec![pr(1), pr(2), pr(3)]).built(&[1, 2, 3], Some(CandidateCheck::Failed));
    assert_eq!(
        decide(&state, &settings()),
        Step::Build(inputs(&commit("base"), &[1, 2]))
    );
    let state = state.built(&[1, 2], None);
    assert_eq!(
        decide(&state, &settings()),
        Step::Start(batch(&commit("base"), &[1, 2]))
    );
}

#[test]
fn a_pr_whose_own_candidate_failed_leaves_the_queue() {
    let state = snapshot(vec![pr(1), pr(2)])
        .built(&[1, 2], Some(CandidateCheck::Failed))
        .built(&[1], Some(CandidateCheck::Failed));
    assert_eq!(
        decide(&state, &settings()),
        Step::RemoveLabel {
            number: 1,
            reason: Removal::CandidateFailed {
                candidate: tip_of(&commit("base"), &[1])
            }
        }
    );
}

#[test]
fn a_pr_labelled_again_is_queued_only_once_its_candidate_s_check_reruns() {
    let relabelled = |check| snapshot(vec![pr(1)]).built(&[1], Some(check));
    assert_eq!(
        decide(&relabelled(CandidateCheck::Failed), &settings()),
        Step::RemoveLabel {
            number: 1,
            reason: Removal::CandidateFailed {
                candidate: tip_of(&commit("base"), &[1])
            }
        }
    );
    for rerun in [CandidateCheck::Pending, CandidateCheck::Passed] {
        assert_eq!(
            decide(&relabelled(rerun), &settings()),
            Step::Start(batch(&commit("base"), &[1])),
            "{rerun:?}"
        );
    }
}

#[test]
fn a_record_is_trusted_only_once_its_rebuilt_candidate_matches_it() {
    let state = snapshot(vec![pr(1), pr(2)]).in_flight(&[1, 2]);
    assert_eq!(
        decide(&state, &settings()),
        Step::Build(inputs(&commit("base"), &[1, 2]))
    );
    let mut forged = state.built(&[1, 2], Some(CandidateCheck::Passed));
    forged.record.as_mut().unwrap().tip = commit("forged");
    forged.queue_branch = Some(commit("forged"));
    assert_eq!(
        decide(&forged, &settings()),
        Step::Replace(batch(&commit("base"), &[1, 2]))
    );
}

#[test]
fn a_record_that_claims_other_replayed_commits_is_stale() {
    let mut state = snapshot(vec![pr(1), pr(2)])
        .in_flight(&[1, 2])
        .built(&[1, 2], Some(CandidateCheck::Passed));
    state.record.as_mut().unwrap().prs[0].last = commit("elsewhere");
    assert_eq!(decide(&state, &settings()), Step::DeleteQueueBranch);

    state.record = None;
    state.queue_branch = None;
    assert_eq!(
        decide(&state, &settings()),
        Step::Start(batch(&commit("base"), &[1, 2]))
    );
}

#[test]
fn a_queue_branch_moved_away_from_its_record_is_stale() {
    let mut state = snapshot(vec![pr(1)])
        .in_flight(&[1])
        .built(&[1], Some(CandidateCheck::Passed));
    state.queue_branch = Some(commit("moved"));
    assert_eq!(
        decide(&state, &settings()),
        Step::Replace(batch(&commit("base"), &[1]))
    );
}

#[test]
fn a_record_that_replays_no_pr_is_stale() {
    let mut state = snapshot(vec![]);
    state.queue_branch = Some(commit("base"));
    state.record = Some(batch(&commit("base"), &[]).record);
    state.record.as_mut().unwrap().tip = commit("base");
    state.candidates.push(Candidate {
        inputs: inputs(&commit("base"), &[]),
        replay: Replay::Built {
            tip: commit("base"),
            lasts: Vec::new(),
            checks: check(Some(CandidateCheck::Failed)),
        },
    });
    assert_eq!(decide(&state, &settings()), Step::DeleteQueueBranch);
}

#[test]
fn a_queue_branch_without_a_record_or_a_queue_is_deleted() {
    let mut state = snapshot(vec![]).in_flight(&[1]);
    state.record = None;
    assert_eq!(decide(&state, &settings()), Step::DeleteQueueBranch);
}

#[test]
fn a_current_batch_waits_for_its_checks_and_lands_once_they_pass() {
    let pending = snapshot(vec![pr(1), pr(2)])
        .in_flight(&[1, 2])
        .built(&[1, 2], Some(CandidateCheck::Pending));
    assert_eq!(decide(&pending, &settings()), Step::Wait);
    let passed = snapshot(vec![pr(1), pr(2)])
        .in_flight(&[1, 2])
        .built(&[1, 2], Some(CandidateCheck::Passed));
    assert_eq!(
        decide(&passed, &settings()),
        Step::Land {
            base: commit("base"),
            tip: tip_of(&commit("base"), &[1, 2])
        }
    );
}

#[test]
fn a_candidate_passes_only_once_every_gating_check_succeeded() {
    let settings = Settings {
        checks: vec![CHECK.to_owned(), "ci / lint".to_owned()],
        ..settings()
    };
    let state = snapshot(vec![pr(1)])
        .in_flight(&[1])
        .built(&[1], Some(CandidateCheck::Passed));
    assert_eq!(decide(&state, &settings), Step::Wait);
}

#[test]
fn a_pr_admitted_later_leaves_the_running_batch_current() {
    let state = snapshot(vec![pr(1), pr(2), pr(3)])
        .in_flight(&[2, 3])
        .built(&[2, 3], Some(CandidateCheck::Pending));
    assert_eq!(decide(&state, &settings()), Step::Wait);
}

#[test]
fn a_moved_default_branch_or_a_lost_label_makes_the_tip_stale() {
    let mut moved = snapshot(vec![pr(1), pr(2)])
        .in_flight(&[1, 2])
        .built(&[1, 2], Some(CandidateCheck::Pending));
    moved.default_head = commit("pushed");
    assert_eq!(
        decide(&moved, &settings()),
        Step::Build(inputs(&commit("pushed"), &[1, 2]))
    );
    let unlabelled = snapshot(vec![pr(1), pr(2)])
        .in_flight(&[1, 2])
        .built(&[1, 2], Some(CandidateCheck::Pending))
        .with_pr(2, |pr| pr.label = None)
        .built(&[1], None);
    assert_eq!(
        decide(&unlabelled, &settings()),
        Step::Replace(batch(&commit("base"), &[1]))
    );
}

#[test]
fn a_failed_batch_halves_its_recorded_prs() {
    let state = snapshot(vec![pr(1), pr(2), pr(3)])
        .in_flight(&[1, 2, 3])
        .built(&[1, 2, 3], Some(CandidateCheck::Failed))
        .built(&[1, 2], None);
    assert_eq!(
        decide(&state, &settings()),
        Step::Replace(batch(&commit("base"), &[1, 2]))
    );
}

#[test]
fn a_failed_batch_of_one_removes_its_pr() {
    let state = snapshot(vec![pr(1)])
        .in_flight(&[1])
        .built(&[1], Some(CandidateCheck::Failed));
    assert_eq!(
        decide(&state, &settings()),
        Step::RemoveLabel {
            number: 1,
            reason: Removal::CandidateFailed {
                candidate: tip_of(&commit("base"), &[1])
            }
        }
    );
}

#[test]
fn a_landing_finishes_from_the_record_whatever_the_queue_branch_holds() {
    let mut state = snapshot(vec![pr(1)])
        .in_flight(&[1])
        .built(&[1], Some(CandidateCheck::Passed))
        .landed();
    state.queue_branch = None;
    assert_eq!(
        decide(&state, &settings()),
        Step::MarkMerged {
            number: 1,
            commit: tip_of(&commit("base"), &[1])
        }
    );
}

#[test]
fn a_landed_tip_marks_its_prs_merged_removes_their_labels_and_then_goes() {
    let base = commit("base");
    let mut state = snapshot(vec![pr(1), pr(2)])
        .in_flight(&[1, 2])
        .built(&[1, 2], Some(CandidateCheck::Passed))
        .landed();
    let last = lasts(&base, &[1, 2]);
    assert_eq!(
        decide(&state, &settings()),
        Step::MarkMerged {
            number: 1,
            commit: last[0].clone()
        }
    );
    state = state.with_pr(1, |pr| pr.state = PrState::Merged);
    assert_eq!(decide(&state, &settings()), Step::Unlabel { number: 1 });
    state = (state.with_pr(1, |pr| pr.label = None))
        .with_pr(2, |pr| (pr.state, pr.label) = (PrState::Merged, None));
    assert_eq!(decide(&state, &settings()), Step::DeleteQueueBranch);
}

#[test]
fn a_head_that_moved_after_the_land_is_unlabelled_without_a_merge() {
    let state = snapshot(vec![pr(1)])
        .in_flight(&[1])
        .built(&[1], Some(CandidateCheck::Passed))
        .landed()
        .with_pr(1, |pr| pr.head = commit("later"));
    assert_eq!(
        decide(&state, &settings()),
        Step::RemoveLabel {
            number: 1,
            reason: Removal::EarlierHeadLanded {
                commit: tip_of(&commit("base"), &[1])
            }
        }
    );
}

#[test]
fn an_unavailable_replay_waits_and_never_starts_a_batch() {
    let mut state = snapshot(vec![pr(1)]);
    state.candidates.push(Candidate {
        inputs: inputs(&commit("base"), &[1]),
        replay: Replay::Unavailable,
    });
    assert_eq!(decide(&state, &settings()), Step::Wait);
}

#[test]
fn an_edited_pr_keeps_its_batch_and_its_landing() {
    let renamed = |pr: &mut QueuePr| pr.message = "Renamed (#1)".to_owned();
    let running = snapshot(vec![pr(1)])
        .in_flight(&[1])
        .built(&[1], Some(CandidateCheck::Pending))
        .with_pr(1, renamed);
    assert_eq!(decide(&running, &settings()), Step::Wait);
    let landed = snapshot(vec![pr(1)])
        .in_flight(&[1])
        .landed()
        .with_pr(1, renamed);
    let base = commit("base");
    let landed = Snapshot {
        candidates: vec![Candidate {
            inputs: inputs(&base, &[1]),
            replay: Replay::Built {
                tip: tip_of(&base, &[1]),
                lasts: lasts(&base, &[1]),
                checks: check(Some(CandidateCheck::Passed)),
            },
        }],
        ..landed
    };
    assert_eq!(
        decide(&landed, &settings()),
        Step::MarkMerged {
            number: 1,
            commit: tip_of(&base, &[1]),
        }
    );
}

#[test]
fn a_pr_the_round_could_not_read_keeps_its_label_and_the_queue_goes_on_without_it() {
    let changed = |pr: &mut QueuePr| pr.label.as_mut().unwrap().head = None;
    let state = snapshot(vec![pr(1), pr(2)])
        .unread_pr(1, true)
        .built(&[2], None);
    assert_eq!(
        decide(&state, &settings()),
        Step::Start(batch(&commit("base"), &[2]))
    );
    let removable = snapshot(vec![pr(1), pr(2)])
        .unread_pr(2, true)
        .with_pr(1, changed);
    assert_eq!(
        decide(&removable, &settings()),
        Step::RemoveLabel {
            number: 1,
            reason: Removal::HeadMoved
        }
    );
}

#[test]
fn a_batch_that_holds_a_queued_pr_the_round_could_not_read_waits_whatever_its_checks() {
    for state in [CandidateCheck::Passed, CandidateCheck::Failed] {
        let held = snapshot(vec![pr(1), pr(2)])
            .in_flight(&[1, 2])
            .built(&[1, 2], Some(state))
            .unread_pr(1, true);
        assert_eq!(decide(&held, &settings()), Step::Wait, "{state:?}");
    }
}

#[test]
fn a_batch_whose_unread_pr_left_the_queued_list_or_that_is_stale_anyway_is_replaced() {
    let unlisted = snapshot(vec![pr(1), pr(2)])
        .in_flight(&[1, 2])
        .built(&[1, 2], Some(CandidateCheck::Passed))
        .unread_pr(1, false)
        .built(&[2], None);
    assert_eq!(
        decide(&unlisted, &settings()),
        Step::Replace(batch(&commit("base"), &[2]))
    );
    let mut moved = snapshot(vec![pr(1), pr(2)])
        .in_flight(&[1, 2])
        .built(&[1, 2], Some(CandidateCheck::Passed))
        .unread_pr(1, true);
    moved.default_head = commit("pushed");
    assert_eq!(
        decide(&moved, &settings()),
        Step::Build(inputs(&commit("pushed"), &[2]))
    );
}

#[test]
fn a_landed_record_that_names_an_unread_pr_waits_while_its_replay_lacks_a_commit() {
    let unavailable = snapshot(vec![pr(1), pr(2)])
        .in_flight(&[1, 2])
        .replayed(&[1, 2], Replay::Unavailable)
        .landed();
    assert!(matches!(decide(&unavailable, &settings()), Step::Build(_)));
    let unread = unavailable.unread_pr(1, false);
    assert_eq!(decide(&unread, &settings()), Step::Wait);

    let contradicted = snapshot(vec![pr(1), pr(2)])
        .in_flight(&[1, 2])
        .replayed(&[1, 2], Replay::Conflicts { number: 2 })
        .landed()
        .unread_pr(1, false);
    assert_ne!(decide(&contradicted, &settings()), Step::Wait);
}

#[test]
fn a_landing_finishes_the_prs_it_reads_and_keeps_its_record_for_the_rest() {
    let base = commit("base");
    let mut state = snapshot(vec![pr(1), pr(2)])
        .in_flight(&[1, 2])
        .built(&[1, 2], Some(CandidateCheck::Passed))
        .landed()
        .unread_pr(1, true);
    assert_eq!(
        decide(&state, &settings()),
        Step::MarkMerged {
            number: 2,
            commit: lasts(&base, &[1, 2])[1].clone()
        }
    );
    state = state.with_pr(2, |pr| (pr.state, pr.label) = (PrState::Merged, None));
    assert_eq!(decide(&state, &settings()), Step::Wait);
}

fn run(number: u64, commit: CommitId) -> QueueRun {
    QueueRun {
        number: RunNumber::new(number),
        commit,
        landed: false,
    }
}

fn cancels(numbers: &[u64]) -> Step {
    Step::CancelRuns(numbers.iter().copied().map(RunNumber::new).collect())
}

fn cancelled(run: u64) -> Option<CandidateCheck> {
    Some(CandidateCheck::Cancelled {
        run: Some(RunNumber::new(run)),
    })
}

#[test]
fn a_deleted_queue_branch_leaves_its_candidates_unfinished_runs_to_cancel() {
    let base = commit("base");
    let mut state = snapshot(vec![]).in_flight(&[1]).built(&[1], None);
    state.unfinished_runs = vec![run(7, tip_of(&base, &[1])), run(8, tip_of(&base, &[1]))];
    assert_eq!(decide(&state, &settings()), Step::DeleteQueueBranch);
    (state.queue_branch, state.record) = (None, None);
    assert_eq!(decide(&state, &settings()), cancels(&[7, 8]));
    state.unfinished_runs.clear();
    assert_eq!(decide(&state, &settings()), Step::Wait);
}

#[test]
fn a_replaced_candidates_runs_are_cancelled_while_the_batchs_own_go_on() {
    let base = commit("base");
    let mut state = snapshot(vec![pr(1)])
        .in_flight(&[1])
        .built(&[1], Some(CandidateCheck::Pending));
    state.unfinished_runs = vec![run(7, tip_of(&base, &[1, 2])), run(8, tip_of(&base, &[1]))];
    assert_eq!(decide(&state, &settings()), cancels(&[7]));
}

#[test]
fn a_batch_that_waits_for_an_unread_pr_keeps_its_runs_while_a_replaced_ones_are_cancelled() {
    let base = commit("base");
    let mut state = snapshot(vec![pr(1), pr(2)])
        .in_flight(&[1, 2])
        .built(&[1, 2], cancelled(8))
        .unread_pr(1, true);
    state.unfinished_runs = vec![run(7, tip_of(&base, &[1])), run(8, tip_of(&base, &[1, 2]))];
    assert_eq!(decide(&state, &settings()), cancels(&[7]));
}

#[test]
fn a_landed_candidates_runs_go_on() {
    let mut state = snapshot(vec![]);
    let landed = QueueRun {
        landed: true,
        ..run(7, commit("base"))
    };
    state.unfinished_runs = vec![landed];
    assert_eq!(decide(&state, &settings()), Step::Wait);
}

#[test]
fn the_queue_cancels_runs_only_once_it_has_nothing_else_to_do() {
    let mut state = snapshot(vec![pr(1)]).built(&[1], None);
    state.unfinished_runs = vec![run(7, commit("gone"))];
    assert_eq!(
        decide(&state, &settings()),
        Step::Start(batch(&commit("base"), &[1]))
    );
}

#[test]
fn a_candidate_whose_run_was_cancelled_is_pushed_again_after_that_run() {
    let mut state = snapshot(vec![pr(1)]).built(&[1], cancelled(7));
    state.newest_run = Some(RunNumber::new(9));
    let mut again = batch(&commit("base"), &[1]);
    again.record.after = Some(RunNumber::new(9));
    assert_eq!(decide(&state, &settings()), Step::Start(again));
}

#[test]
fn a_candidate_that_failed_before_its_run_was_cancelled_is_not_pushed_again() {
    let settings = Settings {
        checks: vec![CHECK.to_owned(), "ci / lint".to_owned()],
        ..settings()
    };
    let mut state = snapshot(vec![pr(1)]).built(&[1], cancelled(7));
    let Replay::Built { checks, .. } = &mut state.candidates[0].replay else {
        panic!("the candidate is built");
    };
    checks.insert("ci / lint".to_owned(), CandidateCheck::Failed);
    assert!(matches!(
        decide(&state, &settings),
        Step::RemoveLabel { number: 1, .. }
    ));
}

#[test]
fn a_cancelled_check_fails_a_batch_only_when_its_run_started_after_the_push() {
    let mut state = snapshot(vec![pr(1)])
        .in_flight(&[1])
        .built(&[1], cancelled(7));
    state.record.as_mut().unwrap().after = Some(RunNumber::new(7));
    assert_eq!(decide(&state, &settings()), Step::Wait);

    let failed = Step::RemoveLabel {
        number: 1,
        reason: Removal::CandidateFailed {
            candidate: tip_of(&commit("base"), &[1]),
        },
    };
    for after in [None, Some(RunNumber::new(6))] {
        state.record.as_mut().unwrap().after = after;
        assert_eq!(decide(&state, &settings()), failed);
    }
    let unlinked = snapshot(vec![pr(1)])
        .in_flight(&[1])
        .built(&[1], Some(CandidateCheck::Cancelled { run: None }));
    assert_eq!(decide(&unlinked, &settings()), failed);
}

#[test]
fn a_candidate_whose_record_was_lost_is_deleted_and_then_pushed_anew() {
    for state in [Some(CandidateCheck::Pending), cancelled(7)] {
        let mut state = snapshot(vec![pr(1)]).in_flight(&[1]).built(&[1], state);
        state.newest_run = Some(RunNumber::new(7));
        state.record = None;
        assert_eq!(decide(&state, &settings()), Step::DeleteQueueBranch);

        state.queue_branch = None;
        let mut again = batch(&commit("base"), &[1]);
        again.record.after = Some(RunNumber::new(7));
        assert_eq!(decide(&state, &settings()), Step::Start(again));
    }
}
