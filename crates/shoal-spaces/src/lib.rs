//! The spaces subsystem of the daemon: workspaces, chats and the tree they
//! form. See `docs/design/spaces.md`.
use shoal_core::process::identity::Inventories;
use shoal_daemon_base::claims::Claims;
use shoal_daemon_base::forge_access::ForgeAccess;
use shoal_daemon_base::operations::Operations;
use shoal_daemon_base::slow_record::SlowRecord;
use std::sync::Arc;

use shoal_coordination::{alerts, approvals, edits, scope, threads};
use shoal_core::{
    agents, caches, config, daemon_handoff, daemon_owner, env, execution, fetched_copies, fsutil,
    hooks, paths, presets, process, refusal, removal, repository, shoal_dirs, start_plan, transfer,
    workers,
};
use shoal_daemon_base::{
    blockers, config_state::ConfigState, events, file_access, file_access::FileAccess, frames,
    gates::Gates, jobs, log, notifications, notifications::Notifications, signals::Signals, stops,
};
use shoal_forge_types as forge;
use shoal_git as git;
use shoal_protocol::{agent, item_numbers, links, model, protocol, state, time, validate};
use shoal_store::{self as store, Store};
use shoal_terminal as terminal;
use shoal_terminal::sessions;

pub use migrations::SCHEMA;

pub mod absorb;
pub mod accesses;
pub mod acp_sessions;
pub mod admission_inputs;
pub mod agent_peaks;
pub mod alerting;
mod byte_streams;
pub mod carried_commits;
pub mod carried_sessions;
pub mod chat_marks;
pub mod chats;
pub mod cleanup;
pub mod completion_cleanup;
pub mod conversions;
pub mod coordinated;
pub mod daemon;
pub mod directory_changes;
mod executions;
pub mod follow_ups;
pub mod hook_settings;
pub mod hub_moves;
pub mod imported_sessions;
pub mod inspection;
pub mod item_claims;
mod labels;
pub mod launches;
pub mod leftovers;
pub mod lifecycle;
mod listing;
pub use listing::SpaceReader;
mod machine_work;
pub mod merges;
mod migrations;
pub mod moves;
pub mod opened_elsewhere;
mod operations;
pub mod ownership;
pub mod preparations;
mod private_caches;
pub mod progress;
pub mod quarantine;
pub mod reads;
pub mod ready_marks;
pub mod recovery;
pub mod removed_operations;
pub mod removing;
pub mod replicas;
pub mod restore;
pub mod space_operations;
pub mod space_processes;
pub mod spaces;
pub mod starts;
pub mod startup_audit;
pub mod target_checks;
pub mod tasks;
pub mod tmp_dirs;
pub mod tree;
pub mod unmerges;
pub mod untracked;
pub mod workspace;
pub mod workspace_files;
pub mod workspace_usage;
mod worktree_merges;
pub mod worktree_numbers;
pub(crate) mod worktree_removals;
mod worktree_selection;
pub mod worktree_sync;

#[cfg(test)]
mod specs;
#[cfg(test)]
mod stand_in;

pub struct Spaces {
    pub store: Store,
    pub gates: Arc<Gates>,
    pub slow_record: Arc<SlowRecord>,
    pub claims: Arc<Claims>,
    pub config: Arc<ConfigState>,
    pub notifications: Arc<Notifications>,
    pub signals: Arc<Signals>,
    pub paths: paths::Paths,
    pub file_access: Arc<FileAccess>,
    forges: Arc<ForgeAccess>,
    operations: Arc<Operations>,
    pub inventories: Inventories,
    pub cleanup_health: cleanup::CleanupHealth,
    pub idle_sleep_health: cleanup::CleanupHealth,
    pub cleanup_removals: cleanup::Removed,
    pub publications: progress::Publications,
    pub usage: workspace::usage::Usage,
    pub leftovers: leftovers::Leftovers,
    pub relocating: conversions::SpaceMarks,
    /// Those a conversion gives a worktree, until its preparation is recorded,
    /// which may follow a worktree that is ready already. A daemon that exits
    /// before then leaves none to wait for.
    opening_worktrees: conversions::SpaceMarks,
    pub space_removals: removing::Removing,
    pub completed_owners: removing::Removing,
    grace_pass: Arc<cleanup::grace::GracePass>,
    pub carried_holds: carried_commits::CarriedHolds,
    pub changed_files: workspace::conflicts::between_spaces::ChangedFiles,
    pending_prunes: workspace::checkpoints::PendingPrunes,
    /// Received files come one at a time, since one file that comes twice at
    /// once would come to one path.
    receiving: tokio::sync::Mutex<()>,
    making_replicas: replicas::making::Making,
    syncing: worktree_sync::Syncing,
    move_steps: Arc<moves::WorkerSteps>,
    /// The move taking them restores none of their agents. A restart forgets
    /// them, and the hub asks again at the next link.
    retiring_after_moves:
        std::sync::Mutex<std::collections::HashSet<shoal_ids::space_ids::SpaceId>>,
    arriving_moves: hub_moves::arrivals::Moves,
    arriving_takeovers: hub_moves::arrivals::Takeovers,
    pub session_feeds: spaces::following::feeds::Feeds,
    pub records: Arc<dyn daemon::Records>,
}

impl Spaces {
    #[expect(
        clippy::too_many_arguments,
        reason = "what the spaces share with the daemon's other subsystems"
    )]
    pub fn new(
        store: Store,
        gates: Arc<Gates>,
        slow_record: Arc<SlowRecord>,
        claims: Arc<Claims>,
        config: Arc<ConfigState>,
        notifications: Arc<Notifications>,
        signals: Arc<Signals>,
        paths: paths::Paths,
        file_access: Arc<FileAccess>,
        forges: Arc<ForgeAccess>,
        operations: Arc<Operations>,
        inventories: Inventories,
        space_removals: removing::Removing,
        records: Arc<dyn daemon::Records>,
    ) -> Self {
        Self {
            store,
            gates,
            slow_record,
            claims,
            config,
            notifications,
            signals,
            paths,
            file_access,
            forges,
            operations,
            inventories,
            cleanup_health: Default::default(),
            idle_sleep_health: cleanup::CleanupHealth::of("Idle sleep"),
            cleanup_removals: Default::default(),
            publications: Default::default(),
            usage: Default::default(),
            leftovers: Default::default(),
            relocating: Default::default(),
            opening_worktrees: Default::default(),
            space_removals,
            completed_owners: Default::default(),
            grace_pass: Default::default(),
            carried_holds: Default::default(),
            changed_files: Default::default(),
            pending_prunes: Default::default(),
            receiving: Default::default(),
            making_replicas: Default::default(),
            syncing: Default::default(),
            move_steps: Default::default(),
            retiring_after_moves: Default::default(),
            arriving_moves: Default::default(),
            arriving_takeovers: Default::default(),
            session_feeds: Default::default(),
            records,
        }
    }
}

#[cfg(test)]
shoal_core::prepare_test_process!();

#[cfg(test)]
mod helper_tests {
    shoal_core::helper_tests!();
}
