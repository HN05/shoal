use shoal_protocol::events::SpaceEvent;
use shoal_protocol::protocol::operations::Preparation;

use super::*;
use crate::preparations::record::StoredFailure;
use crate::preparations::tests::{every_step, launch, nothing, record};

const PENDING: Option<Facts> = Some(Facts {
    pending: true,
    ready: false,
});
const CREATED: Option<Facts> = Some(Facts {
    pending: false,
    ready: false,
});
const READY: Option<Facts> = Some(Facts {
    pending: false,
    ready: true,
});

fn setup_failed() -> Failure {
    Failure::SetupFailed {
        message: "setup command exited with status 1".to_owned(),
    }
}

fn reported(
    state: PreparationState,
    record: &PreparationRecord,
    event: PreparationEvent,
    facts: Option<Facts>,
) -> Decision {
    decide(state, record, &Event::Worker(&event), facts).unwrap()
}

fn done(state: PreparationState, record: &PreparationRecord, facts: Option<Facts>) -> Decision {
    let step = step_of(state).unwrap();
    reported(
        state,
        record,
        PreparationEvent::Done { step, agent: None },
        facts,
    )
}

fn failed(state: PreparationState, record: &PreparationRecord) -> Decision {
    let event = PreparationEvent::Failed {
        step: step_of(state).unwrap(),
        failure: setup_failed(),
    };
    reported(state, record, event, CREATED)
}

fn outcome(decision: &Decision) -> String {
    match &decision.next {
        Next::Stay => "stay".to_owned(),
        Next::Move(state) => state.to_string(),
        Next::End(Ending::Prepared) => "prepared".to_owned(),
        Next::End(Ending::Failed(failure)) => format!("failed: {failure:?}"),
    }
}

#[test]
fn a_preparation_takes_its_steps_in_order() {
    use PreparationState::{Creating, Linking, Queuing, RunningHook, SettingUp, Starting};
    let record = record(every_step());
    let begun = reported(Starting, &record, PreparationEvent::Begun, PENDING);
    assert_eq!(outcome(&begun), "creating");
    let path = [
        (Creating, "setting_up"),
        (SettingUp, "linking"),
        (Linking, "running_hook"),
        (RunningHook, "queuing"),
        (Queuing, "prepared"),
    ];
    for (state, next) in path {
        assert_eq!(outcome(&done(state, &record, CREATED)), next, "{state}");
    }
}

#[test]
fn a_preparation_leaves_out_the_steps_it_was_not_asked_for() {
    use PreparationState::{Creating, Starting};
    let hook_only = record(Preparation {
        post_setup: true,
        ..nothing()
    });
    let begun = reported(Starting, &hook_only, PreparationEvent::Begun, READY);
    assert_eq!(outcome(&begun), "running_hook");
    let nothing = record(nothing());
    let begun = reported(Starting, &nothing, PreparationEvent::Begun, READY);
    assert_eq!(outcome(&begun), "prepared");
    assert_eq!(outcome(&done(Creating, &nothing, CREATED)), "prepared");
}

#[test]
fn a_new_worktree_that_is_ready_skips_setup() {
    let record = record(every_step());
    let created = done(PreparationState::Creating, &record, READY);
    assert_eq!(outcome(&created), "linking");
}

#[test]
fn a_ready_workspace_runs_the_setup_it_was_asked_for() {
    let record = record(every_step());
    let begun = reported(
        PreparationState::Starting,
        &record,
        PreparationEvent::Begun,
        READY,
    );
    assert_eq!(outcome(&begun), "setting_up");
}

#[test]
fn a_failed_worktree_or_setup_leaves_the_agent_waiting() {
    use PreparationState::{Creating, Deferring, SettingUp};
    let waiting = record(Preparation {
        setup: true,
        waiting: launch(),
        ..nothing()
    });
    for record in [record(every_step()), waiting] {
        for state in [Creating, SettingUp] {
            let decision = failed(state, &record);
            assert_eq!(outcome(&decision), "deferring", "{state}");
            let kept = decision.record.unwrap();
            assert!(matches!(
                kept.failure,
                Some(StoredFailure::SetupFailed { .. })
            ));
            let deferred = done(Deferring, &kept, CREATED);
            assert!(outcome(&deferred).contains("SetupFailed"), "{deferred:?}");
        }
    }
}

#[test]
fn a_failure_without_an_agent_or_after_setup_ends_the_preparation() {
    use PreparationState::{Creating, Linking, Queuing, RunningHook, SettingUp};
    let without_agent = record(Preparation {
        setup: true,
        ..nothing()
    });
    for state in [Creating, SettingUp] {
        let decision = failed(state, &without_agent);
        assert!(
            outcome(&decision).contains("SetupFailed"),
            "{state}: {decision:?}"
        );
    }
    let record = record(every_step());
    for state in [Linking, RunningHook, Queuing] {
        let decision = failed(state, &record);
        assert!(
            outcome(&decision).contains("SetupFailed"),
            "{state}: {decision:?}"
        );
    }
}

