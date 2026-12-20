//! What the spaces need of the rest of the daemon, one interface per
//! capability of the subsystem that provides it.
use shoal_core::execution::recovery::{Carried, LastSession, SavedEntry, StoppedAgent};
use shoal_core::repository::ChildRepository;
use shoal_daemon_base::callers::reach::{Need, Question};
use shoal_daemon_base::seed_starts::SeedStart;
use shoal_protocol::agent_ends::EndCause;
use shoal_store::among::Among;
use shoal_store::{Read, State, Write};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_coordination::Coordination;
use shoal_daemon_base::alerts::AlertKind;
use shoal_daemon_base::blockers::Readiness;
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
use shoal_protocol::hub::{Machine, Member};
use shoal_protocol::links::{Unlinked, issue, issue::Claim, pr};
use shoal_protocol::model::KeptLaunch;
use shoal_protocol::model::{AgentRestart, AgentSession, AgentStatus, Asleep, KeptLease};
use shoal_protocol::model::{
    CheckoutSync, Execution, HeldBy, LinkedItem, MergePath, MergeWarning, QueueAdmission,
    QueueEntry, QueuedJob, Relation, Repository, ReviewMark, RunningAgent, Selected, Space,
    SpaceLinks, SpaceRef, StoppedSpace, SyncedRepository, Workspace,
};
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

/// The operations the daemon runs in workers of their own.
#[interface]
pub trait Operations: Send + Sync {
    fn target_check(&self, operation: &Operation) -> Option<TargetCheck>;

    /// What `operation` needs of the space it targets.
    fn need(&self, operation: &Operation) -> Need;

    fn failure(&self, error: &anyhow::Error) -> Body;
}

/// The issues, PRs and CI runs on the forges of the spaces' repositories,
/// and where each space reads them.
#[interface]
pub trait Items: Send + Sync {
    /// The space's own repository, or for a chat without one the registered
    /// repository it acts in.
    fn acting_repository<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<RepositoryId>>;

    /// Where the space's forge is read: for a chat without a repository the
    /// checkout it acts in, for a workspace without its worktree yet its
    /// checkout, and else where the space works.
    fn origin_path<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<PathBuf>>;

    /// Reads the PR with the user's logins.
    fn read_pull_title<'a>(
        &'a self,
        checkout: &'a Path,
        input: &'a ItemInput,
    ) -> BoxFuture<'a, Result<String>>;

    fn space_forge<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<ForgeRepo>>;

    /// `remote` is the space's origin remote.
    fn linked_states<'a>(
        &'a self,
        remote: &'a Result<Option<String>>,
        pr_cleanup: Option<&'a pr::Registration>,
        issues: &'a [issue::Registration],
    ) -> BoxFuture<'a, (Vec<PrStatus>, Vec<IssueStatus>)>;

    /// The item may be linked or not, and a CI run may be of any repository.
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

    /// Refuses a closed issue unless `closed` is set.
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

    /// `run` is a URL or the number in it, read as `caller` may link it.
    fn launch_run<'a>(
        &'a self,
        context: &'a ItemContext,
        run: &'a ItemInput,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Run>>;

    /// The issues or PRs `search` finds in the repository of `context`, as
    /// `caller` reads them.
    fn list_items<'a>(
        &'a self,
        context: &'a ItemContext,
        kind: ItemKind,
        search: &'a Search,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<Item>>>;

    /// The latest CI runs of every branch of the repository of `context`,
    /// as many as one listing reads.
    fn list_runs<'a>(
        &'a self,
        context: &'a ItemContext,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<Run>>>;

    /// Reads the issue with the user's logins and refuses a closed or
    /// unknown one.
    fn read_open_issue<'a>(
        &'a self,
        checkout: &'a Path,
        input: &'a ItemInput,
    ) -> BoxFuture<'a, Result<OpenIssue>>;

    /// With `elsewhere`, an issue, PR or CI run URL of another repository
    /// selects that item.
    fn select_context_items<'a>(
        &'a self,
        target: &'a RepoTarget,
        selection: &'a Selection,
        elsewhere: bool,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Selected>>;

    /// The explicitly selected item, or else the space's linked items of the
    /// selected kind, with every linked run.
    fn selected_items<'a>(
        &'a self,
        space: &'a Space,
        selection: &'a Selection,
    ) -> BoxFuture<'a, Result<Vec<ItemRef>>>;
}

/// The issues, PRs and CI runs each space links.
#[interface]
pub trait Links: Send + Sync {
    /// In the order they were assigned.
    fn issue_registrations<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Vec<issue::Registration>>>;

    /// Refuses an unreadable registration.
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

    /// Each failure becomes a warning.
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
    /// `caller` assigns as an agent, else as the user. Other spaces that
    /// work the issue refuse it unless the claim shares it.
    fn set_issue<'a>(
        &'a self,
        selector: &'a SpaceSelector,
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

    /// Refuses when nothing is linked.
    fn unlink_items<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        relation: Relation,
        kind: Option<LinkKind>,
        input: Option<&'a ItemInput>,
    ) -> BoxFuture<'a, Result<Unlinked>>;
}

/// The updates the watches of spaces deliver to their agents.
#[interface]
pub trait Watches: Send + Sync {
    /// Queue a merge conflict of the workspace `id`'s `branch`, as its
    /// watch reports one, telling `message`, and wake the watches that wait
    /// for it.
    fn queue_branch_conflict<'a>(
        &'a self,
        id: &'a SpaceId,
        branch: &'a BranchName,
        message: String,
    ) -> BoxFuture<'a, Result<()>>;

    /// Record `edited`, a change Shoal made on its own to the issue `url`
    /// while it held the claim on the change, as every space's own, so no
    /// watch reports it back.
    fn record_shoal_edit<'a>(&'a self, url: &'a ItemRef, edited: Edited) -> BoxFuture<'a, ()>;

    /// Record `edited`, a change Shoal made of the item `url` for the space
    /// `id` while it held the claim on the change, as that space's own, so
    /// only other spaces' watches report it.
    fn record_space_edit<'a>(
        &'a self,
        id: &'a SpaceId,
        url: &'a ItemRef,
        edited: Edited,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The assignees Shoal adds on the forge for the agents of spaces.
