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

#[interface]
pub trait Runners: Send + Sync {
    fn start_runner(
        &self,
        start: crate::handed_runs::RunnerStart<'_>,
    ) -> Result<crate::handed_runs::Runner>;
}

#[interface]
pub trait Attestations: Send + Sync {
    fn attestable<'a>(
        &'a self,
        caller: &'a Caller,
        space: &'a SpaceId,
        command: &'a CommandKey,
        configured: Option<&'a Configured>,
    ) -> BoxFuture<'a, Option<Attestable>>;

    /// Its workspace is at the commit the run began at, with nothing
    /// uncommitted.
    fn still_attests<'a>(&'a self, attestable: &'a Attestable) -> BoxFuture<'a, bool>;

    fn attest(&self, attestable: Attestable) -> BoxFuture<'_, ()>;
}

#[interface]
pub trait Spaces: Send + Sync {
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>>;

    fn select_space_id<'a>(&'a self, selector: &'a SpaceSelector)
    -> BoxFuture<'a, Result<SpaceId>>;

    fn space_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>>;

    /// The space's worktree must be ready.
    fn space_environment<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<std::collections::BTreeMap<String, String>>>;

    fn space_exists<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    fn present_spaces(&self) -> BoxFuture<'_, Result<Vec<Space>>>;

    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>>;

    /// Refuses a worktree the space only reads or cannot reach.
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

    fn rename_space<'a>(
        &'a self,
        id: &'a SpaceId,
        name: &'a SpaceName,
    ) -> BoxFuture<'a, Result<Option<SpaceName>>>;

    fn agent_of<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Agent>>>;

    fn launch_priority<'a>(
        &'a self,
        request: &'a QueueRequest,
        repository: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Option<Priority>>>;

    fn touch<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()>;

    fn workspace_usage(&self, id: &SpaceId) -> Option<WorkspaceUsage>;
}

#[interface]
pub trait Chats: Send + Sync {
    fn space_repository<'a>(&'a self, chat: &'a Space)
    -> BoxFuture<'a, Result<Option<Repository>>>;

    fn checkout_path<'a>(&'a self, chat: &'a Space) -> BoxFuture<'a, Result<PathBuf>>;

    fn space_tmp_dir(
        &self,
        repository: Option<&Repository>,
        chat: &Space,
    ) -> Result<Option<PathBuf>>;
}

#[interface]
pub trait Completions: Send + Sync {
    fn completion<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Completion>>>;

    /// Runs before the restore takes the queue gate.
    fn prepare_reopen<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Reopening>>;

    /// Runs once the restore that withdrew the completion committed.
    fn follow_up_reopen(&self, follow_ups: ForeignFollowUps) -> BoxFuture<'_, ()>;

    fn space_blocked<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;
}

/// Held from before the restore takes the queue gate until it commits.
pub struct Reopening {
    pub claim: Option<Claim>,
    /// `None` when a recorded completion stays because the space's worktree is
    /// not proven its own.
    pub space: Option<Space>,
}

#[interface]
pub trait CompletionRecords: Send + Sync {
    /// A space whose state refuses the withdrawal keeps its completion.
    fn reopen_for_resume(&self, tx: &Write<'_>, space: &Space) -> Result<ForeignFollowUps>;
}

#[interface]
pub trait Processes: Send + Sync {
    /// Leaves process `requester` and the processes that started it. Returns
    /// how many it stopped.
    fn stop_untracked_processes<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        requester: Option<u32>,
    ) -> BoxFuture<'a, Result<usize>>;

    fn acknowledge_leftovers<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        pids: &'a [u32],
    ) -> BoxFuture<'a, Result<()>>;

    /// Clears an execution that a daemon restart or an unproven stop left
    /// unknown only once a repair proves that none of its processes remain.
    /// Returns whether it did.
    fn prove_execution_ended<'a>(
        &'a self,
        id: &'a SpaceId,
        execution: &'a ExecutionId,
    ) -> BoxFuture<'a, Result<bool>>;
}

