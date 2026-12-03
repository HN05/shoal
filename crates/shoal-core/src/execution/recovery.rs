//! What lets Shoal restore a stopped agent: the record the daemon keeps of
//! it, what its restore is told, and how its space changed since it ran. A
//! restore command omits the original task and outlives the wrapper.
pub mod carried;
pub mod changes;
mod ending;
mod entries;
mod last_session;
mod record;
mod saved;
mod sessions;
mod stopped;

pub use carried::Carried;
pub use ending::{Ending, StopExt, resumed_prompt};
pub use entries::{SavedEntry, SavedKind, SavedStage, SavedValue};
pub use last_session::LastSessionExt;
pub use record::{RecordExt, Recovery};
pub use saved::{SavedExt, pending_except};
pub use sessions::valid_session;
pub use shoal_protocol::{
    executions::{Copied, HandoffBrief, LastSession, Record, Restorer, Stage, Stop, StoppedAgent},
    saved::{ClaimedSaved, Saved, SavedCommand, SavedSession},
};
pub use stopped::stopped_agents;

#[cfg(test)]
mod tests;
