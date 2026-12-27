//! What the agents need of the rest of the daemon, one interface per
//! capability of the subsystem that provides it.
use crate::queue::cache_needs::CacheNeeds;
use crate::queue::wake::StillBlocked;
use crate::queue::wake::UpdateCheck;
use shoal_store::{Read, State, Write};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::{
    ai::SkillDirectory,
    config::{Effective, repo::NeededCache},
    hooks::HookKind,
    process::load::WorkLimit,
};
use shoal_daemon_base::{
    alerts::{About, AlertKind},
    attestations::Attestable,
    callers::{Caller, reach::Need},
    claims::Claim,
    foreign_follow_ups::ForeignFollowUps,
    jobs::{JobCost, JobStop},
    stops::HandoverHold,
};
use shoal_forge_types::items::{issue::IssueDetails, link::LinkKind, reference::ItemInput};
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, queue_entry_ids::QueueEntryId,
    repository_ids::RepositoryId, space_ids::SpaceId, worktree_ids::WorktreeId,
};
use shoal_interface_derive::interface;
use shoal_protocol::protocol::ItemContext;
use shoal_protocol::{
    agent::Agent,
    approvals::{ApprovalRequest, Released},
    config::{
        modes::ModeName,
        permissions::{PermissionChange, PermissionsConfig},
    },
    hub::directory::{Listed, SpacesAway},
    hub::packages::{Handed, Handing, Leaving},
    item_numbers::ItemNumber,
    model::{
        Completion, MergeOptions, MergePlan, OpenedWorkspace, PortReservation, PreparationWait,
        QueueEntry, QueueRequest, Relation, Repository, RunningBuild, Space, Workspace,
        WorkspaceUsage,
    },
    priority::Priority,
    progress::Progress,
    protocol::ScopeMemory,
    runs::{CommandKey, Configured},
    space_names::{SpaceName, SpaceSelector},
    state::WorkspaceState,
};
use shoal_refs::CommitId;
use shoal_schedule::{
    snapshot::Snapshot,
    stopping::{RunningDemo, RunningJob},
};
use shoal_store::lifecycle::{Generation, Reservation};
use shoal_store::operations::OperationId;
use shoal_store::tree::OwnAgents;
use tokio::sync::watch;

use crate::{
    execution_connection::RecordChange,
    model::QueuedJob,
    queue::job_counts::JobActivity,
    queue::pooled::{ClaimedWork, PoolClaim, PooledOffer},
};

/// The rest of the daemon, which each operation that reaches beyond the
/// agents takes, as one interface per capability.
pub trait Daemon: Send + Sync {
    fn spaces(&self) -> &dyn Spaces;
    fn chats(&self) -> &dyn Chats;
    fn completions(&self) -> &dyn Completions;
    fn processes(&self) -> &dyn Processes;
    fn hooks(&self) -> &dyn Hooks;
    fn checkpoints(&self) -> &dyn Checkpoints;
    fn lifecycles(&self) -> &dyn Lifecycles;
    fn openings(&self) -> &dyn Openings;
    fn conversions(&self) -> &dyn Conversions;
    fn merges(&self) -> &dyn Merges;
    fn turns(&self) -> &dyn Turns;
    fn usage(&self) -> &dyn Usage;
    fn repositories(&self) -> &dyn Repositories;
    fn settings(&self) -> &dyn Settings;
    fn alerts(&self) -> &dyn Alerts;
    fn approvals(&self) -> &dyn Approvals;
    fn scope(&self) -> &dyn Scope;
    fn permissions(&self) -> &dyn Permissions;
    fn demos(&self) -> &dyn Demos;
    fn viewers(&self) -> &dyn Viewers;
    fn terminals(&self) -> &dyn Terminals;
    fn links(&self) -> &dyn Links;
    fn jobs(&self) -> &dyn Jobs;
    fn job_admission(&self) -> &dyn JobAdmission;
    fn job_stops(&self) -> &dyn JobStops;
    fn leases(&self) -> &dyn Leases;
    fn memory(&self) -> &dyn Memory;
    fn handovers(&self) -> &dyn Handovers;
    fn elsewhere(&self) -> &dyn Elsewhere;
    fn ranking(&self) -> &dyn Ranking;
    fn pool(&self) -> &dyn Pool;
    fn skills(&self) -> &dyn Skills;
    fn attestations(&self) -> &dyn Attestations;
    fn runners(&self) -> &dyn Runners;
    fn preparations(self: Arc<Self>) -> Arc<dyn Preparations>;
}

/// The runners that run `shoal run` commands their callers handed over.
#[interface]
pub trait Runners: Send + Sync {
    /// Start the runner `start` describes, detached from the daemon.
    fn start_runner(
        &self,
        start: crate::handed_runs::RunnerStart<'_>,
    ) -> Result<crate::handed_runs::Runner>;
}

/// The CI checks that runs of configured commands attest.
#[interface]
pub trait Attestations: Send + Sync {
    /// The check a run of `command` that `caller` asked for in the space
    /// `space` attests once it succeeds, read as the run starts; none when
    /// it attests nothing.
    fn attestable<'a>(
        &'a self,
        caller: &'a Caller,
        space: &'a SpaceId,
        command: &'a CommandKey,
        configured: Option<&'a Configured>,
    ) -> BoxFuture<'a, Option<Attestable>>;

    /// Whether the run of `attestable`, which just ended, still attests:
    /// its workspace is at the commit the run began at, with nothing
    /// uncommitted.
    fn still_attests<'a>(&'a self, attestable: &'a Attestable) -> BoxFuture<'a, bool>;

    /// Attest the check of `attestable`, whose run succeeded and still
    /// attests.
    fn attest(&self, attestable: Attestable) -> BoxFuture<'_, ()>;
}

/// The spaces agents run in.
#[interface]
pub trait Spaces: Send + Sync {
    /// The workspace or chat `selector` names, by ID or name.
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>>;

    /// The ID of the space `space` returns, without loading it.
    fn select_space_id<'a>(&'a self, selector: &'a SpaceSelector)
    -> BoxFuture<'a, Result<SpaceId>>;

    fn space_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>>;

    /// The variables the space `id` gives the processes it runs, as an
    /// external caller's get them; its worktree must be ready.
    fn space_environment<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<std::collections::BTreeMap<String, String>>>;

