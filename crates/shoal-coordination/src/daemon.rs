//! What coordination needs of the rest of the daemon, one interface per
//! capability of the subsystem that provides it.
use shoal_daemon_base::callers::reach::Question;
use shoal_daemon_base::callers::reach::worktrees::SpaceAccess;
use shoal_ids::worktree_ids::WorktreeId;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::alerts::NewAlert;
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::notifications::{Coordinators, Recorded};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::member_ids::MemberId;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_interface_derive::interface;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::alerts::MarkedAlert;
use shoal_protocol::approvals::ApprovalRequest;
use shoal_protocol::approvals::ProposalDecision;
use shoal_protocol::approvals::action::{ActionDecision, ActionProposal};
use shoal_protocol::config::permissions::Permissions;
use shoal_protocol::files::{FileSource, NewFile, SentFile};
use shoal_protocol::hub::Member;
use shoal_protocol::hub::alerts::AlertMarks;
use shoal_protocol::hub::directory::HubView;
use shoal_protocol::hub::routing::ChainedMode;
use shoal_protocol::model::{Located, QueueEntry, Repository, RunningBuild, Space, Workspace};
use shoal_protocol::protocol::{Body, Operation};
use shoal_protocol::references::Mention;
use shoal_protocol::reviews::ReviewId;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_selectors::Written;
use shoal_store::tree::{OwnAgents, TrackedAgents};
use shoal_store::{State, Write};

use crate::config::{Config, Effective};
use crate::repository::Selector;

/// The rest of the daemon, which each operation that reaches beyond
/// coordination takes, as one interface per capability.
pub trait Daemon: Send + Sync {
    fn spaces(&self) -> &dyn Spaces;
    fn holds(&self) -> &dyn Holds;
    fn merges(&self) -> &dyn Merges;
    fn files(&self) -> &dyn Files;
    fn agents(&self) -> &dyn Agents;
    fn messages(&self) -> &dyn Messages;
    fn queue(&self) -> &dyn Queue;
    fn callers(&self) -> &dyn Callers;
    fn hub(&self) -> &dyn Hub;
    fn relay(&self) -> &dyn Relay;
    fn repositories(&self) -> &dyn Repositories;
    fn settings(&self) -> &dyn Settings;
    fn gate(&self) -> &dyn Gate;
    fn links(&self) -> &dyn Links;
    fn coordinators(&self) -> &dyn Coordinators;
    fn entities(&self) -> &dyn Entities;
}

/// The spaces and workspaces coordination routes between.
#[interface]
pub trait Spaces: Send + Sync {
    /// The workspace or chat, running or stopped, `selector` names.
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>>;

    /// The workspace or chat, running or stopped, with the ID `id`.
    fn space_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>>;

    /// The workspace or chat with the ID `id`, while it exists.
    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>>;

    /// The space `selector` names: one here, else one another joined
    /// machine runs.
    fn space_anywhere<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Located>>;

    /// The space `selector` names here, else on another joined machine, a
    /// task's included.
    fn space_with_task_anywhere<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Located>>;

    /// The space `root` and those below it, or every space.
    fn spaces_within<'a>(&'a self, root: Option<&'a SpaceId>) -> BoxFuture<'a, Result<Vec<Space>>>;

    /// Whether a removal holds `space`.
    fn being_removed(&self, space: &Space) -> bool;

    /// The workspace `selector` names, refusing a chat.
    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>>;

    /// Every workspace.
    fn list_workspaces(&self) -> BoxFuture<'_, Result<Vec<Workspace>>>;

    /// The spaces whose worktrees the space `id` reads.
    fn read_spaces<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<SpaceId>>>;

    /// Each space's access to `worktree`.
    fn worktree_accesses<'a>(
        &'a self,
        worktree: &'a WorktreeId,
    ) -> BoxFuture<'a, Result<Vec<SpaceAccess>>>;
}

/// The holds that keep spaces from cleanup.
#[interface]
pub trait Holds: Send + Sync {
    /// Whether the user holds the space `id`.
    fn user_holds<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    /// What approving the hold `request` holds until the decision is
    /// recorded, as placing the hold directly would.
    fn approval_guard<'a>(
        &'a self,
        request: &'a ApprovalRequest,
    ) -> BoxFuture<'a, Result<Box<dyn Send>>>;
}

