//! What leases need of the rest of the daemon, one interface per capability
//! of the subsystem that provides it.
use shoal_store::Write;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Result;
use futures_util::future::BoxFuture;
use rusqlite::Connection;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_interface_derive::interface;
use shoal_protocol::approvals::{ApprovalRequest, Target};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

use crate::{
    callers::Caller,
    config::{Config, Effective},
    hooks::{Hook, HookKind},
    model::{Repository, Space, Workspace},
    notifications::Coordinators,
    time::UnixTime,
};

/// The rest of the daemon, which each operation that reaches beyond leases
/// takes, as one interface per capability.
pub trait Daemon: Send + Sync {
    fn spaces(&self) -> &dyn Spaces;
    fn hooks(&self) -> &dyn Hooks;
    fn settings(&self) -> &dyn Settings;
    fn repositories(&self) -> &dyn Repositories;
    fn agents(&self) -> &dyn Agents;
    fn queue(&self) -> &dyn Queue;
    fn demos(&self) -> &dyn Demos;
    fn messages(&self) -> &dyn Messages;
    fn approvals(&self) -> &dyn Approvals;
    fn coordinators(&self) -> &dyn Coordinators;
}

/// The workspaces leases belong to.
#[interface]
pub trait Spaces: Send + Sync {
    /// The workspace `selector` names, refusing a chat.
    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>>;

    /// The workspace or chat `selector` names.
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>>;

    /// The workspace `id`, as it is now.
    fn workspace_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Workspace>>;

    /// Record a request of the workspace `id` as its activity, which keeps
    /// it from idle cleanup. A failure is logged.
    fn touch<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()>;

    /// Fail the setup of the workspace `id` with `message` while it is
    /// ready; a lifecycle operation that reserved it meanwhile, such as a
    /// removal, keeps its own state.
    fn fail_setup<'a>(&'a self, id: &'a SpaceId, message: String) -> BoxFuture<'a, Result<()>>;
}

/// The hooks workspaces' settings configure, which run in their worktrees.
#[interface]
pub trait Hooks: Send + Sync {
    /// The executable of the hook `kind` of `workspace`, where its settings
    /// configure one.
    fn hook<'a>(
        &'a self,
        workspace: &'a Workspace,
        kind: HookKind,
    ) -> BoxFuture<'a, Result<Option<PathBuf>>>;

    /// Prove that the worktree of `workspace` is still its own, before a
    /// hook runs there.
    fn verify_worktree<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<()>>;

    /// Run `hook` of `workspace` with its `executable`, in the environment
    /// its settings give hooks, without waiting for what it leaves running.
    fn run_hook<'a>(
        &'a self,
        workspace: &'a Workspace,
        hook: Hook<'a>,
        executable: &'a Path,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The settings of the repositories leases are configured in.
#[interface]
pub trait Settings: Send + Sync {
    /// The settings of `workspace` after every layer, over the global
    /// `config` the caller also reads, so one operation never combines two
    /// versions.
    fn settings<'a>(
        &'a self,
        config: &'a Config,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>>;

    /// The settings of `space`, a workspace or a chat, as its agents'
    /// launches read them, over the global `config`.
    fn space_settings<'a>(
        &'a self,
        config: &'a Config,
        space: &'a Space,
    ) -> BoxFuture<'a, Result<Effective>>;
}

/// The registered repositories, which a pool's members borrow.
#[interface]
pub trait Repositories: Send + Sync {
    /// Every registered repository.
    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>>;
}

/// The agents that acquire leases, which end with them.
#[interface]
pub trait Agents: Send + Sync {
    /// The space of the agent a request from `caller` comes from: the agent
    /// its execution runs, else the one whose process tree registered it.
    fn caller_agent<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Option<SpaceId>>;

    /// Every execution with a record, which a recorded end deletes.
    fn recorded_executions(&self) -> BoxFuture<'_, Result<HashSet<ExecutionId>>>;

    /// The spaces whose agent has not ended for good: it runs, sleeps, waits
    /// in the agent queue for its restore, or restarts.
    fn agent_spaces(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>>;

    /// The asleep agents, which keep their leases while they sleep, the one
    /// whose space ranks lowest in the agent queue first: every one, or
    /// with `yielding_to` those whose space's priority is no higher than
    /// that space's, which may give it a lease.
    fn sleepers<'a>(
        &'a self,
        yielding_to: Option<&'a SpaceId>,
    ) -> BoxFuture<'a, Result<Vec<Sleeper>>>;
}