    fn space_exists<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    /// The spaces of this machine.
    fn present_spaces(&self) -> BoxFuture<'_, Result<Vec<Space>>>;

    /// The workspace `selector` names, refusing a chat.
    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>>;

    /// The worktree `worktree` as the space `id` reaches it through its
    /// write access, whether or not the space works there. Refuses a
    /// worktree the space only reads or cannot reach.
    fn written_workspace<'a>(
        &'a self,
        id: &'a SpaceId,
        worktree: &'a WorktreeId,
    ) -> BoxFuture<'a, Result<Workspace>>;

    /// The worktree `worktree` as the space `id` sets it up: one it writes,
    /// or a replica it has any access to.
    fn prepared_workspace<'a>(
        &'a self,
        id: &'a SpaceId,
        worktree: &'a WorktreeId,
    ) -> BoxFuture<'a, Result<Workspace>>;

    fn workspace_paths(&self) -> BoxFuture<'_, Result<Vec<PathBuf>>>;

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>>;

    /// Returns the name the space had before.
    fn rename_space<'a>(
        &'a self,
        id: &'a SpaceId,
        name: &'a SpaceName,
    ) -> BoxFuture<'a, Result<Option<SpaceName>>>;

    /// The agent the space `id` runs, or last ran, as recorded.
    fn agent_of<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Agent>>>;

    /// The priority a launch of `request` in `repository` takes.
    fn launch_priority<'a>(
        &'a self,
        request: &'a QueueRequest,
        repository: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Option<Priority>>>;

    /// Record that the space `id` was used now.
    fn touch<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()>;

    /// The memory and CPU the workspace `id` used last.
    fn workspace_usage(&self, id: &SpaceId) -> Option<WorkspaceUsage>;
}

/// Where chats run, and the repositories they belong to.
#[interface]
pub trait Chats: Send + Sync {
    fn chat_repository<'a>(&'a self, chat: &'a Space) -> BoxFuture<'a, Result<Option<Repository>>>;

    fn chat_checkout_path<'a>(&'a self, chat: &'a Space) -> BoxFuture<'a, Result<PathBuf>>;

    /// The temporary directory of `chat`, of `repository` where it has one.
    fn chat_tmp_dir(
        &self,
        repository: Option<&Repository>,
        chat: &Space,
    ) -> Result<Option<PathBuf>>;
}

/// What spaces record of their work: its completion, progress and
/// blockers.
#[interface]
pub trait Completions: Send + Sync {
    /// The completion `shoal done` recorded for the space `id`.
    fn completion<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Completion>>>;

    /// Prepare the restore of a stopped agent of the space `id` that may
    /// withdraw its completion, before the restore takes the queue gate.
    fn prepare_reopen<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Reopening>>;

    /// Run the follow-ups of [`CompletionRecords::reopen_for_resume`] once
    /// the restore that withdrew the completion committed.
    fn follow_up_reopen(&self, follow_ups: ForeignFollowUps) -> BoxFuture<'_, ()>;

    fn space_blocked<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;
}

/// What a restore of a stopped agent that may withdraw its space's
/// completion holds from before it takes the queue gate until it commits.
pub struct Reopening {
    /// The space's item claim, which recording a completion holds too,
    /// where a completion was recorded.
    pub claim: Option<Claim>,
    /// The space, unless a recorded completion stays because the space's
    /// worktree is not proven its own.
    pub space: Option<Space>,
}

/// The completions the agents withdraw in their own transactions.
#[interface]
pub trait CompletionRecords: Send + Sync {
    /// Withdraw, in `tx`, the completion of `space`, whose stopped agent the
    /// transaction restores, and reopen the threads it closed. A space
    /// without a completion, or whose state refuses the withdrawal, keeps
    /// it.
    fn reopen_for_resume(&self, tx: &Write<'_>, space: &Space) -> Result<ForeignFollowUps>;
}

/// The processes of spaces that Shoal does not track as executions.
#[interface]
pub trait Processes: Send + Sync {
    /// Stop the untracked processes of the workspace or chat `selector`
    /// names, as `shoal stop` does, other than process `requester` and the
    /// processes that started it, returning how many it stopped.
    fn stop_untracked_processes<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        requester: Option<u32>,
    ) -> BoxFuture<'a, Result<usize>>;

    /// Acknowledge the leftover processes `pids` that the agent of the
    /// space `selector` names was told of.
    fn acknowledge_leftovers<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        pids: &'a [u32],
    ) -> BoxFuture<'a, Result<()>>;

    /// Clear `execution`, which a daemon restart or a stop Shoal could not
    /// prove left unknown in the workspace `id`, once a repair proves that
    /// none of its processes remain; whether it cleared it.
    fn prove_execution_ended<'a>(
        &'a self,
        id: &'a SpaceId,
        execution: &'a ExecutionId,
    ) -> BoxFuture<'a, Result<bool>>;
}

/// The hooks spaces run around their agents.
#[interface]
pub trait Hooks: Send + Sync {
    /// Run `hooks.post_agent_exit` where the agent of `space` worked, for
    /// `agent`, which exited with `exit_code` and, as `complete` says, ended
    /// its work, unless a removal has the space, which runs its own hooks.
    fn run_agent_exit_hook<'a>(
        &'a self,
        space: &'a Space,
        agent: &'a Agent,
        exit_code: Option<i32>,
        complete: bool,
    ) -> BoxFuture<'a, Result<()>>;

    /// The hook of `kind` `workspace` runs, when it has one.
    fn workspace_hook<'a>(
        &'a self,
        workspace: &'a Workspace,
        kind: HookKind,
    ) -> BoxFuture<'a, Result<Option<PathBuf>>>;
}

/// The checkpoints spaces keep.
#[interface]
pub trait Checkpoints: Send + Sync {
    /// Keep a checkpoint of the workspace `id` after its agent exited.
    fn checkpoint_after_agent<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()>;
}