#[interface]
pub trait Hooks: Send + Sync {
    /// A removal that has the space runs its own hooks instead.
    fn run_agent_exit_hook<'a>(
        &'a self,
        space: &'a Space,
        agent: &'a Agent,
        exit_code: Option<i32>,
        complete: bool,
    ) -> BoxFuture<'a, Result<()>>;

    fn workspace_hook<'a>(
        &'a self,
        workspace: &'a Workspace,
        kind: HookKind,
    ) -> BoxFuture<'a, Result<Option<PathBuf>>>;
}

#[interface]
pub trait Checkpoints: Send + Sync {
    /// Does not wait for a busy repository.
    fn checkpoint_before_resume<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()>;

    fn checkpoint_after_agent<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()>;
}

#[interface]
pub trait Lifecycles: Send + Sync {
    /// Only while its preparation, or the setup that just failed, holds it.
    fn fail_preparation<'a>(
        &'a self,
        worktree: &'a WorktreeId,
        error: String,
    ) -> BoxFuture<'a, Result<()>>;

    fn reserve_lifecycle<'a>(
        &'a self,
        id: &'a SpaceId,
        state: WorkspaceState,
    ) -> BoxFuture<'a, Result<Reservation>>;

    /// Returns the workspace to the state it had, with `error`.
    fn release_lifecycle(
        &self,
        reservation: Reservation,
        error: Option<String>,
    ) -> BoxFuture<'_, Result<()>>;

    fn reserved_since<'a>(
        &'a self,
        worktree: &'a WorktreeId,
        seen: Option<Generation>,
    ) -> BoxFuture<'a, Result<bool>>;

    fn lifecycle_generation<'a>(
        &'a self,
        worktree: &'a WorktreeId,
    ) -> BoxFuture<'a, Result<Generation>>;

    fn check_lifecycle<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    /// Refuses once `wanted` does. Returns the generation it waited for.
    fn await_reservation_end<'a>(
        &'a self,
        worktree: &'a WorktreeId,
        wanted: &'a (dyn Fn() -> Result<()> + Send + Sync),
    ) -> BoxFuture<'a, Result<Generation>>;

    fn ensure_no_pending_rename<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    fn verify_worktree<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Openings: Send + Sync {
    fn reopen_workspace<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<OpenedWorkspace>>;

    fn refresh_admitted<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, ()>;

    fn tell_start_warnings<'a>(
        &'a self,
        space: &'a Space,
        warnings: &'a [String],
    ) -> BoxFuture<'a, ()>;
}

#[interface]
pub trait Conversions: Send + Sync {
    /// Runs before the stop claims the space's hand-over. Waits until the worktree
    /// a conversion makes exists or failed.
    fn begin_converting_stop<'a>(
        &'a self,
        id: &'a SpaceId,
        holds: bool,
    ) -> BoxFuture<'a, Result<()>>;

    fn makes_worktree<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    fn hold_converting_agent<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    /// The caller claims the space's hand-over.
    fn stop_converting_agent<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    /// The caller holds the agents' admissions.
    fn ensure_takes_agents<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<()>>;

    fn hand_over_before_removal<'a>(
        &'a self,
        id: &'a SpaceId,
        handovers: HandoverHold,
    ) -> BoxFuture<'a, Result<()>>;

    /// Counts one that waits to restart the agent there.
    fn moves_agent<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    fn switch_profile<'a>(
        &'a self,
        id: &'a SpaceId,
        to: (Agent, shoal_core::agent_tiers::Continues),
        note: String,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Merges: Send + Sync {
    fn prepare_merge<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        options: &'a MergeOptions,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<MergePlan>>;

    fn authorize_merge<'a>(
        &'a self,
        plan: &'a MergePlan,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<()>>;

    fn update_merge_records<'a>(&'a self, change: &'a RecordChange) -> BoxFuture<'a, ()>;

    fn record_merge_plan<'a>(
        &'a self,
        worker: &'a str,
        plan: &'a MergePlan,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Turns: Send + Sync {
    fn end_marked_turn<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        execution: Option<&'a ExecutionId>,
        final_message: Option<String>,
    ) -> BoxFuture<'a, ()>;
}

