use shoal_protocol::approvals::{ApprovalRequest, DecisionStatus, Specification, Target};

use super::*;
use crate::approved_push::tests::approved;
use crate::proposals::proposal;
use ApprovedPushState::{Deciding, Pushing};

fn reported(
    state: ApprovedPushState,
    record: &ApprovedPushRecord,
    event: ApprovedPushEvent,
) -> Result<Decision> {
    decide(state, record, &Event::Worker(&event))
}

fn failed() -> ApprovedPushEvent {
    ApprovedPushEvent::Failed {
        failure: Failure::PushFailed {
            message: "it broke".to_owned(),
        },
    }
}

fn cancelled_push() -> ApprovedPushRecord {
    let cancelled = decide(Pushing, &approved(), &Event::Cancel).unwrap();
    assert!(cancelled.interrupt, "{cancelled:?}");
    (cancelled.record).expect("a cancel during the push is recorded")
}

fn decided() -> Decided {
    let push = Specification::Push(approved().push);
    let request = ApprovalRequest {
        status: DecisionStatus::Approved,
        ..proposal(
            &approved().workspace,
            Target::Push,
            "refs/heads/topic",
            push,
        )
    };
    Decided {
        request,
        message: "Shoal pushed it".to_owned(),
    }
}

#[test]
fn a_worker_that_begins_takes_the_step_of_the_recorded_state() {
    for state in [Pushing, Deciding] {
        let begun = reported(state, &approved(), ApprovedPushEvent::Begun).unwrap();
        assert!(matches!(begun.next, Next::Stay), "{begun:?}");
        assert!(begun.record.is_none() && !begun.interrupt);
    }
    let pushes = step(Pushing, &approved());
    assert!(
        matches!(&pushes, Step::Worker(ApprovedPushAction::Push { push, .. }) if *push == approved().push),
        "{pushes:?}"
    );
    assert!(matches!(step(Deciding, &approved()), Step::Decide));
}

#[test]
fn a_push_on_the_remote_moves_to_deciding_even_once_cancelled() {
    for record in [approved(), cancelled_push()] {
        let pushed = reported(Pushing, &record, ApprovedPushEvent::Pushed).unwrap();
        assert!(matches!(pushed.next, Next::Move(Deciding)), "{pushed:?}");
    }
}

#[test]
fn a_failed_push_ends_with_the_worker_s_failure() {
    let ended = reported(Pushing, &approved(), failed()).unwrap();
    let Next::End(Ending::Failed(Failure::PushFailed { message })) = ended.next else {
        panic!("{ended:?}");
    };
    assert_eq!(message, "it broke");
}

#[test]
fn a_cancel_has_the_next_worker_only_check_the_remote() {
    let record = cancelled_push();
    let checks = step(Pushing, &record);
    assert!(
        matches!(checks, Step::Worker(ApprovedPushAction::Check { .. })),
        "{checks:?}"
    );
    let ended = reported(Pushing, &record, ApprovedPushEvent::Unpushed).unwrap();
    assert!(
        matches!(ended.next, Next::End(Ending::Cancelled)),
        "{ended:?}"
    );
}

#[test]
fn a_failed_check_after_a_cancel_leaves_the_remote_to_check() {
    let ended = reported(Pushing, &cancelled_push(), failed()).unwrap();
    let Next::End(Ending::Failed(failure)) = ended.next else {
        panic!("{ended:?}");
    };
    let message = failure.message().unwrap();
    assert!(message.contains("could not check"), "{message}");
}

#[test]
fn a_cancel_once_the_remote_has_the_push_changes_nothing() {
    let cancelled = decide(Deciding, &approved(), &Event::Cancel).unwrap();
    assert!(matches!(cancelled.next, Next::Stay), "{cancelled:?}");
    assert!(cancelled.record.is_none() && !cancelled.interrupt);
}

#[test]
fn a_lost_worker_or_a_restart_leaves_the_recorded_step_to_the_next_worker() {
    let assigned = ApprovedPushRecord {
        worker: Some("push-1/1".to_owned()),
        ..cancelled_push()
    };
    for state in [Pushing, Deciding] {
        let lost = decide(state, &assigned, &Event::Lost).unwrap();
        assert!(matches!(lost.next, Next::Stay) && lost.record.is_none());
        let restarted = decide(state, &assigned, &Event::Restarted).unwrap();
        assert!(matches!(restarted.next, Next::Stay), "{restarted:?}");
        let record = restarted.record.unwrap();
        assert_eq!((record.worker, record.cancelled), (None, true));
    }
}

#[test]
fn the_decision_ends_the_push_with_the_request_or_its_failure() {
    let decided = decided();
    let ended = decide(Deciding, &approved(), &Event::Decided(Ok(&decided))).unwrap();
    let Next::End(Ending::Decided(kept)) = ended.next else {
        panic!("{ended:?}");
    };
    assert_eq!(kept.request.status, DecisionStatus::Approved);
    let failure = Failure::Failed {
        message: "the PR did not open".to_owned(),
    };
    let ended = decide(Deciding, &approved(), &Event::Decided(Err(&failure))).unwrap();
    assert!(
        matches!(ended.next, Next::End(Ending::Failed(_))),
        "{ended:?}"
    );
}

#[test]
fn reports_out_of_their_step_are_refused() {
    let early = decide(Pushing, &approved(), &Event::Decided(Ok(&decided())));
    assert!(early.is_err(), "{early:?}");
    let unchecked = reported(Pushing, &approved(), ApprovedPushEvent::Unpushed);
    assert!(unchecked.is_err(), "{unchecked:?}");
    for event in [ApprovedPushEvent::Pushed, failed()] {
        let late = reported(Deciding, &approved(), event);
        assert!(late.is_err(), "{late:?}");
    }
}

#[test]
fn a_cancelled_push_fails_saying_its_request_waits_again() {
    let Ended::Failed(failure) = end(Ending::Cancelled) else {
        panic!("a cancelled push fails");
    };
    let message = failure.message().unwrap();
    assert!(message.contains("waits for a decision again"), "{message}");
}