#[interface]
pub trait Assignees: Send + Sync {
    /// Runs in the background and settles once the account can be.
    fn settle_agents(&self, id: &SpaceId);

    /// Forgets the space's assignees, and Shoal's assignments no other space
    /// here links, so that ending the space here takes none off the forge.
    fn hand_over_assignees<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    /// Leaves a login that another space still links the issue for. Returns
    /// why each kept login stays.
    fn release_assignees(&self, dropped: Vec<Dropped>) -> BoxFuture<'_, Vec<String>>;

    /// Returns why each issue that could not be settled was not.
    fn settle_removed_agents<'a>(
        &'a self,
        space: &'a Space,
        issues: &'a [ItemRef],
    ) -> BoxFuture<'a, Result<Vec<String>>>;
}

/// The changes Shoal makes to the spaces' PRs on the forge.
#[interface]
pub trait PullRequests: Send + Sync {
    /// Records the action as the space's own change, which its watch leaves
    /// out.
    fn apply_own<'a>(
        &'a self,
        id: &'a SpaceId,
        forge: &'a ForgeRepo,
        account: &'a Account,
        item: (shoal_forge_types::items::link::ItemKind, u64, String),
        action: &'a Action,
    ) -> BoxFuture<'a, Result<()>>;

    /// Reads as the workspace's agent account. Only labels are checked: Shoal
    /// checked the description when it opened the item.
    fn check_conventions<'a>(
        &'a self,
        space: &'a Space,
        settings: &'a Effective,
        marks: &'a mut [ReviewMark],
    ) -> BoxFuture<'a, ()>;

    /// Claims the items of the space, every space below it and `others`.
    /// Claim them before a change the space makes through Shoal.
    fn claim_change_items<'a>(
        &'a self,
        id: &'a SpaceId,
        others: &'a [&'a SpaceId],
    ) -> BoxFuture<'a, Result<shoal_daemon_base::claims::Claim>>;

    /// Retargets the PRs that still target a merged head, records the new
    /// base and queues a `base_merged` update for the next watch.
    fn restack<'a>(
        &'a self,
        stacked: &'a SpaceId,
        restack: &'a Restack<'_>,
    ) -> BoxFuture<'a, Result<()>>;

    /// Acts as the space's agent account. The caller holds the claim
    /// [`Self::claim_change_items`] takes for the space.
    fn set_draft<'a>(
        &'a self,
        space: &'a Space,
        urls: &'a [ItemRef],
        draft: bool,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The merges of the spaces' work, as their PRs and branches show them.
#[interface]
pub trait Merges: Send + Sync {
    /// The warning the workspace's last conflict check found; no new check
    /// runs.
    fn branch_merge_warning<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Option<MergeWarning>>>;

    /// Does nothing unless `[pr] watch_merge_runs` is on.
    fn follow_pushed_merge(&self, pushed: PushedMerge) -> BoxFuture<'_, Result<()>>;

    /// Whether a PR whose merges the space follows merged on the forge
    /// before any read of Shoal's saw it.
    fn merged_unseen<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    /// Decided from the forge state of each PR the space links as assigned
    /// or opened.
    fn merge_path<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<MergePath>>;
}

/// The agents that work in spaces: stopping and replacing them, and the
/// sessions they leave.
#[interface]
pub trait Agents: Send + Sync {
    fn cleanup_orphan_sessions(&self) -> BoxFuture<'_, ()>;

    /// The repository may be removed already.
    fn agent_environments<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Vec<BTreeMap<String, String>>>>;

    fn chat_environment<'a>(
        &'a self,
        chat: Space,
    ) -> BoxFuture<'a, Result<BTreeMap<String, OsString>>>;

    /// The session of the agent in `space` that a fork starts from, with
    /// that agent: the one `caller` runs there, else the space's only one.
    fn fork_session<'a>(
        &'a self,
        space: &'a SpaceSelector,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<AgentSession>>;

    /// Refuses the scoped `caller` unless it may discard the stopped agent.
    fn ensure_may_replace<'a>(
        &'a self,
        caller: &'a Caller,
        selector: &'a mut SpaceSelector,
        replaces: bool,
    ) -> BoxFuture<'a, Result<()>>;

    /// Refuses while an agent of the space's own runs there or waits in the
    /// agent queue.
    fn ensure_replaceable<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<()>>;

    /// Discards the agent's last sessions and stopped commands too, and
    /// saves `taking` as the space's last session in the transaction that
    /// discards them, so a failure keeps the agent that leaves. Refuses an
    /// agent that runs or waits in the agent queue.
    fn hand_over_agent<'a>(
        &'a self,
        space: &'a Space,
        taking: LastSession,
    ) -> BoxFuture<'a, Result<()>>;

    /// A new agent or a finished assignment replaces them.
    fn forget_last_sessions<'a>(&'a self, workspace_id: &'a SpaceId) -> BoxFuture<'a, ()>;

    fn forget_reports(&self, id: &SpaceId);

    /// Forgets what the space's agents saved and the sessions its running
    /// agents report.
    fn forget_saved<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()>;

    /// Saves a restored space's stopped agents and last sessions for
    /// `shoal resume`.
    fn save_restored<'a>(
        &'a self,
        id: &'a SpaceId,
        agents: Vec<StoppedAgent>,
        last_sessions: Vec<LastSession>,
    ) -> BoxFuture<'a, Result<()>>;

    /// Saves `last` as one of the space's last sessions, replacing what its
    /// execution saved before.
    fn save_last_session<'a>(
        &'a self,
        id: &'a SpaceId,
        last: LastSession,
    ) -> BoxFuture<'a, Result<()>>;

    /// The executions whose agent stopped between turns and waits idle to
    /// be restored.
    fn idle_restores<'a>(
        &'a self,
        workspace_id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<HashSet<ExecutionId>>>;

    /// The executions of the space's stopped agents that come back without
    /// the user: a restore of each waits in the agent queue or starts, or
    /// its agent asked for one, which the queue records.
    fn restores_underway<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<HashSet<ExecutionId>>>;

    /// What holds back the restore of the space's asleep agent, once what
    /// wakes it has come.
    fn asleep_hold<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<HeldBy>>>;

    /// The launch or restore of the space's agent while it waits in the
    /// queue, with what it waits for.
    fn agent_queue_entry<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<QueueEntry>>>;

    fn note_interaction<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, ()>;

    /// Records nothing unless `caller` is the user.
    fn record_user_interaction<'a>(
        &'a self,
        caller: &'a Caller,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, ()>;

    /// The executions whose stopped agents the space saved for `shoal
    /// resume`.
    fn saved_executions<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Vec<ExecutionId>>>;

    /// Cancels its agents' waiting restores too.
    fn stop_space<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        request: StopRequest,
    ) -> BoxFuture<'a, Result<()>>;

    /// Stops as `shoal stop` does: the stopped agents stay as last
    /// sessions, and `launches` says which waiting launches to cancel.
    fn stop_space_manually<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        acknowledge_unproven: bool,
        launches: QueuedLaunches,
    ) -> BoxFuture<'a, Result<StoppedSpace>>;
}