#[interface]
pub trait Usage: Send + Sync {
    /// Without an execution, records its current agent's.
    fn record_turn(
        &self,
        space: &SpaceId,
        execution: Option<&ExecutionId>,
        ended: shoal_protocol::time::UnixTime,
    );

    fn record_exit(&self, space: &SpaceId);
}

#[interface]
pub trait Repositories: Send + Sync {
    fn repository<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Repository>>;

    fn list(&self) -> BoxFuture<'_, Result<Vec<Repository>>>;

    fn waits_for_seed_build(&self, space: &SpaceId) -> bool;

    fn command_needs<'a>(
        &'a self,
        space: &'a Space,
        caches: &'a [NeededCache],
    ) -> BoxFuture<'a, Result<CacheNeeds>>;

    /// A cache without warmed outputs leaves the command to start cold, which only
    /// logs.
    fn take_warmed<'a>(
        &'a self,
        space: &'a SpaceId,
        caches: &'a [NeededCache],
    ) -> BoxFuture<'a, ()>;

    fn recheck_seed_waits(&self);
}

#[interface]
pub trait Settings: Send + Sync {
    fn space_settings<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<Effective>>;

    fn workspace_settings<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>>;

    fn workspace_settings_with_templates<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>>;

    fn repository_settings<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Effective>>;
}

#[interface]
pub trait Alerts: Send + Sync {
    /// A failure only logs.
    fn notify<'a>(
        &'a self,
        name: Option<&'a SpaceName>,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, ()>;

    fn notify_about(&self, about: About, kind: AlertKind, message: String) -> BoxFuture<'_, ()>;

    fn notify_space<'a>(
        &'a self,
        name: &'a SpaceName,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, ()>;

    fn tell_still_blocked<'a>(&'a self, id: &'a SpaceId, why: StillBlocked) -> BoxFuture<'a, ()>;

    fn report_state_failure<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        error: &'a str,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Approvals: Send + Sync {
    fn notify_approval<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, ()>;

    /// Space 0 holds them since their decider ended.
    fn pass_on_released<'a>(&'a self, released: &'a Released) -> BoxFuture<'a, ()>;
}

#[interface]
pub trait Scope: Send + Sync {
    fn visible_spaces<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vec<Space>>>;

    fn confine<'a>(
        &'a self,
        caller: &'a Caller,
        space: &'a mut SpaceSelector,
        need: Need,
    ) -> BoxFuture<'a, Result<()>>;

    fn reachable_queue<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vec<QueueEntry>>>;
}

#[interface]
pub trait Permissions: Send + Sync {
    fn ensure_change_held<'a>(
        &'a self,
        giver: &'a Caller,
        space: &'a Space,
        change: &'a PermissionChange,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<()>>;

    fn ensure_agent_held<'a>(
        &'a self,
        giver: &'a Caller,
        space: &'a SpaceSelector,
        mode: &'a ModeName,
        given: &'a PermissionsConfig,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Demos: Send + Sync {
    fn running_demos(&self) -> BoxFuture<'_, Result<Vec<RunningDemo>>>;

    fn reported_end<'a>(
        &'a self,
        execution: &'a ExecutionId,
        exit_code: Option<i32>,
    ) -> BoxFuture<'a, Option<i32>>;

    /// Runs before the execution's record goes, so a start waiting on a demo
    /// that never ran learns so.
    fn demo_execution_ending<'a>(&'a self, execution: &'a ExecutionId) -> BoxFuture<'a, ()>;

    /// Only while its command has not run.
    fn fail_demo_start<'a>(
        &'a self,
        execution: &'a ExecutionId,
        error: String,
    ) -> BoxFuture<'a, Result<()>>;

    /// Returns whether it did.
    fn restart_demo_command<'a>(
        &'a self,
        execution: &'a ExecutionId,
    ) -> BoxFuture<'a, Result<bool>>;
}

