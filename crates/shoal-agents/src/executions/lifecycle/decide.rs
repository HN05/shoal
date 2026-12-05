//! What each move of an execution's lifecycle does, decided over the phase
//! its record holds, for the writers in `lifecycle` to apply.
use crate::state::ExecutionState;

/// What a stop asked of an execution does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// Record the request with the stopping phase and ask the wrapper: the
    /// wrapper runs its command, or was already asked.
    Record,
    /// Wait for its end: its wrapper already reported its exit, which the
    /// daemon is recording.
    AwaitEnd,
    /// Nothing: no wrapper reports for it, or it is no longer recorded.
    Nothing,
}

/// What a stop of an execution in `phase`, none once it is forgotten, does.
pub fn stop(phase: Option<ExecutionState>) -> Stop {
    match phase {
        Some(ExecutionState::Running | ExecutionState::Stopping) => Stop::Record,
        Some(phase) if phase.completing() => Stop::AwaitEnd,
        Some(_) | None => Stop::Nothing,
    }
}

/// The phase a reattaching wrapper's unknown execution returns to: stopping
/// while the daemon recorded a stop it asked, else running.
pub fn reattached(stop_recorded: bool) -> ExecutionState {
    match stop_recorded {
        true => ExecutionState::Stopping,
        false => ExecutionState::Running,
    }
}

/// The phases a connected execution reaches the completion step `step`
/// from; none when `step` is no completion step. A connection that failed
/// goes straight to verifying.
pub fn completion_sources(step: ExecutionState) -> Option<&'static [ExecutionState]> {
    use ExecutionState::{Finished, Running, Stopping, StoppingSurvivors, Unknown, Verifying};
    match step {
        Finished => Some(&[Running, Stopping]),
        StoppingSurvivors => Some(&[Finished]),
        Verifying => Some(&[Running, Stopping, Finished, StoppingSurvivors]),
        Running | Stopping | Unknown => None,
    }
}

/// The stop asked of a connected execution's wrapper: by its connection,
/// or, for a reattached wrapper, by the previous daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskedStop {
    /// None: an exit ends the agent for a stop only once the wrapper saved
    /// it unasked, as it does when its own session ends.
    None,
    /// A stop that saves the agent, which the wrapper does as it pauses.
    Saving,
    /// A stop that saves nothing, whose end keeps no session either way.
    NotSaving,
}

impl AskedStop {
    /// The stop whose control or request `saves` its agent or not.
    pub fn of(saves: bool) -> Self {
        match saves {
            true => Self::Saving,
            false => Self::NotSaving,
        }
    }
}

/// Whether the wrapper's reported exit ends its agent for a stop, rather
/// than as its own exit, which keeps its session: `saved` says the wrapper
/// saved its agent as stopped. A stop that saves the agent counts only once
/// it was saved, since a wrapper whose command had already exited ignores
/// the stop.
pub fn ends_for_stop(asked: AskedStop, saved: bool) -> bool {
    match asked {
        AskedStop::None | AskedStop::Saving => saved,
        AskedStop::NotSaving => true,
    }
}

#[cfg(test)]
mod tests;