/// The lifecycles of workspaces, which an execution waits out and holds.
#[interface]
pub trait Lifecycles: Send + Sync {
    /// Fail the worktree with `error` while its preparation, or the setup
    /// that just failed, holds it.
    fn fail_preparation<'a>(
        &'a self,
        worktree: &'a WorktreeId,
        error: String,
    ) -> BoxFuture<'a, Result<()>>;

    /// Hold the workspace `id` in `state` until the reservation is released.
    fn reserve_lifecycle<'a>(
        &'a self,
        id: &'a SpaceId,
        state: WorkspaceState,
    ) -> BoxFuture<'a, Result<Reservation>>;

    /// Return the workspace `reservation` holds to the state it had, with
    /// `error`.
    fn release_lifecycle(
        &self,
        reservation: Reservation,
        error: Option<String>,
    ) -> BoxFuture<'_, Result<()>>;

    /// Whether a lifecycle operation held the worktree since `seen`.
    fn reserved_since<'a>(
        &'a self,
        worktree: &'a WorktreeId,
        seen: Option<Generation>,
    ) -> BoxFuture<'a, Result<bool>>;

    /// How many times the lifecycle of the worktree changed.
    fn lifecycle_generation<'a>(
        &'a self,
        worktree: &'a WorktreeId,
    ) -> BoxFuture<'a, Result<Generation>>;

    fn check_lifecycle<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    /// Wait until no lifecycle operation that passes holds the worktree,
    /// refusing once `wanted` does; the generation it waited for.
    fn await_reservation_end<'a>(
        &'a self,
        worktree: &'a WorktreeId,
        wanted: &'a (dyn Fn() -> Result<()> + Send + Sync),
    ) -> BoxFuture<'a, Result<Generation>>;

    fn ensure_no_pending_rename<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    /// Refuse `workspace` unless its worktree is verifiably its own.
    fn verify_worktree<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<()>>;
}

/// What opens a workspace for an agent the queue admits.
#[interface]
pub trait Openings: Send + Sync {
    /// Reopen the workspace `selector` names, recreating its worktree.
    fn reopen_workspace<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<OpenedWorkspace>>;

    /// Bring `workspace`, which an agent is admitted to, up to date.
    fn refresh_admitted<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, ()>;

    /// Tell whoever receives the events of `space` of the `warnings` its
    /// start left.
    fn tell_start_warnings<'a>(
        &'a self,
        space: &'a Space,
        warnings: &'a [String],
    ) -> BoxFuture<'a, ()>;
}

/// The conversions that hand a space's agent over to its new place.
#[interface]
pub trait Conversions: Send + Sync {
    /// Record a stop of the space `id` before it claims the space's
    /// hand-over: keep the agent a conversion hands over down until
    /// `shoal resume` when the stop `holds` it, and wait until the worktree
    /// a conversion makes exists or failed.
    fn begin_converting_stop<'a>(
        &'a self,
        id: &'a SpaceId,
        holds: bool,
    ) -> BoxFuture<'a, Result<()>>;

    /// Whether a conversion makes the worktree of the space `id` now, as one
    /// recorded since [`Self::begin_converting_stop`] may.
    fn makes_worktree<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    /// Keep the agent a conversion of the space `id` hands over down until
    /// `shoal resume`.
    fn hold_converting_agent<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    /// Stop the agent a conversion of the space `id` waits to hand over;
    /// whether one was. The caller claims the space's hand-over.
    fn stop_converting_agent<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    /// Refuse an agent of the workspace `selector` names while it converts
    /// into a chat or a chat converts into it. The caller holds the agents'
    /// admissions.
    fn ensure_takes_agents<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<()>>;

    /// Hand over the agent of the space `id` before its removal, within
    /// `handovers`.
    fn hand_over_before_removal<'a>(
        &'a self,
        id: &'a SpaceId,
        handovers: HandoverHold,
    ) -> BoxFuture<'a, Result<()>>;

    /// Whether a conversion moves the agent of the space `id` to its new
    /// place: one that restarts it there waits, or moves it now.
    fn moves_agent<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    /// Continue the agent of the space `id` on profile `to`, as `continues`
    /// says, telling a new session `note`.
    fn switch_profile<'a>(
        &'a self,
        id: &'a SpaceId,
        to: (Agent, shoal_core::agent_tiers::Continues),
        note: String,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The merges an execution runs.
#[interface]
pub trait Merges: Send + Sync {
    /// The merge of the space `selector` names under `options`.
    fn prepare_merge<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        options: &'a MergeOptions,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<MergePlan>>;

    /// Refuse `caller` the merge `plan` its permission does not let it
    /// run.
    fn authorize_merge<'a>(
        &'a self,
        plan: &'a MergePlan,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<()>>;

    /// Bring the merge records in line with what the execution behind
    /// `change` left the default branch at.
    fn update_merge_records<'a>(&'a self, change: &'a RecordChange) -> BoxFuture<'a, ()>;

    /// Record that the merge execution of the recorded merge's worker
    /// `worker` set out to carry out `plan`, before it merges anything.
    fn record_merge_plan<'a>(
        &'a self,
        worker: &'a str,
        plan: &'a MergePlan,
    ) -> BoxFuture<'a, Result<()>>;
}

/// What else ends with an agent's turn.
#[interface]
pub trait Turns: Send + Sync {
    /// Post the `final_message` of the turn the agent `execution` runs in
    /// the space `selector` names ended where its turn marked it to go.
    fn end_marked_turn<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        execution: Option<&'a ExecutionId>,
        final_message: Option<String>,
    ) -> BoxFuture<'a, ()>;
}

/// The usage records of the responses in agents' sessions.
#[interface]
pub trait Usage: Send + Sync {
    /// Record the usage of the sessions of the space `space` once the turn
    /// of its agent `execution` runs ended at `ended`; without an
    /// execution, of its current agent.
    fn record_turn(
        &self,
        space: &SpaceId,
        execution: Option<&ExecutionId>,
        ended: shoal_protocol::time::UnixTime,
    );

    /// Record the rest of the usage of the sessions of the space `space`
    /// whose agents ended, as [`UsageRecords::agent_ended`] recorded them.
    fn record_exit(&self, space: &SpaceId);
}

/// The registered repositories, whose paths agents trust.
#[interface]
pub trait Repositories: Send + Sync {
    fn repository<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Repository>>;

    /// Every registered repository.
    fn list(&self) -> BoxFuture<'_, Result<Vec<Repository>>>;

    /// Whether the new worktree of `space` waits for a seed build.
    fn waits_for_seed_build(&self, space: &SpaceId) -> bool;

