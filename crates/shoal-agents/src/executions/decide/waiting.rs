//! What an event does to a wrapper that waits for its agent's restore:
//! until its processes are proven stopped and the agent queue admits the
//! restore, or only for the proof after `shoal restart`. Failed ownership
//! checks never authorize a replacement process.
use std::time::Duration;

use shoal_protocol::agent_ends::EndCause;

use super::connected;
use super::connection::{
    Connection, Execution, Phase, Recovery, RecoveryStep, RestartStep, Resuming, Wait,
};
use super::events::{Event, Failure, Resumed};
use super::outcome::{Decision, End, Exit, Hold, Slot, Step, Task};
use super::records::Records;
use super::stops::Cancel;
use crate::control::{Pause, ProtectionExt as _};
use crate::protocol::Control;
use crate::protocol::timing::PROCESS_PROOF_TIMEOUT;

/// How often a waiting restore checks again for survivors it could not stop.
const SURVIVOR_POLL_INTERVAL: Duration = Duration::from_secs(5);

/// How long a restore that what it waits out set back waits before it
/// tries again.
const SETBACK_RETRY_INTERVAL: Duration = Duration::from_secs(30);

/// How soon a wake that came while the agent still stopped tries again.
const WAKE_RETRY_INTERVAL: Duration = Duration::from_secs(1);

/// Wait for the restore of the agent `paused` leaves, which a restart in
/// progress or a protection stop restores. A stop request cancelled one
/// that neither restores.
pub(super) fn enter(execution: &Execution, paused: Decision, records: &Records) -> Decision {
    // An update waits for the restore; other shutdowns hand the wait to
    // the next daemon.
    let mut waiting = paused.then(Step::Hold(Hold::TryTake));
    let wait = if records.restarting() {
        Wait::Restart(RestartStep::Proving)
    } else if let Some(protection) = records.protection() {
        Wait::Recovery(Recovery {
            protection,
            step: RecoveryStep::Proving,
            setback: None,
        })
    } else {
        let cancel = Cancel::requested(records.stop_request());
        return cancelled(execution, waiting, records, cancel);
    };
    waiting.connection.phase = Phase::Waiting(wait);
    // Stop survivors before anything can cancel the restore, so every
    // outcome leaves only processes Shoal cannot stop. The wrapper
    // finishes on each, and the daemon's completion scan decides whether
    // they leave it unknown.
    waiting.then(prove(PROCESS_PROOF_TIMEOUT))
}

pub(super) fn decide(
    execution: &Execution,
    connection: Connection,
    records: &Records,
    event: Event,
) -> Decision {
    let stay = Decision::stay;
    match event {
        Event::Finished { code, error, .. } => {
            let exit = Exit { code, error };
            let stopped = true;
            stay(connection)
                .cleared()
                .ending(End::Finished { exit, stopped })
        }
        // A key on the agent's sleep screen is the user's.
        Event::Wake => (stay(connection))
            .then(Step::RecordInteraction)
            .then(Step::WakeRestore),
        Event::Woken { settled } => {
            let mut woken = stay(connection);
            woken.wake = match settled {
                true => Slot::Clear,
                false => Slot::Set(WAKE_RETRY_INTERVAL),
            };
            woken
        }
        Event::WakeDue => stay(connection).then(Step::WakeRestore),
        Event::StopAsked => {
            let cancel = Cancel::requested(records.stop_request());
            cancelled(execution, stay(connection), records, cancel)
        }
        Event::WaitEnded { .. }
        | Event::Tokens(_)
        | Event::Granted { .. }
        | Event::RestoreLeft(_)
        | Event::Disconnected { .. }
        | Event::Acknowledged(_)
        | Event::CommandKept(_)
        | Event::AgentSaved(_) => connected::decide(execution, connection, records, event),
        Event::Started(_)
        | Event::Paused(_)
        | Event::ReattachedWaiting(_)
        | Event::ChildExited
        | Event::Register { .. }
        | Event::CommandStopped { .. } => stay(connection).ending(End::Failed(
            "unexpected event while the agent waits for its restore".into(),
        )),
        Event::RecoveryDisabled
        | Event::Proven(_)
        | Event::DoneChecked(_)
        | Event::Queued(_)
        | Event::Elapsed
        | Event::Admitted(_)
        | Event::Settled(_)
        | Event::Resumed(_)
        | Event::HandedOver(_)
        // A waiting wrapper neither releases a child nor registers again.
        | Event::ChildReleased(_)
        | Event::Reregistered(_) => match &connection.phase {
            Phase::Waiting(Wait::Restart(step)) => {
                let step = *step;
                restart(execution, connection, records, step, event)
            }
            Phase::Waiting(Wait::Recovery(recovery)) => {
                let recovery = recovery.clone();
                recover(execution, connection, records, recovery, event)
            }
            _ => stay(connection),
        },
    }
}

