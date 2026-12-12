use super::*;
use crate::executions::{ExecutionKind, Save, StopRequest};
use crate::model::Protection;
use crate::protocol::{Control, ScopeMemory};
use crate::restarts::steps::RestartState;
use shoal_protocol::agent_ends::{EndCause, Load};

mod connected;
mod exit;
mod properties;
mod renumbering;
mod waiting;

/// An agent's wrapper of this release, which reattaches and restores its
/// agent.
fn agent() -> Execution {
    Execution {
        kind: ExecutionKind::Command,
        agent: true,
        recover: true,
        reattach: true,
        hears_restore_waits: true,
    }
}

/// What a tracked agent's records hold without any stop, under a policy
/// that recovers what load stopped.
fn records() -> Records {
    Records {
        tracked: Some(None),
        recovery_enabled: true,
        ..Records::default()
    }
}

/// Records that hold `request`.
fn stopped_for(request: StopRequest) -> Records {
    Records {
        stop: Some(request),
        ..records()
    }
}

/// Records that hold a memory protection stop.
fn protected() -> Records {
    Records {
        protection: Some(memory()),
        ..records()
    }
}

/// Records of a restart that begun.
fn restarting() -> Records {
    Records {
        restart: Some(RestartState::Begun),
        ..records()
    }
}

fn memory() -> Protection {
    Protection {
        cause: EndCause::Pressure {
            load: Load::Memory,
            reading: None,
        },
        between_turns: false,
    }
}

fn at(phase: Phase) -> Connection {
    Connection {
        phase,
        ending: Ending::default(),
    }
}

fn running() -> Connection {
    at(Phase::Running { prior: None })
}

/// A connection whose daemon resumed its agent, from the record it claimed
/// when `restored_record`, before the restored child started.
fn resumed(restored_record: bool) -> Connection {
    let mut connection = at(Phase::Starting);
    connection.ending.resuming = Some(Resuming { restored_record });
    connection
}

/// What `event` does to `connection` of an [`agent`] with `records`.
fn on(connection: Connection, records: &Records, event: Event) -> Decision {
    decide(&agent(), connection, records, event)
}

/// The controls a decision sends, whether its loss ends the connection or
/// not.
fn sent(decision: &Decision) -> Vec<&Control> {
    (decision.steps.iter())
        .filter_map(|step| match step {
            Step::Send(control) | Step::Tell(control) => Some(control),
            _ => None,
        })
        .collect()
}

/// The single control a decision sends.
fn only_sent(decision: &Decision) -> &Control {
    match sent(decision)[..] {
        [control] => control,
        ref controls => panic!("sent {controls:?}"),
    }
}

fn exit(code: i32) -> Event {
    Event::Finished {
        code,
        error: None,
        memory: None,
    }
}

/// Whether a decision ends the connection with the wrapper's exit as a
/// stop's.
fn stopped(decision: &Decision) -> bool {
    match &decision.end {
        Some(End::Finished { stopped, .. }) => *stopped,
        end => panic!("ended {end:?}"),
    }
}

#[test]
fn a_run_restored_after_a_pause_reports_its_own_memory_alone() {
    let killed = Some(ScopeMemory {
        oom_kills: 2,
        peak: 1 << 30,
    });
    // A pause's report stays for an end that reports nothing more.
    let mut paused = ReportedMemory::default();
    paused.paused(killed);
    paused.finished(None);
    assert_eq!(paused.last(), killed);
    // A restored run's end reports its own, here none, not the pause's.
    let mut restored = ReportedMemory::default();
    restored.paused(killed);
    restored.started();
    restored.finished(None);
    assert_eq!(restored.last(), None);
}

#[test]
fn a_registered_wrapper_holds_updates_until_its_child_runs() {
    assert!(Connection::registered().holds_updates());
    assert!(!Connection::reattached(None, true, false).holds_updates());
    let stopping = Some(StopRequest::manual());
    assert!(Connection::reattached(stopping, true, true).holds_updates());
}

#[test]
fn a_reattached_wrapper_carries_the_stop_the_previous_daemon_asked() {
    let unasked = Connection::reattached(None, true, false);
    assert_eq!(
        unasked.phase,
        Phase::Running {
            prior: Some(AskedStop::None)
        }
    );
    assert_eq!(unasked.ending.stop_cause, None);

    let stopped = Connection::reattached(Some(StopRequest::manual()), true, false);
    let prior = Some(AskedStop::Saving);
    assert_eq!(stopped.phase, Phase::Running { prior });
    assert_eq!(stopped.ending.stop_cause, Some(EndCause::UserStop));

    // A removal saves the session of an agent alone.
    let removal = StopRequest::requested(EndCause::UserStop, Save::RemovedAgents);
    let command = Connection::reattached(Some(removal), false, false);
    let prior = Some(AskedStop::NotSaving);
    assert_eq!(command.phase, Phase::Running { prior });
}

#[test]
fn a_failed_resume_is_one_whose_restored_child_never_started() {
    assert!(resumed(false).resuming());
    assert!(!Connection::registered().resuming());
}

#[test]
fn a_saving_stop_ends_the_agent_only_once_it_was_saved() {
    assert!(ends_for_stop(AskedStop::Saving, true));
    // The command had already exited, so the wrapper ignored the stop.
    assert!(!ends_for_stop(AskedStop::Saving, false));
    assert!(ends_for_stop(AskedStop::NotSaving, false));
    // The wrapper paused as its own session ended.
    assert!(ends_for_stop(AskedStop::None, true));
    assert!(!ends_for_stop(AskedStop::None, false));
}

#[test]
fn a_stop_request_or_restart_cancels_the_protection_stop_an_agent_awaits() {
    assert_eq!(protected().protection(), Some(memory()));
    let stopping = Records {
        stop: Some(StopRequest::manual()),
        ..protected()
    };
    assert_eq!(stopping.protection(), None);
    let unrecorded = Records {
        tracked: Some(Some(StopRequest::manual())),
        ..protected()
    };
    assert_eq!(unrecorded.protection(), None);
    assert_eq!(unrecorded.stop_request(), Some(StopRequest::manual()));
    let restarting = Records {
        restart: Some(RestartState::Resumed),
        ..protected()
    };
    assert_eq!(restarting.protection(), None);
    // An execution no agent connected for authorizes nothing.
    let untracked = Records {
        tracked: None,
        ..protected()
    };
    assert_eq!(untracked.protection(), None);
}

#[test]
fn only_a_begun_or_settled_restart_stops_the_agent() {
    for (state, stops) in [
        (RestartState::Waiting, false),
        (RestartState::Begun, true),
        (RestartState::Settled, true),
        (RestartState::Renewing, false),
        (RestartState::Resumed, false),
    ] {
        let records = Records {
            restart: Some(state),
            ..records()
        };
        assert_eq!(records.restarting(), stops, "{state}");
    }
}