    /// Which of `caches` a command in `space` lacks useful outputs of, so that
    /// it may wait for their warmings.
    fn command_needs<'a>(
        &'a self,
        space: &'a Space,
        caches: &'a [NeededCache],
    ) -> BoxFuture<'a, Result<CacheNeeds>>;

    /// Give the worktree of `space` the warmed outputs of each of `caches` it
    /// lacks, before a command there starts. A cache that has none leaves the
    /// command to start cold, which only logs.
    fn take_warmed<'a>(
        &'a self,
        space: &'a SpaceId,
        caches: &'a [NeededCache],
    ) -> BoxFuture<'a, ()>;

    /// Have each new worktree that waits for a seed build check again
    /// whether it still has to.
    fn recheck_seed_waits(&self);
}

/// The settings of spaces and repositories, as their config layers
/// resolve them.
#[interface]
pub trait Settings: Send + Sync {
    /// The settings of `space`, as its config layers resolve them.
    fn space_settings<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<Effective>>;

    /// The settings of `workspace`, as its config layers resolve them.
    fn workspace_settings<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>>;

    /// [`Settings::workspace_settings`] with the templates of its modes.
    fn workspace_settings_with_templates<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>>;

    fn repository_settings<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Effective>>;
}

/// The alerts that tell of agents.
#[interface]
pub trait Alerts: Send + Sync {
    /// Tell whoever receives the events of the space named `name`, or the
    /// user without one, of `message`. A failure only logs.
    fn notify<'a>(
        &'a self,
        name: Option<&'a SpaceName>,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, ()>;

    /// [`Alerts::notify`] about what `about` names.
    fn notify_about(&self, about: About, kind: AlertKind, message: String) -> BoxFuture<'_, ()>;

    /// Tell whoever receives the events of the space `id`, which has `name`,
    /// of `message`. A failure only logs.
    fn notify_space<'a>(
        &'a self,
        name: &'a SpaceName,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, ()>;

    /// Tell the agent of the space `id`, restored as `why` says while the
    /// space is still blocked, what blocks it.
    fn tell_still_blocked<'a>(&'a self, id: &'a SpaceId, why: StillBlocked) -> BoxFuture<'a, ()>;

    /// Tell the user that a state report of the agent of the space
    /// `selector` names failed with `error`.
    fn report_state_failure<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        error: &'a str,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The approval requests whose decider an agent's start or end changes.
#[interface]
pub trait Approvals: Send + Sync {
    /// Announce `request` to whoever decides it.
    fn notify_approval<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, ()>;

    /// Pass the `released` requests, which space 0 holds since their decider
    /// ended, on to the parties above that may decide them.
    fn pass_on_released<'a>(&'a self, released: &'a Released) -> BoxFuture<'a, ()>;
}

/// The spaces and queue entries a caller's scope reaches.
#[interface]
pub trait Scope: Send + Sync {
    /// The spaces `caller`'s scope reaches, every space for the user.
    fn visible_spaces<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vec<Space>>>;

    /// Refuse `caller` the space `space` names unless its request meets
    /// `need` there, and name the space by ID.
    fn confine<'a>(
        &'a self,
        caller: &'a Caller,
        space: &'a mut SpaceSelector,
        need: Need,
    ) -> BoxFuture<'a, Result<()>>;

    /// The queue entries `caller`'s scope reaches, every entry for the user.
    fn reachable_queue<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vec<QueueEntry>>>;
}

/// The permissions a caller gives the agents it starts.
#[interface]
pub trait Permissions: Send + Sync {
    /// Refuse a scoped `giver` the permissions `change` gives an agent in
    /// `space` beyond what its own space holds.
    fn ensure_change_held<'a>(
        &'a self,
        giver: &'a Caller,
        space: &'a Space,
        change: &'a PermissionChange,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<()>>;

    /// Refuse a scoped `giver` an agent in the space `space` names whose
    /// `mode` and `given` permissions exceed what its own space holds.
    fn ensure_agent_held<'a>(
        &'a self,
        giver: &'a Caller,
        space: &'a SpaceSelector,
        mode: &'a ModeName,
        given: &'a PermissionsConfig,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The demos executions run.
#[interface]
pub trait Demos: Send + Sync {
    fn running_demos(&self) -> BoxFuture<'_, Result<Vec<RunningDemo>>>;

    /// The exit code the demo of `execution` reported, else `exit_code`.
    fn reported_end<'a>(
        &'a self,
        execution: &'a ExecutionId,
        exit_code: Option<i32>,
    ) -> BoxFuture<'a, Option<i32>>;

    /// Note that `execution` ends, before its record goes, so a start
    /// waiting on the demo it never ran learns so.
    fn demo_execution_ending<'a>(&'a self, execution: &'a ExecutionId) -> BoxFuture<'a, ()>;

    /// Fail the start of the demo `execution` runs, while its command has
    /// not run, with `error`.
    fn fail_demo_start<'a>(
        &'a self,
        execution: &'a ExecutionId,
        error: String,
    ) -> BoxFuture<'a, Result<()>>;

    /// Restart the command of the demo `execution` runs; whether it did.
    fn restart_demo_command<'a>(
        &'a self,
        execution: &'a ExecutionId,
    ) -> BoxFuture<'a, Result<bool>>;
}

/// The skills the AI tools read.
#[interface]
pub trait Skills: Send + Sync {
    /// Install Shoal's skills and the sources' instructions for the AI
    /// tool of `agent`, which launches under `settings` with `environment`
    /// added to the daemon's, so it never starts on an old copy; the skill
    /// directory the tool reads, if it receives skills.
    fn install_skills<'a>(
        &'a self,
        agent: &'a Agent,
        settings: &'a Effective,
        environment: &'a BTreeMap<String, OsString>,
    ) -> BoxFuture<'a, Option<SkillDirectory>>;

    /// Install Shoal's skills in `directory`, where the AI tool of `agent`
    /// read them when it launched, before it starts again there.
    fn install_skills_in<'a>(
        &'a self,
        agent: &'a Agent,
        directory: &'a SkillDirectory,
    ) -> BoxFuture<'a, ()>;
}

/// The terminal hosts that keep the places agents run in.
#[interface]
pub trait Terminals: Send + Sync {
    /// Type `keys` into `place`, as they are, through the host that keeps
    /// it.
    fn send_keys<'a>(
        &'a self,
        place: &'a shoal_protocol::sessions::Origin,
        keys: &'a str,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The viewers of the simulators demos run.
#[interface]
pub trait Viewers: Send + Sync {
    /// The process group of the viewer the demo of `execution` runs.
    fn viewer_group<'a>(&'a self, execution: &'a ExecutionId)
    -> BoxFuture<'a, Result<Option<u32>>>;

