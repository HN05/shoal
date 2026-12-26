//! What an event does to a connected execution that does not wait for its
//! agent's restore.
use shoal_protocol::executions::Restorer;

use super::connection::{Connection, Execution, Phase, Stop};
use super::events::{EarlierPause, Event, PauseReport, StartedChild};
use super::outcome::{Decision, End, Exit, Hold, Step};
use super::records::{Records, SavedStop};
use super::stops::{self, AskedStop, Chosen, ends_for_stop};
use super::waiting;
use crate::protocol::Control;
use crate::saved_agents::pauses::Halt;

pub(super) fn decide(
    execution: &Execution,
    connection: Connection,
    records: &Records,
    event: Event,
) -> Decision {
    let stay = |connection| Decision::stay(connection);
    match event {
        Event::StopAsked => stop(execution, connection, records),
        Event::Started(child) => started(connection, child),
        Event::Paused(report) => paused(execution, connection, records, report, None),
        Event::ReattachedWaiting(earlier) => paused(
            execution,
            connection,
            records,
            PauseReport::default(),
            Some(earlier),
        ),
        Event::Finished {
            code,
            error,
            memory,
        } => {
            let stopped = ends_for_a_stop(&connection.phase, records);
            let mut connection = connection;
            connection.ending.memory.finished(memory);
            let exit = Exit { code, error };
            stay(connection).ending(End::Finished { exit, stopped })
        }
        // A daemon update waits from the release until the next run
        // registers, as it does for a start, so it cannot detach the wrapper
        // while that registration waits for its answer.
        Event::ChildExited => (stay(connection))
            .then(Step::Hold(Hold::Take))
            .then(Step::ReleaseChild),
        // As for a start, a daemon update waits until the next child runs,
        // since the wrapper cannot reattach before it does.
        Event::Register { origin } => (stay(connection))
            .then(Step::Hold(Hold::Take))
            .then(Step::RegisterAgain { origin }),
        Event::CommandStopped { argv, report } => {
            stay(connection).then(Step::KeepCommand { argv, report })
        }
        // A wrapper whose session ended as the daemon resumed its agent
        // leaves the restore to the agent queue all the same.
        Event::WaitEnded { environment } => {
            stay(connection).then(Step::LeaveRestoreToQueue { environment })
        }
        Event::Disconnected { error } => stay(connection).ending(End::Failed(error)),
        Event::Tokens(tokens) => stay(connection).then(Step::ReportTokens(tokens)),
        Event::Granted { tokens } => stay(connection).then(Step::Tell(Control::Grant { tokens })),
        Event::Acknowledged(Ok(())) => stay(connection),
        Event::Acknowledged(Err(error)) | Event::AgentSaved(Err(error)) => {
            stay(connection).ending(End::Failed(error))
        }
        // A refusal stops a demo instead of letting it run again.
        Event::ChildReleased(Ok(())) => stay(connection).send(Control::ChildReleased),
        Event::Reregistered(Ok(plan)) => stay(connection).send(Control::Registered { plan }),
        Event::ChildReleased(Err(error)) | Event::Reregistered(Err(error)) => {
            refuse(connection, error)
        }
        Event::CommandKept(Ok(())) => stay(connection).send(Control::CommandKept),
        Event::CommandKept(Err(error)) => stay(connection).send(Control::CommandNotKept { error }),
        Event::RestoreLeft(restorer) => stay(connection).send(Control::Saved { restorer }),
        Event::AgentSaved(Ok(restorer)) => {
            let saved = stay(connection).send(Control::Saved { restorer });
            after_pause(execution, saved, records, restorer == Restorer::Wrapper)
        }
        // A wake that crossed the restore it asks for, or reached a wrapper
        // no restore waits for, has nothing left to start. The others are
        // the wait's, which ended before they arrived.
        Event::Wake
        | Event::RecoveryDisabled
        | Event::Proven(_)
        | Event::DoneChecked(_)
        | Event::Queued(_)
        | Event::Elapsed
        | Event::Admitted(_)
        | Event::Settled(_)
        | Event::Resumed(_)
        | Event::HandedOver(_)
        | Event::Woken { .. }
        | Event::WakeDue => stay(connection),
    }
}

/// Stop a running execution as its records ask; an execution that stops
/// already, or has not started, hears the stop once it runs.
fn stop(execution: &Execution, connection: Connection, records: &Records) -> Decision {
    let Phase::Running { prior } = connection.phase else {
        return Decision::stay(connection);
    };
    match stops::choose(execution, records) {
        Chosen::Detach => (Decision::stay(connection))
            .send(Control::Detach)
            .ending(End::Detached),
        Chosen::Stop {
            control,
            cause,
            recovering,
        } => {
            let (asked, halt) = stops::asked(&control);
            let stop = Stop {
                asked,
                prior: prior.is_some(),
                halt,
                recovering,
            };
            let mut ending = connection.ending;
            ending.stop_cause = cause;
            let phase = Phase::Stopping(stop);
            let stopping = Decision::stay(Connection { phase, ending });
            // An update waits for the restore.
            let stopping = match recovering {
                true => stopping.then(Step::Hold(Hold::TryTake)),
                false => stopping,
            };
            stopping.send(control)
        }
    }
}