#[interface]
pub trait Skills: Send + Sync {
    /// Runs before each launch, so the tool never starts on an old copy.
    /// `environment` adds to the daemon's. Returns `None` for a tool that
    /// receives no skills.
    fn install_skills<'a>(
        &'a self,
        agent: &'a Agent,
        settings: &'a Effective,
        environment: &'a BTreeMap<String, OsString>,
    ) -> BoxFuture<'a, Option<SkillDirectory>>;

    fn install_skills_in<'a>(
        &'a self,
        agent: &'a Agent,
        directory: &'a SkillDirectory,
    ) -> BoxFuture<'a, ()>;
}

#[interface]
pub trait Terminals: Send + Sync {
    fn send_keys<'a>(
        &'a self,
        place: &'a shoal_protocol::sessions::Origin,
        keys: &'a str,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Viewers: Send + Sync {
    fn viewer_group<'a>(&'a self, execution: &'a ExecutionId)
    -> BoxFuture<'a, Result<Option<u32>>>;

    fn retire_execution_viewer<'a>(
        &'a self,
        execution: &'a ExecutionId,
    ) -> BoxFuture<'a, Result<()>>;

    fn viewer_spawn_lock(&self, execution: &ExecutionId) -> Arc<tokio::sync::Mutex<()>>;

    fn end_viewer(&self, execution: &ExecutionId);
}

#[interface]
pub trait Links: Send + Sync {
    fn settle_agent(&self, id: &SpaceId);

    fn acknowledge_item_updates<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        deliveries: Vec<String>,
    ) -> BoxFuture<'a, Result<()>>;

    fn agent_updates_recorded<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    fn wake_due<'a>(
        &'a self,
        space: &'a Space,
        hooked: Option<&'a ExecutionId>,
    ) -> BoxFuture<'a, Result<bool>>;

    fn check_updates<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<UpdateCheck>>;

    fn restart_watches<'a>(
        &'a self,
        id: &'a SpaceId,
        stop: watch::Receiver<bool>,
    ) -> BoxFuture<'a, Result<()>>;

    fn current_head<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<CommitId>>;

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

#[interface]
pub trait Jobs: Send + Sync {
    fn job_executions(&self) -> BoxFuture<'_, Result<HashMap<SpaceId, ExecutionId>>>;

    fn running_jobs(&self) -> BoxFuture<'_, Result<Vec<RunningJob>>>;

    fn runs_job<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool>;

    fn job_directory<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Option<PathBuf>>;

    fn job_spaces(&self) -> BoxFuture<'_, HashSet<SpaceId>>;

    fn job_activities(&self) -> BoxFuture<'_, Result<Vec<JobActivity>>>;

    fn claimed_jobs(&self) -> BoxFuture<'_, Result<Vec<crate::control::due_updates::RunnerJob>>>;

    fn running_builds(&self) -> BoxFuture<'_, Result<Vec<RunningBuild>>>;
}

#[interface]
pub trait JobAdmission: Send + Sync {
    fn wake_jobs(&self);

    fn job_permits_busy(&self, id: &RepositoryId) -> bool;

    fn job_cost<'a>(
        &'a self,
        id: &'a RepositoryId,
        job: &'a QueuedJob,
    ) -> BoxFuture<'a, Result<JobCost>>;

    /// Passes it to another runner. Returns whether it waited.
    fn pass_over_job<'a>(
        &'a self,
        id: &'a QueueEntryId,
        repository: &'a RepositoryId,
        job: &'a QueuedJob,
    ) -> BoxFuture<'a, Result<bool>>;
}

#[interface]
pub trait JobStops: Send + Sync {
    fn wake_runner_for_ended_job<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, ()>;

    fn stop_jobs_to_rerun(&self, why: JobStop) -> BoxFuture<'_, ()>;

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

#[interface]
pub trait Leases: Send + Sync {
    fn release_execution_leases<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, ()>;

    fn release_ended_leases_of<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    /// Of the lowest-ranked asleep agent that holds one, to free memory.
    /// Returns whether one stopped.
    fn stop_a_sleepers_running_lease(&self) -> BoxFuture<'_, bool>;

