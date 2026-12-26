//! The agent queue. `docs/design/queue.md` covers its admission and order.
pub mod actions;
pub mod agents;
pub mod asleep;
pub mod blockers;
pub mod cache_needs;
pub mod cancelled_restores;
pub mod carrier;
pub mod chats;
pub mod claims;
pub mod commands;
pub mod concurrency;
pub mod demand;
pub mod dispatch;
mod displacers;
pub mod entries;
pub mod entry_waits;
mod exclusive;
pub mod expiry;
pub mod failures;
pub(crate) mod firings;
mod forecast;
pub mod gate;
pub mod givers;
pub mod held_jobs;
pub mod job_counts;
pub mod jobs;
pub mod kept_launches;
pub mod limits;
pub mod openings;
pub mod passing;
mod pending;
mod per_job;
pub mod placements;
pub mod pooled;
pub mod profiles;
pub mod ranking;
pub mod replay;
mod reservations;
pub mod restores;
pub mod restores_here;
pub mod room;
mod seed_first;
pub mod setup_waits;
pub mod slots;
pub mod started;
pub mod state;
pub mod stopped;
pub mod store;
pub mod target;
pub mod timeline;
mod upstream;
pub mod waits;
pub mod wake;
pub mod weight;
pub mod won;
pub mod worker;

pub use blockers::Readiness;
pub use dispatch::Start;
pub use state::{
    AgentQueue, Ending, LongRun, OneShotAdmission, OneShotStop, Place, RestoreLink, Serving,
};
pub use store::last_number;
pub use wake::Grant;

#[cfg(test)]
pub(crate) mod tests;
