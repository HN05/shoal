use shoal_core::execution::recovery::{Carried, LastSession, SavedEntry, StoppedAgent};
use shoal_core::repository::ChildRepository;
use shoal_daemon_base::callers::reach::{Need, Question};
use shoal_daemon_base::seed_starts::SeedStart;
use shoal_protocol::agent_tiers::{AgentSettingsChange, SpaceAgentSettings};
use shoal_store::among::Among;
use shoal_store::operations::OperationId;
use shoal_store::{Read, State, Write};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_coordination::Coordination;
use shoal_daemon_base::alerts::AlertKind;
use shoal_daemon_base::blockers::Readiness;
use shoal_daemon_base::foreign_follow_ups::ForeignFollowUps;
use shoal_daemon_base::gates;
use shoal_daemon_base::stops::{StopPolicy, StopRequest};
use shoal_forge::transport::account::Account;
use shoal_forge::updates::Edited;
use shoal_forge_types::activity::status::PrStatus;
use shoal_forge_types::ci::run_action::Run;
use shoal_forge_types::items::action::Action;
use shoal_forge_types::items::issue::IssueDetails;
use shoal_forge_types::items::item::Item;
use shoal_forge_types::items::link::{ItemKind, LinkKind, Selection};
use shoal_forge_types::items::list::Search;
use shoal_forge_types::items::reference::{ItemInput, ItemRef};
use shoal_forge_types::{ForgeRepo, PullRequest};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::member_ids::MemberId;
use shoal_ids::move_tickets::MoveTicket;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_interface_derive::interface;
use shoal_protocol::agent::Agent;
use shoal_protocol::approvals::ApprovalRequest;
use shoal_protocol::cleanup::Emptying;
use shoal_protocol::containers::ContainerProject;
use shoal_protocol::executions::{ProxyRetry, TurnRetry};
use shoal_protocol::hub::directory::{HubView, Listed};
use shoal_protocol::hub::packages::KeptPackage;
use shoal_protocol::hub::placement::Placing;
use shoal_protocol::hub::pool::PooledTask;
use shoal_protocol::hub::routing::Vouched;
use shoal_protocol::hub::worktrees::WorktreeHome;
use shoal_protocol::hub::{Machine, Member};
use shoal_protocol::links::{Unlinked, issue, issue::Claim, pr};
use shoal_protocol::model::{AgentRestart, AgentSession, AgentStatus, Asleep, KeptLease};
use shoal_protocol::model::{
    CheckoutSync, Execution, HeldBy, LinkedItem, MergePath, MergeWarning, QueueAdmission,
    QueueEntry, QueuedJob, Relation, Repository, ReviewMark, RunningAgent, Selected, Space,
    SpaceLinks, SpaceRef, StoppedSpace, SyncedRepository, Workspace,
};
use shoal_protocol::model::{KeptLaunch, WorktreeSelector};
use shoal_protocol::placement::snapshot::{Mode, Request};
use shoal_protocol::processes::Identity;
use shoal_protocol::progress::Blocker;
use shoal_protocol::protocol::operations::{LaunchRequest, QueuedLaunch};
use shoal_protocol::protocol::{
    Body, ConfigTarget, ItemContext, Operation, QueuedLaunches, RepoTarget,
};
use shoal_protocol::resources::ResourceLease;
use shoal_protocol::reviews::{InfluenceKind, ReviewId, ReviewRequest, ReviewStatus};
use shoal_protocol::sessions::Origin;
use shoal_protocol::sim::Simulator;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_protocol::space_state::{HeldLeases, PendingStart};
use shoal_protocol::state::AgentState;
use shoal_protocol::state::BlockerKind;
use shoal_protocol::state::ExecutionState;
use shoal_protocol::state::Sleep;
use shoal_protocol::status::IssueStatus;
use shoal_protocol::time::UnixTime;
use shoal_protocol::transcripts::ReportedSession;
use shoal_protocol::transfer::PackedWatches;
use shoal_refs::{BranchName, CommitId};
use shoal_store::tree::OwnAgents;

use crate::Spaces;
use crate::alerts::NewAlert;
use crate::config::repo::ConfigLayers;
use crate::config::{Config, Effective};
use crate::model::EventCause;
use crate::repository::Selector;
use crate::scope::Caller;
use crate::target_checks::TargetCheck;
use shoal_core::launches::SpaceRepository;

#[interface]
pub trait Operations: Send + Sync {
    fn target_check(&self, operation: &Operation) -> Option<TargetCheck>;

    fn need(&self, operation: &Operation) -> Need;

    fn failure(&self, error: &anyhow::Error) -> Body;
}

#[interface]
pub trait Items: Send + Sync {
    fn acting_repository<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<RepositoryId>>;

    /// For a space without a repository the checkout it acts in, for a workspace
    /// without its worktree yet its checkout, and else where the space works.
    fn origin_path<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<PathBuf>>;

    fn read_pull_title<'a>(
        &'a self,
        checkout: &'a Path,
        input: &'a ItemInput,
    ) -> BoxFuture<'a, Result<String>>;

    fn space_forge<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<ForgeRepo>>;

    fn linked_states<'a>(
        &'a self,
        remote: &'a Result<Option<String>>,
        pr_cleanup: Option<&'a pr::Registration>,
        issues: &'a [issue::Registration],
    ) -> BoxFuture<'a, (Vec<PrStatus>, Vec<IssueStatus>)>;

    fn explicit_item<'a>(
        &'a self,
        checkout: &'a Path,
        selection: &'a Selection,
    ) -> BoxFuture<'a, Result<Option<ItemRef>>>;

    fn issue_blockers<'a>(
        &'a self,
        context: &'a ItemContext,
        item: &'a ItemInput,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<Blocker>>>;

    fn issue_details<'a>(
        &'a self,
        context: &'a ItemContext,
        item: &'a ItemInput,
        closed: bool,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<IssueDetails>>;

    fn issue_forge<'a>(
        &'a self,
        checkout: &'a Path,
        input: &'a ItemInput,
    ) -> BoxFuture<'a, Result<(ForgeRepo, ItemRef)>>;

    fn pull_request<'a>(
        &'a self,
        context: &'a ItemContext,
        item: &'a ItemInput,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<PullRequest>>;

    fn launch_run<'a>(
        &'a self,
        context: &'a ItemContext,
        run: &'a ItemInput,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Run>>;

    fn list_items<'a>(
        &'a self,
        context: &'a ItemContext,
        kind: ItemKind,
        search: &'a Search,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<Item>>>;

    fn list_runs<'a>(
        &'a self,
        context: &'a ItemContext,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<Run>>>;

    fn read_open_issue<'a>(
        &'a self,
        checkout: &'a Path,
        input: &'a ItemInput,
    ) -> BoxFuture<'a, Result<OpenIssue>>;

    fn select_context_items<'a>(
        &'a self,
        target: &'a RepoTarget,
        selection: &'a Selection,
        elsewhere: bool,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Selected>>;

    fn selected_items<'a>(
        &'a self,
        space: &'a Space,
        selection: &'a Selection,
    ) -> BoxFuture<'a, Result<Vec<ItemRef>>>;
}