    fn give_demo_its_leases<'a>(
        &'a self,
        execution: &'a ExecutionId,
        id: &'a SpaceId,
        launch: &'a shoal_protocol::demos::Launch,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Memory: Send + Sync {
    fn record_scope_memory<'a>(
        &'a self,
        id: &'a ExecutionId,
        memory: ScopeMemory,
    ) -> BoxFuture<'a, ()>;

    fn work_limit(&self) -> Option<WorkLimit>;
}

#[interface]
pub trait Handovers: Send + Sync {
    /// One joined to a hub does, and the hub's own once paused.
    fn hands_over(&self, leaving: Leaving) -> BoxFuture<'_, bool>;

    /// Returns nothing on a machine that hands nothing over then, but for a
    /// pause the spaces it takes, which stay.
    fn hand_over(
        &self,
        deadline: tokio::time::Instant,
        handing: Handing,
        leaving: Leaving,
    ) -> BoxFuture<'_, Vec<(Space, Handed)>>;

    /// The `busy` spaces had something to do before the stop. The hub waits for
    /// this machine to come back before it takes them over. A machine in no
    /// hub, and the hub's own, do nothing.
    fn announce_shutdown(
        &self,
        deadline: tokio::time::Instant,
        busy: HashSet<SpaceId>,
    ) -> BoxFuture<'_, ()>;

    /// The hub retires the spaces it handed over that other machines took.
    fn stay(&self) -> BoxFuture<'_, ()>;
}

#[interface]
pub trait Elsewhere: Send + Sync {
    fn awaits_below_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool>;

    fn reached_through_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>>;

    fn reaches_other_machines(&self) -> bool;

    /// Also the spaces of the hub's pool, and those other machines claim before
    /// they report them. `None` on a machine in no hub.
    fn spaces_elsewhere(&self) -> BoxFuture<'_, Result<Option<SpacesAway>>>;

    fn done_elsewhere<'a>(&'a self, listed: &'a Listed) -> BoxFuture<'a, Result<bool>>;
}

#[interface]
pub trait Pool: Send + Sync {
    fn pooled_offers(&self) -> BoxFuture<'_, Result<Vec<PooledOffer>>>;

    /// `displaces` says this machine starts it only by displacing running work.
    fn hold_pooled<'a>(
        &'a self,
        offer: &'a PooledOffer,
        claimed: ClaimedWork,
        displaces: bool,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Ranking: Send + Sync {
    fn ranking_snapshot(&self) -> BoxFuture<'_, Result<Snapshot>>;
}

#[interface]
pub trait Preparations: Send + Sync {
    /// Each change is routed to the
    /// [`SpaceKind`](shoal_store::space_records::SpaceKind) key of the
    /// workspace it may let prepare.
    fn interests(&self) -> Vec<shoal_store::watches::Interest>;

    fn start_waiting_preparations(
        self: Arc<Self>,
        changes: shoal_store::watches::Changes,
    ) -> BoxFuture<'static, Result<()>>;
}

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
}

#[interface]
pub trait UsageRecords: Send + Sync {
    fn account_reported(
        &self,
        tx: &Write<'_>,
        space: &SpaceId,
        execution: &ExecutionId,
        account: Option<shoal_protocol::usage::Account>,
    );

    /// Usage then reads the session until its agent ends, whatever session the
    /// agent reports next.
    fn session_reported(
        &self,
        tx: &Write<'_>,
        reported: (&SpaceId, &AgentSessionId),
        ran: (&crate::agent::Agent, &ExecutionId),
    );

    /// Usage then reads the rest of the session, also after a crash.
    fn agent_ended(
        &self,
        tx: &Write<'_>,
        ended: (&SpaceId, &AgentSessionId),
        ran: (&crate::agent::Agent, &ExecutionId),
    );
}

#[interface]
pub trait PoolRecords: Send + Sync {
    fn admission_interests(&self) -> Vec<shoal_store::watches::Interest>;

    /// Leaves out the CI jobs it queued itself, whose entries count them.
    fn pool_claims(&self, state: &shoal_store::State) -> Vec<PoolClaim>;
}