    /// Stop the viewer the demo of `execution` ran.
    fn retire_execution_viewer<'a>(
        &'a self,
        execution: &'a ExecutionId,
    ) -> BoxFuture<'a, Result<()>>;

    /// The lock a viewer's spawn holds for `execution`.
    fn viewer_spawn_lock(&self, execution: &ExecutionId) -> Arc<tokio::sync::Mutex<()>>;

    /// Forget the viewer locks of `execution`, which ended.
    fn end_viewer(&self, execution: &ExecutionId);
}

/// The links and watches that follow an agent's work.
#[interface]
pub trait Links: Send + Sync {
    /// Settle what the agent of the space `id` follows once it changed.
    fn settle_agent(&self, id: &SpaceId);

    /// Acknowledge the item updates of `deliveries` that the agent of the
    /// space `selector` names received.
    fn acknowledge_item_updates<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        deliveries: Vec<String>,
    ) -> BoxFuture<'a, Result<()>>;

    /// Whether the updates the agent of the space `id` follows are recorded.
    fn agent_updates_recorded<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    /// Whether the idle agent of `space` is due a wake that its hook cannot
    /// make, when the `hooked` execution runs one that has a hook.
    fn wake_due<'a>(
        &'a self,
        space: &'a Space,
        hooked: Option<&'a ExecutionId>,
    ) -> BoxFuture<'a, Result<bool>>;

    /// Whether updates wait for the agent of the space `selector` names.
    fn check_updates<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<UpdateCheck>>;

    /// Restart the watches of the space `id` until `stop`.
    fn restart_watches<'a>(
        &'a self,
        id: &'a SpaceId,
        stop: watch::Receiver<bool>,
    ) -> BoxFuture<'a, Result<()>>;

    fn current_head<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<CommitId>>;

    /// Link the item `item` names to the space `selector` names with
    /// `relation`, as `caller` asked; the warnings it left.
    fn link_item<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        kind: LinkKind,
        item: &'a ItemInput,
        relation: Relation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<String>>>;

    /// A `closed` issue is refused unless asked for.
    fn issue_details<'a>(
        &'a self,
        context: &'a ItemContext,
        item: &'a ItemInput,
        closed: bool,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<IssueDetails>>;
}

/// The CI jobs this machine runs.
#[interface]
pub trait Jobs: Send + Sync {
    /// The execution of each claimed job whose runner started, by the
    /// workspace it runs in.
    fn job_executions(&self) -> BoxFuture<'_, Result<HashMap<SpaceId, ExecutionId>>>;

    /// The claimed jobs whose runner's execution runs, by the space each
    /// runs in, with when it started.
    fn running_jobs(&self) -> BoxFuture<'_, Result<Vec<RunningJob>>>;

    fn runs_job<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool>;

    /// The directory under the state directory where the runner of the CI
    /// job claimed in the space `id` runs; none where no claim names it.
    fn job_directory<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Option<PathBuf>>;

    fn job_spaces(&self) -> BoxFuture<'_, HashSet<SpaceId>>;

    fn job_activities(&self) -> BoxFuture<'_, Result<Vec<JobActivity>>>;

    /// The claimed jobs, each with when its runner started.
    fn claimed_jobs(&self) -> BoxFuture<'_, Result<Vec<crate::control::due_updates::RunnerJob>>>;

    /// The running jobs, each with what it holds, and what admission would
    /// reserve for it at its own cost, which a job under a jobserver
    /// replaces with what its jobs count at.
    fn running_builds(&self) -> BoxFuture<'_, Result<Vec<RunningBuild>>>;
}

/// The CI jobs waiting for the agent queue to admit them.
#[interface]
pub trait JobAdmission: Send + Sync {
    /// Wake the jobs' loops, since the queue admitted one.
    fn wake_jobs(&self);

    fn job_permits_busy(&self, id: &RepositoryId) -> bool;

    fn job_cost<'a>(
        &'a self,
        id: &'a RepositoryId,
        job: &'a QueuedJob,
    ) -> BoxFuture<'a, Result<JobCost>>;

    /// Take the waiting `job` of `repository`, queued as `id`, out of the
    /// queue, passing it to another runner; whether it waited.
    fn pass_over_job<'a>(
        &'a self,
        id: &'a QueueEntryId,
        repository: &'a RepositoryId,
        job: &'a QueuedJob,
    ) -> BoxFuture<'a, Result<bool>>;
}

/// The stops of the CI jobs this machine runs.
#[interface]
pub trait JobStops: Send + Sync {
    /// Wake the runner whose job the execution `id` ran.
    fn wake_runner_for_ended_job<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, ()>;

    /// End every running job for `why`, what cuts them off, to rerun.
    fn stop_jobs_to_rerun(&self, why: JobStop) -> BoxFuture<'_, ()>;

    /// Cancel the job running in the space `selector` names, for `why`.
    fn cancel_job_in<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        why: JobStop,
    ) -> BoxFuture<'a, Result<Option<String>>>;

    fn stop_job_for_overload<'a>(
        &'a self,
        id: &'a SpaceId,
        load: shoal_protocol::agent_ends::Load,
    ) -> BoxFuture<'a, Result<bool>>;
}

/// The leases executions and agents hold.
#[interface]
pub trait Leases: Send + Sync {
    /// Release the leases the demo of execution `id` acquired.
    fn release_execution_leases<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, ()>;

    /// Release the leases held in the space `id` or by its agent whose
    /// acquirer ended, as a stop of the space or its agent's end leaves
    /// them.
    fn release_ended_leases_of<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    /// Stop one running lease of the lowest-ranked asleep agent that holds
    /// one, to free memory, returning whether one stopped.
    fn stop_a_sleepers_running_lease(&self) -> BoxFuture<'_, bool>;

    /// Give the demo of `execution` in the space `id` its leases; fails
    /// when the lease its preset took ended before the demo registered.
    fn give_demo_its_leases<'a>(
        &'a self,
        execution: &'a ExecutionId,
        id: &'a SpaceId,
        launch: &'a shoal_protocol::demos::Launch,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The memory agents' work takes.
#[interface]
pub trait Memory: Send + Sync {
    /// Record what the scope of execution `id` used.
    fn record_scope_memory<'a>(
        &'a self,
        id: &'a ExecutionId,
        memory: ScopeMemory,
    ) -> BoxFuture<'a, ()>;