#[interface]
pub trait Links: Send + Sync {
    fn issue_registrations<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Vec<issue::Registration>>>;

    fn pr_registration<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<pr::Registration>>>;

    fn link_related_run<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        run: &'a ItemRef,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<()>>;

    fn relink_space<'a>(
        &'a self,
        id: &'a SpaceId,
        links: &'a SpaceLinks,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Vec<String>>;

    fn relate_subject<'a>(
        &'a self,
        id: &'a SpaceId,
        url: ItemRef,
        title: Option<String>,
        claim: Claim,
    ) -> BoxFuture<'a, Result<Vec<String>>>;

    /// Assigns it on the forge where no assignee is recorded for it. A scoped
    /// `caller` assigns as an agent, else as the user. Other spaces that work
    /// the issue refuse it unless the claim shares it.
    fn set_issue<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        input: &'a ItemInput,
        title_and_claim: (Option<String>, Claim),
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<String>>>;

    /// As [`Self::set_issue`] does for the space `id`, found by its ID,
    /// acting in `repository` when the space has no repository of its own.
    fn set_issue_in<'a>(
        &'a self,
        space_in: (&'a SpaceId, &'a RepositoryId),
        input: &'a ItemInput,
        title_and_claim: (Option<String>, Claim),
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<String>>>;

    fn check_new_plan<'a>(
        &'a self,
        url: &'a ItemRef,
        parent: &'a SpaceId,
        claim: Claim,
    ) -> BoxFuture<'a, Result<()>>;

    fn check_new_issue_claim<'a>(
        &'a self,
        url: &'a ItemRef,
        parent: &'a SpaceId,
        claim: Claim,
    ) -> BoxFuture<'a, Result<()>>;

    /// Runs under the space's item claim.
    fn set_pr<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        action: pr::Action,
    ) -> BoxFuture<'a, Result<()>>;

    fn unlink_items<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        relation: Relation,
        kind: Option<LinkKind>,
        input: Option<&'a ItemInput>,
    ) -> BoxFuture<'a, Result<Unlinked>>;
}

#[interface]
pub trait Watches: Send + Sync {
    fn queue_branch_conflict<'a>(
        &'a self,
        id: &'a SpaceId,
        branch: &'a BranchName,
        message: String,
    ) -> BoxFuture<'a, Result<()>>;

    /// Shoal made `edited` while it held the claim on the change, and records
    /// it as every space's own, so no watch reports it back.
    fn record_shoal_edit<'a>(&'a self, url: &'a ItemRef, edited: Edited) -> BoxFuture<'a, ()>;

    /// Shoal made `edited` for the space `id` while it held the claim on the
    /// change, and records it as that space's own, so only other spaces'
    /// watches report it.
    fn record_space_edit<'a>(
        &'a self,
        id: &'a SpaceId,
        url: &'a ItemRef,
        edited: Edited,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Assignees: Send + Sync {
    fn settle_agents(&self, id: &SpaceId);

    /// Shoal's assignments no other space here links are forgotten too, so that
    /// ending the space here takes none off the forge.
    fn hand_over_assignees<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    fn release_assignees(&self, dropped: Vec<Dropped>) -> BoxFuture<'_, Vec<String>>;

    fn settle_removed_agents<'a>(
        &'a self,
        space: &'a Space,
        issues: &'a [ItemRef],
    ) -> BoxFuture<'a, Result<Vec<String>>>;
}

#[interface]
pub trait PullRequests: Send + Sync {
    fn apply_own<'a>(
        &'a self,
        id: &'a SpaceId,
        forge: &'a ForgeRepo,
        account: &'a Account,
        item: (shoal_forge_types::items::link::ItemKind, u64, String),
        action: &'a Action,
    ) -> BoxFuture<'a, Result<()>>;

    /// Only labels are checked: Shoal checked the description when it opened
    /// the item.
    fn check_conventions<'a>(
        &'a self,
        space: &'a Space,
        settings: &'a Effective,
        marks: &'a mut [ReviewMark],
    ) -> BoxFuture<'a, ()>;

    /// Claim them before a change the space makes through Shoal.
    fn claim_change_items<'a>(
        &'a self,
        id: &'a SpaceId,
        others: &'a [&'a SpaceId],
    ) -> BoxFuture<'a, Result<shoal_daemon_base::claims::Claim>>;

    /// The caller holds the claim [`Self::claim_change_items`] takes for the
    /// space.
    fn set_draft<'a>(
        &'a self,
        space: &'a Space,
        urls: &'a [ItemRef],
        draft: bool,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Merges: Send + Sync {
    fn branch_merge_warning<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Option<MergeWarning>>>;

    fn follow_pushed_merge(&self, pushed: PushedMerge) -> BoxFuture<'_, Result<()>>;

    fn merged_unseen<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    fn merge_path<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<MergePath>>;
}

#[interface]
pub trait Agents: Send + Sync {
    fn cleanup_orphan_sessions(&self) -> BoxFuture<'_, ()>;

    fn agent_environments<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Vec<BTreeMap<String, String>>>>;