/// What the result `event` does to the restore of an agent `shoal restart`
/// stopped, at `step`.
fn restart(
    execution: &Execution,
    connection: Connection,
    records: &Records,
    step: RestartStep,
    event: Event,
) -> Decision {
    use RestartStep::{HandingOver, Proving, Resuming, Settling, Surviving};
    let waiting = Decision::stay(connection);
    let failed = |waiting, failure| restore_failed(execution, waiting, records, failure);
    match (step, event) {
        (Proving | Surviving, Event::Proven(Ok(Pause::Paused))) => {
            stepped(waiting, Wait::Restart(Settling))
                .cleared()
                .then(Step::Checkpoint)
                .then(Step::Settle)
        }
        (Proving, Event::Proven(Ok(Pause::Unproven(issue)))) => {
            let surviving = stepped(waiting, Wait::Restart(Surviving));
            survivors_found(execution, surviving, issue)
        }
        (Surviving, Event::Proven(Ok(Pause::Unproven(issue)))) => survivors_remain(waiting, issue),
        (Surviving, Event::Elapsed) => waiting.then(prove(Duration::ZERO)),
        (Settling, Event::Settled(Ok(settled))) => {
            let change = settled.change;
            match settled.in_place {
                true => {
                    stepped(waiting, Wait::Restart(Resuming)).then(Step::ResumeRestarted { change })
                }
                false => {
                    stepped(waiting, Wait::Restart(HandingOver)).then(Step::HandOver { change })
                }
            }
        }
        // A wrapper of any release finishes on the stop that cancels its
        // restore, keeping the agent's record, which a new wrapper restores
        // once this one finished.
        (HandingOver, Event::HandedOver(Ok(()))) => {
            let cancel = Cancel::because(EndCause::RestartsElsewhere);
            cancelled(execution, waiting, records, cancel)
        }
        (Resuming, Event::Resumed(Ok(resumed))) => resume(execution, waiting, records, resumed),
        (Proving | Surviving, Event::Proven(Err(failure)))
        | (Settling, Event::Settled(Err(failure)))
        | (HandingOver, Event::HandedOver(Err(failure)))
        | (Resuming, Event::Resumed(Err(failure))) => failed(waiting, failure),
        _ => waiting,
    }
}

/// What the result `event` does to the restore of an agent protection
/// stopped, as `recovery` stands.
fn recover(
    execution: &Execution,
    connection: Connection,
    records: &Records,
    recovery: Recovery,
    event: Event,
) -> Decision {
    use RecoveryStep::{
        Admitting, CheckingDone, Proving, Queueing, Rechecking, Resuming, SetBack, Surviving,
    };
    let waiting = Decision::stay(connection);
    let protection = recovery.protection.clone();
    let at = |step| {
        Wait::Recovery(Recovery {
            step,
            ..recovery.clone()
        })
    };
    match (recovery.step.clone(), event) {
        (_, Event::RecoveryDisabled) => {
            let cancel = Cancel::because(EndCause::RecoveryDisabled);
            cancelled(execution, waiting, records, cancel)
        }
        (Proving, Event::Proven(Ok(pause))) => {
            stepped(waiting, at(CheckingDone(pause))).then(Step::DoneCancels { protection })
        }
        (CheckingDone(_) | Rechecking(_), Event::DoneChecked(Ok(true))) => cancelled(
            execution,
            waiting,
            records,
            Cancel::because(EndCause::WorkDone),
        ),
        // Take a place in the agent queue as the agent stops, so restores
        // and launches start in the order they arrived.
        (CheckingDone(pause), Event::DoneChecked(Ok(false))) => {
            stepped(waiting, at(Queueing(pause))).then(Step::QueueRestore)
        }
        (Queueing(Pause::Paused), Event::Queued(Ok(())))
        | (Surviving, Event::Proven(Ok(Pause::Paused))) => admit(waiting, at(Admitting)),
        (Queueing(Pause::Unproven(issue)), Event::Queued(Ok(()))) => {
            survivors_found(execution, stepped(waiting, at(Surviving)), issue)
        }
        (Surviving, Event::Proven(Ok(Pause::Unproven(issue)))) => survivors_remain(waiting, issue),
        (Surviving, Event::Elapsed) => waiting.then(prove(Duration::ZERO)),
        (SetBack, Event::Elapsed) => {
            stepped(waiting, at(Proving)).then(prove(PROCESS_PROOF_TIMEOUT))
        }
        (Admitting, Event::Admitted(Ok(grant))) => {
            let admitted = waiting.then(Step::Hold(Hold::Take));
            if recovery.protection.follows_overload_recovery() && !records.recovery_enabled {
                let failure = Failure {
                    error: "overload recovery was disabled while the agent waited".into(),
                    waits_out: false,
                };
                return set_back(execution, admitted, records, recovery, failure);
            }
            stepped(admitted, at(Rechecking(grant))).then(Step::DoneCancels { protection })
        }
        (Rechecking(grant), Event::DoneChecked(Ok(false))) => {
            stepped(waiting, at(Resuming)).then(Step::ResumeAdmitted { grant, protection })
        }
        (Resuming, Event::Resumed(Ok(resumed))) => resume(execution, waiting, records, resumed),
        (Proving | Surviving, Event::Proven(Err(failure)))
        | (CheckingDone(_) | Rechecking(_), Event::DoneChecked(Err(failure)))
        | (Queueing(_), Event::Queued(Err(failure)))
        | (Admitting, Event::Admitted(Err(failure)))
        | (Resuming, Event::Resumed(Err(failure))) => {
            set_back(execution, waiting, records, recovery, failure)
        }
        _ => waiting,
    }
}

