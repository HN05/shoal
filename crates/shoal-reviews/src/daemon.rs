//! What reviews need of the rest of the daemon, one interface per
//! capability of the subsystem that provides it.
use shoal_daemon_base::callers::Caller;
use shoal_protocol::hub::Member;
use shoal_protocol::protocol::{Body, Operation};
use shoal_store::{Read, Write};

use anyhow::Result;
use futures_util::future::BoxFuture;
use rusqlite::Connection;
use shoal_daemon_base::notifications::About;
use shoal_forge::transport::account::Account;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_interface_derive::interface;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::code::CodeAt;
use shoal_protocol::item_numbers::ItemNumber;
use shoal_protocol::repository::Selector;
use shoal_protocol::reviews::{ReviewId, Severity};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_protocol::threads::{Thread, ThreadSpace};
use shoal_refs::CommitId;

use shoal_protocol::forge::items::reference::ItemInput;
use shoal_protocol::protocol::ItemContext;

use crate::{
    config::Effective,
    forge::PullRequest,
    forge::{ForgeRepo, items::reference::ItemRef, items::review::NewReview},
    model::{Repository, Space, Workspace},
};

/// The rest of the daemon, which each operation of reviews that reaches
/// beyond them takes, as one interface per capability.
pub trait Daemon: Send + Sync {
    fn spaces(&self) -> &dyn Spaces;
    fn reviewer_spaces(&self) -> &dyn ReviewerSpaces;
    fn pulls(&self) -> &dyn Pulls;
    fn scope(&self) -> &dyn Scope;
    fn worktrees(&self) -> &dyn Worktrees;
    fn repositories(&self) -> &dyn Repositories;
    fn settings(&self) -> &dyn Settings;
    fn threads(&self) -> &dyn Threads;
    fn messages(&self) -> &dyn Messages;
    fn alerts(&self) -> &dyn Alerts;
    fn forge(&self) -> &dyn Forge;
    fn machines(&self) -> &dyn Machines;
    fn notices(&self) -> &dyn Notices;
}

/// The spaces reviews are of.
#[interface]
pub trait Spaces: Send + Sync {
    /// The workspace `selector` names, refusing a chat.
    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>>;

    /// The workspace `id`, as it is now.
    fn workspace_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Workspace>>;

    /// The space `id`, a workspace or a chat.
    fn space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>>;

    /// The space `selector` names, a workspace or a chat.
    fn selected_space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>>;

    /// The workspace of `repository` whose reviews are `pull`'s: the one
    /// that owns its head branch, or for a fork's, the one at a commit made
    /// for or linked to it; none without one.
    fn pull_owner<'a>(
        &'a self,
        repository: &'a RepositoryId,
        pull: &'a PullRequest,
    ) -> BoxFuture<'a, Result<Option<Workspace>>>;
}

/// The workspaces reviewers run in, each at the commit it reviews, without
/// a branch or setup.
#[interface]
pub trait ReviewerSpaces: Send + Sync {
    /// Create the workspace of a new reviewer as `new` says.
    fn create_reviewer<'a>(&'a self, new: &'a NewReviewer) -> BoxFuture<'a, Result<Workspace>>;

    /// Move the workspace of the reviewer in the space `space` to `commit`,
    /// which its repository has.
    fn move_reviewer<'a>(
        &'a self,
        space: &'a SpaceId,
        commit: &'a CommitId,
    ) -> BoxFuture<'a, Result<()>>;

    /// Fetch the head and the base branch of `pull` into `repository`; the
    /// head's commit and the base's.
    fn fetch_pull<'a>(
        &'a self,
        repository: &'a RepositoryId,
        pull: &'a PullRequest,
    ) -> BoxFuture<'a, Result<(CommitId, CommitId)>>;
}

/// A new reviewer's workspace: in `repository`, below the space `parent`,
/// none for a top-level one, at `commit`, named `name`.
pub struct NewReviewer {
    pub repository: RepositoryId,
    pub parent: Option<SpaceId>,
    pub commit: CommitId,
    pub name: SpaceName,
}

/// The PRs reviews read.
#[interface]
pub trait Pulls: Send + Sync {
    /// The PR `item` names in the repository of `context`, as `caller`
    /// reads it, with that repository.
    fn read_pull<'a>(
        &'a self,
        caller: &'a Caller,
        context: &'a ItemContext,
        item: &'a ItemInput,
    ) -> BoxFuture<'a, Result<(RepositoryId, PullRequest)>>;
}

/// The worktrees of the workspaces reviews are of.
#[interface]
pub trait Worktrees: Send + Sync {
    /// The committed HEAD of `workspace`, refused when its worktree is not
    /// on the branch, or at the commit, it records.
    fn head<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<CommitId>>;

    /// The commit `shoal diff` compares the workspace `id` with.
    fn diff_base<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<CommitId>>;
}

/// The registered repositories reviews run in.
#[interface]
pub trait Repositories: Send + Sync {
    /// The registered repository `selector` names.
    fn select_repository(&self, selector: Selector) -> BoxFuture<'_, Result<Repository>>;
}

/// The settings reviews run under.
#[interface]
pub trait Settings: Send + Sync {
    /// The settings of `workspace` after every layer.
    fn settings<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<Effective>>;

    /// The settings of the repository `id` itself, which no branch's own
    /// config file changes.
    fn repository_settings<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Effective>>;
}

/// The threads of a review's findings, which the daemon follows once their
/// records commit.
#[interface]
pub trait Threads: Send + Sync {
    /// Wake what waits for threads after a review of `workspace` opened,
    /// reopened, delivered or dropped its threads, and keep the versions of
    /// the code they point at.
    fn review_threads_changed<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, ()>;
}