    fn chat_environment<'a>(
        &'a self,
        chat: Space,
    ) -> BoxFuture<'a, Result<BTreeMap<String, OsString>>>;

    fn fork_session<'a>(
        &'a self,
        space: &'a SpaceSelector,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<AgentSession>>;

    fn ensure_may_replace<'a>(
        &'a self,
        caller: &'a Caller,
        selector: &'a mut SpaceSelector,
        replaces: bool,
    ) -> BoxFuture<'a, Result<()>>;

    fn ensure_replaceable<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<()>>;

    /// Saves `taking` as the space's last session in the transaction that
    /// discards the old ones, so a failure keeps the agent that leaves. Refuses
    /// an agent that runs or waits in the agent queue.
    fn hand_over_agent<'a>(
        &'a self,
        space: &'a Space,
        taking: LastSession,
    ) -> BoxFuture<'a, Result<()>>;

    /// Run the follow-ups of the agents' writer that a committed write of
    /// the spaces called, such as [`SavedRecords::finish_agents`].
    fn follow_up_records(&self, follow_ups: ForeignFollowUps) -> BoxFuture<'_, ()>;

    fn forget_reports(&self, id: &SpaceId);

    fn forget_saved<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()>;

    fn save_restored<'a>(
        &'a self,
        id: &'a SpaceId,
        agents: Vec<StoppedAgent>,
        last_sessions: Vec<LastSession>,
    ) -> BoxFuture<'a, Result<()>>;

    fn save_last_session<'a>(
        &'a self,
        id: &'a SpaceId,
        last: LastSession,
    ) -> BoxFuture<'a, Result<()>>;

    fn idle_restores<'a>(
        &'a self,
        workspace_id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<HashSet<ExecutionId>>>;

    fn restores_underway<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<HashSet<ExecutionId>>>;

    fn asleep_hold<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<HeldBy>>>;

    fn agent_queue_entry<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<QueueEntry>>>;

    fn note_interaction<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, ()>;

    fn record_user_interaction<'a>(
        &'a self,
        caller: &'a Caller,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, ()>;

    fn saved_executions<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Vec<ExecutionId>>>;

    fn stop_space<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        request: StopRequest,
    ) -> BoxFuture<'a, Result<()>>;

    fn stop_space_manually<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        acknowledge_unproven: bool,
        launches: QueuedLaunches,
    ) -> BoxFuture<'a, Result<StoppedSpace>>;
}

#[interface]
pub trait Callers: Send + Sync {
    fn agent_turn<'a>(
        &'a self,
        space: &'a Space,
        execution: Option<&'a ExecutionId>,
    ) -> BoxFuture<'a, Result<(ExecutionId, Agent)>>;

    fn caller_agent<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Option<CallerAgent>>;
}

#[interface]
pub trait Queue: Send + Sync {
    fn agents_suspended(&self) -> bool;

    fn opening_readiness<'a>(&'a self, id: &'a SpaceId)
    -> BoxFuture<'a, Result<Option<Readiness>>>;

    fn unstarted_launch<'a>(&'a self, id: &'a SpaceId)
    -> BoxFuture<'a, Result<Option<KeptLaunch>>>;

    fn keep_carried_launch<'a>(
        &'a self,
        id: &'a SpaceId,
        kept: KeptLaunch,
    ) -> BoxFuture<'a, Result<()>>;

    fn kept_runs<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Vec<shoal_protocol::handed_runs::KeptRun>>>;

    fn keep_carried_runs<'a>(
        &'a self,
        id: &'a SpaceId,
        runs: Vec<shoal_protocol::handed_runs::KeptRun>,
    ) -> BoxFuture<'a, Result<()>>;

    fn tell_launch_failed<'a>(&'a self, id: &'a SpaceId, error: &'a str) -> BoxFuture<'a, ()>;

    fn queue_start_agent<'a>(
        &'a self,
        place: (&'a Space, bool),
        launch: QueuedLaunch,
        follows: (
            Option<ItemInput>,
            shoal_daemon_base::blockers::WorkerBlockers,
        ),
    ) -> BoxFuture<'a, Result<QueueAdmission>>;

    fn queue_attach<'a>(
        &'a self,
        id: &'a QueueEntryId,
        space: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<()>>;

    fn disk_holds_back_starts(&self) -> BoxFuture<'_, Result<bool>>;

    fn end_handed_runs(&self, id: &SpaceId);

    /// The runners of the handed runs that have not ended.
    fn handed_runners(&self) -> Vec<shoal_protocol::processes::Identity>;

    fn space_blocker_target<'a>(
        &'a self,
        repository: Option<&'a RepositoryId>,
        named: &'a str,
    ) -> BoxFuture<'a, Result<shoal_daemon_base::blockers::Target>>;

    fn check_blockers<'a>(
        &'a self,
        repository: Option<&'a RepositoryId>,
        blockers: Vec<Blocker>,
    ) -> BoxFuture<'a, Result<()>>;

    fn claimed_blockers<'a>(
        &'a self,
        repository: Option<&'a RepositoryId>,
        pooled: (&'a SpaceId, u64),
        blockers: Vec<Blocker>,
    ) -> BoxFuture<'a, Result<Vec<Blocker>>>;

    fn cleared_locally<'a>(
        &'a self,
        repository: Option<&'a RepositoryId>,
        kind: BlockerKind,
        target: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>>>;

    /// Requires the queue gate, which keeps another launch out until this one
    /// is recorded.
    fn ensure_takes_worker<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<()>>;

    fn queue_agent<'a>(
        &'a self,
        workspace: &'a SpaceSelector,
        launch: LaunchRequest,
        blockers: shoal_daemon_base::blockers::WorkerBlockers,
        pr: Option<ItemInput>,
    ) -> BoxFuture<'a, Result<QueueEntry>>;

    /// Restarts the agent a conversion handed over, at once. `None` once the
    /// conversion no longer restarts it, as after a stop held it.
    fn start_converted_agent<'a>(
        &'a self,
        workspace: &'a SpaceSelector,
        restarting: Restarting,
        env: BTreeMap<String, String>,
    ) -> BoxFuture<'a, Result<Option<QueueEntry>>>;
}

/// The restart a conversion makes, which the agent queue admits only while
/// the conversion still makes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restarting {
    pub conversion: OperationId,
    pub execution: ExecutionId,
}

