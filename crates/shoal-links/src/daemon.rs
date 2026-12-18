//! What links need of the rest of the daemon, one interface per capability
//! of the subsystem that provides it.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::config::Effective;
use shoal_daemon_base::{
    alerts::{About, Alert, AlertKind, NewAlert, Unread},
    blockers::{ChangedBlockers, IssueBlockerEdit},
    callers::{
        Caller,
        reach::{Need, Reach},
    },
    notifications::Coordinators,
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
    space_ids::SpaceId,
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
    tree::{OwnAgents, Receiver},
};

use crate::space::LinkSpace;

/// The rest of the daemon, which each operation that reaches beyond links
/// takes, as one interface per capability.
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
    fn routing(&self) -> &dyn Routing;
    fn scope(&self) -> &dyn Scope;
    fn permissions(&self) -> &dyn Permissions;
    fn approvals(&self) -> &dyn Approvals;
    fn alerts(&self) -> &dyn Alerts;
    fn coordinators(&self) -> &dyn Coordinators;
    fn gate(&self) -> &dyn Gate;
    fn reviews(&self) -> &dyn Reviews;
}

/// The spaces and workspaces requests about items come from.
#[interface]
pub trait Spaces: Send + Sync {
    /// The workspace or chat `selector` names, by ID or name.
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>>;

    /// The workspace or chat with the ID `id`, while it exists.
    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>>;

    /// Verify a workspace's worktree before a request relies on it.
    fn verify_space<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<()>>;

    /// The items `selection` names among the space's links, each with the
    /// relations the space links it under. With `elsewhere`, an issue or
    /// PR URL of another repository selects that item.
    fn select_items<'a>(
        &'a self,
        space: &'a LinkSpace,
        selection: &'a Selection,
        elsewhere: bool,
    ) -> BoxFuture<'a, Result<Selected>>;

    /// The present workspaces by name, then the chats in start order.
    fn present_spaces(&self) -> BoxFuture<'_, Result<Vec<Space>>>;

    /// The workspace `selector` names, refusing a chat.
    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>>;

    /// The workspace `id`, as it is now.
    fn workspace_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Workspace>>;

    /// The workspaces of the space `root` and those below it, or every
    /// workspace.
    fn workspaces_within<'a>(
        &'a self,
        root: Option<&'a SpaceId>,
    ) -> BoxFuture<'a, Result<Vec<Workspace>>>;

    /// Prove that the worktree of `workspace` is still its own, before a
    /// request relies on it.
    fn verify_worktree<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<()>>;

    /// The workspace of the repository `id` that owns `branch`.
    fn branch_owner<'a>(
        &'a self,
        id: &'a RepositoryId,
        branch: &'a BranchName,
    ) -> BoxFuture<'a, Result<Option<SpaceId>>>;

    /// `name`, or the name derived from it that neither a branch or
    /// workspace of the repository `id` nor `reserved` takes yet.
    fn available_branch<'a>(
        &'a self,
        id: &'a RepositoryId,
        name: &'a str,
        reserved: &'a [BranchName],
    ) -> BoxFuture<'a, Result<BranchName>>;

    /// The workspace of the repository `id` at a commit made for, or
    /// linked to, the fork's PR `url` numbered `number`.
    fn pull_workspace<'a>(
        &'a self,
        id: &'a RepositoryId,
        url: &'a ItemRef,
        number: PullNumber,
    ) -> BoxFuture<'a, Result<Option<Workspace>>>;
}

/// The conflict checks of workspaces' branches.
#[interface]
pub trait Conflicts: Send + Sync {
    /// The conflicts a workspace watch reports for the workspace
    /// `selector` names, or none when `only_sensitive` and its repository
    /// lists no sensitive files.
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

/// The progress spaces publish on their PRs.
#[interface]
pub trait Progress: Send + Sync {
    /// Publish the progress of the space `id` on its PRs again soon.
    fn request_publication(&self, id: &SpaceId);
}

/// The processes a space's commands left running.
#[interface]
pub trait Leftovers: Send + Sync {
    /// The leftovers of the space `id` its agent has not been told about,
    /// as many as one delivery names in `room` bytes.
    fn undelivered_leftovers(&self, id: &SpaceId, room: usize) -> Result<Vec<Leftover>>;
}

/// The memory workspaces' processes use.
#[interface]
pub trait Usage: Send + Sync {
    /// As a tool call of the agent of the space `id` ends, how far the
    /// agent's own memory rose during it, when it should hear that it ran a
    /// build directly.
    fn rise_after_call(&self, id: &SpaceId) -> Option<u64>;
}

/// The registered repositories.
#[interface]
pub trait Repositories: Send + Sync {
    /// The registered repository `id`.
    fn repository<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Repository>>;