#[test]
fn a_cancel_before_the_queuing_interrupts_and_stops_at_the_next_report() {
    use PreparationState::{Creating, Linking, RunningHook, SettingUp, Starting};
    let record = record(every_step());
    for state in [Starting, Creating, SettingUp, Linking, RunningHook] {
        let cancelled = decide(state, &record, &Event::Cancel, CREATED).unwrap();
        assert!(cancelled.interrupt, "{state}");
        assert_eq!(outcome(&cancelled), "stay", "{state}");
        assert!(cancelled.record.unwrap().cancelled, "{state}");
    }
    let cancelled = PreparationRecord {
        cancelled: true,
        ..record
    };
    let before_setup = done(Creating, &cancelled, CREATED);
    assert_eq!(outcome(&before_setup), "deferring");
    let before_the_hook = done(Linking, &cancelled, READY);
    let before_the_hook = outcome(&before_the_hook);
    assert!(before_the_hook.contains("cancelled"), "{before_the_hook}");
    let hook_only = PreparationRecord {
        steps: Preparation {
            post_setup: true,
            ..nothing()
        }
        .into(),
        ..cancelled
    };
    let nothing_left = done(RunningHook, &hook_only, READY);
    assert_eq!(outcome(&nothing_left), "prepared");
}

#[test]
fn a_cancel_from_the_queuing_on_lets_the_preparation_finish() {
    use PreparationState::{Deferring, Queuing};
    let record = record(every_step());
    for state in [Queuing, Deferring] {
        let cancelled = decide(state, &record, &Event::Cancel, READY).unwrap();
        assert!(!cancelled.interrupt, "{state}");
        assert!(cancelled.record.is_none(), "{state}");
        assert_eq!(outcome(&cancelled), "stay", "{state}");
    }
}

const RESTARTED: Event<'_> = Event::Restarted { agent_taken: false };
const LOST: Event<'_> = Event::Lost { agent_taken: false };

#[test]
fn a_restart_resumes_the_step_under_way_without_its_worker() {
    let record = record(every_step());
    let state = PreparationState::SettingUp;
    let decision = decide(state, &record, &RESTARTED, CREATED).unwrap();
    assert_eq!(outcome(&decision), "stay");
    let resumed = decision.record.unwrap();
    assert_eq!((resumed.worker.as_deref(), resumed.resumed), (None, true));
    let begun = reported(state, &resumed, PreparationEvent::Begun, CREATED);
    assert_eq!(outcome(&begun), "stay");
    assert!(matches!(
        action(state, &resumed).unwrap(),
        PreparationAction::SetUp { for_agent: true }
    ));
}

#[test]
fn a_lost_worker_leaves_its_step_to_the_next_worker() {
    use PreparationState::{
        Creating, Deferring, Linking, Queuing, RunningHook, SettingUp, Starting,
    };
    let record = record(every_step());
    for state in [
        Starting,
        Creating,
        SettingUp,
        Linking,
        RunningHook,
        Queuing,
        Deferring,
    ] {
        let lost = decide(state, &record, &LOST, CREATED).unwrap();
        assert_eq!(outcome(&lost), "stay", "{state}");
        assert!(lost.record.is_none(), "{state}");
    }
}

#[test]
fn a_queuing_whose_agent_is_taken_recovers_as_prepared() {
    use PreparationState::{Deferring, Queuing, RunningHook};
    let record = record(every_step());
    let taken = [
        Event::Lost { agent_taken: true },
        Event::Restarted { agent_taken: true },
    ];
    for event in taken {
        let queued = decide(Queuing, &record, &event, READY).unwrap();
        assert_eq!(outcome(&queued), "prepared", "{event:?}");
        for state in [RunningHook, Deferring] {
            let earlier = decide(state, &record, &event, READY).unwrap();
            assert_eq!(outcome(&earlier), "stay", "{event:?} {state}");
        }
    }
}

#[test]
fn a_recorded_cancel_stops_a_recovered_preparation_before_the_queuing() {
    use PreparationState::{
        Creating, Deferring, Linking, Queuing, RunningHook, SettingUp, Starting,
    };
    let cancelled = PreparationRecord {
        cancelled: true,
        ..record(every_step())
    };
    for event in [LOST, RESTARTED] {
        for state in [Creating, SettingUp] {
            let stopped = decide(state, &cancelled, &event, CREATED).unwrap();
            assert_eq!(outcome(&stopped), "deferring", "{event:?} {state}");
            let failure = stopped.record.unwrap().failure;
            assert!(
                matches!(failure, Some(StoredFailure::Failed { .. })),
                "{event:?} {state}: {failure:?}"
            );
        }
        for state in [Linking, RunningHook] {
            let stopped = outcome(&decide(state, &cancelled, &event, READY).unwrap());
            assert!(
                stopped.contains("cancelled"),
                "{event:?} {state}: {stopped}"
            );
        }
        for state in [Starting, Queuing, Deferring] {
            let goes_on = decide(state, &cancelled, &event, READY).unwrap();
            assert_eq!(outcome(&goes_on), "stay", "{event:?} {state}");
        }
    }
}