/// The agents that requests come from.
#[interface]
pub trait Callers: Send + Sync {
    /// Looks the turn up by `execution` when it names one.
    fn agent_turn<'a>(
        &'a self,
        space: &'a Space,
        execution: Option<&'a ExecutionId>,
    ) -> BoxFuture<'a, Result<(ExecutionId, Agent)>>;

    fn caller_agent<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Option<CallerAgent>>;
}

/// The agent queue, which starts agents in spaces.
#[interface]
pub trait Queue: Send + Sync {
    /// Whether the queue holds back every start, as for a shutdown or a
    /// daemon stop.
    fn agents_suspended(&self) -> bool;

    /// None when no launch waits to open the workspace.
    fn opening_readiness<'a>(&'a self, id: &'a SpaceId)
    -> BoxFuture<'a, Result<Option<Readiness>>>;

    /// The launch of the agent of the space `id` that has yet to start, as
    /// the space's removal record keeps it.
    fn unstarted_launch<'a>(&'a self, id: &'a SpaceId)
    -> BoxFuture<'a, Result<Option<KeptLaunch>>>;

    /// Keep `kept`, the launch of its agent that the removal record of the
    /// space `id` kept, as its failed launch: one the resume of the space's
    /// agents queues, or one that stays failed until `shoal resume`.
    fn keep_carried_launch<'a>(
        &'a self,
        id: &'a SpaceId,
        kept: KeptLaunch,
    ) -> BoxFuture<'a, Result<()>>;

    /// The `shoal run` commands of the workspace `id` that wait or run, as a
    /// package of the space carries them to another machine.
    fn kept_runs<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Vec<shoal_protocol::handed_runs::KeptRun>>>;

    /// Keep `runs`, which a package of the workspace `id` brought, to run
    /// again once its agents resume.
    fn keep_carried_runs<'a>(
        &'a self,
        id: &'a SpaceId,
        runs: Vec<shoal_protocol::handed_runs::KeptRun>,
    ) -> BoxFuture<'a, Result<()>>;

    /// Tell the coordinator of the space `id` that its agent's launch did not
    /// start, for `error`.
    fn tell_launch_failed<'a>(&'a self, id: &'a SpaceId, error: &'a str) -> BoxFuture<'a, ()>;

    /// Waits for the space's preparation when it awaits one, and links `pr`
    /// once `blockers` are done and the agent starts.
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

    /// The stopped agents stay stopped until `shoal resume`, for `cause`.
    fn cancel_stopped_restores<'a>(
        &'a self,
        workspace_id: &'a SpaceId,
        cause: &'a EndCause,
    ) -> BoxFuture<'a, Result<()>>;

    /// End the `shoal run` commands that runners hold for the space `id`.
    fn end_handed_runs(&self, id: &SpaceId);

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

    /// The `blockers` the pooled start of `pooled`, which this machine
    /// claimed, still waits for, as admission judged them for its bid.
    fn claimed_blockers<'a>(
        &'a self,
        repository: Option<&'a RepositoryId>,
        pooled: (&'a SpaceId, u64),
        blockers: Vec<Blocker>,
    ) -> BoxFuture<'a, Result<Vec<Blocker>>>;

    /// Decides as admission does for a launch. None while the blocker blocks,
    /// and for the other kinds, which only the forge clears.
    fn cleared_locally<'a>(
        &'a self,
        repository: Option<&'a RepositoryId>,
        kind: BlockerKind,
        target: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>>>;

    /// Requires the queue gate, which keeps another launch out until this
    /// one is recorded.
    fn ensure_takes_worker<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<()>>;

    /// Starts it once `blockers` are done and it can run there, linking
    /// `pr` as it starts.
    fn queue_agent<'a>(
        &'a self,
        workspace: &'a SpaceSelector,
        launch: LaunchRequest,
        blockers: shoal_daemon_base::blockers::WorkerBlockers,
        pr: Option<ItemInput>,
    ) -> BoxFuture<'a, Result<QueueEntry>>;

    /// Starts it at once, regardless of the limits.
    fn start_stopped_restore<'a>(
        &'a self,
        workspace: &'a SpaceSelector,
        execution: &'a ExecutionId,
        env: BTreeMap<String, String>,
    ) -> BoxFuture<'a, Result<QueueEntry>>;
}

/// The executions the daemon tracks: agents' wrappers and commands.
#[interface]
pub trait Executions: Send + Sync {
    /// Held while registering or stopping an execution.
    fn lock_connections(&self) -> BoxFuture<'_, Box<dyn Send + '_>>;

    fn execution_connected<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, bool>;

    /// Each wrapper owns its agent, wherever the process that started it
    /// runs.
    fn agent_wrappers(&self) -> BoxFuture<'_, Result<Vec<Identity>>>;

    /// Marks each execution whose agent protection stopped and whose wrapper
    /// waits to restore it.
    fn annotate_stops<'a>(&'a self, executions: &'a mut [Execution]) -> BoxFuture<'a, ()>;

    fn proxy_retry(&self, executions: &[Execution]) -> Option<ProxyRetry>;

    fn running_agents(&self) -> BoxFuture<'_, Result<Vec<RunningAgent>>>;

    /// The agent reported itself idle, or no agent `runs` matches runs any
    /// longer.
    fn turn_ended<'a>(
        &'a self,
        id: &'a SpaceId,
        runs: &'a (dyn Fn(&RunningAgent) -> bool + Send + Sync),
    ) -> BoxFuture<'a, Result<bool>>;

    /// The workspaces whose agent the daemon tracks now.
    fn running_agent_workspaces(&self) -> BoxFuture<'_, Vec<SpaceId>>;

    /// The spaces with an agent of their own.
    fn own_agents(&self) -> BoxFuture<'_, Result<OwnAgents>>;
}