#[interface]
pub trait Executions: Send + Sync {
    fn lock_connections(&self) -> BoxFuture<'_, Box<dyn Send + '_>>;

    fn execution_connected<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, bool>;

    fn agent_wrappers(&self) -> BoxFuture<'_, Result<Vec<Identity>>>;

    fn annotate_stops<'a>(&'a self, executions: &'a mut [Execution]) -> BoxFuture<'a, ()>;

    fn proxy_retry(&self, executions: &[Execution]) -> Option<ProxyRetry>;

    fn running_agents(&self) -> BoxFuture<'_, Result<Vec<RunningAgent>>>;

    fn turn_ended<'a>(
        &'a self,
        id: &'a SpaceId,
        runs: &'a (dyn Fn(&RunningAgent) -> bool + Send + Sync),
    ) -> BoxFuture<'a, Result<bool>>;

    fn running_agent_workspaces(&self) -> BoxFuture<'_, Vec<SpaceId>>;

    fn own_agents(&self) -> BoxFuture<'_, Result<OwnAgents>>;
}

#[interface]
pub trait Stops: Send + Sync {
    fn forget_workspace_executions<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()>;

    /// The caller must have proved the execution's processes stopped.
    fn forget_execution<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, Result<()>>;

    fn stop_executions<'a>(
        &'a self,
        id: &'a SpaceId,
        policy: StopPolicy,
        request: &'a StopRequest,
    ) -> BoxFuture<'a, Result<()>>;

    fn stop_space_agent_executions<'a>(
        &'a self,
        id: &'a SpaceId,
        request: &'a StopRequest,
    ) -> BoxFuture<'a, Result<()>>;

    /// Cancel the `shoal run` commands waiting to run in the space `id`,
    /// whose removal began.
    fn cancel_removed_commands(&self, id: &SpaceId);
}

#[interface]
pub trait Places: Send + Sync {
    /// Every removal runs this once it has committed.
    fn close_space_places<'a>(&'a self, id: &'a SpaceId, name: &'a SpaceName) -> BoxFuture<'a, ()>;

    /// A rename runs this once it has committed.
    fn relabel_space_session<'a>(
        &'a self,
        id: &'a SpaceId,
        name: &'a SpaceName,
    ) -> BoxFuture<'a, ()>;

    /// A rename from `previous` runs this once it has committed.
    fn relabel_space_places<'a>(
        &'a self,
        id: &'a SpaceId,
        previous: &'a SpaceName,
        caller: &'a Caller,
    ) -> BoxFuture<'a, ()>;

    fn owned_places(&self, space: Option<SpaceId>)
    -> BoxFuture<'_, Result<Vec<(SpaceId, Origin)>>>;

    fn take_chat_place<'a>(&'a self, chat: &'a SpaceId, place: Origin)
    -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Messages: Send + Sync {
    fn queue_alert<'a>(
        &'a self,
        id: &'a SpaceId,
        alert: NewAlert,
        for_user: bool,
    ) -> BoxFuture<'a, Result<i64>>;

    /// Wakes the agents of the space `id` as `kind` does by default.
    fn queue_agent_message<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Repositories: Send + Sync {
    fn ensure_available<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<()>>;

    fn empty_caches<'a>(
        &'a self,
        repo: &'a Repository,
        dry_run: bool,
    ) -> BoxFuture<'a, Result<Option<Emptying>>>;

    fn lock_repository(
        &self,
        selector: Selector,
    ) -> BoxFuture<'_, Result<(Repository, gates::Gate)>>;

    fn prepare_chat_root(&self) -> BoxFuture<'_, Result<PathBuf>>;

    fn register_repository(
        &self,
        source: Selector,
        name: Option<String>,
        clone_path: Option<PathBuf>,
    ) -> BoxFuture<'_, Result<Repository>>;

    fn tracked_config<'a>(&'a self, repository: &'a Repository) -> BoxFuture<'a, Result<String>>;

    fn repository(&self, selector: Selector) -> BoxFuture<'_, Result<Repository>>;

    fn all(&self) -> BoxFuture<'_, Result<Vec<Repository>>>;

    /// Record the origin the checkout of `id` names now.
    fn record_origin<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, ()>;
}

#[interface]
pub trait Syncs: Send + Sync {
    fn checkout_sync(&self, repository_id: &RepositoryId) -> Option<CheckoutSync>;

    fn fetch_default_branch<'a>(
        &'a self,
        repository_id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<()>>;

    fn default_branch_fresh<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, bool>;

    fn sync_repository<'a>(
        &'a self,
        selector: &'a Selector,
    ) -> BoxFuture<'a, Result<SyncedRepository>>;
}

#[interface]
pub trait Seeds: Send + Sync {
    fn apply_seed<'a>(
        &'a self,
        repo: &'a Repository,
        workspace: &'a Workspace,
        settings: &'a Effective,
        start: SeedStart,
    ) -> BoxFuture<'a, ()>;

    fn destroy_seed_outputs<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, ()>;

    fn stop_seed_wait(&self, id: &SpaceId);

    /// The worktrees of `repo`'s seeds in `root` that Shoal owns.
    fn verified_seed_worktrees<'a>(
        &'a self,
        repo: &'a Repository,
        root: &'a Path,
    ) -> BoxFuture<'a, Vec<PathBuf>>;
}

#[interface]
pub trait Settings: Send + Sync {
    fn acting_settings<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<Effective>>;

    fn repository_settings<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Effective>>;

    fn repository_settings_with_templates<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Effective>>;

    fn space_settings<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<Effective>>;

    fn space_settings_with_templates<'a>(
        &'a self,
        space: &'a Space,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Effective>>;

    fn target_settings_with_templates(
        &self,
        target: ConfigTarget,
    ) -> BoxFuture<'_, Result<Effective>>;

    fn tracked_settings(&self, tracked: &str) -> Result<Effective>;

    fn workspace_layers<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<ConfigLayers>>;

    fn workspace_settings<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>>;

    fn workspace_settings_from<'a>(
        &'a self,
        config: &'a Config,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>>;

    fn workspace_settings_with_templates<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>>;

    fn space_settings_in<'a>(
        &'a self,
        id: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Effective>>;
}