#[test]
fn only_the_recorded_worker_carries_a_preparation() {
    let replaced = PreparationRecord {
        worker: Some("operation/2".to_owned()),
        ..record(nothing())
    };
    assert!(carries(&replaced, "operation/2"));
    assert!(!carries(&replaced, "operation/1"));
    let cut_off = PreparationRecord {
        worker: None,
        ..replaced
    };
    assert!(!carries(&cut_off, "operation/2"));
}

#[test]
fn a_preparation_whose_workspace_is_gone_ends_failed() {
    let record = record(every_step());
    let state = PreparationState::Linking;
    for event in [Event::Cancel, LOST, RESTARTED] {
        let ended = decide(state, &record, &event, None).unwrap();
        assert!(
            outcome(&ended).contains("no longer a workspace"),
            "{event:?}: {ended:?}"
        );
        assert_eq!(ended.interrupt, matches!(event, Event::Cancel), "{event:?}");
    }
}

#[test]
fn a_removed_workspaces_preparation_names_the_repository_it_went_with() {
    let removal = |cause| EventDetails {
        space_id: "w".into(),
        worktree: None,
        repository_id: Some("repo-id".into()),
        name: "fix".into(),
        cause: Some(cause),
        error: None,
        event: SpaceEvent::Removed { parent: None },
    };
    let message = |removal: Option<&EventDetails>| {
        let failure = unrecorded("preparation/1", Subject::Removed(removal));
        assert!(matches!(failure, Failure::Removed { .. }), "{failure:?}");
        failure.message().unwrap().to_owned()
    };
    assert_eq!(
        message(Some(&removal(EventCause::Repository))),
        "fix was removed with its repository repo-id before its preparation finished"
    );
    assert_eq!(
        message(Some(&removal(EventCause::Manual))),
        "fix was removed before its preparation finished"
    );
    assert_eq!(
        message(None),
        "the workspace was removed before its preparation finished"
    );
}

#[test]
fn a_report_of_another_step_is_refused() {
    let record = record(every_step());
    let event = PreparationEvent::Done {
        step: PreparationStep::Queue,
        agent: None,
    };
    let error = decide(
        PreparationState::SettingUp,
        &record,
        &Event::Worker(&event),
        CREATED,
    )
    .unwrap_err();
    assert!(error.to_string().contains("waits to set_up"), "{error}");
}

#[test]
fn each_state_hands_its_worker_the_step_with_what_it_needs() {
    let record = record(every_step());
    let queue = action(PreparationState::Queuing, &record).unwrap();
    assert!(matches!(queue, PreparationAction::Queue { .. }));
    let link = action(PreparationState::Linking, &record).unwrap();
    assert!(matches!(link, PreparationAction::Link { .. }));
    let PreparationAction::Defer { pr, .. } = action(PreparationState::Deferring, &record).unwrap()
    else {
        panic!("a deferring preparation leaves its agent waiting");
    };
    assert!(pr.is_some());
    assert!(action(PreparationState::Starting, &record).is_err());
}

#[test]
fn a_request_is_covered_by_the_steps_a_running_preparation_has_yet_to_finish() {
    use PreparationState::{Deferring, Linking, RunningHook, SettingUp, Starting};
    let running: StoredSteps = every_step().into();
    let setup: StoredSteps = Preparation {
        setup: true,
        ..nothing()
    }
    .into();
    assert!(covers(Starting, &running, &setup, None));
    assert!(
        covers(SettingUp, &running, &setup, None),
        "the setup under way"
    );
    assert!(
        !covers(Linking, &running, &setup, None),
        "its setup is over"
    );
    assert!(
        !covers(Deferring, &running, &setup, None),
        "it takes no more steps"
    );
    assert!(covers(RunningHook, &running, &nothing().into(), None));
    let hook_only: StoredSteps = Preparation {
        post_setup: true,
        ..nothing()
    }
    .into();
    assert!(
        !covers(Starting, &hook_only, &setup, None),
        "it runs no setup"
    );
    let another_pr: StoredSteps = Preparation {
        pr: Some("8".parse().unwrap()),
        ..nothing()
    }
    .into();
    assert!(!covers(Starting, &running, &another_pr, None));
    assert!(
        !covers(Starting, &running, &running, None),
        "its agent is its own"
    );
    let within_setup = Some(ExecutionKind::Setup);
    assert!(
        !covers(SettingUp, &running, &setup, within_setup),
        "a setup command would wait for itself"
    );
    let within_command = Some(ExecutionKind::Command);
    assert!(covers(SettingUp, &running, &setup, within_command));
}