/// Stopping the executions of spaces and forgetting them.
#[interface]
pub trait Stops: Send + Sync {
    fn forget_workspace_executions<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()>;

    /// The caller must have proved the execution's processes stopped.
    fn forget_execution<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, Result<()>>;

    /// Asks the connected wrappers to stop and signals the survivors of
    /// disconnected ones.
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
}

/// The terminal places agents run in.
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

    /// For `space`, or for every space when it is `None`.
    fn owned_places(&self, space: Option<SpaceId>)
    -> BoxFuture<'_, Result<Vec<(SpaceId, Origin)>>>;

    fn take_chat_place<'a>(&'a self, chat: &'a SpaceId, place: Origin)
    -> BoxFuture<'a, Result<()>>;
}

/// The alerts and Shoal's messages queued for the agents of spaces.
#[interface]
pub trait Messages: Send + Sync {
    /// The message waits for the agent's next turn or update instead of
    /// starting one.
    fn queue_agent_message_next_turn<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>>;

    /// Queue `alert` for the agents of the space `id`; its ID.
    fn queue_alert<'a>(
        &'a self,
        id: &'a SpaceId,
        alert: NewAlert,
        for_user: bool,
    ) -> BoxFuture<'a, Result<i64>>;

    /// Queue Shoal's `message` of `kind` for the agents of the space `id`.
    fn queue_agent_message<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The registered repositories and their checkouts.
#[interface]
pub trait Repositories: Send + Sync {
    /// Refuses while a removal or move of the repository is under way or
    /// unfinished.
    fn ensure_available<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<()>>;

    /// With `dry_run`, only says what it would empty.
    fn empty_caches<'a>(
        &'a self,
        repo: &'a Repository,
        dry_run: bool,
    ) -> BoxFuture<'a, Result<Option<Emptying>>>;

    /// Takes the Git gate, then refuses the repository while a removal or
    /// move of it is under way or unfinished.
    fn lock_repository(
        &self,
        selector: Selector,
    ) -> BoxFuture<'_, Result<(Repository, gates::Gate)>>;

    /// Prepares `root_dir`, where a chat without a repository runs, as
    /// registering a repository prepares it.
    fn prepare_chat_root(&self) -> BoxFuture<'_, Result<PathBuf>>;

    /// Registers a local checkout in place, or clones a URL.
    fn register_repository(
        &self,
        source: Selector,
        name: Option<String>,
        clone_path: Option<PathBuf>,
    ) -> BoxFuture<'_, Result<Repository>>;

    fn tracked_config<'a>(&'a self, repository: &'a Repository) -> BoxFuture<'a, Result<String>>;

    /// The registered repository `selector` names.
    fn repository(&self, selector: Selector) -> BoxFuture<'_, Result<Repository>>;

    /// Every registered repository.
    fn all(&self) -> BoxFuture<'_, Result<Vec<Repository>>>;
}

/// The syncs of the repositories' default branches with their remotes.
#[interface]
pub trait Syncs: Send + Sync {
    /// None until the sync was tried.
    fn checkout_sync(&self, repository_id: &RepositoryId) -> Option<CheckoutSync>;

    fn fetch_default_branch<'a>(
        &'a self,
        repository_id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<()>>;

    /// Fetches it now when the last fetch is too old for a decision that
    /// needs what the remotes have.
    fn default_branch_fresh<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, bool>;

    /// Fast-forwards the local default branch as the background syncs do.
    fn sync_repository<'a>(
        &'a self,
        selector: &'a Selector,
    ) -> BoxFuture<'a, Result<SyncedRepository>>;
}

/// The seed builds that a repository's new workspaces start from.
#[interface]
pub trait Seeds: Send + Sync {
    /// Applies the snapshot only when the worktree's own settings describe
    /// the build that made it.
    fn apply_seed<'a>(
        &'a self,
        repo: &'a Repository,
        workspace: &'a Workspace,
        settings: &'a Effective,
        start: SeedStart,
    ) -> BoxFuture<'a, ()>;

    /// Destroys the subvolumes among the seed outputs, so that removing the
    /// worktree need not delete their files one by one.
    fn destroy_seed_outputs<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, ()>;

    /// Ends the wait of the workspace `id`'s creation for its seed build,
    /// so the worktree starts without the seed.
    fn stop_seed_wait(&self, id: &SpaceId);

    /// None unless the worktree under `root` verifies as Shoal's.
    fn verified_seed_worktree<'a>(
        &'a self,
        repo: &'a Repository,
        root: &'a Path,
    ) -> BoxFuture<'a, Option<PathBuf>>;
}

/// The settings of spaces: the global config under their repositories'
/// layers.
#[interface]
pub trait Settings: Send + Sync {
    fn acting_settings<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<Effective>>;

    fn repository_settings<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Effective>>;

    /// Adds the mode and rule files beside the global config.
    fn repository_settings_with_templates<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Effective>>;

    fn space_settings<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<Effective>>;

    /// Adds the mode and rule files beside the global config. A space without
    /// a repository of its own reads `repository`.
    fn space_settings_with_templates<'a>(
        &'a self,
        space: &'a Space,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Effective>>;

    /// Adds the mode and rule files beside the global config.
    fn target_settings_with_templates(
        &self,
        target: ConfigTarget,
    ) -> BoxFuture<'_, Result<Effective>>;

    /// For a repository this machine does not have: `tracked` is the config
    /// another machine sent, applied over the global config.
    fn tracked_settings(&self, tracked: &str) -> Result<Effective>;

    /// Leaves out a worktree file the current format rejects.
    fn workspace_layers<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<ConfigLayers>>;

    fn workspace_settings<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>>;

    /// Reads `global`, which the caller also reads, instead of a new
    /// snapshot.
    fn workspace_settings_from<'a>(
        &'a self,
        config: &'a Config,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>>;

    /// Adds the mode and rule files beside the global config.
    fn workspace_settings_with_templates<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>>;

