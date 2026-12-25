mod connected;
mod connection;
mod events;
pub mod exit;
mod outcome;
mod records;
mod renumbering;
mod stops;
mod waiting;

pub use connection::{
    Connection, Ending, Execution, Listen, Phase, Recovery, RecoveryStep, ReportedMemory,
    RestartStep, Resuming, Stop, Wait,
};
pub use events::{EarlierPause, Event, Failure, PauseReport, Resumed, Settled, StartedChild};
pub use outcome::{Decision, End, Exit, Hold, Slot, Step, Task};
pub use records::{Records, SavedStop};
pub use renumbering::Numbering;
pub use stops::{AskedStop, Cancel, ends_for_stop};

pub fn decide(
    execution: &Execution,
    connection: Connection,
    records: &Records,
    event: Event,
) -> Decision {
    match connection.phase {
        Phase::Waiting(_) => waiting::decide(execution, connection, records, event),
        _ => connected::decide(execution, connection, records, event),
    }
}

#[cfg(test)]
mod tests;