#[interface]
pub trait ConfigRejections: Send + Sync {
    fn forget_rejected_config(&self, id: &SpaceId);
}

#[interface]
pub trait Hub: Send + Sync {
    fn coordinator_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool>;

    fn children_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<SpaceRef>>>;

    fn descendants_elsewhere<'a>(&'a self, id: &'a SpaceId)
    -> BoxFuture<'a, Result<Vec<SpaceRef>>>;

    fn below_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    /// The other machines that run a space at or below `id`, as the hub lists
    /// them now. Fails while the hub cannot be asked.
    fn machines_below<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<Member>>>;

    fn ensure_parent_elsewhere<'a>(
        &'a self,
        space: Option<&'a SpaceId>,
        repository: ChildRepository<'a>,
        parent: &'a SpaceId,
    ) -> BoxFuture<'a, Result<()>>;

    fn hub_view<'a>(
        &'a self,
        caller: &'a Caller,
        question: Question,
    ) -> BoxFuture<'a, Result<Option<HubView>>>;

    fn answered_in<'a>(
        &'a self,
        caller: &'a Caller,
        view: &'a HubView,
        question: Question,
    ) -> BoxFuture<'a, Result<HashSet<SpaceId>>>;

    fn kept_package<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<KeptPackage>>>;

    /// Waits, for a bounded time, until the hub took a report of the space that
    /// this machine read after the call, so other machines find it there as it
    /// is now.
    fn listed<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool>;

    /// Whether the hub took a report of this machine begun after the call.
    fn reported_now(&self) -> BoxFuture<'_, bool>;

    /// The machine that is the home of the worktree `selector` names, as the
    /// hub lists it. None for a machine in no hub.
    fn worktree_home<'a>(
        &'a self,
        selector: &'a WorktreeSelector,
    ) -> BoxFuture<'a, Result<Option<WorktreeHome>>>;

    fn report_removals<'a>(&'a self, ids: &'a [SpaceId]) -> BoxFuture<'a, Result<()>>;

    fn kept_number<'a>(
        &'a self,
        id: &'a SpaceId,
        number: SpaceNumber,
    ) -> BoxFuture<'a, Result<SpaceNumber>>;

    /// [`Self::kept_number`] of a space that opened again under its ID.
    fn reopened_number<'a>(
        &'a self,
        id: &'a SpaceId,
        number: SpaceNumber,
    ) -> BoxFuture<'a, Result<SpaceNumber>>;

    fn waiting_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, usize>;

    fn machine_of<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Option<(Member, Listed)>>>;

    fn record_keeper<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Option<Member>>>;

    fn origin_url_elsewhere<'a>(&'a self, id: &'a SpaceId)
    -> BoxFuture<'a, Result<Option<String>>>;

    fn parent_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<SpaceRef>>>;

    fn refuse_live_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    fn claim_restored<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    fn repository_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<SpaceRepository>>;

    fn space_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Option<SpaceRef>>;

    fn reached_through_elsewhere<'a>(&'a self, root: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>>;

    fn reaches_elsewhere<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
        question: Question,
    ) -> BoxFuture<'a, Result<bool>>;
}

#[interface]
pub trait Machines: Send + Sync {
    fn machine_name(&self) -> BoxFuture<'_, String>;

    fn other_machines(&self) -> BoxFuture<'_, Vec<Member>>;

    fn named_machine<'a>(&'a self, named: &'a str) -> BoxFuture<'a, Result<(Member, bool)>>;

    fn joined_machines(&self) -> BoxFuture<'_, Result<Vec<Member>>>;

    fn place_start(
        &self,
        request: Request,
        poolable: bool,
    ) -> BoxFuture<'_, Result<Option<Placing>>>;

    fn open_modes(&self, request: Request) -> BoxFuture<'_, Result<Vec<Mode>>>;

    /// Keeps `task` in the hub's pool as the only record of its space, until a
    /// machine claims it. Fails while the hub cannot be asked.
    fn pool_task(&self, task: PooledTask) -> BoxFuture<'_, Result<SpaceNumber>>;

    fn this_machine(&self) -> BoxFuture<'_, Result<Option<Machine>>>;
}

#[interface]
pub trait Relay: Send + Sync {
    fn vouch<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vouched>>;

    fn deliver_file<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
        file: &'a Path,
    ) -> BoxFuture<'a, Result<Body>>;

    /// `file` must not exist yet.
    fn fetch_package<'a>(&'a self, id: &'a SpaceId, file: &'a Path) -> BoxFuture<'a, Result<()>>;

    fn files_stay_here(&self, elsewhere: &str) -> anyhow::Error;

    /// Whether `error` comes from a call through the hub that never left this
    /// side, so the other side never ran it.
    fn never_sent(&self, error: &anyhow::Error) -> bool;

    fn remove_children_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        below: BelowElsewhere<'a>,
    ) -> BoxFuture<'a, Result<Vec<SpaceName>>>;

    fn ask_machine<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>>;
}

#[interface]
pub trait Claims: Send + Sync {
    fn claim_moved<'a>(
        &'a self,
        id: &'a SpaceId,
        ticket: &'a MoveTicket,
    ) -> BoxFuture<'a, Result<(), ClaimFailure>>;

    fn claim_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    fn claim_taken_over<'a>(
        &'a self,
        id: &'a SpaceId,
        package_sequence: u64,
    ) -> BoxFuture<'a, Result<(), ClaimFailure>>;

    fn settle_move<'a>(
        &'a self,
        id: &'a SpaceId,
        machine: &'a MemberId,
        ticket: &'a MoveTicket,
    ) -> BoxFuture<'a, Result<bool>>;

    fn move_kept(&self) -> BoxFuture<'_, ()>;
}

#[interface]
pub trait Runner: Send + Sync {
    fn attach_jobs<'a>(&'a self, spaces: &'a mut [Space]) -> BoxFuture<'a, Result<()>>;