    /// The settings of a space in the repository `id`, or of a space
    /// without one, after the repository's layers.
    fn space_settings_in<'a>(
        &'a self,
        id: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Effective>>;
}

/// The worktree config the settings rejected, which each space is warned of once.
#[interface]
pub trait ConfigRejections: Send + Sync {
    fn forget_rejected_config(&self, id: &SpaceId);
}

/// The spaces of other machines, as the hub's directory lists them.
#[interface]
pub trait Hub: Send + Sync {
    /// Whether a space above the space on another machine has an agent,
    /// which may work in it.
    fn coordinator_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool>;

    /// The spaces directly below the space that other machines run.
    fn children_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<SpaceRef>>>;

    /// Deepest first.
    fn descendants_elsewhere<'a>(&'a self, id: &'a SpaceId)
    -> BoxFuture<'a, Result<Vec<SpaceRef>>>;

    /// Whether a space below the space, at any depth, runs on another
    /// machine, as a recent reading of the hub's directory lists it.
    fn below_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    fn ensure_parent_elsewhere<'a>(
        &'a self,
        space: Option<&'a SpaceId>,
        repository: ChildRepository<'a>,
        parent: &'a SpaceId,
    ) -> BoxFuture<'a, Result<()>>;

    /// The other machines' spaces for which `caller` answers yes to
    /// `question`.
    fn hub_view<'a>(
        &'a self,
        caller: &'a Caller,
        question: Question,
    ) -> BoxFuture<'a, Result<Option<HubView>>>;

    /// The spaces of `view` for which `caller` answers yes to `question`.
    fn answered_in<'a>(
        &'a self,
        caller: &'a Caller,
        view: &'a HubView,
        question: Question,
    ) -> BoxFuture<'a, Result<HashSet<SpaceId>>>;

    /// The hub keeps a package of a space whose machine is offline.
    fn kept_package<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<KeptPackage>>>;

    /// Waits, for a bounded time, until the hub took a report of the space
    /// that this machine read after the call, so other machines find it
    /// there as it is now. Returns whether it did.
    fn listed<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool>;

    fn report_removals<'a>(&'a self, ids: &'a [SpaceId]) -> BoxFuture<'a, Result<()>>;

    /// Waits, for a bounded time, until the hub settled the number of the
    /// space, which took `number` here, and returns the number it keeps.
    fn kept_number<'a>(
        &'a self,
        id: &'a SpaceId,
        number: SpaceNumber,
    ) -> BoxFuture<'a, Result<SpaceNumber>>;

    /// Counts the threads the space opened on other machines that wait for
    /// their holder, as the hub lists them.
    fn waiting_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, usize>;

    /// As the hub's directory lists it.
    fn machine_of<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Option<(Member, Listed)>>>;

    /// The machine that keeps the space's removal record, as the hub's
    /// directory lists it.
    fn record_keeper<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Option<Member>>>;

    fn origin_url_elsewhere<'a>(&'a self, id: &'a SpaceId)
    -> BoxFuture<'a, Result<Option<String>>>;

    /// None unless the parent runs on another machine.
    fn parent_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<SpaceRef>>>;

    fn refuse_live_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    fn claim_restored<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    fn repository_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<SpaceRepository>>;

    /// The space `id` as the hub lists it on another machine; none for one
    /// that runs here or nowhere.
    fn space_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Option<SpaceRef>>;

    /// The spaces of other machines that the space `root` reaches.
    fn reached_through_elsewhere<'a>(&'a self, root: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>>;

    /// Whether `caller` reaches the space `id` of another machine.
    fn reaches_elsewhere<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
        question: Question,
    ) -> BoxFuture<'a, Result<bool>>;
}

/// The machines joined to the hub, and which of them a start runs on.
#[interface]
pub trait Machines: Send + Sync {
    /// The hub name, else the host name.
    fn machine_name(&self) -> BoxFuture<'_, String>;

    /// Empty outside a hub.
    fn other_machines(&self) -> BoxFuture<'_, Vec<Member>>;

    /// Matches a machine's ID or a name only one machine has. The flag
    /// says whether it is this machine.
    fn named_machine<'a>(&'a self, named: &'a str) -> BoxFuture<'a, Result<(Member, bool)>>;

    /// The joined machines, as `named_machine` reads them.
    fn joined_machines(&self) -> BoxFuture<'_, Result<Vec<Member>>>;

    /// Where a start of `request` goes, to the hub's pool only where it is
    /// `poolable`; none where no machine can take it.
    fn place_start(
        &self,
        request: Request,
        poolable: bool,
    ) -> BoxFuture<'_, Result<Option<Placing>>>;

    /// The modes a start of `request` whose caller picks its mode may run
    /// in on the machines that fit it.
    fn open_modes(&self, request: Request) -> BoxFuture<'_, Result<Vec<Mode>>>;

    /// Keeps `task` in the hub's pool as the only record of its space,
    /// until a machine claims it, numbering the space from this machine's
    /// spares, and returns the number the hub keeps for it. Fails while the
    /// hub cannot be asked.
    fn pool_task(&self, task: PooledTask) -> BoxFuture<'_, Result<SpaceNumber>>;

    fn this_machine(&self) -> BoxFuture<'_, Result<Option<Machine>>>;
}

/// The requests this machine sends other machines through the hub.
#[interface]
pub trait Relay: Send + Sync {
    /// What this machine vouches for `caller` in the requests it sends.
    fn vouch<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vouched>>;

    /// Returns the answer `machine` gives once it took the file.
    fn deliver_file<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
        file: &'a Path,
    ) -> BoxFuture<'a, Result<Body>>;

    /// `file` must not exist yet.
    fn fetch_package<'a>(&'a self, id: &'a SpaceId, file: &'a Path) -> BoxFuture<'a, Result<()>>;

    /// The hub holds the operation until `machine` can be reached. Returns
    /// an error `machine` answered.
    fn tell_machine<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
    ) -> BoxFuture<'a, Result<()>>;

    /// `elsewhere` names where it runs, such as "machine desk".
    fn files_stay_here(&self, elsewhere: &str) -> anyhow::Error;

    /// Whether `error` comes from a call through the hub that never left
    /// this side, so the other side never ran it.
    fn never_sent(&self, error: &anyhow::Error) -> bool;

    /// Removes only the spaces directly below, as `below` asks, and returns
    /// their names.
    fn remove_children_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        below: BelowElsewhere<'a>,
    ) -> BoxFuture<'a, Result<Vec<SpaceName>>>;

    /// Send `operation` from `caller` to `machine`; its answer, or a
    /// failure at once while that machine is offline.
    fn ask_machine<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>>;
}

