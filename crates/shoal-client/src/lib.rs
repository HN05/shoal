//! What apps use Shoal through: the connection to the daemon, an operation
//! for each request, the handles that read from a connection, and what the
//! `shoal` command prints. The types the protocol carries are
//! `shoal-protocol`'s.

pub mod agent_updates;
pub mod agents;
pub mod alerts;
pub mod approvals;
pub mod apps;
pub mod assignments;
pub mod attaching;
pub mod blockers;
pub mod branches;
pub mod caffeine;
pub mod change_log;
pub mod chats;
pub mod ci;
mod clock;
pub mod config;
pub mod connection;
pub mod conversions;
pub mod demos;
pub mod devices;
pub mod diffs;
pub mod edits;
pub mod entity_views;
pub mod events;
#[cfg(not(target_arch = "wasm32"))]
pub mod executions;
pub mod files;
pub mod following;
pub mod forge_reads;
pub mod gateway;
pub mod hub;
pub mod items;
pub mod launches;
pub mod leases;
pub mod live_views;
pub mod log;
pub mod merging;
pub mod named_items;
pub mod operations;
pub mod output;
pub mod overviews;
pub mod pause;
pub mod permissions;
pub mod places;
pub mod platform;
pub mod preparation;
pub mod progress;
pub mod queue;
pub mod recovery;
pub mod removal;
pub mod repositories;
pub mod reviews;
pub mod saved;
pub mod skills;
pub mod sleep;
pub mod slow_units;
pub mod spaces;
pub mod stalls;
pub mod stopping;
pub mod subscriptions;
#[cfg(test)]
mod test_daemon;
pub mod threads;
pub mod transcripts;
pub mod transfer;
pub mod triggers;
pub mod view_paths;
pub mod views;
pub mod watches;
pub mod workspaces;

pub use shoal_forge_types as forge;

#[cfg(test)]
shoal_core::prepare_test_process!();