    /// Every registered repository.
    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>>;

    /// The workspaces of the repository `id`.
    fn repository_workspaces<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Vec<Workspace>>>;

    /// Sync the local default branch of the repository `id` before the
    /// next scheduled pass.
    fn request_sync(&self, id: &RepositoryId);
}

/// The settings of spaces and places, after their repositories' config
/// layers.
#[interface]
pub trait Settings: Send + Sync {
    /// The settings of `space` in the repository it acts in.
    fn acting_settings<'a>(&'a self, space: &'a LinkSpace) -> BoxFuture<'a, Result<Effective>>;

    /// The settings of `space`, in its own repository or, for a chat
    /// without one, under the global config.
    fn space_settings<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<Effective>>;

    /// The settings of the registered repository `id`, with the file in
    /// its checkout.
    fn repository_settings<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Effective>>;

    /// The settings of a place outside a worktree in the repository `id`,
    /// or the global config's alone without one.
    fn settings_in<'a>(&'a self, id: Option<&'a RepositoryId>) -> BoxFuture<'a, Result<Effective>>;

    /// The settings of `workspace`, read from its worktree.
    fn workspace_settings<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>>;
}

/// The agents the daemon tracks.
#[interface]
pub trait Agents: Send + Sync {
    /// The spaces with an agent of their own, which keep their activity.
    fn own_agents(&self) -> BoxFuture<'_, Result<OwnAgents>>;

    /// The agent the execution `id` runs, while it does.
    fn agent_of<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, Option<Agent>>;

    /// What the daemon records of the agent of the space `id`.
    fn space_agent<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<SpaceAgent>>;

    fn manual_sleep(&self, id: &SpaceId) -> bool;

    /// Whether the updates of the space `id` wake its agent for no turn for
    /// now, since one would fail as its last did.
    fn wakes_held<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;
}

/// What settling the agent account on a space's issues reads of its agent.
pub struct SpaceAgent {
    pub done: bool,
    /// Whether it has an agent that runs, sleeps, is queued, restarts or
    /// waits for a conversion to restart it.
    pub present: bool,
}

/// The messages queued for agents, which they receive beside their items'
/// activity.
#[interface]
pub trait Messages: Send + Sync {
    /// The unread messages of the space `id`, oldest first, and whether one
    /// of them wakes an idle agent.
    fn unread_messages<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Unread>>;

    /// The unread messages of `space` that have settled: all of them, or
    /// none while they wait for more.
    fn deliverable_messages<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<Vec<Alert>>>;

    /// The unread `messages` of `space` once they have settled, waiting for
    /// them to.
    fn settled_messages<'a>(
        &'a self,
        space: &'a Space,
        messages: Vec<Alert>,
    ) -> BoxFuture<'a, Result<Vec<Alert>>>;
}

/// What the hub reports of the machines joined to it.
#[interface]
pub trait Hub: Send + Sync {
    /// Whether this machine is the hub or reaches it now.
    fn reaches_hub(&self) -> bool;

    /// Whether a space above `below`, a space directly below one on
    /// another machine, has an agent there.
    fn coordinator_elsewhere<'a>(&'a self, below: &'a SpaceId) -> BoxFuture<'a, bool>;

    /// The other machines' spaces the hub's directory lists, with its
    /// machines; none on a machine that joined no network. Fails while the hub
    /// cannot be reached.
    fn other_machines(&self) -> BoxFuture<'_, Result<Option<Directory>>>;
}

/// What reaches the other machines of the hub through it.
#[interface]
pub trait Relay: Send + Sync {
    /// Pass `message`, the item activity of `space`, up to the space
    /// `above` on another machine by `delivery`, returning once the hub
    /// took it.
    fn pass_up_activity<'a>(
        &'a self,
        above: SpaceId,
        space: &'a SpaceRef,
        message: String,
        delivery: DeliveryId,
    ) -> BoxFuture<'a, Result<()>>;
}

/// Where coordination sends the events of a space that its coordinator
/// hears.
#[interface]
pub trait Routing: Send + Sync {
    /// Who hears of the daemon's events about the space `id`: its
    /// coordinator here, which may be space 0, or the space above it on
    /// another machine.
    fn coordinator_route<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Receiver>>;
}

/// The spaces a scoped caller reaches.
#[interface]
pub trait Scope: Send + Sync {
    /// The spaces for which `caller` meets `need`.
    fn reach<'a>(&'a self, caller: &'a Caller, need: Need) -> BoxFuture<'a, Result<Reach>>;

    /// Whether `caller` controls the space `id`, here or on another machine.
    fn controls<'a>(&'a self, caller: &'a Caller, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;
}