/// The agent queue, which starts agents.
#[interface]
pub trait Queue: Send + Sync {
    /// Whether an agent launch waits to start in the space `id`.
    fn has_queued_launch<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;
}

/// The demos, whose leases end with their executions.
#[interface]
pub trait Demos: Send + Sync {
    /// Whether `execution` runs a demo.
    fn runs_demo<'a>(&'a self, execution: &'a ExecutionId) -> BoxFuture<'a, Result<bool>>;
}

/// The messages queued for agents.
#[interface]
pub trait Messages: Send + Sync {
    /// Tell the agent of the space `id` `message` once it runs again,
    /// without waking it.
    fn tell_agent<'a>(&'a self, id: &'a SpaceId, message: String) -> BoxFuture<'a, ()>;
}

/// An asleep agent, as the leases it keeps read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sleeper {
    pub space: SpaceId,
    /// When its harness stopped.
    pub since: UnixTime,
    /// How long it keeps the leases that keep something running: its
    /// space's `[sleep] keep_leases_minutes`.
    pub keeps_running: Duration,
}

impl Sleeper {
    /// Whether it has slept past how long it keeps its running leases.
    pub fn overdue(&self, now: UnixTime) -> bool {
        now.duration_since(self.since) >= self.keeps_running
    }
}

/// The approval requests a lease that needs one waits for.
#[interface]
pub trait Approvals: Send + Sync {
    /// Tell whoever decides the pending `request` about it.
    fn announce<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, ()>;
}

/// The records of other subsystems that leases read or write in the
/// transaction that claims or releases one, so nothing they check changes
/// before the claim commits: a decision never lands between the check and
/// the claim. One interface per subsystem; their methods run on the store's
/// thread, so they are not futures.
pub trait Records: Send + Sync {
    fn approvals(&self) -> &dyn ApprovalRecords;
    fn repositories(&self) -> &dyn RepositoryRecords;
    fn spaces(&self) -> &dyn SpaceRecords;
}

/// The approval requests' records.
#[interface]
pub trait ApprovalRecords: Send + Sync {
    /// Record the approval `request` unless a grant covers it, returning
    /// the request still waiting for or refused a decision, or `None` once
    /// granted.
    fn check_approval(
        &self,
        tx: &Write<'_>,
        request: ApprovalRequest,
    ) -> Result<Option<ApprovalRequest>>;

    /// Cancel the approval request of `owner` for `name` of `target`, or end
    /// its grant, returning whether there was one.
    fn release_approval(
        &self,
        tx: &Write<'_>,
        owner: &SpaceId,
        target: &Target,
        name: &str,
    ) -> Result<bool>;

    /// The active approval request of `owner` for `name` of `target`.
    fn current_approval(
        &self,
        db: &Connection,
        owner: &SpaceId,
        target: &Target,
        name: &str,
    ) -> Result<Option<ApprovalRequest>>;
}

/// The registered repositories' records.
#[interface]
pub trait RepositoryRecords: Send + Sync {
    /// Why a pool member cannot borrow the registered `repository` now, or
    /// `None` when it can.
    fn unborrowable(
        &self,
        db: &Connection,
        repository: &Repository,
    ) -> Result<Option<Unborrowable>>;
}

/// The spaces' records.
#[interface]
pub trait SpaceRecords: Send + Sync {
    /// The name of the space `id`, while it exists.
    fn space_name(&self, db: &Connection, id: &SpaceId) -> Result<Option<SpaceName>>;

    /// The repository of the space `id`, while it exists and has one.
    fn space_repository(&self, db: &Connection, id: &SpaceId) -> Result<Option<RepositoryId>>;
}

/// Why a registered repository cannot be borrowed, in the order the checks
/// run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unborrowable {
    /// It is no longer registered at the path it was resolved at.
    Registration,
    /// Its removal is incomplete.
    Removal,
    /// Its move is incomplete.
    Move,
    /// A managed workspace's worktree is at its checkout's path.
    Worktree,
}
