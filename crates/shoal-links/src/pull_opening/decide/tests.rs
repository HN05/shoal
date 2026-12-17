use shoal_protocol::links::OpenOutcome;

use super::*;
use crate::pull_opening::tests::{opened, opening};
use PullOpeningState::{Opening, Pushing};

fn reported(
    state: PullOpeningState,
    record: &PullOpeningRecord,
    event: PullOpeningEvent,
) -> Decision {
    decide(state, record, &Event::Worker(&event)).unwrap()
}

fn failure(step: PullOpeningStep) -> PullOpeningEvent {
    PullOpeningEvent::Failed {
        step,
        failure: Failure::PushFailed {
            message: "it broke".to_owned(),
        },
    }
}

fn cancelled_opening() -> PullOpeningRecord {
    let cancelled = decide(Pushing, &opening(), &Event::Cancel).unwrap();
    cancelled
        .record
        .expect("a cancel during the push is recorded")
}

#[test]
fn a_worker_that_begins_takes_the_step_of_the_recorded_state() {
    for state in [Pushing, Opening] {
        let begun = reported(state, &opening(), PullOpeningEvent::Begun);
        assert!(matches!(begun.next, Next::Stay), "{begun:?}");
        assert!(begun.record.is_none() && !begun.interrupt);
    }
}

#[test]
fn a_push_moves_to_the_opening_with_whether_it_was_held() {
    for held in [false, true] {
        let pushed = reported(Pushing, &opening(), PullOpeningEvent::Pushed { held });
        assert!(matches!(pushed.next, Next::Move(Opening)), "{pushed:?}");
        let record = pushed.record.unwrap();
        assert_eq!(record.push_held, held);
        let PullOpeningAction::Open { held: opens, .. } = action(Opening, &record) else {
            panic!("an opening that pushed opens its PR");
        };
        assert_eq!(opens, held);
    }
}

#[test]
fn an_opened_pr_ends_the_opening_with_its_outcome() {
    let ended = reported(
        Opening,
        &opening(),
        PullOpeningEvent::Opened { outcome: opened() },
    );
    let Next::End(Ending::Opened(OpenOutcome::Opened(opened))) = ended.next else {
        panic!("{ended:?}");
    };
    assert_eq!(opened.item.number, 9);
}

#[test]
fn a_failed_step_ends_the_opening_with_the_worker_s_failure() {
    for (state, step) in [
        (Pushing, PullOpeningStep::Push),
        (Opening, PullOpeningStep::Open),
    ] {
        let failed = reported(state, &opening(), failure(step));
        let Next::End(Ending::Failed(Failure::PushFailed { message })) = failed.next else {
            panic!("{failed:?}");
        };
        assert_eq!(message, "it broke");
    }
}

#[test]
fn a_report_of_another_step_is_refused() {
    let record = opening();
    for (state, event) in [
        (Pushing, PullOpeningEvent::Opened { outcome: opened() }),
        (Pushing, failure(PullOpeningStep::Open)),
        (Opening, PullOpeningEvent::Pushed { held: false }),
        (Opening, failure(PullOpeningStep::Push)),
    ] {
        let error = decide(state, &record, &Event::Worker(&event)).unwrap_err();
        assert!(error.to_string().contains("waits to"), "{error}");
    }
}

#[test]
fn a_cancel_during_the_push_interrupts_it_and_ends_with_the_next_report() {
    let cancelled = decide(Pushing, &opening(), &Event::Cancel).unwrap();
    assert!(cancelled.interrupt);
    assert!(matches!(cancelled.next, Next::Stay), "{cancelled:?}");
    let record = cancelled.record.unwrap();
    assert!(record.cancelled);
    for event in [
        PullOpeningEvent::Begun,
        PullOpeningEvent::Pushed { held: false },
        failure(PullOpeningStep::Push),
    ] {
        let ended = reported(Pushing, &record, event);
        assert!(
            matches!(ended.next, Next::End(Ending::Cancelled)),
            "{ended:?}"
        );
    }
}

#[test]
fn a_cancel_once_the_pr_opens_changes_nothing() {
    let cancelled = decide(Opening, &opening(), &Event::Cancel).unwrap();
    assert!(matches!(cancelled.next, Next::Stay), "{cancelled:?}");
    assert!(cancelled.record.is_none() && !cancelled.interrupt);
}

#[test]
fn a_restart_resumes_the_recorded_step_without_its_worker() {
    let working = PullOpeningRecord {
        worker: Some("worker-1".to_owned()),
        ..opening()
    };
    for state in [Pushing, Opening] {
        let restarted = decide(state, &working, &Event::Restarted).unwrap();
        assert!(matches!(restarted.next, Next::Stay), "{restarted:?}");
        let record = restarted.record.unwrap();
        assert!(record.resumed && record.worker.is_none());
    }
}

#[test]
fn a_restart_ends_an_opening_a_cancel_reached() {
    let restarted = decide(Pushing, &cancelled_opening(), &Event::Restarted).unwrap();
    assert!(
        matches!(restarted.next, Next::End(Ending::Cancelled)),
        "{restarted:?}"
    );
    assert!(restarted.record.unwrap().resumed);
}

#[test]
fn a_lost_worker_leaves_its_step_to_its_replacement() {
    for state in [Pushing, Opening] {
        let lost = decide(state, &opening(), &Event::Lost { opened: None }).unwrap();
        assert!(matches!(lost.next, Next::Stay), "{lost:?}");
        assert!(!lost.record.unwrap().resumed);
    }
    let kept = opened();
    let lost = Event::Lost {
        opened: Some(&kept),
    };
    let pushing = decide(Pushing, &opening(), &lost).unwrap();
    assert!(matches!(pushing.next, Next::Stay), "{pushing:?}");
}

#[test]
fn a_lost_worker_s_kept_answer_ends_the_opening_as_opened() {
    let kept = opened();
    let lost = Event::Lost {
        opened: Some(&kept),
    };
    let lost = decide(Opening, &opening(), &lost).unwrap();
    assert!(
        matches!(lost.next, Next::End(Ending::Opened(_))),
        "{lost:?}"
    );
}

#[test]
fn a_lost_worker_ends_an_opening_a_cancel_reached_as_cancelled() {
    let lost = Event::Lost { opened: None };
    let lost = decide(Pushing, &cancelled_opening(), &lost).unwrap();
    assert!(
        matches!(lost.next, Next::End(Ending::Cancelled)),
        "{lost:?}"
    );
}

#[test]
fn a_cancelled_opening_reads_as_a_failure_that_names_the_pushed_branch() {
    let Ended::Failed(failure) = end(Ending::Cancelled) else {
        panic!("a cancelled opening failed");
    };
    let message = failure.message().unwrap();
    assert!(message.contains("was cancelled"), "{message}");
    assert!(message.contains("stays on its remote"), "{message}");
}

#[test]
fn the_push_step_checks_the_labels_the_pr_opens_with() {
    let record = PullOpeningRecord {
        options: shoal_forge_types::items::create::PullOptions {
            labels: vec!["type/bug".to_owned()],
            ..Default::default()
        },
        ..opening()
    };
    let PullOpeningAction::Push { workspace, labels } = action(Pushing, &record) else {
        panic!("a new opening pushes");
    };
    assert_eq!(
        (workspace, labels),
        (record.workspace, vec!["type/bug".to_owned()])
    );
}