    /// The limit of the agents' work slice, where one applies.
    fn work_limit(&self) -> Option<WorkLimit>;
}

/// The hub, through which a machine hands its spaces over as its user walks
/// away or pauses it, and which it tells that it shuts down.
#[interface]
pub trait Handovers: Send + Sync {
    /// Whether this machine hands its spaces over as it is `leaving`: one
    /// joined to a hub, and the hub's own once paused.
    fn hands_over(&self, leaving: Leaving) -> BoxFuture<'_, bool>;

    /// Hand the spaces `handing` takes over through the hub by `deadline`
    /// as this machine is `leaving`, and where each went; none on a
    /// machine that hands nothing over then, but for a pause the spaces it
    /// takes, which stay.
    fn hand_over(
        &self,
        deadline: tokio::time::Instant,
        handing: Handing,
        leaving: Leaving,
    ) -> BoxFuture<'_, Vec<(Space, Handed)>>;

    /// Tell the hub this machine shuts down, and send it the final packages
    /// of its spaces but those a hand-over sends or sent, by `deadline`. The
    /// `busy` spaces had something to do before the stop.
    /// The hub waits for it to come back before it takes them over. A
    /// machine in no hub, and the hub's own, do nothing.
    fn announce_shutdown(
        &self,
        deadline: tokio::time::Instant,
        busy: HashSet<SpaceId>,
    ) -> BoxFuture<'_, ()>;

    /// Tell the hub this machine stays after all, as once its shutdown was
    /// cancelled or its user came back. The hub retires the spaces it handed
    /// over that other machines took.
    fn stay(&self) -> BoxFuture<'_, ()>;
}

/// The spaces of the other machines joined to the hub.
#[interface]
pub trait Elsewhere: Send + Sync {
    /// Whether a space below the space `id`, reached through another
    /// machine, sends `id`'s agent reports through the hub: its agent can
    /// still report on its own, or it passes up its items' activity.
    fn awaits_below_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool>;

    /// This machine's spaces below the space `id` through spaces on other
    /// machines.
    fn reached_through_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>>;

    /// Whether this machine reaches the other machines now: as the hub, or
    /// through its open link to one.
    fn reaches_other_machines(&self) -> bool;

    /// The spaces of the other machines and of the hub's pool, and those
    /// other machines claim before they report them, as the hub's
    /// directory lists them; none on a machine in no hub.
    fn spaces_elsewhere(&self) -> BoxFuture<'_, Result<Option<SpacesAway>>>;

    /// Whether the space `listed`, which the hub's directory lists done on
    /// another machine, is done there at its current HEAD, as that machine
    /// judges it.
    fn done_elsewhere<'a>(&'a self, listed: &'a Listed) -> BoxFuture<'a, Result<bool>>;
}

/// The hub's pool of unplaced starts and CI jobs, which this machine's
/// queue admits beside its own entries.
#[interface]
pub trait Pool: Send + Sync {
    /// The pooled starts and CI jobs the hub last offered this machine that
    /// it has not bid for.
    fn pooled_offers(&self) -> BoxFuture<'_, Result<Vec<PooledOffer>>>;

    /// Hold room for `claimed`, the pooled task `offer`, which admission
    /// picked, and bid for it, saying whether this machine starts it only
    /// by displacing running work, as it `displaces`.
    fn hold_pooled<'a>(
        &'a self,
        offer: &'a PooledOffer,
        claimed: ClaimedWork,
        displaces: bool,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The snapshot the agent queue ranks.
#[interface]
pub trait Ranking: Send + Sync {
    fn ranking_snapshot(&self) -> BoxFuture<'_, Result<Snapshot>>;
}

/// The preparations of workspaces that wait for what clears.
#[interface]
pub trait Preparations: Send + Sync {
    /// What a waiting preparation reads outside the agent queue's records,
    /// each change routed to the
    /// [`SpaceKind`](shoal_store::space_records::SpaceKind) key of the
    /// workspace it may let prepare.
    fn interests(&self) -> Vec<shoal_store::watches::Interest>;

    /// Start the waiting preparations `changes` names that what they waited
    /// for now allows, every one on a rebuild.
    fn start_waiting_preparations(
        self: Arc<Self>,
        changes: shoal_store::watches::Changes,
    ) -> BoxFuture<'static, Result<()>>;
}

/// What the agents read and write of other subsystems' records in their
/// own transactions, one interface per subsystem.
pub trait Records: Send + Sync {
    fn spaces(&self) -> &dyn SpaceRecords;
    fn setups(&self) -> &dyn SetupRecords;
    fn links(&self) -> &dyn LinkRecords;
    fn demos(&self) -> &dyn DemoRecords;
    fn leases(&self) -> &dyn LeaseRecords;
    fn jobs(&self) -> &dyn JobRecords;
    fn edits(&self) -> &dyn EditRecords;
    fn scope(&self) -> &dyn ScopeRecords;
    fn approvals(&self) -> &dyn ApprovalRecords;
    fn threads(&self) -> &dyn ThreadRecords;
    fn pool(&self) -> &dyn PoolRecords;
    fn usage(&self) -> &dyn UsageRecords;
    fn reviews(&self) -> &dyn ReviewRecords;
}

/// The reviews reviewers write.
#[interface]
pub trait ReviewRecords: Send + Sync {
    /// What asks the agent of the space `id` to continue the pending review
    /// it was asked to write, while it has one.
    fn continue_message(&self, state: &State, id: &SpaceId) -> Option<String>;
}

/// The usage records of agents' sessions.
#[interface]
pub trait UsageRecords: Send + Sync {
    fn account_reported(
        &self,
        tx: &Write<'_>,
        space: &SpaceId,
        execution: &ExecutionId,
        account: Option<shoal_protocol::usage::Account>,
    );

    /// Record, in `tx`, that an agent reported the session it runs:
    /// `ran`, the agent and its execution, which runs `reported`, a space
    /// and its session. Usage then reads the session until its agent ends,
    /// whatever session the agent reports next.
    fn session_reported(
        &self,
        tx: &Write<'_>,
        reported: (&SpaceId, &AgentSessionId),
        ran: (&crate::agent::Agent, &ExecutionId),
    );

