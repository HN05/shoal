use super::*;
use crate::agent_ends::EndCause;
use crate::model::Asleep;
use crate::space_state::PendingStart;
use crate::state::ExecutionState;

fn asleep() -> Asleep {
    Asleep::new(
        EndCause::Pressure {
            load: crate::agent_ends::Load::Memory,
            reading: None,
        },
        false,
    )
}

fn queued(kind: StartKind, state: QueueState) -> Option<PendingStart> {
    Some(PendingStart { kind, state })
}

#[test]
fn nothing_recorded_is_no_agent() {
    assert_eq!(AgentStage::of(&AgentRecords::default()), AgentStage::None);
}

#[test]
fn a_reattached_execution_runs_with_its_reported_turn() {
    let records = AgentRecords {
        executions: vec![ExecutionState::Unknown, ExecutionState::Running],
        turn: Some(AgentState::Waiting),
        ..AgentRecords::default()
    };
    assert_eq!(
        AgentStage::of(&records),
        AgentStage::Running {
            turn: Some(AgentState::Waiting)
        }
    );
}

#[test]
fn an_execution_none_reattached_to_is_unknown() {
    let records = AgentRecords {
        executions: vec![ExecutionState::Unknown],
        turn: Some(AgentState::Working),
        ..AgentRecords::default()
    };
    assert_eq!(AgentStage::of(&records), AgentStage::Unknown);
}

#[test]
fn a_begun_restart_outranks_the_execution_it_replaces() {
    let records = AgentRecords {
        executions: vec![ExecutionState::Running],
        restarting: true,
        ..AgentRecords::default()
    };
    assert_eq!(AgentStage::of(&records), AgentStage::Restarting);
}

#[test]
fn an_asleep_agent_carries_its_cause() {
    let records = AgentRecords {
        asleep: Some(asleep()),
        queued: queued(StartKind::Restore, QueueState::Queued),
        recovery: true,
        ..AgentRecords::default()
    };
    assert_eq!(
        AgentStage::of(&records),
        AgentStage::Asleep {
            cause: EndCause::Pressure {
                load: crate::agent_ends::Load::Memory,
                reading: None,
            },
        }
    );
}

#[test]
fn a_queued_start_is_queued_then_starting() {
    let launch = AgentRecords {
        queued: queued(StartKind::Launch, QueueState::Queued),
        ..AgentRecords::default()
    };
    assert_eq!(
        AgentStage::of(&launch),
        AgentStage::Queued {
            start: StartKind::Launch
        }
    );
    let restore = AgentRecords {
        queued: queued(StartKind::Restore, QueueState::Starting),
        recovery: true,
        ..AgentRecords::default()
    };
    assert_eq!(
        AgentStage::of(&restore),
        AgentStage::Starting {
            start: StartKind::Restore
        }
    );
}

#[test]
fn a_failed_launch_is_failed() {
    let records = AgentRecords {
        queued: queued(StartKind::Launch, QueueState::Failed),
        ..AgentRecords::default()
    };
    assert_eq!(AgentStage::of(&records), AgentStage::Failed);
}

#[test]
fn a_saved_agent_without_a_start_is_stopped_for_its_cause() {
    let recovery = AgentRecords {
        recovery: true,
        stop_cause: Some(EndCause::UserStop),
        ..AgentRecords::default()
    };
    assert_eq!(
        AgentStage::of(&recovery),
        AgentStage::Stopped {
            cause: Some(EndCause::UserStop)
        }
    );
    let last_session = AgentRecords {
        last_session: true,
        ..AgentRecords::default()
    };
    assert_eq!(
        AgentStage::of(&last_session),
        AgentStage::Stopped { cause: None }
    );
}

#[test]
fn a_sleep_maps_its_cause_onto_the_specs_sleep_reason() {
    let asleep = AgentStage::Asleep {
        cause: EndCause::Blocked,
    };
    assert_eq!(asleep.sleep_reason(), Some(SleepReason::SleptBlocked));
    let stopped = AgentStage::Stopped {
        cause: Some(EndCause::Removal),
    };
    assert_eq!(stopped.sleep_reason(), None);
}

#[test]
fn an_agent_shoal_did_not_launch_runs_while_it_reports_its_turn() {
    let records = AgentRecords {
        turn: Some(AgentState::Idle),
        untracked: true,
        ..AgentRecords::default()
    };
    assert_eq!(
        AgentStage::of(&records),
        AgentStage::Running {
            turn: Some(AgentState::Idle)
        }
    );
}

#[test]
fn a_command_that_reports_turns_runs_an_agent_unless_it_sleeps() {
    let mut records = AgentRecords {
        turn: Some(AgentState::Waiting),
        ..AgentRecords::default()
    };
    assert_eq!(
        AgentStage::of(&records),
        AgentStage::Running {
            turn: Some(AgentState::Waiting)
        }
    );
    records.asleep = Some(asleep());
    assert!(AgentStage::of(&records).asleep());
}

#[test]
fn an_admitted_restore_starts_while_its_sleep_and_waiting_wrapper_remain() {
    let records = AgentRecords {
        executions: vec![ExecutionState::Running],
        asleep: Some(asleep()),
        queued: queued(StartKind::Restore, QueueState::Starting),
        ..AgentRecords::default()
    };
    assert_eq!(
        AgentStage::of(&records),
        AgentStage::Starting {
            start: StartKind::Restore
        }
    );
}