#[interface]
pub trait SpaceRecords: Send + Sync {
    fn admission_interests(&self) -> Vec<shoal_store::watches::Interest>;

    fn removal_settled(&self, state: &State, id: &SpaceId) -> bool;

    fn opened_chat(&self, tx: &Write<'_>, entry: &str, chat: &SpaceId);

    fn progress(&self, state: &State, id: &SpaceId) -> Option<Progress>;

    fn selected_space(&self, state: &State, selector: &SpaceSelector) -> Result<Option<SpaceId>>;

    fn parent_ids(&self, state: &State) -> std::collections::HashMap<SpaceId, SpaceId>;

    /// `None` when it takes the alert.
    fn alert_refusal(
        &self,
        state: &State,
        id: &SpaceId,
    ) -> Option<shoal_daemon_base::alerts::Refused>;

    fn space_done(&self, state: &State, id: &SpaceId) -> bool;

    /// Routes each change to its space.
    fn done_interests(&self) -> Vec<shoal_store::watches::Interest>;

    fn record_space_mode(
        &self,
        db: &Write<'_>,
        id: &SpaceId,
        mode: &ModeName,
        narrowing: &PermissionsConfig,
    ) -> Result<()>;

    fn conversion_restarts(
        &self,
        state: &State,
        id: &SpaceId,
        conversion: OperationId,
        execution: &ExecutionId,
    ) -> Result<bool>;

    fn switching_agent(&self, state: &State, id: &SpaceId) -> bool;

    fn converting_to_workspaces(&self, state: &State) -> HashSet<SpaceId>;

    /// Routes each change to its space.
    fn conversion_interests(&self) -> Vec<shoal_store::watches::Interest>;

    /// Their agents stay stopped here until the move ends.
    fn moving_spaces(&self, state: &State) -> HashSet<SpaceId>;

    fn writing_their_worktrees(&self, state: &State) -> HashSet<SpaceId>;

    fn status_interests(&self, id: &SpaceId) -> Vec<shoal_store::watches::Interest>;

    fn space_status(
        &self,
        read: &Read<'_>,
        id: &SpaceId,
        pushing: &dyn Fn(&str) -> bool,
    ) -> Result<Option<SpaceStatus>>;
}

#[interface]
pub trait SetupRecords: Send + Sync {
    /// Clears what an earlier setup recorded. Returns whether it reserved.
    fn reserve_setup(&self, tx: &Write<'_>, id: &WorktreeId) -> Result<bool>;

    /// Only while the worktree prepares.
    fn end_setup(&self, tx: &Write<'_>, id: &WorktreeId, error: Option<&str>) -> Result<()>;

    /// `None` unless it waits.
    fn preparation_waits(&self, db: &Read<'_>, id: &SpaceId) -> Result<Option<PreparationWait>>;

    /// Counts one that a restart cut off and this daemon goes on with.
    fn preparation_runs(&self, state: &State, id: &SpaceId) -> Result<bool>;

    fn note_preparation_stopped(&self, db: &Write<'_>, id: &SpaceId) -> Result<()>;
}

#[interface]
pub trait LinkRecords: Send + Sync {
    fn admission_interests(&self) -> Vec<shoal_store::watches::Interest>;

    /// Also of a space below it whose activity it receives while the spaces
    /// `own` have agents of their own.
    fn receives_open_pr_activity(&self, read: &Read, id: &SpaceId, own: &OwnAgents)
    -> Result<bool>;

    /// Routes each change to its space, which can change what each space above
    /// it receives.
    fn open_pr_interests(&self) -> Vec<shoal_store::watches::Interest>;

    /// Also a space below it whose activity its agent receives while the spaces
    /// `own` have agents of their own. An open PR counts, a CI run that has not
    /// finished, and the runs its own merge started.
    fn awaits_item_activity(&self, read: &Read, id: &SpaceId, own: &OwnAgents) -> Result<bool>;

    fn agent_ended(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()>;

    fn issue_workspaces(
        &self,
        read: &Read,
        repository: Option<&RepositoryId>,
        url: &str,
    ) -> Result<Vec<Workspace>>;
}

#[interface]
pub trait DemoRecords: Send + Sync {
    fn record_demo(
        &self,
        tx: &Write<'_>,
        id: &ExecutionId,
        space: &SpaceId,
        launch: &shoal_protocol::demos::Launch,
    ) -> Result<()>;

    fn mark_demo_run(&self, tx: &Write<'_>, id: &ExecutionId) -> Result<()>;

    fn demo_launch(
        &self,
        state: &shoal_store::State,
        id: &ExecutionId,
    ) -> Result<Option<shoal_protocol::demos::Launch>>;
}

#[interface]
pub trait LeaseRecords: Send + Sync {
    fn workspace_ports(&self, state: &shoal_store::State, id: &SpaceId) -> Vec<PortReservation>;
}

#[interface]
pub trait JobRecords: Send + Sync {
    fn admission_interests(&self) -> Vec<shoal_store::watches::Interest>;

    fn recorded_job_spaces(&self, state: &shoal_store::State) -> HashSet<SpaceId>;

    fn runners_registered(&self, state: &shoal_store::State) -> bool;
}

#[interface]
pub trait EditRecords: Send + Sync {
    /// No hook reports their end once the agent is idle.
    fn end_commands(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()>;
}

#[interface]
pub trait ScopeRecords: Send + Sync {
    fn agent_token(
        &self,
        state: &State,
        id: &SpaceId,
    ) -> Option<shoal_protocol::scope_tokens::ScopeToken>;

    fn issue(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
    ) -> Result<shoal_protocol::scope_tokens::ScopeToken>;

    fn revoke(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        token: &shoal_protocol::scope_tokens::ScopeToken,
    ) -> Result<()>;
}

#[interface]
pub trait ApprovalRecords: Send + Sync {
    fn release_decided_by(&self, tx: &Write<'_>, id: &SpaceId) -> Result<Released>;

    /// Counts requests the space only proposed.
    fn waits_for_decision(&self, read: &Read<'_>, id: &SpaceId) -> Result<bool>;
}

#[interface]
pub trait ThreadRecords: Send + Sync {
    fn waits_for_holder(&self, read: &Read<'_>, id: &SpaceId) -> Result<bool>;

    fn current_thread(
        &self,
        state: &State,
        id: &SpaceId,
    ) -> Option<shoal_protocol::item_numbers::ItemNumber>;
}

#[interface]
pub trait AlertRecords: Send + Sync {
    /// An alert of a kind that goes up the tree goes to the coordinator of the
    /// space it names, with `agents` those the daemon tracks. A party that
    /// refuses it leaves it to the user; a store failure fails `tx`.
    fn notify(
        &self,
        tx: &Write<'_>,
        agents: &shoal_store::tree::TrackedAgents,
        alert: shoal_daemon_base::alerts::NewAlert,
    ) -> Result<shoal_daemon_base::notifications::Alerted>;

    /// `None` where the space takes none, recording nothing; a store failure fails
    /// `tx`.
    fn tell_space(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        kind: AlertKind,
        message: String,
    ) -> Result<Option<shoal_daemon_base::notifications::Alerted>>;
}

/// The daemon reserves a space before its final checks, and the transactions
/// that record new work read the reservation.
#[interface]
pub trait Removals: Send + Sync {
    /// Also refuses for a space that is not ready.
    fn require_taking_work(&self, db: &shoal_store::Read<'_>, id: &SpaceId) -> Result<()>;

    fn being_removed(&self, id: &SpaceId) -> bool;
}

pub struct SpaceStatus {
    pub name: String,
    pub thread: Option<Waiting>,
    pub approval: Option<Waiting>,
    pub done: Option<Done>,
    pub ready: Option<Ready>,
    pub progress: Steps,
}

pub struct Waiting {
    pub number: ItemNumber,
    pub about: String,
}

pub struct Done {
    pub summary: Option<String>,
}

pub struct Ready {
    pub item_url: Option<String>,
}

#[derive(Default)]
pub struct Steps {
    pub line: Option<String>,
    pub done: usize,
    pub total: usize,
}