/// The permissions callers act with.
#[interface]
pub trait Permissions: Send + Sync {
    /// Let `caller` take `action` as its space's permission for the
    /// action's key allows; the user takes every action.
    fn authorize_action<'a>(
        &'a self,
        caller: &'a Caller,
        action: Action,
    ) -> BoxFuture<'a, Result<()>>;

    /// Let `caller` take each of `actions` together: none is taken until
    /// all may be.
    fn authorize_actions<'a>(
        &'a self,
        caller: &'a Caller,
        actions: Vec<Action>,
    ) -> BoxFuture<'a, Result<()>>;

    /// The permissions of `caller`'s space in `repository`, or under the
    /// global config without one.
    fn caller_permissions<'a>(
        &'a self,
        caller: &'a Caller,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<permissions::Permissions>>;

    /// Refuse `caller` the actions `key` governs in `repository` where its
    /// space's permission for it is `deny`, before the work that names one.
    fn refuse_denied<'a>(
        &'a self,
        caller: &'a Caller,
        key: PermissionKey,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The approval requests that proposals and pushes wait for.
#[interface]
pub trait Approvals: Send + Sync {
    /// Tell whoever decides the pending `request` about it.
    fn announce<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, ()>;
}

/// The alerts that tell spaces and the user how a request went.
#[interface]
pub trait Alerts: Send + Sync {
    /// Tell the agent of the space `id` how its request went, wherever the
    /// space runs; whether the message was queued.
    fn tell_space<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, bool>;

    /// Tell the user, or the coordinator of the space `about` names, of a
    /// problem with a request.
    fn notify_about(&self, about: About, kind: AlertKind, message: String) -> BoxFuture<'_, ()>;
}

/// The gate agent, which decides requests where a permission sends them.
#[interface]
pub trait Gate: Send + Sync {
    /// Refuse `request` where its governing permission is `gate` and the
    /// gate agent cannot hear it.
    fn ensure_gate_hears<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>>;
}

/// The local reviews a new PR and a PR merge wait for, as `[review]
/// require_for_pr` and `require_for_merge` ask.
#[interface]
pub trait Reviews: Send + Sync {
    /// Whether `settings` require a review of a PR merge from `caller`.
    fn merge_review_required(&self, settings: &Effective, caller: &Caller) -> bool;

    /// Refuse merging a PR, which `owner` reviews, at `head` until a
    /// finished review of `owner` covers it with every finding resolved.
    fn require_merge_review<'a>(
        &'a self,
        owner: &'a Workspace,
        head: &'a CommitId,
    ) -> BoxFuture<'a, Result<()>>;

    /// The workspace of the newest reviewer of the PR `url` that no
    /// workspace owns, whose reviews are the PR's; none without one.
    fn pull_reviewer<'a>(&'a self, url: &'a ItemRef) -> BoxFuture<'a, Result<Option<Workspace>>>;

    /// Refuse a new PR of `workspace` at `head` from `caller` until a
    /// finished review covers it with every finding resolved.
    fn require_pr_review<'a>(
        &'a self,
        workspace: &'a Workspace,
        head: &'a CommitId,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<()>>;

    /// The `shoal/review` status the reviews of `owner` give `head`; none
    /// when nobody asked a reviewer to review it.
    fn head_status<'a>(
        &'a self,
        owner: &'a Workspace,
        head: &'a CommitId,
    ) -> BoxFuture<'a, Result<Option<CommitStatus>>>;

    /// What the review sync delivers to the space `id` of the activity of
    /// the PR `pull`, which the space's poll leaves out; none while the
    /// space imports none of the PR's reviews.
    fn synced_activity(&self, id: &SpaceId, pull: &ItemRef) -> Option<ReviewSync>;

    /// Carry what is new between the published findings of the PR `pull`,
    /// which the space `owner` owns, and their forge threads, and import
    /// the reviews people wrote there.
    fn sync_published<'a>(
        &'a self,
        owner: &'a SpaceId,
        pull: &'a ItemRef,
    ) -> BoxFuture<'a, Result<()>>;
}

/// What links read and write of other subsystems' records in their own
/// transactions, one interface per role. Its methods run on the store's
/// thread, so they are not futures.
pub trait Records: Send + Sync {
    fn spaces(&self) -> &dyn SpaceRecords;
    fn ready_marks(&self) -> &dyn ReadyMarkRecords;
    fn bases(&self) -> &dyn BaseRecords;
    fn conflicts(&self) -> &dyn ConflictRecords;
    fn tree(&self) -> &dyn TreeRecords;
    fn approvals(&self) -> &dyn ApprovalRecords;
    fn alerts(&self) -> &dyn AlertRecords;
}

