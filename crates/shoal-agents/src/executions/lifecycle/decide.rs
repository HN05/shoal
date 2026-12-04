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

#[cfg(test)]
mod tests;
