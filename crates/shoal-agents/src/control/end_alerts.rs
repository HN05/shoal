use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::space_names::SpaceSelector;

pub mod decide;

use crate::executions::decide::Records;
use crate::executions::decide::exit::AgentEnd;
use crate::model::Protection;
use decide::{End, Exit, Restore, SpaceState, Stop, StopEnd, Stopped};

pub(crate) fn exit_alert(
    (space, execution): (&crate::model::Space, &ExecutionId),
    agent: &crate::agent::Agent,
    end: &AgentEnd,
    done: bool,
) -> Option<decide::Alert> {
    let stop = end.stop.as_ref().map(|stop| StopEnd {
        execution,
        cause: &stop.cause,
        restore_cancelled: stop.restore_cancelled.as_ref(),
        recovery_record: stop.recovery_record,
    });
    let exit = Exit {
        agent,
        space: space.number,
        worktree: space.worktree().is_some(),
        exit_code: end.code,
        complete: end.complete,
        oom_kills: end.oom_kills,
        stop,
        announced_removal: end.announced_removal,
    };
    let state = SpaceState {
        done,
        ..SpaceState::default()
    };
    decide::alert(&End::Exit(exit), state)
}

pub(crate) struct Pause<'a> {
    pub agent: &'a crate::agent::Agent,
    pub execution: &'a ExecutionId,
    pub space: &'a SpaceSelector,
    pub records: &'a Records,
    pub resume: bool,
    pub recovery: bool,
    /// Protection tries for every stop but a disk stop, whose signal does not
    /// wait for it.
    pub handoff_tried: bool,
}

pub(crate) fn pause_alert(pause: &Pause<'_>, state: SpaceState) -> Option<decide::Alert> {
    let (protection, restore) = paused_for(pause)?;
    let stop = Stop {
        agent: pause.agent,
        execution: pause.execution,
        space: pause.space,
        protection: &protection,
        stopped: Stopped::of(&protection.cause, protection.between_turns),
        restore,
        handoff_saved: !pause.handoff_tried || pause.records.saved.holds_agent(),
    };
    decide::alert(&End::Stop(stop), state)
}

/// A stop the store could not record arrives as the stop request it sent.
fn paused_for(pause: &Pause<'_>) -> Option<(Protection, Restore)> {
    if let Some(protection) = pause.records.protection() {
        let restore = Restore::of(&protection, pause.resume, pause.recovery);
        return Some((protection, restore));
    }
    match pause.records.stop_request()?.cause {
        EndCause::Unrecorded { cause } => {
            let protection = Protection {
                cause: *cause,
                between_turns: false,
            };
            Some((protection, Restore::Unrecorded))
        }
        _ => None,
    }
}

pub(crate) fn reads_waits(protection: &Protection) -> bool {
    Stopped::of(&protection.cause, protection.between_turns) == Stopped::BetweenTurns
}