/// Acknowledge the child the wrapper started, which a resume of the agent
/// here restores.
fn started(connection: Connection, child: StartedChild) -> Decision {
    let Connection { phase, mut ending } = connection;
    ending.started = true;
    ending.memory.started();
    let resuming = ending.resuming.take();
    let phase = match phase {
        Phase::Starting => Phase::Running { prior: None },
        phase => phase,
    };
    let reports = child.reports_status;
    let starting = Decision::stay(Connection { phase, ending });
    let starting = match reports {
        true => starting.then(Step::ReportStatus),
        false => starting,
    };
    starting.then(Step::AcknowledgeStart {
        child,
        resumed_here: resuming.is_some(),
        restored_record: resuming.is_some_and(|resuming| resuming.restored_record),
    })
}

/// Record the wrapper's pause and save its agent, unless the wrapper
/// reattached after the previous daemon saved it, which leaves to record
/// only a pause that daemon had not heard, its `earlier` pause. A wrapper
/// whose own session ended pauses unasked, which stops the agent as a
/// requested pause does.
fn paused(
    execution: &Execution,
    connection: Connection,
    records: &Records,
    report: PauseReport,
    earlier: Option<EarlierPause>,
) -> Decision {
    let Connection { phase, mut ending } = connection;
    let (halt, recovering) = match phase {
        Phase::Stopping(stop) => (stop.halt, stop.recovering),
        _ => (None, false),
    };
    ending.handoff_claimed = true;
    // Named again by the stop's alert once the wrapper finishes without a
    // restore; a restored run reports its own.
    ending.memory.paused(report.memory);
    let cause = ending.stop_cause.clone();
    let phase = Phase::Paused;
    let mut pausing = Decision::stay(Connection { phase, ending });
    if !execution.agent {
        return after_pause(execution, pausing, records, recovering);
    }
    let PauseReport {
        memory,
        ended,
        environment,
    } = report;
    let record = Step::RecordPause {
        memory,
        ended,
        cause,
    };
    match earlier {
        None => {
            let oom_kills = memory.map_or(0, |memory| memory.oom_kills);
            let halt = Halt::reported(halt.as_ref(), ended, oom_kills);
            pausing.connection.phase = Phase::Saving;
            return (pausing.then(record)).then(Step::SaveAgent { halt, environment });
        }
        Some(EarlierPause::Unheard) => pausing = pausing.then(record),
        Some(EarlierPause::Recorded) => {}
    }
    after_pause(execution, pausing, records, recovering)
}

/// Wait for the paused agent's restore when the wrapper restores it, or
/// else let it finish once a protection stop's survivors stopped.
fn after_pause(
    execution: &Execution,
    mut paused: Decision,
    records: &Records,
    recovering: bool,
) -> Decision {
    if recovering {
        return waiting::enter(execution, paused, records);
    }
    paused.connection.phase = Phase::Paused;
    match records.protection() {
        Some(_) => paused.then(Step::StopSurvivors),
        None => paused,
    }
}

/// Refuse the wrapper's request for `error`, which stops its command.
fn refuse(connection: Connection, error: String) -> Decision {
    let (control, cause) = stops::refusal(error);
    let mut ending = connection.ending;
    ending.stop_cause = Some(cause);
    let phase = Phase::Stopping(Stop {
        asked: AskedStop::NotSaving,
        prior: false,
        halt: None,
        recovering: false,
    });
    Decision::stay(Connection { phase, ending }).send(control)
}

/// Whether the wrapper's exit in `phase` ends its agent for a stop, as
/// [`ends_for_stop`] says: the wrapper saved its agent here once it paused,
/// and a reattached wrapper's once its records show the agent saved as
/// stopped, for whichever stop reached it.
fn ends_for_a_stop(phase: &Phase, records: &Records) -> bool {
    let (asked, prior, saved_here) = match phase {
        Phase::Saving | Phase::Paused | Phase::Waiting(_) => (AskedStop::None, false, true),
        Phase::Starting => (AskedStop::None, false, false),
        Phase::Running { prior } => (prior.unwrap_or(AskedStop::None), prior.is_some(), false),
        Phase::Stopping(stop) => (stop.asked, stop.prior, false),
    };
    let saved = saved_here || (prior && records.saved == SavedStop::Paused);
    ends_for_stop(asked, saved)
}