/// The hub's claims on the spaces that move between machines.
#[interface]
pub trait Claims: Send + Sync {
    /// Claims the space for this machine's import of the move `ticket`.
    fn claim_moved<'a>(
        &'a self,
        id: &'a SpaceId,
        ticket: &'a MoveTicket,
    ) -> BoxFuture<'a, Result<(), ClaimFailure>>;

    /// Claims the space for this machine's import as another machine moves
    /// it here.
    fn claim_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    /// Claims the space for this machine's takeover from the package the
    /// hub keeps.
    fn claim_taken_over<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<(), ClaimFailure>>;

    /// Returns whether `machine` claimed the space.
    fn settle_move<'a>(
        &'a self,
        id: &'a SpaceId,
        machine: &'a MemberId,
        ticket: &'a MoveTicket,
    ) -> BoxFuture<'a, Result<bool>>;

    /// A move of spaces here ended with them still here, which kept any
    /// that another machine took over from retiring.
    fn move_kept(&self) -> BoxFuture<'_, ()>;
}

/// The CI jobs this machine's runner runs, each in a workspace or in its
/// task space.
#[interface]
pub trait Runner: Send + Sync {
    /// Name the job each of `spaces` runs, where it runs one.
    fn attach_jobs<'a>(&'a self, spaces: &'a mut [Space]) -> BoxFuture<'a, Result<()>>;

    /// Cancels the job before its runner stops, as `why` stops it.
    fn cancel_job_before_stopping<'a>(
        &'a self,
        id: &'a SpaceId,
        why: shoal_daemon_base::jobs::JobStop,
    ) -> BoxFuture<'a, ()>;

    /// The spaces of the jobs running for the PR, or a workspace's branch,
    /// the space `id` links now, each with its job and what it uses.
    fn linked_job_spaces<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<Space>>>;

    fn linked_waiting_jobs<'a>(&'a self, id: &'a SpaceId)
    -> BoxFuture<'a, Result<Vec<QueueEntry>>>;

    /// The job the space `id` runs, if any.
    fn space_job<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Box<QueuedJob>>>>;
}

/// The reviews of workspaces.
#[interface]
pub trait Reviews: Send + Sync {
    /// Refuses `caller` where the setting for `gate` holds it, unless a
    /// finished review covers `head`.
    fn check_review<'a>(
        &'a self,
        workspace: &'a Workspace,
        gate: ReviewGate,
        head: &'a CommitId,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<()>>;

    /// Request the review `request` asks for `caller`, as `shoal review
    /// request` does.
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

    /// Cancel `review`, whose new reviewer's launch failed, so no pending
    /// review waits for an agent that never started.
    fn drop_reviewer_request(&self, review: ReviewId) -> BoxFuture<'_, Result<()>>;

    /// Refuse while a reviewer writes a pending review of one of `spaces`,
    /// or one of them is a reviewer writing one: a move would leave that
    /// review behind.
    fn ensure_no_review_written<'a>(&'a self, spaces: &'a [SpaceId]) -> BoxFuture<'a, Result<()>>;
}

/// The review a request asked for, of the reviewer in the space `reviewer`.
pub struct RequestedReview {
    pub review: ReviewId,
    pub reviewer: SpaceId,
    /// The reviewer's agent to start, where none runs.
    pub start: Option<ReviewerToStart>,
}

/// A reviewer's workspace `space`, where `agent` starts, with `model` over
/// its configured model and effort, in the `review` mode, told `task`.
pub struct ReviewerToStart {
    pub space: SpaceId,
    pub agent: crate::agent::Agent,
    pub model: crate::agent::ModelChoice,
    pub task: String,
}

/// The gate agent, which decides approval requests.
#[interface]
pub trait Gate: Send + Sync {
    /// Refuses without asking the gate when the gate decides `request` and
    /// has denied the same action too often.
    fn ensure_gate_hears<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>>;
}

/// The ports, simulators, containers and resource leases spaces hold.
#[interface]
pub trait Leases: Send + Sync {
    fn container_project<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<ContainerProject>>>;

    /// Of every space when `selector` is `None`.
    fn list_resources<'a>(
        &'a self,
        selector: Option<&'a SpaceSelector>,
    ) -> BoxFuture<'a, Result<Vec<ResourceLease>>>;

    fn list_simulators<'a>(
        &'a self,
        owner: Option<&'a SpaceId>,
    ) -> BoxFuture<'a, Result<Vec<Simulator>>>;

    /// Takes the volumes down too.
    fn remove_containers<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<()>>;

    fn remove_simulators<'a>(&'a self, owner: &'a SpaceId) -> BoxFuture<'a, Result<()>>;

    /// Each running lease comes with when it stops. Empty unless the agent
    /// is asleep.
    fn kept_leases<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<KeptLease>>>;

    /// A failure keeps the lease.
    fn run_resource_release_hook<'a>(
        &'a self,
        workspace: &'a Workspace,
        lease: &'a ResourceLease,
        command: Option<&'a Path>,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The usage records of the responses in agents' sessions.
#[interface]
pub trait Usage: Send + Sync {
    /// Record the usage of the sessions of the space `id` that its agents
    /// left unread, before its removal deletes what usage keeps of them.
    fn record_before_removal<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()>;
}

/// The demos spaces run.
#[interface]
pub trait Demos: Send + Sync {
    /// Stops every demo of the space when `name` is `None`.
    fn stop_demos<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        name: Option<String>,
    ) -> BoxFuture<'a, Result<()>>;
}

