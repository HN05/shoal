use shoal_store::{Read, State, Write};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_interface_derive::interface;
use shoal_protocol::approvals::{ApprovalRequest, Target};
use shoal_protocol::priority::Priority;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

use crate::{
    callers::Caller,
    config::{Config, Effective},
    hooks::{Hook, HookKind},
    model::{Repository, Space, Workspace},
    notifications::Coordinators,
    time::UnixTime,
};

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

#[interface]
pub trait Spaces: Send + Sync {
    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>>;

    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>>;

    fn workspace_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Workspace>>;

    fn touch<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()>;

    /// A lifecycle operation that reserved the workspace meanwhile, such as
    /// a removal, keeps its own state.
    fn fail_setup<'a>(&'a self, id: &'a SpaceId, message: String) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Hooks: Send + Sync {
    fn hook<'a>(
        &'a self,
        workspace: &'a Workspace,
        kind: HookKind,
    ) -> BoxFuture<'a, Result<Option<PathBuf>>>;

    fn verify_worktree<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<()>>;

    /// Does not wait for what the hook leaves running.
    fn run_hook<'a>(
        &'a self,
        workspace: &'a Workspace,
        hook: Hook<'a>,
        executable: &'a Path,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Settings: Send + Sync {
    /// The caller reads the same global `config`, so one operation never
    /// combines two versions.
    fn settings<'a>(
        &'a self,
        config: &'a Config,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>>;

    fn space_settings<'a>(
        &'a self,
        config: &'a Config,
        space: &'a Space,
    ) -> BoxFuture<'a, Result<Effective>>;
}

#[interface]
pub trait Repositories: Send + Sync {
    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>>;
}

#[interface]
pub trait Agents: Send + Sync {
    /// The agent the caller's execution runs, else the one whose process
    /// tree registered it.
    fn caller_agent<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Option<SpaceId>>;

    fn recorded_executions(&self) -> BoxFuture<'_, Result<HashSet<ExecutionId>>>;

    /// An agent that has not ended for good runs, sleeps, waits in the
    /// agent queue for its restore, or restarts.
    fn agent_spaces(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>>;

    fn asleep_agents(&self) -> BoxFuture<'_, Result<HashMap<SpaceId, UnixTime>>>;
}

#[interface]
pub trait Queue: Send + Sync {
    fn has_queued_launch<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    fn ranked_spaces<'a>(
        &'a self,
        ids: &'a [SpaceId],
    ) -> BoxFuture<'a, Result<Vec<(SpaceId, Priority)>>>;
}

#[interface]
pub trait Demos: Send + Sync {
    fn runs_demo<'a>(&'a self, execution: &'a ExecutionId) -> BoxFuture<'a, Result<bool>>;
}

#[interface]
pub trait Messages: Send + Sync {
    /// Does not wake the agent.
    fn tell_agent<'a>(&'a self, id: &'a SpaceId, message: String) -> BoxFuture<'a, ()>;
}

#[interface]
pub trait Approvals: Send + Sync {
    fn announce<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, ()>;
}

/// The methods run in the transaction that claims or releases a lease, so a
/// decision never lands between the check and the claim. They run on the
/// store's thread, so they are not futures.
pub trait Records: Send + Sync {
    fn agents(&self) -> &dyn AgentRecords;
    fn approvals(&self) -> &dyn ApprovalRecords;
    fn repositories(&self) -> &dyn RepositoryRecords;
    fn spaces(&self) -> &dyn SpaceRecords;
}

#[interface]
pub trait AgentRecords: Send + Sync {
    /// When the agent of `space` fell asleep, as [`Agents::asleep_agents`]
    /// reports it, or `None` while it does not sleep.
    fn asleep_since(&self, state: &State, space: &SpaceId) -> Result<Option<UnixTime>>;
}

#[interface]
pub trait ApprovalRecords: Send + Sync {
    /// `None` once a grant covers the request.
    fn check_approval(
        &self,
        tx: &Write<'_>,
        request: ApprovalRequest,
    ) -> Result<Option<ApprovalRequest>>;

    /// Returns whether there was a request or grant.
    fn release_approval(
        &self,
        tx: &Write<'_>,
        owner: &SpaceId,
        target: &Target,
        name: &str,
    ) -> Result<bool>;

    fn current_approval(
        &self,
        read: &Read<'_>,
        owner: &SpaceId,
        target: &Target,
        name: &str,
    ) -> Result<Option<ApprovalRequest>>;
}

#[interface]
pub trait RepositoryRecords: Send + Sync {
    fn unborrowable(&self, db: &Read<'_>, repository: &Repository) -> Result<Option<Unborrowable>>;
}

#[interface]
pub trait SpaceRecords: Send + Sync {
    fn space_name(&self, state: &State, id: &SpaceId) -> Option<SpaceName>;

    fn space_repository(&self, state: &State, id: &SpaceId) -> Option<RepositoryId>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unborrowable {
    /// No longer registered at the path it was resolved at.
    Registration,
    Removal,
    Move,
    /// A managed workspace's worktree is at the checkout's path.
    Worktree,
}
