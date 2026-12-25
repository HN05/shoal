use crate::state::ExecutionState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Record,
    AwaitEnd,
    Nothing,
}

pub fn stop(phase: Option<ExecutionState>) -> Stop {
    match phase {
        Some(ExecutionState::Running | ExecutionState::Stopping) => Stop::Record,
        Some(phase) if phase.completing() => Stop::AwaitEnd,
        Some(_) | None => Stop::Nothing,
    }
}

pub fn reattached(stop_recorded: bool) -> ExecutionState {
    match stop_recorded {
        true => ExecutionState::Stopping,
        false => ExecutionState::Running,
    }
}

/// A connection that failed goes straight to verifying.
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