/// What other subsystems record of a space, which the spaces read and write
/// in their own transactions, as one interface per subsystem.
pub trait Records: Send + Sync {
    fn for_view(self: std::sync::Arc<Self>) -> std::sync::Arc<dyn Records>;
    fn links(&self) -> &dyn LinkRecords;
    fn turns(&self) -> &dyn TurnRecords;
    fn wakes(&self) -> &dyn WakeRecords;
    fn executions(&self) -> &dyn ExecutionRecords;
    fn queue(&self) -> &dyn QueueRecords;
    fn saved(&self) -> &dyn SavedRecords;
    fn alerts(&self) -> &dyn AlertRecords;
    fn reviews(&self) -> &dyn ReviewRecords;
    fn repositories(&self) -> &dyn RepositoryRecords;
    fn leases(&self) -> &dyn LeaseRecords;
    fn jobs(&self) -> &dyn JobRecords;
    fn numbers(&self) -> &dyn NumberRecords;
    fn pool(&self) -> &dyn PoolRecords;
    fn coordination(&self) -> &dyn shoal_coordination::daemon::Records;
}

/// The issues, PRs and CI runs each space links.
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

    /// Links the PRs the space assigns as related instead.
    fn relate_assigned_prs(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()>;

    /// The spaces `among` covers that are assigned an issue.
    fn with_assigned_issues(&self, state: &State, among: &Among) -> Result<HashSet<SpaceId>>;

    /// The spaces `among` covers that look for the CI runs of a merge, or
    /// follow one that has not finished.
    fn awaiting_merge_runs(&self, state: &State, among: &Among) -> Result<HashSet<SpaceId>>;

    /// The spaces `among` covers whose cleanup waits for the PRs they
    /// watch.
    fn watching_prs(&self, state: &State, among: &Among) -> Result<HashSet<SpaceId>>;

    /// Forgets the logins the removed space stood for on its issues, and its
    /// issue links, and returns them.
    fn remove_issue_links(
        &self,
        state: &State,
        id: &SpaceId,
    ) -> Result<(Vec<Dropped>, Vec<ItemRef>)>;
}

/// The turns of spaces' agents: the state each last reported, and its sleep,
/// wake and restart.
#[interface]
pub trait TurnRecords: Send + Sync {
    /// What the agents' records hold of the agent of the space `id`.
    fn agent_record(&self, db: &State, id: &SpaceId) -> Result<AgentRecord>;

    /// What the agents' records hold of the turn of the agent of each space
    /// `among` covers, of those that hold anything.
    fn agent_turns(&self, db: &State, among: &Among) -> Result<HashMap<SpaceId, AgentTurn>>;
}

/// The wakes Shoal has set for spaces' agents: their timers and turn retries.
#[interface]
pub trait WakeRecords: Send + Sync {
    /// Cancels the turn retry too.
    fn cancel_wake(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()>;

    fn turn_retry(&self, state: &State, id: &SpaceId) -> Option<TurnRetry>;
}

/// The executions of spaces' agents and commands.
#[interface]
pub trait ExecutionRecords: Send + Sync {
    /// Of `space`, or of every space when it is `None`.
    fn other_executions(
        &self,
        state: &State,
        space: Option<&SpaceId>,
        own: Option<&ExecutionId>,
    ) -> Vec<(SpaceId, ExecutionId)>;

    /// Leaves out those whose restore waits in the queue.
    fn running_agents(&self, db: &State, id: &SpaceId) -> Result<Vec<ExecutionId>>;

    /// The states of the executions [`Self::running_agents`] lists, of
    /// each space `among` covers that has any.
    fn agent_states(
        &self,
        db: &State,
        among: &Among,
    ) -> Result<HashMap<SpaceId, Vec<ExecutionState>>>;