    fn cancel_job_before_stopping<'a>(
        &'a self,
        id: &'a SpaceId,
        why: shoal_daemon_base::jobs::JobStop,
    ) -> BoxFuture<'a, ()>;

    fn linked_job_spaces<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<Space>>>;

    fn linked_waiting_jobs<'a>(&'a self, id: &'a SpaceId)
    -> BoxFuture<'a, Result<Vec<QueueEntry>>>;

    fn space_job<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Box<QueuedJob>>>>;
}

#[interface]
pub trait Reviews: Send + Sync {
    fn check_review<'a>(
        &'a self,
        workspace: &'a Workspace,
        gate: ReviewGate,
        head: &'a CommitId,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<()>>;

    fn request_review<'a>(
        &'a self,
        request: ReviewRequest,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<RequestedReview>>;

    fn record_influence_on<'a>(
        &'a self,
        caller: &'a Caller,
        reviewer: &'a SpaceId,
        kind: InfluenceKind,
    ) -> BoxFuture<'a, Result<()>>;

    /// Cancels `review`, whose new reviewer's launch failed, so no pending
    /// review waits for an agent that never started.
    fn drop_reviewer_request(&self, review: ReviewId) -> BoxFuture<'_, Result<()>>;

    /// A move would leave behind a pending review that a reviewer writes of one
    /// of `spaces`, or that one of them writes.
    fn ensure_no_review_written<'a>(&'a self, spaces: &'a [SpaceId]) -> BoxFuture<'a, Result<()>>;
}

pub struct RequestedReview {
    pub review: ReviewId,
    pub reviewer: SpaceId,
    pub start: Option<ReviewerToStart>,
}

pub struct ReviewerToStart {
    pub space: SpaceId,
    /// None for the queue to choose from the review mode's agent tiers.
    pub agent: Option<crate::agent::Agent>,
    pub model: crate::agent::ModelChoice,
    pub task: String,
}

#[interface]
pub trait Gate: Send + Sync {
    fn ensure_gate_hears<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Leases: Send + Sync {
    fn container_project<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<ContainerProject>>>;

    fn list_resources<'a>(
        &'a self,
        owner: Option<&'a SpaceId>,
    ) -> BoxFuture<'a, Result<Vec<ResourceLease>>>;

    fn list_simulators<'a>(
        &'a self,
        owner: Option<&'a SpaceId>,
    ) -> BoxFuture<'a, Result<Vec<Simulator>>>;

    fn remove_containers<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<()>>;

    fn remove_simulators<'a>(&'a self, owner: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    fn kept_leases<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<KeptLease>>>;

    fn run_resource_release_hook<'a>(
        &'a self,
        workspace: &'a Workspace,
        lease: &'a ResourceLease,
        command: Option<&'a Path>,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Usage: Send + Sync {
    /// Runs before the removal deletes what usage keeps of the space's
    /// sessions.
    fn record_before_removal<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()>;
}

#[interface]
pub trait Demos: Send + Sync {
    /// Run the stops that [`DemoRecords::plan_stops`] recorded.
    fn run_stops(&self, planned: ForeignFollowUps) -> BoxFuture<'_, Result<()>>;
}

#[interface]
pub trait NoticeRecords: Send + Sync {
    fn record_notice(
        &self,
        tx: &shoal_store::Write<'_>,
        notice: shoal_protocol::hub::notices::Notice,
    ) -> anyhow::Result<crate::follow_ups::FollowUps>;
    fn notice_sequence(
        &self,
        state: &shoal_store::State,
        opener: &SpaceId,
    ) -> shoal_protocol::hub::notices::NoticeSequence;
    fn continue_notice_sequence(
        &self,
        tx: &Write<'_>,
        opener: &SpaceId,
        sequence: shoal_protocol::hub::notices::NoticeSequence,
    ) -> Result<()>;
    fn take_carried_completion(
        &self,
        tx: &shoal_store::Write<'_>,
        opener: &shoal_ids::space_ids::SpaceId,
    ) -> Option<shoal_protocol::hub::notices::ThreadChange>;
    /// What this machine heard of `opener` by its thread change notices.
    fn heard(
        &self,
        state: &shoal_store::State,
        opener: &SpaceId,
    ) -> shoal_protocol::hub::notices::Heard;
    /// Kept for the restore of `space`, which takes it with
    /// [`Self::take_carried`].
    fn keep_heard(
        &self,
        tx: &Write<'_>,
        space: &SpaceId,
        heard: BTreeMap<SpaceId, shoal_protocol::hub::notices::Heard>,
    );
    /// None unless `space` arrived in a package. Else the parties of its
    /// threads, each where the later of its source and this machine heard it.
    fn take_carried(
        &self,
        tx: &Write<'_>,
        space: &SpaceId,
    ) -> Option<BTreeMap<SpaceId, shoal_protocol::hub::notices::CarriedParty>>;

    fn take_thread_change(
        &self,
        tx: &Write<'_>,
        opener: &SpaceId,
        number: u64,
        change: shoal_protocol::hub::notices::ThreadChange,
    ) -> anyhow::Result<bool>;
}

pub trait Records: Send + Sync {
    fn notices(&self) -> &dyn NoticeRecords;
    fn for_view(self: std::sync::Arc<Self>) -> std::sync::Arc<dyn Records>;
    fn links(&self) -> &dyn LinkRecords;
    fn turns(&self) -> &dyn TurnRecords;
    fn wakes(&self) -> &dyn WakeRecords;
    fn saved_watches(&self) -> &dyn SavedWatchRecords;
    fn executions(&self) -> &dyn ExecutionRecords;
    fn queue(&self) -> &dyn QueueRecords;
    fn saved(&self) -> &dyn SavedRecords;
    fn agent_settings(&self) -> &dyn AgentSettingsRecords;
    fn alerts(&self) -> &dyn AlertRecords;
    fn reviews(&self) -> &dyn ReviewRecords;
    fn repositories(&self) -> &dyn RepositoryRecords;
    fn leases(&self) -> &dyn LeaseRecords;
    fn jobs(&self) -> &dyn JobRecords;
    fn numbers(&self) -> &dyn NumberRecords;
    fn pool(&self) -> &dyn PoolRecords;
    fn demos(&self) -> &dyn DemoRecords;
    fn coordination(&self) -> &dyn shoal_coordination::daemon::Records;
}