/// The messages queued for agents.
#[interface]
pub trait Messages: Send + Sync {
    /// Queue `message`, an alert of `kind`, for the agents of the space
    /// `id`.
    fn message<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The alerts coordination routes to a space's agents, wherever it runs,
/// and to its coordinator.
#[interface]
pub trait Alerts: Send + Sync {
    /// Tell the coordinator of the space `id`, named `name`, about one of
    /// its reviews, in an alert of `kind`.
    fn tell_coordinator<'a>(
        &'a self,
        name: &'a SpaceName,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, ()>;
}

/// The forge a PR's review is read from and posted on.
#[interface]
pub trait Forge: Send + Sync {
    /// The forge of `workspace`'s repository and the account its agents
    /// act as there.
    fn forge_account<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<(ForgeRepo, Account)>>;

    /// Post `review` on the PR `pull` as `workspace`'s agents, recording
    /// the change as the space's own.
    fn post<'a>(
        &'a self,
        workspace: &'a Workspace,
        pull: &'a ItemRef,
        review: NewReview,
    ) -> BoxFuture<'a, Result<()>>;
}

/// The other machines of the hub, which keep the reviews of the spaces
/// they run.
#[interface]
pub trait Machines: Send + Sync {
    /// The other machines that run a space `caller` sees; none outside a
    /// hub.
    fn machines_seen<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vec<Member>>>;

    /// What `machine` answers `operation`, sent for `caller`.
    fn ask_machine<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>>;
}

/// The scope of callers.
#[interface]
pub trait Scope: Send + Sync {
    /// Whether `caller` controls the space `id`.
    fn controls<'a>(&'a self, caller: &'a Caller, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;
}

/// The notifications the user receives.
#[interface]
pub trait Notices: Send + Sync {
    /// Tell the user `message`, of `kind`, about what `about` names.
    fn notify(&self, about: About, kind: AlertKind, message: String) -> BoxFuture<'_, ()>;
}

/// A finding's `review` thread to open: the review whose finding it is, the
/// reviewer's space, which opens it, the reviewed workspace, which numbers
/// and holds it, or the reviewer's own for one the user holds, how much it
/// matters, its title, which names the thread, its body, the opening post,
/// and the code that post points at in the reviewed commit.
pub struct FindingThread<'a> {
    pub review: ReviewId,
    pub reviewer: &'a SpaceId,
    pub workspace: &'a SpaceId,
    pub severity: Severity,
    pub title: &'a str,
    pub body: &'a str,
    pub code: &'a [FindingCode],
}

/// Where a finding is in the reviewed commit `commit`: its file, lines and
/// the blob of the file there, and the snippet of its lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindingCode {
    pub commit: CommitId,
    pub at: CodeAt,
    pub snippet: Option<String>,
}

/// The records of other subsystems reviews read and write in the connection
/// or transaction that reads or records the reviews, so a review, its
/// workspace and its threads change as one, one interface per subsystem.
/// Their methods run on the store's thread, so they are not futures.
pub trait Records: Send + Sync {
    fn spaces(&self) -> &dyn SpaceRecords;
    fn threads(&self) -> &dyn ThreadRecords;
}

/// The records of the spaces reviews are of.
#[interface]
pub trait SpaceRecords: Send + Sync {
    /// The name of the space `id`, while it exists.
    fn space_name(&self, db: &Connection, id: &SpaceId) -> Result<Option<SpaceName>>;

    /// The space `id` as threads name it, by its number and name while it
    /// exists.
    fn thread_space(&self, db: &Connection, id: &SpaceId) -> Result<ThreadSpace>;

    /// The workspaces of `repository`, or every workspace without one.
    fn workspaces(
        &self,
        db: &Connection,
        repository: Option<&RepositoryId>,
    ) -> Result<Vec<SpaceId>>;
}

/// The records of the threads of reviews' findings.
#[interface]
pub trait ThreadRecords: Send + Sync {
    /// Open the `review` thread of `finding` from its reviewer, with its
    /// body as the opening post, holding its posts until its review is
    /// submitted; the thread's record ID. It tells no one: the review's own
    /// alert names its threads.
    fn open_finding(&self, tx: &Write<'_>, finding: &FindingThread<'_>) -> Result<i64>;

    /// The record ID of the thread `number` when it is a reviewer's finding
    /// of `workspace` resolved `fixed`, which a later review may reopen.
    fn fixed_finding(
        &self,
        read: &Read<'_>,
        workspace: &SpaceId,
        number: ItemNumber,
    ) -> Result<Option<i64>>;

    /// Reopen the thread `thread` with a post from the reviewer in the
    /// second of `spaces` saying `why`, while [`Self::fixed_finding`] still
    /// names it for the first, the reviewed workspace; whether it did. Like
    /// opening, it tells no one.
    fn reopen_finding(
        &self,
        tx: &Write<'_>,
        spaces: (&SpaceId, &SpaceId),
        thread: i64,
        why: &str,
    ) -> Result<bool>;

    /// Delete the threads of review `review`, which its writer cancelled
    /// while it was pending.
    fn drop_review_threads(&self, tx: &Write<'_>, review: ReviewId) -> Result<()>;

    /// Let the threads of review `review`, which its writer submitted, post
    /// as any thread does; it tells no one, since the review's own alert
    /// names its threads.
    fn release_review_threads(&self, tx: &Write<'_>, review: ReviewId) -> Result<()>;

    /// The threads review `review` opened, in the order it opened them.
    fn review_threads(&self, read: &Read<'_>, review: ReviewId) -> Result<Vec<Thread>>;

    /// The threads whose records are `ids`, in that order.
    fn threads(&self, read: &Read<'_>, ids: &[i64]) -> Result<Vec<Thread>>;
}
