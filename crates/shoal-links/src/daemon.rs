use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::config::Effective;
use shoal_daemon_base::{
    alerts::{About, Alert, AlertKind, NewAlert, Refused, Unread},
    blockers::{ChangedBlockers, IssueBlockerEdit},
    callers::{
        Caller,
        reach::{Need, Reach},
    },
    notifications::{Alerted, Coordinators},
    permitted_actions::Action,
};
use shoal_forge::updates::ReviewSync;
use shoal_forge_types::{
    ci::commit_status::CommitStatus,
    items::{link::Selection, reference::ItemRef},
    numbers::PullNumber,
};
use shoal_ids::{
    delivery_ids::DeliveryId, execution_ids::ExecutionId, repository_ids::RepositoryId,
    space_ids::SpaceId, worktree_ids::WorktreeId,
};
use shoal_interface_derive::interface;
use shoal_protocol::item_numbers::ItemNumber;
use shoal_protocol::{
    agent::Agent,
    approvals::ApprovalRequest,
    config::permissions::{self, PermissionKey},
    hub::directory::Directory,
    model::{
        ChangedOnBothSides, ConflictCheck, EventCause, Repository, Selected, Space, SpaceRef,
        Workspace,
    },
    processes::Leftover,
    space_names::SpaceSelector,
};
use shoal_refs::{BranchName, CommitId};
use shoal_store::{
    Read, State, Write,
    tree::{OwnAgents, Receiver, TrackedAgents},
};

use crate::space::LinkSpace;

pub trait Daemon: Send + Sync {
    fn spaces(&self) -> &dyn Spaces;
    fn conflicts(&self) -> &dyn Conflicts;
    fn progress(&self) -> &dyn Progress;
    fn issue_blockers(&self) -> &dyn IssueBlockers;
    fn leftovers(&self) -> &dyn Leftovers;
    fn usage(&self) -> &dyn Usage;
    fn repositories(&self) -> &dyn Repositories;
    fn settings(&self) -> &dyn Settings;
    fn agents(&self) -> &dyn Agents;
    fn messages(&self) -> &dyn Messages;
    fn hub(&self) -> &dyn Hub;
    fn relay(&self) -> &dyn Relay;
    fn scope(&self) -> &dyn Scope;
    fn permissions(&self) -> &dyn Permissions;
    fn approvals(&self) -> &dyn Approvals;
    fn alerts(&self) -> &dyn Alerts;
    fn coordinators(&self) -> &dyn Coordinators;
    fn gate(&self) -> &dyn Gate;
    fn reviews(&self) -> &dyn Reviews;
}

#[interface]
pub trait Spaces: Send + Sync {
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>>;

    /// The ID of the space `space` returns, without loading it.
    fn select_space_id<'a>(&'a self, selector: &'a SpaceSelector)
    -> BoxFuture<'a, Result<SpaceId>>;

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>>;

    /// The space `id` as it acts for itself, a built-in one such as space 0
    /// included.
    fn acting_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>>;

    fn verify_space<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<()>>;

    fn select_items<'a>(
        &'a self,
        space: &'a LinkSpace,
        selection: &'a Selection,
        elsewhere: bool,
    ) -> BoxFuture<'a, Result<Selected>>;

    fn present_spaces(&self) -> BoxFuture<'_, Result<Vec<Space>>>;

    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>>;

    fn workspace_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Workspace>>;

    /// The worktree as the space `id`, which has access to it, sees it.
    fn workspace_in<'a>(
        &'a self,
        id: &'a SpaceId,
        worktree: &'a WorktreeId,
    ) -> BoxFuture<'a, Result<Workspace>>;

    fn workspaces_within<'a>(
        &'a self,
        root: Option<&'a SpaceId>,
    ) -> BoxFuture<'a, Result<Vec<Workspace>>>;

    fn verify_worktree<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<()>>;

    fn branch_owner<'a>(
        &'a self,
        id: &'a RepositoryId,
        branch: &'a BranchName,
    ) -> BoxFuture<'a, Result<Option<SpaceId>>>;

    fn available_branch<'a>(
        &'a self,
        id: &'a RepositoryId,
        name: &'a str,
        reserved: &'a [BranchName],
    ) -> BoxFuture<'a, Result<BranchName>>;

    fn pull_workspace<'a>(
        &'a self,
        id: &'a RepositoryId,
        url: &'a ItemRef,
        number: PullNumber,
    ) -> BoxFuture<'a, Result<Option<Workspace>>>;
}