/// The merges of workspaces' branches that approval requests carry out.
#[interface]
pub trait Merges: Send + Sync {
    /// Refuse to approve the merge `request` once its branch moved on.
    fn ensure_current<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>>;
}

/// The files spaces attach to what they send.
#[interface]
pub trait Files: Send + Sync {
    /// Copies of `files` that `space` sends with `message`, recorded as
    /// coming from `source` and attached by the agent `caller` comes from,
    /// else the user, until the message is sent or refused.
    fn attach_files<'a>(
        &'a self,
        space: &'a Space,
        source: FileSource,
        message: &'a str,
        files: Vec<NewFile>,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Attaching>>;

    /// The records of the copies at `paths`, as an alert sends them.
    fn sent_files(&self, paths: Vec<PathBuf>) -> BoxFuture<'_, Result<Vec<SentFile>>>;

    /// Queue `alert` for the agents of `space` with copies of
    /// `attachments`, attached as [`Self::attach_files`] says; the alert's
    /// ID.
    fn queue_with_files<'a>(
        &'a self,
        space: Space,
        alert: NewAlert,
        attachments: Vec<NewFile>,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<i64>>;
}

/// Copies of the files a message sends, until it is sent or refused.
pub struct Attaching {
    pub files: Vec<SentFile>,
    /// Deletes the copies made for a message that was refused.
    pub unsent: Box<dyn Unsent>,
}

/// The copies made for a message, which go if it is refused.
pub trait Unsent: Send {
    /// Delete the copies, unless an identical earlier message made them.
    fn forget(self: Box<Self>) -> BoxFuture<'static, ()>;
}

/// The agents the daemon tracks.
#[interface]
pub trait Agents: Send + Sync {
    /// The spaces whose agent the daemon tracks now.
    fn tracked_agents(&self) -> BoxFuture<'_, TrackedAgents>;

    /// The spaces with an agent of their own.
    fn own_agents(&self) -> BoxFuture<'_, Result<OwnAgents>>;
}

/// The alerts queued for agents.
#[interface]
pub trait Messages: Send + Sync {
    /// Queue `alert` for the agents of the space `id`; its ID.
    fn queue_alert<'a>(
        &'a self,
        id: &'a SpaceId,
        alert: NewAlert,
        for_user: bool,
    ) -> BoxFuture<'a, Result<i64>>;

    /// Queue `alert`, sent up, for the party `id`: the agents of a space,
    /// or space 0, which takes it as the user's alert when it is
    /// `for_user`; its ID, none where the party took nothing.
    fn alert_party<'a>(
        &'a self,
        id: &'a SpaceId,
        alert: NewAlert,
        for_user: bool,
    ) -> BoxFuture<'a, Result<Option<i64>>>;

    /// Mark `alerts` of the space `selector` names delivered to its agents.
    fn mark_messages_delivered<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        alerts: Vec<MarkedAlert>,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The agent queue, which starts agents.
#[interface]
pub trait Queue: Send + Sync {
    /// The agent queue's entries.
    fn queue_entries(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>>;

    /// The commands, seed builds and CI jobs this machine runs, with what
    /// admission reserves for each.
    fn running_builds(&self) -> BoxFuture<'_, Result<Vec<RunningBuild>>>;

    /// The space each launch among `entries` starts below.
    fn launch_parents(&self, entries: &[QueueEntry]) -> HashMap<QueueEntryId, SpaceId>;

    /// The space the launch `entry` started, once it did.
    fn started_launch<'a>(
        &'a self,
        entry: &'a QueueEntryId,
    ) -> BoxFuture<'a, Result<Option<SpaceId>>>;
}

/// The callers scope tokens stand for besides the spaces that issued them.
#[interface]
pub trait Callers: Send + Sync {
    /// The caller of the connected execution `token` was given to.
    fn execution_caller<'a>(&'a self, token: &'a ScopeToken) -> BoxFuture<'a, Option<Caller>>;
}