    /// Record, in `tx`, that an agent ended: `ran`, the agent and its
    /// execution, which ran `ended`, a space and its session. Usage then
    /// reads the rest of the session, also after a crash.
    fn agent_ended(
        &self,
        tx: &Write<'_>,
        ended: (&SpaceId, &AgentSessionId),
        ran: (&crate::agent::Agent, &ExecutionId),
    );
}

/// The claims of pooled starts and CI jobs this machine records.
#[interface]
pub trait PoolRecords: Send + Sync {
    /// What admission reads of the claims.
    fn admission_interests(&self) -> Vec<shoal_store::watches::Interest>;

    /// Every claim of a pooled start or CI job this machine holds, but for
    /// the CI jobs it queued itself, whose entries count them.
    fn pool_claims(&self, state: &shoal_store::State) -> Vec<PoolClaim>;
}

/// The spaces' records.
#[interface]
pub trait SpaceRecords: Send + Sync {
    /// What admission reads of the spaces' records.
    fn admission_interests(&self) -> Vec<shoal_store::watches::Interest>;

    fn removal_settled(&self, state: &State, id: &SpaceId) -> bool;

    fn opened_chat(&self, tx: &Write<'_>, entry: &str, chat: &SpaceId);

    fn progress(&self, state: &State, id: &SpaceId) -> Option<Progress>;

    /// The ID of the space `selector` names, while it exists.
    fn selected_space(&self, state: &State, selector: &SpaceSelector) -> Result<Option<SpaceId>>;

    fn parent_ids(&self, state: &State) -> std::collections::HashMap<SpaceId, SpaceId>;

    /// Why the agent of the space `id` takes no alert: the space is gone,
    /// or being removed, since its removal decides from the alerts it has.
    fn alert_refusal(
        &self,
        state: &State,
        id: &SpaceId,
    ) -> Option<shoal_daemon_base::alerts::Refused>;

    /// Whether `shoal done` recorded the work of the space `id` complete.
    fn space_done(&self, state: &State, id: &SpaceId) -> bool;

    /// The records [`Self::space_done`] reads, each change as its space.
    fn done_interests(&self) -> Vec<shoal_store::watches::Interest>;

    /// Record `mode` and `narrowing` as the space `id`'s agent's.
    fn record_space_mode(
        &self,
        db: &Write<'_>,
        id: &SpaceId,
        mode: &ModeName,
        narrowing: &PermissionsConfig,
    ) -> Result<()>;

    /// Whether the conversion `conversion` still restarts the agent of the
    /// space `id` from `execution`, as it does until a stop holds the agent.
    fn conversion_restarts(
        &self,
        state: &State,
        id: &SpaceId,
        conversion: OperationId,
        execution: &ExecutionId,
    ) -> Result<bool>;

    /// Whether the space `id` hands its agent over to another one, which
    /// takes the alerts that wait.
    fn switching_agent(&self, state: &State, id: &SpaceId) -> bool;

    /// The workspaces in which a chat's agent has yet to restart after a
    /// conversion into them.
    fn converting_to_workspaces(&self, state: &State) -> HashSet<SpaceId>;

    /// The records [`Self::converting_to_workspaces`] reads, each change as
    /// its space.
    fn conversion_interests(&self) -> Vec<shoal_store::watches::Interest>;

    /// The spaces a recorded move takes, whose agents stay stopped here
    /// until it ends.
    fn moving_spaces(&self, state: &State) -> HashSet<SpaceId>;

    /// The spaces with write access to the worktree their agents work in.
    fn writing_their_worktrees(&self, state: &State) -> HashSet<SpaceId>;

    fn status_interests(&self, id: &SpaceId) -> Vec<shoal_store::watches::Interest>;

    /// What the space `id` records that its agent's terminal shows, with
    /// `pushing` telling which operations still push what the user
    /// approved; none once the space is gone.
    fn space_status(
        &self,
        read: &Read<'_>,
        id: &SpaceId,
        pushing: &dyn Fn(&str) -> bool,
    ) -> Result<Option<SpaceStatus>>;
}

/// The records of workspaces' setups and preparations.
#[interface]
pub trait SetupRecords: Send + Sync {
    /// Reserve the worktree `id`, ready, failed or preparing, for its
    /// setup, clearing what an earlier one recorded; whether it was.
    fn reserve_setup(&self, tx: &Write<'_>, id: &WorktreeId) -> Result<bool>;

    /// End the setup of the worktree `id` while it prepares: ready
    /// without an `error`, failed with one.
    fn end_setup(&self, tx: &Write<'_>, id: &WorktreeId, error: Option<&str>) -> Result<()>;

    /// What the preparation of the workspace `id` waits for, while it waits.
    fn preparation_waits(&self, db: &Read<'_>, id: &SpaceId) -> Result<Option<PreparationWait>>;

    /// Whether a preparation of the workspace `id` runs, or goes on once this
    /// daemon takes over one that a restart cut off.
    fn preparation_runs(&self, state: &State, id: &SpaceId) -> Result<bool>;

    /// Record that the preparation of the workspace `id` waits for its
    /// agent, which stopped.
    fn note_preparation_stopped(&self, db: &Write<'_>, id: &SpaceId) -> Result<()>;
}

/// The links' records.
#[interface]
pub trait LinkRecords: Send + Sync {
    /// What admission reads of the links: the updates queued for a space
    /// where a restore waits for them.
    fn admission_interests(&self) -> Vec<shoal_store::watches::Interest>;

    /// Whether the agent of the space `id`, or of a space below it whose
    /// activity it receives while the spaces `own` have agents of their
    /// own, watches an open PR, whose activity starts its next turn.
    fn receives_open_pr_activity(&self, read: &Read, id: &SpaceId, own: &OwnAgents)
    -> Result<bool>;

    /// The records whose changes tell whether a space watches an open PR,
    /// each change as its space. A change to one can change what each
    /// space above it receives.
    fn open_pr_interests(&self) -> Vec<shoal_store::watches::Interest>;

    /// Whether the space `id`, or a space below it whose activity its agent
    /// receives while the spaces `own` have agents of their own, awaits the
    /// activity of what it follows: an open PR or a CI run that has not
    /// finished, or the runs its own merge started.
    fn awaits_item_activity(&self, read: &Read, id: &SpaceId, own: &OwnAgents) -> Result<bool>;

    /// Record that the agent of the space `id` ended, for the issues it was
    /// assigned.
    fn agent_ended(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()>;

    /// The workspaces of `repository`, or of any repository for none, that
    /// link the issue at `url`, by name.
    fn issue_workspaces(
        &self,
        read: &Read,
        repository: Option<&RepositoryId>,
        url: &str,
    ) -> Result<Vec<Workspace>>;
}

/// The demos' records.
#[interface]
pub trait DemoRecords: Send + Sync {
    /// Record the demo `launch` the execution `id` runs in the space `space`.
    fn record_demo(
        &self,
        tx: &Write<'_>,
        id: &ExecutionId,
        space: &SpaceId,
        launch: &shoal_protocol::demos::Launch,
    ) -> Result<()>;

    /// Record that the demo of the execution `id` runs.
    fn mark_demo_run(&self, tx: &Write<'_>, id: &ExecutionId) -> Result<()>;

    /// The launch of the demo the execution `id` runs.
    fn demo_launch(
        &self,
        state: &shoal_store::State,
        id: &ExecutionId,
    ) -> Result<Option<shoal_protocol::demos::Launch>>;
}

/// The leases' records.
#[interface]
pub trait LeaseRecords: Send + Sync {
    /// The ports the workspace `id` reserved.
    fn workspace_ports(&self, state: &shoal_store::State, id: &SpaceId) -> Vec<PortReservation>;
}

/// The CI runner's records.
#[interface]
pub trait JobRecords: Send + Sync {
    /// What admission reads of the CI runner's records.
    fn admission_interests(&self) -> Vec<shoal_store::watches::Interest>;

    fn recorded_job_spaces(&self, state: &shoal_store::State) -> HashSet<SpaceId>;

    fn runners_registered(&self, state: &shoal_store::State) -> bool;
}

/// The records of the commands agents run.
#[interface]
pub trait EditRecords: Send + Sync {
    /// Forget the commands the agent of the space `id` left running, which
    /// no hook reports the end of once it is idle.
    fn end_commands(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()>;
}

/// The scope tokens of spaces' agents.
#[interface]
pub trait ScopeRecords: Send + Sync {
    fn agent_token(
        &self,
        state: &State,
        id: &SpaceId,
    ) -> Option<shoal_protocol::scope_tokens::ScopeToken>;

    /// Issue a token that acts for the space `id` until revoked.
    fn issue(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
    ) -> Result<shoal_protocol::scope_tokens::ScopeToken>;

    /// Revoke `token`, which the space `id` issued.
    fn revoke(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        token: &shoal_protocol::scope_tokens::ScopeToken,
    ) -> Result<()>;
}

/// The approval requests spaces make and decide.
#[interface]
pub trait ApprovalRecords: Send + Sync {
    /// Give the user back the requests the space `id` decides, which its
    /// agent leaves.
    fn release_decided_by(&self, tx: &Write<'_>, id: &SpaceId) -> Result<Released>;

    /// Whether a request the space `id` made or proposed waits for a
    /// decision.
    fn waits_for_decision(&self, read: &Read<'_>, id: &SpaceId) -> Result<bool>;
}

/// The threads spaces open.
#[interface]
pub trait ThreadRecords: Send + Sync {
    /// Whether a thread the space `id` opened waits for its holder.
    fn waits_for_holder(&self, read: &Read<'_>, id: &SpaceId) -> Result<bool>;

    /// [`Self::waits_for_holder`] for the threads that ask something,
    /// leaving out the findings of a review.
    fn awaits_answer(&self, read: &Read<'_>, id: &SpaceId) -> Result<bool>;

    /// The canonical number of the thread the agent of the space `id` works
    /// for, here or on another machine.
    fn current_thread(
        &self,
        state: &State,
        id: &SpaceId,
    ) -> Option<shoal_protocol::item_numbers::ItemNumber>;
}

/// Shoal's alerts, which the agents record in their own transactions.
#[interface]
pub trait AlertRecords: Send + Sync {
    /// Record `alert`, one of Shoal's, in `tx` for the coordinator of the
    /// space it names when its kind goes up the tree, with `agents` those
    /// the daemon tracks, or else for the user. A party that refuses it
    /// leaves it to the user; a store failure fails `tx`.
    fn notify(
        &self,
        tx: &Write<'_>,
        agents: &shoal_store::tree::TrackedAgents,
        alert: shoal_daemon_base::alerts::NewAlert,
    ) -> Result<shoal_daemon_base::notifications::Alerted>;

    /// Record `message` in `tx` for the agent of the space `id`, here or on
    /// another machine, which leaves it to the user should it refuse it
    /// later. None where the space takes none, recording nothing; a store
    /// failure fails `tx`.
    fn tell_space(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        kind: AlertKind,
        message: String,
    ) -> Result<Option<shoal_daemon_base::notifications::Alerted>>;
}

/// The removals under way, which the daemon reserves a space for before its
/// final checks and which the transactions that record new work read.
#[interface]
pub trait Removals: Send + Sync {
    /// Refuse new work, such as a launch it queues, for the space `id` while
    /// a removal holds it or it is not ready.
    fn require_taking_work(&self, db: &shoal_store::Read<'_>, id: &SpaceId) -> Result<()>;

    fn being_removed(&self, id: &SpaceId) -> bool;
}

/// What a space records that its agent's terminal shows.
pub struct SpaceStatus {
    pub name: String,
    /// The newest of its threads whose turn is the user's.
    pub thread: Option<Waiting>,
    /// The oldest of its approval requests the user decides.
    pub approval: Option<Waiting>,
    pub done: Option<Done>,
    pub ready: Option<Ready>,
    pub progress: Steps,
}

/// Something of a space that waits for the user.
pub struct Waiting {
    pub number: ItemNumber,
    /// One line saying what it asks.
    pub about: String,
}

/// A space's recorded completion.
pub struct Done {
    pub summary: Option<String>,
}

/// A space's first ready mark.
pub struct Ready {
    pub item_url: Option<String>,
}

/// Where the agent is in its work.
#[derive(Default)]
pub struct Steps {
    pub line: Option<String>,
    pub done: usize,
    pub total: usize,
}