#[interface]
pub trait Conflicts: Send + Sync {
    fn watched_conflicts<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        only_sensitive: bool,
    ) -> BoxFuture<'a, Result<Option<ConflictCheck>>>;
}

#[interface]
pub trait IssueBlockers: Send + Sync {
    fn change_issue_blockers(
        &self,
        edit: IssueBlockerEdit,
    ) -> BoxFuture<'_, Result<ChangedBlockers>>;
}

#[interface]
pub trait Progress: Send + Sync {
    fn request_publication(&self, id: &SpaceId);
}

#[interface]
pub trait Leftovers: Send + Sync {
    fn undelivered_leftovers(&self, id: &SpaceId, room: usize) -> Result<Vec<Leftover>>;
}

#[interface]
pub trait Usage: Send + Sync {
    fn rise_after_call(&self, id: &SpaceId) -> Option<u64>;
}

#[interface]
pub trait Repositories: Send + Sync {
    fn repository<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Repository>>;

    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>>;

    fn repository_workspaces<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Vec<Workspace>>>;

    fn request_sync(&self, id: &RepositoryId);
}

#[interface]
pub trait Settings: Send + Sync {
    fn acting_settings<'a>(&'a self, space: &'a LinkSpace) -> BoxFuture<'a, Result<Effective>>;

    fn space_settings<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<Effective>>;

    fn repository_settings<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Effective>>;

    fn settings_in<'a>(&'a self, id: Option<&'a RepositoryId>) -> BoxFuture<'a, Result<Effective>>;

    fn workspace_settings<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>>;
}

#[interface]
pub trait Agents: Send + Sync {
    fn own_agents(&self) -> BoxFuture<'_, Result<OwnAgents>>;

    fn tracked_agents(&self) -> BoxFuture<'_, TrackedAgents>;

    fn agent_of<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, Option<Agent>>;

    fn space_agent<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<SpaceAgent>>;

    fn manual_sleep(&self, id: &SpaceId) -> bool;

    fn wakes_held<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    fn switch_before_wake<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;
}

pub struct SpaceAgent {
    pub done: bool,
    /// Whether it has an agent that runs, sleeps, is queued, restarts or
    /// waits for a conversion to restart it.
    pub present: bool,
}

#[interface]
pub trait Messages: Send + Sync {
    fn unread_messages<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Unread>>;

    /// All of the space's unread messages once they settle, or none while
    /// they wait for more.
    fn deliverable_messages<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<Vec<Alert>>>;

    /// Waits for the messages to settle.
    fn settled_messages<'a>(
        &'a self,
        space: &'a Space,
        messages: Vec<Alert>,
    ) -> BoxFuture<'a, Result<Vec<Alert>>>;
}

#[interface]
pub trait Hub: Send + Sync {
    fn reaches_hub(&self) -> bool;

    fn coordinator_elsewhere<'a>(&'a self, below: &'a SpaceId) -> BoxFuture<'a, bool>;

    /// `None` on a machine that joined no network. Fails while the hub
    /// cannot be reached.
    fn other_machines(&self) -> BoxFuture<'_, Result<Option<Directory>>>;

    /// Whether this machine is a hub or joined one.
    fn in_network(&self) -> BoxFuture<'_, bool>;
}