/// Wait at `wait`.
fn stepped(mut waiting: Decision, wait: Wait) -> Decision {
    waiting.connection.phase = Phase::Waiting(wait);
    waiting
}

fn prove(patience: Duration) -> Step {
    Step::Prove { patience }
}

/// Wait at `admitting` until the agent queue admits the restore, once
/// every process the agent left has stopped writing. The wait may last
/// indefinitely, such as for an update or for a heavy slot a machine never
/// frees, so it lets a daemon update through, which hands the wait to the
/// next daemon as other shutdowns do, and takes the hold back before the
/// agent resumes.
fn admit(waiting: Decision, admitting: Wait) -> Decision {
    stepped(waiting, admitting)
        .then(Step::Checkpoint)
        .then(Step::Hold(Hold::Release))
        .waiting_on(Task::Admit)
}

/// The restore must not start beside the processes `issue` names, which
/// survived: tell the user and the wrapper's terminal once what it waits
/// for, and look again.
fn survivors_found(execution: &Execution, surviving: Decision, issue: String) -> Decision {
    let notified = surviving.then(Step::NotifyRestoreWaits {
        issue: issue.clone(),
    });
    let told = match execution.hears_restore_waits {
        true => notified.then(Step::Tell(Control::RestoreWaits { issue })),
        false => notified,
    };
    told.waiting_on(Task::Sleep(SURVIVOR_POLL_INTERVAL))
}

/// Tell a restart's requests what `issue` holds its restore back for now,
/// and look again.
fn survivors_remain(surviving: Decision, issue: String) -> Decision {
    (surviving)
        .then(Step::RestartWaits { issue })
        .waiting_on(Task::Sleep(SURVIVOR_POLL_INTERVAL))
}

/// Resume the agent as `resumed` says, unless a stop cancelled its restore
/// first.
fn resume(
    execution: &Execution,
    waiting: Decision,
    records: &Records,
    resumed: Option<Resumed>,
) -> Decision {
    let Some(resumed) = resumed else {
        let cancel = Cancel::requested(records.stop_request());
        return cancelled(execution, waiting, records, cancel);
    };
    let mut resuming = waiting.cleared();
    let restored_record = resumed.saved.is_some();
    resuming.connection.phase = Phase::Starting;
    let ending = &mut resuming.connection.ending;
    ending.resuming = Some(Resuming { restored_record });
    ending.handoff_claimed = false;
    resuming.then(Step::Resume(resumed))
}

/// Try again after a setback the restore waits out, logging each kind once
/// rather than on every attempt while it lasts, or else cancel the restore.
fn set_back(
    execution: &Execution,
    waiting: Decision,
    records: &Records,
    recovery: Recovery,
    failure: Failure,
) -> Decision {
    if !failure.waits_out {
        return restore_failed(execution, waiting, records, failure);
    }
    let logged = match recovery.setback.as_ref() == Some(&failure.error) {
        true => waiting,
        false => waiting.then(Step::Log(format!(
            "agent recovery tries again: {}",
            failure.error
        ))),
    };
    let setback = Recovery {
        step: RecoveryStep::SetBack,
        setback: Some(failure.error),
        ..recovery
    };
    stepped(logged, Wait::Recovery(setback)).waiting_on(Task::Sleep(SETBACK_RETRY_INTERVAL))
}

/// Cancel the restore for `failure`.
fn restore_failed(
    execution: &Execution,
    waiting: Decision,
    records: &Records,
    failure: Failure,
) -> Decision {
    let logged = waiting.then(Step::Log(format!(
        "agent recovery cancelled: {}",
        failure.error
    )));
    let cause = EndCause::RestoreFailed {
        error: failure.error,
    };
    cancelled(execution, logged, records, Cancel::because(cause))
}

/// End the wait as `cancel` says. A restart that a stop someone requested
/// did not cancel, and that no new wrapper carries on, fails. A wrapper
/// that outlives the daemon's shutdown detaches, and the next daemon
/// continues the wait once it reattaches.
fn cancelled(
    execution: &Execution,
    waiting: Decision,
    records: &Records,
    cancel: Cancel,
) -> Decision {
    let restarting = matches!(waiting.connection.phase, Phase::Waiting(Wait::Restart(_)));
    let mut ended = waiting.cleared();
    if restarting && !cancel.requested && cancel.cause != Some(EndCause::RestartsElsewhere) {
        let reason = (cancel.cause.as_ref())
            .map_or_else(|| "the restart was cancelled".into(), ToString::to_string);
        ended = ended.then(Step::FailRestart { reason });
    }
    if execution.reattach && records.shutting_down {
        return ended.send(Control::Detach).ending(End::Detached);
    }
    ended.connection.ending.restore_cancelled = cancel.unrequested_cause().cloned();
    ended.connection.phase = Phase::Paused;
    ended.send(cancel.control())
}