#[interface]
pub trait LinkRecords: Send + Sync {
    fn space_links(&self, state: &State, id: &SpaceId) -> Result<SpaceLinks>;

    fn assigned_items(
        &self,
        state: &State,
        id: &SpaceId,
        kind: Option<shoal_forge_types::items::link::ItemKind>,
    ) -> Result<Vec<ItemRef>>;

    fn recorded_items(
        &self,
        state: &State,
        id: &SpaceId,
        relation: Relation,
    ) -> Result<Vec<LinkedItem>>;

    fn relate_assigned_prs(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()>;

    fn with_assigned_issues(&self, state: &State, among: &Among) -> Result<HashSet<SpaceId>>;

    fn awaiting_merge_runs(&self, state: &State, among: &Among) -> Result<HashSet<SpaceId>>;

    fn watching_prs(&self, state: &State, among: &Among) -> Result<HashSet<SpaceId>>;

    /// Whether it waits for PRs to merge, rather than had a merge acknowledged.
    fn awaits_pr_merges(&self, state: &State, id: &SpaceId) -> bool;

    fn remove_issue_links(
        &self,
        state: &State,
        id: &SpaceId,
    ) -> Result<(Vec<Dropped>, Vec<ItemRef>)>;
}

#[interface]
pub trait TurnRecords: Send + Sync {
    fn agent_record(&self, db: &State, id: &SpaceId) -> Result<AgentRecord>;