/// What the other machines of the hub report of the tree that goes on
/// there.
#[interface]
pub trait Hub: Send + Sync {
    /// The caller another machine vouches for with `token`, the root for
    /// the user's request.
    fn vouched_caller(&self, token: &ScopeToken) -> Option<Caller>;

    /// Whether the space `id` runs on another machine.
    fn runs_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool>;

    /// The spaces above the space `id` on the machines above this one.
    fn ancestors_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>>;

    /// The spaces of other machines that the space `root` reaches.
    fn reached_through_elsewhere<'a>(&'a self, root: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>>;

    /// Whether `caller` reaches the space `id` of another machine.
    fn reaches_elsewhere<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
        question: Question,
    ) -> BoxFuture<'a, Result<bool>>;

    /// The spaces on the machines above that decide the requests of the
    /// space `id`, only those `online`.
    fn deciders_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        online: bool,
    ) -> BoxFuture<'a, Vec<SpaceId>>;

    /// The spaces with an agent from the space `id`, which another machine
    /// runs, up, nearest first, only those `online`.
    fn deciders_from_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        online: bool,
    ) -> BoxFuture<'a, Vec<SpaceId>>;

    /// The permissions in `repository` of the first space above the space
    /// `id` that another machine runs, as that machine vouches for them.
    fn permissions_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>>;

    /// The permissions in `repository` of the space `id`, which another
    /// machine runs, as that machine vouches for them.
    fn space_permissions_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>>;

    /// What the machines above report of the spaces above the space `id`:
    /// their permissions and the modes of the chain.
    fn reported_above<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Reported>>>;

    /// The repositories every machine of the hub registered.
    fn repositories_view(&self) -> BoxFuture<'_, Result<Option<HubView>>>;
}

/// What the machines above report of the spaces above a space: the
/// permissions of the nearest and the modes of the chain.
pub type Reported = (Option<Permissions>, Vec<ChainedMode>);

/// What reaches the other machines of the hub through it.
#[interface]
pub trait Relay: Send + Sync {
    fn action_decision_elsewhere(
        &self,
        proposal: ActionProposal,
    ) -> BoxFuture<'_, Result<ActionDecision>>;

    /// Queue Shoal's `message` of `kind` for the space `id` of another
    /// machine.
    fn message_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>>;

    /// Send `operation` from `caller` to `machine`; its answer, or a
    /// failure at once while that machine is offline.
    fn ask_machine<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>>;

    /// Send `operation` from `caller` to `machine`, or hold it until that
    /// machine connects; its answer.
    fn ask_machine_or_hold<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>>;

    /// Pass `event` up to the space `above`, which another machine runs.
    fn pass_up<'a>(&'a self, above: SpaceId, event: PassedUp<'a>) -> BoxFuture<'a, Result<()>>;

    /// Read or clear, as `marks` says, alerts to the user that the machine
    /// `machine` keeps, through the hub.
    fn mark_alerts_elsewhere<'a>(
        &'a self,
        machine: &'a MemberId,
        marks: AlertMarks,
    ) -> BoxFuture<'a, Result<()>>;

    /// Send `operation` from `caller` to the joined machine `machine`, by
    /// its ID; its answer, or a failure at once while that machine is
    /// offline or the hub lists none.
    fn ask_member<'a>(
        &'a self,
        machine: &'a MemberId,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>>;
}

/// An event about a space passed up to a machine above.
pub struct PassedUp<'a> {
    pub name: &'a SpaceName,
    pub space: &'a SpaceId,
    pub kind: AlertKind,
    pub for_user: bool,
    pub message: String,
    /// What the agent that takes it reads, where that differs from
    /// `message`, which the user reads, as a thread's post does.
    pub agent: Option<String>,
    pub files: &'a [SentFile],
}

/// The registered repositories.
#[interface]
pub trait Repositories: Send + Sync {
    /// The registered repository `selector` names.
    fn repository(&self, selector: Selector) -> BoxFuture<'_, Result<Repository>>;

    /// Every registered repository.
    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>>;
}

/// The settings of spaces, after their repositories' config layers.
#[interface]
pub trait Settings: Send + Sync {
    /// The settings of a space in the repository `id`, or of a space
    /// without one, after the repository's layers.
    fn space_settings_in<'a>(
        &'a self,
        id: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Effective>>;