    /// Forgets the queue entries that restore or opened them too, as the
    /// space's kind changes under it.
    fn forget_executions(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()>;

    fn forget_command_executions(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()>;

    /// Marks the executions recorded as connected when the daemon stopped
    /// as interrupted.
    fn interrupt_executions(&self, tx: &Write<'_>) -> Result<()>;
}

/// The agent queue's entries for spaces.
#[interface]
pub trait QueueRecords: Send + Sync {
    /// From the space's newest queue entry.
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

    /// The first start of the agent of each space `among` covers that waits
    /// in the queue or starts, or else its failed launch.
    fn pending_starts(&self, state: &State, among: &Among) -> HashMap<SpaceId, PendingStart>;

    /// The spaces `among` covers in which an agent launch, or one of a chat
    /// its scoped process queued that has not recorded the chat, waits in
    /// the queue or starts.
    fn queued_launches(&self, state: &State, among: &Among) -> HashSet<SpaceId>;

    /// What each waiting launch waits for that is a space or a queued agent.
    fn space_waits(&self, state: &State) -> Vec<crate::moves::SpaceWait>;

    /// The space the queued launch `entry` starts its agent in, once it has
    /// one; none for any other entry ID.
    fn launch_space(&self, state: &State, entry: &str) -> Option<SpaceId>;
}

/// The stopped agents and last sessions each space saved for `shoal resume`,
/// as the agents record them.
#[interface]
pub trait SavedRecords: Send + Sync {
    /// The stopped agents, then the last sessions, then the stopped
    /// commands the space saved.
    fn of_space(&self, state: &State, id: &SpaceId) -> Vec<SavedEntry>;

    /// What each space `among` covers that saved anything saved, as
    /// [`Self::of_space`] lists it.
    fn of_spaces(&self, state: &State, among: &Among) -> HashMap<SpaceId, Vec<SavedEntry>>;

    /// What each space that saved anything saved, as [`Self::of_space`]
    /// lists it.
    fn by_space(&self, state: &State) -> HashMap<SpaceId, Vec<SavedEntry>>;

    /// The session the running agent `execution` continues, with how its
    /// space changed since the agent that reported it ran.
    fn continued(&self, state: &State, execution: &ExecutionId) -> Carried;

    /// The sessions the space's running agents continue.
    fn running_sessions(&self, state: &State, id: &SpaceId) -> Vec<AgentSessionId>;
}

/// The alerts queued for spaces' agents and the files they hold.
#[interface]
pub trait AlertRecords: Send + Sync {
    /// Hands the alerts the agent did not read to the user, as removal does.
    /// Returns the alert the user got for them.
    fn hand_alerts_to_user(&self, tx: &Write<'_>, id: &SpaceId) -> Result<Option<i64>>;

    /// Refuses while alerts hold more files than fit.
    fn ensure_holders_fit(&self, db: &Read<'_>, paths: &[PathBuf]) -> Result<()>;
}

/// The reviews of workspaces.
#[interface]
pub trait ReviewRecords: Send + Sync {
    fn latest_review(&self, db: &Read<'_>, id: &SpaceId) -> Result<Option<ReviewStatus>>;

    /// Drops the pending reviews the removed space writes, or of it, with
    /// their comments.
    fn drop_pending_reviews(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()>;

    /// Cancels the pending reviews of the space `id`, whose worktree goes
    /// while the space stays.
    fn cancel_pending_reviews_of(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()>;
}

/// The registered repositories.
#[interface]
pub trait RepositoryRecords: Send + Sync {
    fn touch_repository(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()>;

    /// The directories repository moves reserved, which a failed move
    /// deletes.
    fn move_destinations(&self, state: &State) -> Result<Vec<PathBuf>>;
}

/// The leases spaces hold.
#[interface]
pub trait LeaseRecords: Send + Sync {
    fn leasing_workspaces(&self, state: &State, name: &str) -> Vec<SpaceId>;

    /// Marks the simulator clean requests recorded as running when the
    /// daemon stopped as interrupted.
    fn interrupt_clean_requests(&self, tx: &Write<'_>) -> Result<()>;

    /// The leases each space `among` covers holds that keep it, of those
    /// that hold any.
    fn held_leases(&self, state: &State, among: &Among) -> HashMap<SpaceId, HeldLeases>;

    /// Releases the ports and resource permits of the space `id`, which
    /// stays while what held them goes: its worktree, or a CI job's claim.
    fn release_ports_and_permits(&self, tx: &Write<'_>, id: &SpaceId);

    /// The ports the workspace `id` reserved.
    fn workspace_ports(
        &self,
        state: &shoal_store::State,
        id: &SpaceId,
    ) -> Vec<shoal_protocol::model::PortReservation>;
}

/// The CI jobs the runner claimed.
#[interface]
pub trait JobRecords: Send + Sync {
    /// Forgets the claim of the job that runs in the space `id`, which
    /// gives way to the job's task space again.
    fn forget_claim(&self, tx: &Write<'_>, id: &SpaceId);

    /// The spaces the claimed jobs run in, workspaces and task spaces.
    fn claimed_spaces(&self, state: &State) -> HashSet<SpaceId>;
}

/// The numbers of spaces, which a hub's sequence gives.
#[interface]
pub trait NumberRecords: Send + Sync {
    /// None on a machine that does not number its spaces from a hub's
    /// sequence.
    fn next_space_number(&self, tx: &Write<'_>, id: &SpaceId) -> Result<Option<SpaceNumber>>;
}

/// The starts this machine claimed from a hub's pool.
#[interface]
pub trait PoolRecords: Send + Sync {
    /// Whether this machine's claim of the pooled start of the space `id`
    /// may remove it: one a crash cut off before its launch was queued,
    /// which a recording run again replaces.
    fn claimed_space_unsettled(&self, state: &State, id: &SpaceId) -> bool;
}

/// What the agents' records hold of a space's agent, which every space's
/// record shows.
pub struct AgentRecord {
    pub state: Option<AgentStatus>,
    pub sleep: Option<Sleep>,
    pub wake_at: Option<UnixTime>,
    pub asleep: Option<Asleep>,
    pub restart: Option<AgentRestart>,
    /// Whether a restart the daemon began replaces its agent.
    pub restarting: bool,
    /// Whether an agent Shoal did not launch reports its turn there.
    pub untracked: bool,
}

/// What the agents' records hold of the turn of a space's agent, which its
/// state reads.
#[derive(Debug, Clone, Default)]
pub struct AgentTurn {
    /// The turn state its agent last reported, while it can still be in it.
    pub turn: Option<AgentState>,
    /// Whether a restart the daemon began replaces its agent.
    pub restarting: bool,
    /// Whether an agent Shoal did not launch reports its turn there.
    pub untracked: bool,
    /// Why Shoal stopped its agent and what wakes it, while Shoal restores
    /// that agent on its own.
    pub asleep: Option<Asleep>,
}

/// The agent a request comes from, and the space it runs in.
pub struct CallerAgent {
    pub execution: ExecutionId,
    pub name: Agent,
    pub space_id: SpaceId,
}

/// Why claiming a space that a move through the hub brings failed.
#[derive(Debug)]
pub enum ClaimFailure {
    Refused(anyhow::Error),
    /// The call never reached the hub, which took no claim and decided
    /// nothing.
    Unreachable(anyhow::Error),
    /// The hub may have taken the claim, as when its answer never came.
    Unknown(anyhow::Error),
}

/// What a removal asks of the spaces directly below its space that other
/// machines run. Each machine removes its own as it removes a child.
pub struct BelowElsewhere<'a> {
    /// Leave the spaces the user holds, as a workspace process's removal
    /// does.
    pub refuse_holds: bool,
    /// When the caller confirmed the spaces it saw, the only ones the
    /// removal takes.
    pub confirmed: Option<&'a [SpaceId]>,
    pub cause: EventCause,
}

/// Where the workspaces stacked on a base go once its work merged.
pub struct Restack<'a> {
    pub base: &'a Workspace,
    /// Stacked branches rebase past this commit.
    pub head: &'a CommitId,
    /// Stacked PRs that still target one of these are retargeted.
    pub merged_heads: &'a [BranchName],
    /// Stacked branches rebase onto it and their PRs target it.
    pub target: &'a BranchName,
    pub onto: Onto,
    /// None for the default branch.
    pub new_base: Option<SpaceId>,
    pub cause: EventCause,
    pub account: &'a Account,
}

/// Where a stacked branch finds the branch its base merged into.
#[derive(Clone, Copy)]
pub enum Onto {
    /// Fetched first.
    Remote,
    Local,
    /// The stacked branch has the base's work already and needs no rebase.
    Held,
}

/// A merge that `shoal merge` pushed to the default branch's upstream.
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

/// The login a space stood for among an issue's assignees until it dropped
/// the issue's link.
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

/// The rest of the daemon, which each operation that reaches beyond the
/// spaces takes, as one interface per capability.
pub trait Daemon: Send + Sync {
    fn spaces(&self) -> &Spaces;

    fn coordination(&self) -> &Coordination;

    /// The rest of the daemon as coordination's operations take it.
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

    /// The spaces for which `caller` answers yes to `question`, as
    /// listings show them: as the daemon's view holds them, or as the
    /// store records them for a daemon without one.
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
