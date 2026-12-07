//! The agent queue. `docs/design/queue.md` covers its admission and order.
pub mod actions;
pub mod agents;
pub mod asleep;
pub mod blockers;
pub mod carrier;
pub mod chats;
pub mod claims;
pub mod commands;
pub mod demand;
pub mod dispatch;
pub mod entries;
pub mod expiry;
pub mod failures;
pub mod gate;
pub mod givers;
pub mod jobs;
pub mod kept_launches;
pub mod limits;
pub mod openings;
pub mod passing;
mod pending;
pub mod placements;
pub mod pooled;
pub mod ranking;
pub mod replay;
pub mod restores;
pub mod room;
pub mod setup_waits;
pub mod slots;
pub mod started;
pub mod state;
pub mod stopped;
pub mod store;
pub mod target;
mod upstream;
pub mod waits;
pub mod wake;
pub mod weight;
pub mod worker;

pub use blockers::Readiness;
pub use dispatch::Start;
pub use state::{AgentQueue, OneShotAdmission, OneShotStop, RestoreLink, Serving};
pub use store::last_seq;
pub use wake::Grant;

#[cfg(test)]
pub(crate) mod tests;
