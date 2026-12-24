use shoal_daemon_base::callers::reach::Question;
use shoal_daemon_base::callers::reach::worktrees::SpaceAccess;
use shoal_ids::worktree_ids::WorktreeId;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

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
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Written;
use shoal_store::tree::{OwnAgents, TrackedAgents};
use shoal_store::{State, Write};

use crate::config::{Config, Effective};
use crate::repository::Selector;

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

#[interface]
pub trait Spaces: Send + Sync {
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>>;

    /// The ID of the space `space` returns, without loading it.
    fn select_space_id<'a>(&'a self, selector: &'a SpaceSelector)
    -> BoxFuture<'a, Result<SpaceId>>;

    fn space_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>>;

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>>;

    fn space_anywhere<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Located>>;

    fn space_with_task_anywhere<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Located>>;

    fn spaces_within<'a>(&'a self, root: Option<&'a SpaceId>) -> BoxFuture<'a, Result<Vec<Space>>>;

    fn being_removed(&self, space: &Space) -> bool;

    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>>;

    fn list_workspaces(&self) -> BoxFuture<'_, Result<Vec<Workspace>>>;

    fn read_spaces<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<SpaceId>>>;

    fn worktree_accesses<'a>(
        &'a self,
        worktree: &'a WorktreeId,
    ) -> BoxFuture<'a, Result<Vec<SpaceAccess>>>;
}

#[interface]
pub trait Holds: Send + Sync {
    fn user_holds<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    fn approval_guard<'a>(
        &'a self,
        request: &'a ApprovalRequest,
    ) -> BoxFuture<'a, Result<Box<dyn Send>>>;
}

#[interface]
pub trait Merges: Send + Sync {
    fn ensure_current<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Files: Send + Sync {
    fn attach_files<'a>(
        &'a self,
        space: &'a Space,
        source: FileSource,
        message: &'a str,
        files: Vec<NewFile>,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Attaching>>;

    fn queue_with_files<'a>(
        &'a self,
        space: Space,
        alert: NewAlert,
        attachments: Vec<NewFile>,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<i64>>;
}

pub struct Attaching {
    pub files: Vec<SentFile>,
    pub unsent: Box<dyn Unsent>,
}

pub trait Unsent: Send {
    /// Keeps copies an identical earlier message made.
    fn forget(self: Box<Self>) -> BoxFuture<'static, ()>;
}

#[interface]
pub trait Agents: Send + Sync {
    fn tracked_agents(&self) -> BoxFuture<'_, TrackedAgents>;

    fn own_agents(&self) -> BoxFuture<'_, Result<OwnAgents>>;

    /// Whether the agent of the space `id` has taken no turn and takes an
    /// alert as its first prompt.
    fn takes_first_turn<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool>;
}

#[interface]
pub trait Messages: Send + Sync {
    fn queue_alert<'a>(
        &'a self,
        id: &'a SpaceId,
        alert: NewAlert,
        for_user: bool,
    ) -> BoxFuture<'a, Result<i64>>;

    fn mark_messages_delivered<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        alerts: Vec<MarkedAlert>,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Queue: Send + Sync {
    fn queue_entries(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>>;

    /// Those of CI jobs, without their rank, position, wait and estimate.
    fn job_entries(&self) -> Result<Vec<QueueEntry>>;

    fn running_builds(&self) -> BoxFuture<'_, Result<Vec<RunningBuild>>>;

    fn launch_parents(&self, entries: &[QueueEntry]) -> HashMap<QueueEntryId, SpaceId>;

    fn started_launch<'a>(
        &'a self,
        entry: &'a QueueEntryId,
    ) -> BoxFuture<'a, Result<Option<SpaceId>>>;
}

#[interface]
pub trait Callers: Send + Sync {
    fn execution_caller<'a>(&'a self, token: &'a ScopeToken) -> BoxFuture<'a, Option<Caller>>;
}

#[interface]
pub trait Hub: Send + Sync {
    fn vouched_caller(&self, token: &ScopeToken) -> Option<Caller>;

    fn runs_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool>;

    fn ancestors_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<SpaceId>>>;

    fn reached_through_elsewhere<'a>(&'a self, root: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>>;

    fn reaches_elsewhere<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
        question: Question,
    ) -> BoxFuture<'a, Result<bool>>;

    fn deciders_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        online: bool,
    ) -> BoxFuture<'a, Result<Vec<SpaceId>>>;

    fn deciders_from_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        online: bool,
    ) -> BoxFuture<'a, Result<Vec<SpaceId>>>;

    fn permissions_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>>;

    fn space_permissions_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>>;

    fn reported_above<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Reported>>>;

    fn repositories_view(&self) -> BoxFuture<'_, Result<Option<HubView>>>;
}