/// Whether a space takes link changes.
#[interface]
pub trait SpaceRecords: Send + Sync {
    /// Refuse a change to the space `id`'s links while it takes none, as
    /// while a workspace is removed.
    fn ensure_accepts_links(&self, db: &Read<'_>, id: &SpaceId) -> Result<()>;

    /// Whether the space `id` still exists and takes link changes now.
    fn accepts_links(&self, db: &Read<'_>, id: &SpaceId) -> Result<bool>;

    /// Whether `shoal done` recorded the work of the space `id` complete.
    fn space_done(&self, state: &State, id: &SpaceId) -> bool;
}

/// The ready marks spaces hold on the items they link.
#[interface]
pub trait ReadyMarkRecords: Send + Sync {
    /// Forget the ready marks the space `id` holds on the items at `urls`,
    /// which it no longer links.
    fn forget_ready_marks(&self, db: &Write<'_>, id: &SpaceId, urls: &[String]) -> Result<()>;
}

/// The workspaces whose branches build on others'.
#[interface]
pub trait BaseRecords: Send + Sync {
    /// Have the workspace `id` build on `new_base`, or the default branch
    /// without one, in place of `base`, journaled for `cause`; false once it
    /// no longer builds on `base`.
    fn change_base(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        base: &SpaceId,
        new_base: Option<&SpaceId>,
        cause: EventCause,
    ) -> Result<bool>;
}

/// The conflict checks workspaces record.
#[interface]
pub trait ConflictRecords: Send + Sync {
    /// Each workspace's last conflict check that lists files changed on
    /// both sides.
    fn changed_on_both_sides(&self, state: &State) -> Vec<(SpaceId, ChangedOnBothSides)>;
}

/// The tree of spaces, as their activity goes up it.
#[interface]
pub trait TreeRecords: Send + Sync {
    /// The spaces below `id` whose activity its agent receives, where
    /// `agents` are the spaces with an agent of their own.
    fn delegated(&self, db: &Read<'_>, id: &SpaceId, agents: &OwnAgents) -> Result<Vec<SpaceRef>>;

    /// The space `id` and those below it whose activity its agent
    /// receives, each as the path down to it from the topmost space that
    /// receives `id`'s own activity.
    fn receiving_paths(
        &self,
        db: &Read<'_>,
        id: &SpaceId,
        agents: &OwnAgents,
    ) -> Result<Vec<Vec<SpaceId>>>;

    /// This machine's spaces whose activity goes to a coordinator on
    /// another machine, by the space above them there: each space without
    /// an agent of its own whose parent runs elsewhere, then those below it
    /// whose activity it would receive, where `agents` are the spaces with
    /// an agent of their own.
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

/// The approval requests and the proposals among them.
#[interface]
pub trait ApprovalRecords: Send + Sync {
    /// Record `request` as the proposal of `kind`, or find the identical
    /// one still pending, returning it and whether this recorded it.
    fn record_proposal(
        &self,
        tx: &Write<'_>,
        request: ApprovalRequest,
        kind: ProposalKind,
    ) -> Result<(ApprovalRequest, bool)>;

    /// Store the changes made to the pending proposal `request`.
    fn save_proposal(&self, tx: &Write<'_>, request: &ApprovalRequest) -> Result<()>;

    /// Journal the decided proposal `request` and forget it.
    fn forget_proposal(&self, tx: &Write<'_>, request: &ApprovalRequest) -> Result<()>;

    /// Keep the request stored under `key` as outdated, so it is no longer
    /// decided.
    fn retire_approval(&self, tx: &Write<'_>, key: &str) -> Result<()>;

    /// The approval request numbered `number`.
    fn approval_by_number(
        &self,
        read: &Read<'_>,
        number: ItemNumber,
    ) -> Result<Option<ApprovalRequest>>;

    /// The approval request numbered `number`, refusing a number no
    /// request has.
    fn known_approval(&self, read: &Read<'_>, number: ItemNumber) -> Result<ApprovalRequest>;

    /// The approval request whose key is `key`.
    fn approval_by_key(&self, read: &Read<'_>, key: &str) -> Result<Option<ApprovalRequest>>;

    /// The approval requests of the space `space`, or of every space.
    fn approval_requests(
        &self,
        read: &Read<'_>,
        space: Option<&SpaceId>,
    ) -> Result<Vec<ApprovalRequest>>;
}

/// The alerts queued for agents.
#[interface]
pub trait AlertRecords: Send + Sync {
    /// Queue `alert` for the agents of the space `id`, which they receive
    /// once the transaction `tx` commits.
    fn queue_alert_in(&self, tx: &Write<'_>, id: &SpaceId, alert: &NewAlert) -> Result<()>;
}
