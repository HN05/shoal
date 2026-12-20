use shoal_refs::CommitId;

use super::*;
use crate::unmerges::tests::record;

fn decided(state: UnmergeState, record: &UnmergeRecord, event: Event<'_>) -> Decision {
    decide(state, record, &event).unwrap()
}

fn cancelled(later: bool) -> UnmergeRecord {
    UnmergeRecord {
        cancelled: true,
        ..record(later)
    }
}

fn commit(id: &str) -> CommitId {
    id.into()
}

#[test]
fn the_first_step_replays_only_where_later_commits_follow_the_merge() {
    let latest = decided(UnmergeState::Starting, &record(false), Event::Take);
    assert_eq!(latest.next, Next::Move(UnmergeState::Moving));
    let later = decided(UnmergeState::Starting, &record(true), Event::Take);
    assert_eq!(later.next, Next::Move(UnmergeState::Replaying));
}

#[test]
fn the_latest_merge_moves_main_to_the_commit_before_it() {
    assert_eq!(record(false).target, Some(commit("bbbb")));
    assert_eq!(record(true).target, None);
}

#[test]
fn a_replay_records_its_target_before_main_moves() {
    let took = Took::Replayed {
        target: commit("eeee"),
        replayed: 2,
    };
    let decision = decided(UnmergeState::Replaying, &record(true), Event::Took(&took));
    assert_eq!(decision.next, Next::Move(UnmergeState::Moving));
    let replayed = decision.record.unwrap();
    assert_eq!(
        (replayed.target, replayed.replayed),
        (Some(commit("eeee")), 2)
    );
}

#[test]
fn a_cancel_before_main_moves_ends_the_unmerge_at_its_next_step() {
    for state in [UnmergeState::Starting, UnmergeState::Replaying] {
        let decision = decided(state, &record(true), Event::Cancel);
        assert_eq!(decision.next, Next::Stay);
        let recorded = decision.record.unwrap();
        assert!(recorded.cancelled);
        let taken = decided(state, &recorded, Event::Take);
        assert_eq!(taken.next, Next::End(Ending::Cancelled));
    }
    let took = Took::Replayed {
        target: commit("eeee"),
        replayed: 1,
    };
    let replayed = decided(
        UnmergeState::Replaying,
        &cancelled(true),
        Event::Took(&took),
    );
    assert_eq!(replayed.next, Next::End(Ending::Cancelled));
}

#[test]
fn a_cancel_once_main_may_have_moved_lets_the_unmerge_finish() {
    for state in [UnmergeState::Moving, UnmergeState::Finishing] {
        let decision = decided(state, &record(false), Event::Cancel);
        assert_eq!(decision, Decision::stay());
    }
    let moved = decided(
        UnmergeState::Moving,
        &cancelled(false),
        Event::Took(&Took::Moved),
    );
    assert_eq!(moved.next, Next::Move(UnmergeState::Finishing));
}

#[test]
fn a_failed_last_step_says_main_no_longer_holds_the_merge() {
    let took = Took::Failed {
        message: "the branch is locked".to_owned(),
    };
    let Next::End(Ending::Failed { message }) =
        decided(UnmergeState::Finishing, &record(false), Event::Took(&took)).next
    else {
        panic!("a failed last step ends the unmerge");
    };
    assert!(
        message.contains("main no longer holds the merge of topic"),
        "{message}"
    );
    let moving = decided(UnmergeState::Moving, &record(false), Event::Took(&took));
    let failed = Ending::Failed {
        message: "the branch is locked".to_owned(),
    };
    assert_eq!(moving.next, Next::End(failed));
}

#[test]
fn a_lost_move_goes_on_from_where_main_stands() {
    let unmerge = record(false);
    let at = |default: &str| {
        let default = commit(default);
        let event = Event::Lost {
            default: Some(&default),
        };
        decided(UnmergeState::Moving, &unmerge, event).next
    };
    assert_eq!(at("bbbb"), Next::Stay);
    assert_eq!(at("cccc"), Next::Stay);
    assert!(
        matches!(at("ffff"), Next::End(Ending::Failed { .. })),
        "a main that moved elsewhere is left as it is"
    );
    let gone = decided(
        UnmergeState::Moving,
        &unmerge,
        Event::Lost { default: None },
    );
    assert!(matches!(gone.next, Next::End(Ending::Failed { .. })));
}

#[test]
fn a_lost_replay_ends_cancelled_once_a_cancel_came_and_repeats_otherwise() {
    let tip = commit("dddd");
    let lost = Event::Lost {
        default: Some(&tip),
    };
    let repeated = decided(UnmergeState::Replaying, &record(true), lost);
    assert_eq!(repeated, Decision::stay());
    let cancelled = decided(UnmergeState::Replaying, &cancelled(true), lost);
    assert_eq!(cancelled.next, Next::End(Ending::Cancelled));
}

#[test]
fn a_restart_resumes_the_unmerge_without_its_worker() {
    let tip = commit("cccc");
    let restarted = Event::Restarted {
        default: Some(&tip),
    };
    let decision = decided(UnmergeState::Moving, &record(false), restarted);
    assert_eq!(decision.next, Next::Stay);
    let resumed = decision.record.unwrap();
    assert!(resumed.resumed);
    assert_eq!(resumed.worker, None);
}

#[test]
fn the_finished_unmerge_reports_the_target_and_the_tip_it_replaced() {
    let finished = UnmergeRecord {
        target: Some(commit("eeee")),
        replayed: 2,
        ..record(true)
    };
    let unmerged = unmerged("work-1".into(), &finished).unwrap();
    assert_eq!(
        (unmerged.previous_commit, unmerged.commit, unmerged.replayed),
        (commit("dddd"), commit("eeee"), 2)
    );
}