pub type Reported = (Option<Permissions>, Vec<ChainedMode>);

#[interface]
pub trait Relay: Send + Sync {
    fn action_decision_elsewhere(
        &self,
        proposal: ActionProposal,
    ) -> BoxFuture<'_, Result<ActionDecision>>;

    fn message_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>>;

    /// Fails at once while that machine is offline.
    fn ask_machine<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>>;

    /// Holds `operation` until that machine connects.
    fn ask_machine_or_hold<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>>;

    fn mark_alerts_elsewhere<'a>(
        &'a self,
        machine: &'a MemberId,
        marks: AlertMarks,
    ) -> BoxFuture<'a, Result<()>>;

    /// Fails at once while that machine is offline or the hub lists none.
    fn ask_member<'a>(
        &'a self,
        machine: &'a MemberId,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>>;
}

#[interface]
pub trait Repositories: Send + Sync {
    fn repository(&self, selector: Selector) -> BoxFuture<'_, Result<Repository>>;

    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>>;
}

#[interface]
pub trait Settings: Send + Sync {
    fn space_settings_in<'a>(
        &'a self,
        id: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Effective>>;

    fn space_settings_from<'a>(
        &'a self,
        config: &'a Config,
        space: &'a Space,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Effective>>;
}

#[interface]
pub trait Gate: Send + Sync {
    fn give_gate<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<bool>>;
}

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

#[interface]
pub trait Links: Send + Sync {
    fn ensure_not_pushing(&self, request: &ApprovalRequest) -> Result<()>;

    fn decide_proposal<'a>(
        &'a self,
        request: ApprovalRequest,
        approve: bool,
        decision: ProposalDecision,
        env: Option<BTreeMap<String, String>>,
        routed_to: Option<&'a SpaceId>,
    ) -> BoxFuture<'a, Result<ApprovalRequest>>;

    fn prune_proposal_files<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, ()>;
}

#[interface]
pub trait NoticeRecords: Send + Sync {
    /// Record `told` in the caller's transaction for the hub to deliver
    /// after commit; none while this machine joined no network to carry it.
    fn record_event(
        &self,
        tx: &shoal_store::Write<'_>,
        told: shoal_protocol::hub::routing::Told,
        fallback: shoal_protocol::hub::notices::Fallback,
    ) -> Result<Option<shoal_daemon_base::signals::Wake>>;
}

pub trait Records: Send + Sync {
    fn notices(&self) -> &dyn NoticeRecords;
    fn spaces(&self) -> &dyn SpaceRecords;
    fn reviews(&self) -> &dyn ReviewRecords;
    fn turns(&self) -> &dyn TurnRecords;
    fn alerts(&self) -> &dyn AlertRecords;
}

#[interface]
pub trait SpaceRecords: Send + Sync {
    fn require_taking_work(&self, db: &shoal_store::Read<'_>, id: &SpaceId) -> Result<()>;

    fn place_approved_hold(&self, tx: &Write<'_>, request: &ApprovalRequest) -> Result<()>;
}

#[interface]
pub trait ReviewRecords: Send + Sync {
    /// The pending review that `writer`, or the user without one, writes of
    /// `workspace`, which the threads it opens towards that space join.
    /// Where the space has none and `starts`, a new one when the space is a
    /// workspace.
    fn joined_review(
        &self,
        tx: &Write<'_>,
        workspace: &SpaceId,
        writer: Option<&SpaceId>,
        starts: bool,
    ) -> Result<Option<ReviewId>>;

    fn record_reviewer_agreement(
        &self,
        tx: &Write<'_>,
        review: ReviewId,
        thread: i64,
        by: &SpaceId,
    ) -> Result<()>;
}

#[interface]
pub trait TurnRecords: Send + Sync {
    fn agent_turn(&self, state: &State, space: &SpaceId) -> (Option<i64>, Option<ExecutionId>);
}

#[interface]
pub trait AlertRecords: Send + Sync {
    /// Queue `alert` for the agent of the space `id` in the caller's
    /// transaction, `for_user` when the user receives it should the space
    /// go before its agent reads it, or say why the space refuses it,
    /// recording nothing.
    fn queue_alert_in(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        alert: &NewAlert,
        for_user: bool,
    ) -> Result<Result<Recorded, shoal_daemon_base::alerts::Refused>>;
}

#[cfg(test)]
mod tests;