#[interface]
pub trait Relay: Send + Sync {
    fn pass_up_activity<'a>(
        &'a self,
        above: SpaceId,
        space: &'a SpaceRef,
        message: String,
        delivery: DeliveryId,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Scope: Send + Sync {
    fn reach<'a>(&'a self, caller: &'a Caller, need: Need) -> BoxFuture<'a, Result<Reach>>;

    fn controls<'a>(&'a self, caller: &'a Caller, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;
}

#[interface]
pub trait Permissions: Send + Sync {
    fn authorize_action<'a>(
        &'a self,
        caller: &'a Caller,
        action: Action,
    ) -> BoxFuture<'a, Result<()>>;

    /// The actions are authorized together: none is taken until all may be.
    fn authorize_actions<'a>(
        &'a self,
        caller: &'a Caller,
        actions: Vec<Action>,
    ) -> BoxFuture<'a, Result<()>>;

    fn caller_permissions<'a>(
        &'a self,
        caller: &'a Caller,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<permissions::Permissions>>;

    fn refuse_denied<'a>(
        &'a self,
        caller: &'a Caller,
        key: PermissionKey,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Approvals: Send + Sync {
    fn announce<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, ()>;
}

#[interface]
pub trait Alerts: Send + Sync {
    fn tell_space<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, bool>;

    fn notify_about(&self, about: About, kind: AlertKind, message: String) -> BoxFuture<'_, ()>;
}

#[interface]
pub trait Gate: Send + Sync {
    fn ensure_gate_hears<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Reviews: Send + Sync {
    fn merge_review_required(&self, settings: &Effective, caller: &Caller) -> bool;

    fn require_merge_review<'a>(
        &'a self,
        owner: &'a Workspace,
        head: &'a CommitId,
    ) -> BoxFuture<'a, Result<()>>;

    fn pull_reviewer<'a>(&'a self, url: &'a ItemRef) -> BoxFuture<'a, Result<Option<Workspace>>>;

    fn require_pr_review<'a>(
        &'a self,
        workspace: &'a Workspace,
        head: &'a CommitId,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<()>>;

    fn head_status<'a>(
        &'a self,
        owner: &'a Workspace,
        head: &'a CommitId,
    ) -> BoxFuture<'a, Result<Option<CommitStatus>>>;

    /// None while the space imports none of the PR's reviews.
    fn synced_activity(&self, id: &SpaceId, pull: &ItemRef) -> Option<ReviewSync>;

    /// Also imports the reviews people wrote on the forge.
    fn sync_published<'a>(
        &'a self,
        owner: &'a SpaceId,
        pull: &'a ItemRef,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The methods run on the store's thread, so they are not futures.
pub trait Records: Send + Sync {
    fn spaces(&self) -> &dyn SpaceRecords;
    fn ready_marks(&self) -> &dyn ReadyMarkRecords;
    fn bases(&self) -> &dyn BaseRecords;
    fn conflicts(&self) -> &dyn ConflictRecords;
    fn tree(&self) -> &dyn TreeRecords;
    fn approvals(&self) -> &dyn ApprovalRecords;
    fn alerts(&self) -> &dyn AlertRecords;
}