    /// The settings of `space` in `repository` under the global `config`.
    fn space_settings_from<'a>(
        &'a self,
        config: &'a Config,
        space: &'a Space,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Effective>>;
}

/// The gate agent, which decides requests where a permission sends them.
#[interface]
pub trait Gate: Send + Sync {
    /// Give `request` to the gate agent where a permission sends it there;
    /// whether it took it.
    fn give_gate<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<bool>>;
}

/// The entities posts and alerts reference.
#[interface]
pub trait Entities: Send + Sync {
    /// The entities the reference `written` names for `caller`, writing in
    /// its current space, which the user's working directory `directory`
    /// decides, as they stand now; a reference to one entity that names
    /// none is refused.
    fn mention<'a>(
        &'a self,
        caller: &'a Caller,
        directory: Option<&'a Path>,
        written: Written,
    ) -> BoxFuture<'a, Result<Mention>>;
}

/// The pushes and proposals approval requests carry out.
#[interface]
pub trait Links: Send + Sync {
    /// Refuse to withdraw `request` while its push runs.
    fn ensure_not_pushing(&self, request: &ApprovalRequest) -> Result<()>;

    /// Decide the proposal `request`, approving it with `decision`'s edits
    /// and opening what it proposes with `env`, as the space `routed_to`
    /// does when one decides it.
    fn decide_proposal<'a>(
        &'a self,
        request: ApprovalRequest,
        approve: bool,
        decision: ProposalDecision,
        env: Option<BTreeMap<String, String>>,
        routed_to: Option<&'a SpaceId>,
    ) -> BoxFuture<'a, Result<ApprovalRequest>>;

    /// Delete the files the proposal `request` kept.
    fn prune_proposal_files<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, ()>;
}

/// What coordination reads and writes of other subsystems' records in its
/// own transactions, one interface per subsystem.
pub trait Records: Send + Sync {
    fn spaces(&self) -> &dyn SpaceRecords;
    fn reviews(&self) -> &dyn ReviewRecords;
    fn turns(&self) -> &dyn TurnRecords;
    fn alerts(&self) -> &dyn AlertRecords;
}

/// The spaces' records.
#[interface]
pub trait SpaceRecords: Send + Sync {
    /// Refuse new work, such as a thread, for the space `id` while a
    /// removal holds it or it is not ready.
    fn require_taking_work(&self, db: &shoal_store::Read<'_>, id: &SpaceId) -> Result<()>;

    /// Place the hold the approved hold `request` asks for.
    fn place_approved_hold(&self, tx: &Write<'_>, request: &ApprovalRequest) -> Result<()>;
}

/// The local reviews' records.
#[interface]
pub trait ReviewRecords: Send + Sync {
    /// The pending review of the space `workspace` that the space `writer`,
    /// or the user without one, writes, which the threads it opens towards
    /// that space join; where it has none and `starts`, a new one when the
    /// space is a workspace.
    fn joined_review(
        &self,
        tx: &Write<'_>,
        workspace: &SpaceId,
        writer: Option<&SpaceId>,
        starts: bool,
    ) -> Result<Option<ReviewId>>;

    /// Record that the space `by` agreed to settle the finding of review
    /// `review` in the thread `thread`, with what it was told by then;
    /// refused unless `by` is the review's reviewer.
    fn record_reviewer_agreement(
        &self,
        tx: &Write<'_>,
        review: ReviewId,
        thread: i64,
        by: &SpaceId,
    ) -> Result<()>;
}

/// The turns of agents.
#[interface]
pub trait TurnRecords: Send + Sync {
    /// The turn the agent of the space `space` is in, as the space counts
    /// them, and its execution.
    fn agent_turn(&self, state: &State, space: &SpaceId) -> (Option<i64>, Option<ExecutionId>);
}

/// The alerts queued for agents.
#[interface]
pub trait AlertRecords: Send + Sync {
    /// Queue `alert` for the agents of the space `id`, which they receive
    /// once the transaction `tx` commits.
    fn queue_alert_in(&self, tx: &Write<'_>, id: &SpaceId, alert: &NewAlert) -> Result<Recorded>;
}

#[cfg(test)]
mod tests;
