use super::*;
use crate::merges::tests::{landed, origin, planned, record};

fn failure(message: &str) -> Failure {
    Failure::Failed {
        message: message.to_owned(),
    }
}

/// A merge whose execution planned `planned`.
fn planning(planned: PlannedMerge) -> MergeRecord {
    MergeRecord {
        planned: Some(planned),
        ..record()
    }
}

/// A merge that pushes, standing at its push.
fn pushing() -> MergeRecord {
    let planned = planned(Some(origin()));
    MergeRecord {
        merged: Some(landed(&planned)),
        ..planning(planned)
    }
}

fn reported(state: MergeState, record: &MergeRecord, event: MergeEvent) -> Result<Decision> {
    decide(state, record, &Event::Worker(&event, &Facts::default()))
}

fn merged_event(record: &MergeRecord) -> MergeEvent {
    let planned = record.planned.as_ref().unwrap();
    MergeEvent::Merged {
        merged: Box::new(landed(planned)),
    }
}

/// The state a decision moves to, or how it ends.
fn outcome(decision: &Decision) -> String {
    match &decision.next {
        Next::Stay => "stay".to_owned(),
        Next::Move(state) => state.to_string(),
        Next::End(Ending::Merged(merged)) => match &merged.pushed_to {
            Some(remote) => format!("merged {} to {remote}", merged.commit.short()),
            None => format!("merged {}", merged.commit.short()),
        },
        Next::End(Ending::Failed(failure)) => format!("failed: {failure:?}"),
        Next::End(Ending::Cancelled) => "cancelled".to_owned(),
    }
}

#[test]
fn a_merge_that_pushes_moves_to_its_push_and_one_that_does_not_ends() {
    let pushes = planning(planned(Some(origin())));
    let local = planning(planned(None));

    let to_push = reported(MergeState::Merging, &pushes, merged_event(&pushes)).unwrap();
    let ended = reported(MergeState::Merging, &local, merged_event(&local)).unwrap();

    assert_eq!(outcome(&to_push), "pushing");
    assert_eq!(
        to_push.record.and_then(|record| record.merged),
        Some(landed(&planned(Some(origin()))))
    );
    assert_eq!(outcome(&ended), "merged cccccccccccc");
}

#[test]
fn a_merge_the_execution_never_planned_is_refused() {
    let unplanned = record();
    let event = merged_event(&planning(planned(None)));

    let refused = reported(MergeState::Merging, &unplanned, event).unwrap_err();

    assert!(format!("{refused:#}").contains("no plan"), "{refused:#}");
}

#[test]
fn a_push_ends_the_merge_with_the_remote_it_pushed_to() {
    let pushed = reported(MergeState::Pushing, &pushing(), MergeEvent::Pushed).unwrap();

    assert_eq!(outcome(&pushed), "merged cccccccccccc to origin");
}

#[test]
fn a_failed_push_names_the_merge_it_left_on_the_default_branch() {
    let event = MergeEvent::Failed {
        step: MergeStep::Push,
        failure: failure("the remote refused"),
    };

    let failed = reported(MergeState::Pushing, &pushing(), event).unwrap();

    let Next::End(Ending::Failed(Failure::Failed { message })) = &failed.next else {
        panic!(
            "the failed push did not fail the merge: {}",
            outcome(&failed)
        );
    };
    assert!(
        message.contains("merged into main (cccc")
            && message.contains("pushing main to origin failed: the remote refused"),
        "{message}"
    );
}

#[test]
fn a_report_of_another_step_is_refused() {
    let event = MergeEvent::Failed {
        step: MergeStep::Merge,
        failure: failure("it broke"),
    };

    let refused = reported(MergeState::Pushing, &pushing(), event).unwrap_err();

    assert!(
        format!("{refused:#}").contains("waits to push"),
        "{refused:#}"
    );
}

#[test]
fn a_lost_worker_whose_merge_landed_goes_on_without_merging_again() {
    let pushes = planning(planned(Some(origin())));
    let local = planning(planned(None));
    let facts = Facts {
        landed: Some(landed(&planned(None))),
        published: false,
    };

    let to_push = decide(MergeState::Merging, &pushes, &Event::Lost(&facts)).unwrap();
    let ended = decide(MergeState::Merging, &local, &Event::Lost(&facts)).unwrap();

    assert_eq!(
        (outcome(&to_push), outcome(&ended)),
        ("pushing".to_owned(), "merged cccccccccccc".to_owned())
    );
}

#[test]
fn a_lost_worker_whose_merge_did_not_land_repeats_it_unless_cancelled() {
    let merging = planning(planned(None));
    let cancelled = MergeRecord {
        cancelled: true,
        ..merging.clone()
    };
    let facts = Facts::default();

    let repeats = decide(MergeState::Merging, &merging, &Event::Lost(&facts)).unwrap();
    let ends = decide(MergeState::Merging, &cancelled, &Event::Lost(&facts)).unwrap();

    assert_eq!(
        (outcome(&repeats), outcome(&ends)),
        ("stay".to_owned(), "cancelled".to_owned())
    );
}

#[test]
fn a_lost_worker_whose_push_published_the_merge_ends_it_without_pushing_again() {
    let published = Facts {
        landed: None,
        published: true,
    };
    let unpublished = Facts::default();

    let ends = decide(MergeState::Pushing, &pushing(), &Event::Lost(&published)).unwrap();
    let repeats = decide(MergeState::Pushing, &pushing(), &Event::Lost(&unpublished)).unwrap();

    assert_eq!(
        (outcome(&ends), outcome(&repeats)),
        (
            "merged cccccccccccc to origin".to_owned(),
            "stay".to_owned()
        )
    );
}

#[test]
fn a_cancel_interrupts_the_merge_until_it_lands_and_then_changes_nothing() {
    let merging = decide(MergeState::Merging, &record(), &Event::Cancel).unwrap();
    let pushing = decide(MergeState::Pushing, &pushing(), &Event::Cancel).unwrap();

    assert!(merging.interrupt && merging.record.is_some_and(|record| record.cancelled));
    assert!(!pushing.interrupt && pushing.record.is_none());
    assert_eq!(outcome(&pushing.clone()), "stay");
}

#[test]
fn a_cancelled_merge_plans_nothing_and_ends_on_its_interrupted_step() {
    let cancelled = MergeRecord {
        cancelled: true,
        ..record()
    };
    let plan = planned(None);
    let event = MergeEvent::Failed {
        step: MergeStep::Merge,
        failure: failure("the operation was cancelled"),
    };

    let planning = decide(MergeState::Merging, &cancelled, &Event::Planned(&plan));
    let interrupted = reported(MergeState::Merging, &cancelled, event).unwrap();

    assert!(planning.is_err());
    assert_eq!(outcome(&interrupted), "cancelled");
}

#[test]
fn a_restart_resumes_the_merge_without_its_worker() {
    let facts = Facts::default();

    let restarted = decide(MergeState::Merging, &record(), &Event::Restarted(&facts)).unwrap();

    let record = restarted.record.unwrap();
    assert!(record.resumed && record.worker.is_none(), "{record:?}");
}

#[test]
fn a_push_pushes_the_merged_commit_where_the_plan_says() {
    let path = Path::new("/work");

    let action = action(MergeState::Pushing, &pushing(), path).unwrap();

    let MergeAction::Push { push, commit, .. } = action else {
        panic!("the push step took {action:?}");
    };
    assert_eq!((push, commit.short()), (origin(), "cccccccccccc"));
}