#[interface]
pub trait SpaceRecords: Send + Sync {
    fn ensure_accepts_links(&self, db: &Read<'_>, id: &SpaceId) -> Result<()>;

    fn accepts_links(&self, db: &Read<'_>, id: &SpaceId) -> Result<bool>;

    fn space_done(&self, state: &State, id: &SpaceId) -> bool;
}

#[interface]
pub trait ReadyMarkRecords: Send + Sync {
    fn forget_ready_marks(&self, db: &Write<'_>, id: &SpaceId, urls: &[String]) -> Result<()>;
}

#[interface]
pub trait BaseRecords: Send + Sync {
    /// Returns false once the workspace no longer builds on `moved.from`.
    fn change_base(&self, tx: &Write<'_>, id: &WorktreeId, moved: &BaseMove<'_>) -> Result<bool>;
}

/// A restack's move of a worktree off its merged base `from`.
pub struct BaseMove<'a> {
    pub from: &'a WorktreeId,
    /// A worktree to stack on, whose branch the moved one then compares with.
    pub new_base: Option<&'a WorktreeId>,
    /// The ref to compare with without a new base worktree.
    pub target: &'a str,
    pub merged_head: &'a CommitId,
    pub cause: EventCause,
}

#[interface]
pub trait ConflictRecords: Send + Sync {
    fn changed_on_both_sides(&self, state: &State) -> Vec<(SpaceId, ChangedOnBothSides)>;
}

#[interface]
pub trait TreeRecords: Send + Sync {
    fn delegated(&self, db: &Read<'_>, id: &SpaceId, agents: &OwnAgents) -> Result<Vec<SpaceRef>>;

    fn receiving_paths(
        &self,
        db: &Read<'_>,
        id: &SpaceId,
        agents: &OwnAgents,
    ) -> Result<Vec<Vec<SpaceId>>>;

    fn delegated_elsewhere(
        &self,
        db: &Read<'_>,
        agents: &OwnAgents,
    ) -> Result<Vec<(SpaceId, Vec<SpaceRef>)>>;
}

#[derive(Clone, Copy)]
pub enum ProposalKind {
    Issue,
    Pull,
    Push,
    Label,
}

#[interface]
pub trait ApprovalRecords: Send + Sync {
    /// Finds the identical proposal still pending instead; the `bool` says
    /// whether this call recorded it.
    fn record_proposal(
        &self,
        tx: &Write<'_>,
        request: ApprovalRequest,
        kind: ProposalKind,
    ) -> Result<(ApprovalRequest, bool)>;

    fn save_proposal(&self, tx: &Write<'_>, request: &ApprovalRequest) -> Result<()>;

    fn forget_proposal(&self, tx: &Write<'_>, request: &ApprovalRequest) -> Result<()>;

    fn retire_approval(&self, tx: &Write<'_>, key: &str) -> Result<()>;

    fn approval_by_number(
        &self,
        read: &Read<'_>,
        number: ItemNumber,
    ) -> Result<Option<ApprovalRequest>>;

    fn known_approval(&self, read: &Read<'_>, number: ItemNumber) -> Result<ApprovalRequest>;

    fn approval_by_key(&self, read: &Read<'_>, key: &str) -> Result<Option<ApprovalRequest>>;

    fn approval_requests(
        &self,
        read: &Read<'_>,
        space: Option<&SpaceId>,
    ) -> Result<Vec<ApprovalRequest>>;
}

#[interface]
pub trait AlertRecords: Send + Sync {
    fn queue_alert_in(&self, tx: &Write<'_>, id: &SpaceId, alert: &NewAlert) -> Result<()>;

    /// Queue `alert` in `tx` for the agent of the space `id`, which reads it
    /// once it runs, or say why the space refuses it, recording nothing.
    fn offer_alert_in(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        alert: &NewAlert,
    ) -> Result<Result<Alerted, Refused>>;

    /// Record `alert`, one of Shoal's events in the space it names, in `tx`
    /// for that space's coordinator, which [`Self::coordinator_of`] finds.
    /// The coordinator may run on another machine. Space 0 takes it, and
    /// what a coordinator refuses, only when it is `for_user`.
    fn tell_coordinator_in(
        &self,
        tx: &Write<'_>,
        agents: &TrackedAgents,
        alert: &NewAlert,
        for_user: bool,
    ) -> Result<Alerted>;

    /// The coordinator of the space `id` that Shoal's events in it reach,
    /// with `agents` those the daemon tracks.
    fn coordinator_of(
        &self,
        db: &Read<'_>,
        id: &SpaceId,
        agents: &TrackedAgents,
    ) -> Result<Receiver>;
}