    fn agent_turns(&self, db: &State, among: &Among) -> Result<HashMap<SpaceId, AgentTurn>>;
}

#[interface]
pub trait WakeRecords: Send + Sync {
    fn cancel_wake(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()>;

    fn turn_retry(&self, state: &State, id: &SpaceId) -> Option<TurnRetry>;
}

#[interface]
pub trait SavedWatchRecords: Send + Sync {
    /// Stop the watches of the space `id`, which is done, until its
    /// completion is undone.
    fn suspend_watches(&self, tx: &Write<'_>, id: &SpaceId, now: UnixTime);

    /// Keep the watches of the space `id` with its removal record, which
    /// `tx` recorded.
    fn keep_watches(&self, tx: &Write<'_>, id: &SpaceId, now: UnixTime);

    /// Keep the watches of the space `id` beyond its removal record, which
    /// its restore is about to take.
    fn reopen_watches(&self, tx: &Write<'_>, id: &SpaceId);

    /// Give the space `id`, whose restore gave it its links, the watches
    /// kept of it.
    fn restore_watches(&self, tx: &Write<'_>, id: &SpaceId);

    /// The watches of the space `id`, live or removed, for a package.
    fn pack_watches(
        &self,
        state: &State,
        id: &SpaceId,
        now: UnixTime,
    ) -> Result<Option<PackedWatches>>;

    /// Keep the watches a package brought with the removal record of the
    /// space `id`.
    fn unpack_watches(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        watches: PackedWatches,
        now: UnixTime,
    ) -> Result<()>;

    /// What a package of the space `id` would be out of date without: what
    /// it watches and how far it heard of that.
    fn watch_state(&self, state: &State, id: &SpaceId) -> serde_json::Value;
}

#[interface]
pub trait ExecutionRecords: Send + Sync {
    fn other_executions(
        &self,
        state: &State,
        space: Option<&SpaceId>,
        own: Option<&ExecutionId>,
    ) -> Vec<(SpaceId, ExecutionId)>;

    fn running_agents(&self, db: &State, id: &SpaceId) -> Result<Vec<ExecutionId>>;

    fn agent_states(
        &self,
        db: &State,
        among: &Among,
    ) -> Result<HashMap<SpaceId, Vec<ExecutionState>>>;

    fn forget_executions(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()>;

    fn forget_command_executions(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()>;

    fn interrupt_executions(&self, tx: &Write<'_>) -> Result<()>;
}

#[interface]
pub trait QueueRecords: Send + Sync {
    fn queued_agent(&self, state: &State, id: &SpaceId) -> Option<Agent>;

    fn launch_waits(&self, state: &State, id: &SpaceId)
    -> shoal_daemon_base::blockers::LaunchWaits;

    fn retain_waits(
        &self,
        tx: &shoal_store::Write<'_>,
        id: &SpaceId,
        waits: shoal_daemon_base::blockers::LaunchWaits,
    ) -> anyhow::Result<()>;

    fn launch_waits_to_open(&self, state: &State, id: &SpaceId) -> bool;

    fn pending_starts(&self, state: &State, among: &Among) -> HashMap<SpaceId, PendingStart>;

    fn queued_launches(&self, state: &State, among: &Among) -> HashSet<SpaceId>;

    fn space_waits(&self, state: &State) -> Vec<crate::moves::SpaceWait>;

    fn launch_space(&self, state: &State, entry: &str) -> Option<SpaceId>;
}

#[interface]
pub trait SavedRecords: Send + Sync {
    fn of_space(&self, state: &State, id: &SpaceId) -> Vec<SavedEntry>;

    fn of_spaces(&self, state: &State, among: &Among) -> HashMap<SpaceId, Vec<SavedEntry>>;

    fn by_space(&self, state: &State) -> HashMap<SpaceId, Vec<SavedEntry>>;

    fn continued(&self, state: &State, execution: &ExecutionId) -> Carried;

    fn running_sessions(&self, state: &State, id: &SpaceId) -> Vec<AgentSessionId>;

    /// The sessions of the space `id` that no agent continues, for their
    /// transcripts.
    fn cleared_sessions(&self, state: &State, id: &SpaceId) -> Vec<ReportedSession>;

    /// Leave the agents of the space `id`, whose work is finished, nothing
    /// Shoal restores on its own: forget its last sessions and cancel the
    /// restores of its stopped agents, which `shoal resume` still restores.
    /// The caller's transaction runs while no one holds the queue gate.
    fn finish_agents(&self, tx: &Write<'_>, id: &SpaceId) -> Result<ForeignFollowUps>;
}

/// The agent tiers and switch each space has of its own, which the
/// agents' records keep.
#[interface]
pub trait AgentSettingsRecords: Send + Sync {
    fn of_space(&self, state: &State, id: &SpaceId) -> SpaceAgentSettings;

    fn change(&self, tx: &Write<'_>, id: &SpaceId, change: &AgentSettingsChange);
}

#[interface]
pub trait AlertRecords: Send + Sync {
    fn hand_alerts_to_user(&self, tx: &Write<'_>, id: &SpaceId) -> Result<Option<i64>>;

    fn ensure_holders_fit(&self, db: &Read<'_>, paths: &[PathBuf]) -> Result<()>;
}

#[interface]
pub trait ReviewRecords: Send + Sync {
    fn latest_review(&self, db: &Read<'_>, id: &SpaceId) -> Result<Option<ReviewStatus>>;

    fn drop_pending_reviews(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()>;

    fn cancel_pending_reviews_of(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()>;
}

#[interface]
pub trait RepositoryRecords: Send + Sync {
    fn touch_repository(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()>;

    fn move_destinations(&self, state: &State) -> Result<Vec<PathBuf>>;
}

#[interface]
pub trait LeaseRecords: Send + Sync {
    fn leasing_workspaces(&self, state: &State, name: &str) -> Vec<SpaceId>;

    fn interrupt_clean_requests(&self, tx: &Write<'_>) -> Result<()>;

    fn held_leases(&self, state: &State, among: &Among) -> HashMap<SpaceId, HeldLeases>;

    fn release_ports_and_permits(&self, tx: &Write<'_>, id: &SpaceId);

    fn workspace_ports(
        &self,
        state: &shoal_store::State,
        id: &SpaceId,
    ) -> Vec<shoal_protocol::model::PortReservation>;
}

#[interface]
pub trait JobRecords: Send + Sync {
    fn forget_claim(&self, tx: &Write<'_>, id: &SpaceId);

    fn claimed_spaces(&self, state: &State) -> HashSet<SpaceId>;
}

#[interface]
pub trait NumberRecords: Send + Sync {
    fn next_space_number(&self, tx: &Write<'_>, id: &SpaceId) -> Result<Option<SpaceNumber>>;
}

#[interface]
pub trait DemoRecords: Send + Sync {
    /// Record a stop of each demo of the workspace `id`, and fail its starts
    /// that run no demo yet.
    fn plan_stops(&self, tx: &Write<'_>, id: &SpaceId) -> Result<ForeignFollowUps>;
}

#[interface]
pub trait PoolRecords: Send + Sync {
    /// Only a claim that a crash cut off before its launch was queued may
    /// remove the space, which a recording run again replaces.
    fn claimed_space_unsettled(&self, state: &State, id: &SpaceId) -> bool;
}

pub struct AgentRecord {
    pub state: Option<AgentStatus>,
    pub sleep: Option<Sleep>,
    pub wake_at: Option<UnixTime>,
    pub asleep: Option<Asleep>,
    pub restart: Option<AgentRestart>,
    pub restarting: bool,
    pub untracked: bool,
}

#[derive(Debug, Clone, Default)]
pub struct AgentTurn {
    pub turn: Option<AgentState>,
    pub restarting: bool,
    pub untracked: bool,
    pub asleep: Option<Asleep>,
}

pub struct CallerAgent {
    pub execution: ExecutionId,
    pub name: Agent,
    pub space_id: SpaceId,
}

#[derive(Debug)]
pub enum ClaimFailure {
    Refused(anyhow::Error),
    /// The call never reached the hub, which took no claim and decided nothing.
    Unreachable(anyhow::Error),
    /// The hub may have taken the claim, as when its answer never came.
    Unknown(anyhow::Error),
}

pub struct BelowElsewhere<'a> {
    pub confirmed: Option<&'a [SpaceId]>,
    pub cause: EventCause,
    /// Shoal announces the removal, so the ends of the agents it stops need
    /// no alert.
    pub announced: bool,
}

pub struct PushedMerge {
    pub space: SpaceId,
    pub remotes: Vec<String>,
    pub branch: BranchName,
    pub commit: CommitId,
}

#[derive(Debug, Clone)]
pub struct OpenIssue {
    pub url: ItemRef,
    pub title: String,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Dropped {
    pub url: String,
    pub login: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewGate {
    Ready,
    Merge,
}

pub trait Daemon: Send + Sync {
    fn spaces(&self) -> &Spaces;

    fn coordination(&self) -> &Coordination;

    fn coordination_daemon(&self) -> &dyn shoal_coordination::daemon::Daemon;

    fn operations(&self) -> &dyn Operations;
    fn items(&self) -> &dyn Items;
    fn links(&self) -> &dyn Links;
    fn watches(&self) -> &dyn Watches;
    fn assignees(&self) -> &dyn Assignees;
    fn pull_requests(&self) -> &dyn PullRequests;
    fn merges(&self) -> &dyn Merges;
    fn agents(&self) -> &dyn Agents;
    fn callers(&self) -> &dyn Callers;
    fn queue(&self) -> &dyn Queue;
    fn executions(&self) -> &dyn Executions;
    fn stops(&self) -> &dyn Stops;
    fn places(&self) -> &dyn Places;
    fn messages(&self) -> &dyn Messages;
    fn repositories(&self) -> &dyn Repositories;
    fn syncs(&self) -> &dyn Syncs;
    fn seeds(&self) -> &dyn Seeds;
    fn settings(&self) -> &dyn Settings;
    fn config_rejections(&self) -> &dyn ConfigRejections;
    fn hub(&self) -> &dyn Hub;
    fn machines(&self) -> &dyn Machines;
    fn relay(&self) -> &dyn Relay;
    fn claims(&self) -> &dyn Claims;
    fn runner(&self) -> &dyn Runner;
    fn reviews(&self) -> &dyn Reviews;
    fn gate(&self) -> &dyn Gate;
    fn leases(&self) -> &dyn Leases;
    fn demos(&self) -> &dyn Demos;
    fn usage(&self) -> &dyn Usage;

    fn shown_spaces<'a>(
        &'a self,
        caller: &'a Caller,
        question: Question,
    ) -> BoxFuture<'a, Result<Vec<Space>>> {
        Box::pin(async move {
            let daemon = self.coordination_daemon();
            self.coordination()
                .visible_spaces(daemon, caller, Need::reading(question))
                .await
        })
    }
}
