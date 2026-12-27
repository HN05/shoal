use shoal_daemon_base::callers::Caller;
use shoal_protocol::hub::Member;
use shoal_protocol::protocol::{Body, Operation};
use shoal_store::{Read, State, Write};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::notifications::About;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_interface_derive::interface;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::code::CodeAt;
use shoal_protocol::item_numbers::ItemNumber;
use shoal_protocol::reach::Question;
use shoal_protocol::repository::Selector;
use shoal_protocol::reviews::{ReviewId, Severity};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_protocol::threads::{Thread, ThreadSpace};
use shoal_protocol::time::UnixTime;
use shoal_refs::CommitId;

use shoal_protocol::forge::items::reference::ItemInput;
use shoal_protocol::protocol::ItemContext;

use crate::{
    config::Effective,
    forge::PullRequest,
    forge::{
        activity::view::Review as ForgeReview,
        items::{action::ThreadChange, reference::ItemRef, review::NewReview},
    },
    model::{Repository, Space, Workspace},
};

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
    fn agents(&self) -> &dyn Agents;
    fn alerts(&self) -> &dyn Alerts;
    fn forge(&self) -> &dyn Forge;
    fn machines(&self) -> &dyn Machines;
    fn notices(&self) -> &dyn Notices;
}

#[interface]
pub trait Spaces: Send + Sync {
    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>>;

    fn workspace_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Workspace>>;

    fn space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>>;

    fn selected_space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>>;

    /// The workspace that owns the PR's head branch, or for a fork's, the one
    /// at a commit made for or linked to it.
    fn pull_owner<'a>(
        &'a self,
        repository: &'a RepositoryId,
        pull: &'a PullRequest,
    ) -> BoxFuture<'a, Result<Option<Workspace>>>;
}

#[interface]
pub trait ReviewerSpaces: Send + Sync {
    fn create_reviewer<'a>(&'a self, new: &'a NewReviewer) -> BoxFuture<'a, Result<Workspace>>;

    fn move_reviewer<'a>(
        &'a self,
        space: &'a SpaceId,
        commit: &'a CommitId,
    ) -> BoxFuture<'a, Result<ReviewerMove>>;

    /// Whether the worktree of the reviewer's workspace `space` is being
    /// created now.
    fn creating<'a>(&'a self, space: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;

    /// Returns the head's commit and the base's.
    fn fetch_pull<'a>(
        &'a self,
        repository: &'a RepositoryId,
        pull: &'a PullRequest,
    ) -> BoxFuture<'a, Result<(CommitId, CommitId)>>;
}

/// How a move of a reviewer's workspace to a new commit went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewerMove {
    Moved,
    /// Its worktree is being created, which holds the move off until it ends.
    Creating,
}

pub struct NewReviewer {
    pub repository: RepositoryId,
    pub parent: SpaceId,
    pub commit: CommitId,
    pub name: SpaceName,
}

#[interface]
pub trait Pulls: Send + Sync {
    fn read_pull<'a>(
        &'a self,
        caller: &'a Caller,
        context: &'a ItemContext,
        item: &'a ItemInput,
    ) -> BoxFuture<'a, Result<(RepositoryId, PullRequest)>>;
}

#[interface]
pub trait Worktrees: Send + Sync {
    /// Refused when the worktree is not on the branch, or at the commit, the
    /// workspace records.
    fn head<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<CommitId>>;

    fn diff_base<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<CommitId>>;
}

#[interface]
pub trait Repositories: Send + Sync {
    fn select_repository(&self, selector: Selector) -> BoxFuture<'_, Result<Repository>>;
}

#[interface]
pub trait Settings: Send + Sync {
    fn settings<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<Effective>>;

    /// No branch's own config file changes these settings.
    fn repository_settings<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Effective>>;
}

#[interface]
pub trait Threads: Send + Sync {
    fn review_threads_changed<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, ()>;

    /// Post `text` in the finding `thread` for the user, delivered as the
    /// user's post is; the thread after it.
    fn post_for_user<'a>(
        &'a self,
        thread: &'a Thread,
        text: String,
    ) -> BoxFuture<'a, Result<Thread>>;

    /// Settle the open finding `thread` as dismissed by `by`, who resolved
    /// it on the forge.
    fn dismiss<'a>(&'a self, thread: &'a Thread, by: String) -> BoxFuture<'a, Result<()>>;

    /// Reopen the settled finding `thread` for the user.
    fn reopen<'a>(&'a self, thread: &'a Thread) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Messages: Send + Sync {
    fn message<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Agents: Send + Sync {
    /// The agent of the space `id` if it has been idle since `before` or
    /// earlier with nothing left to wait for.
    fn stalled<'a>(
        &'a self,
        id: &'a SpaceId,
        before: UnixTime,
    ) -> BoxFuture<'a, Result<Option<Stalled>>>;
}

/// An idle agent that nothing is about to wake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stalled {
    /// The turn it is idle after.
    pub turn: i64,
    /// Whether Shoal stopped it, for a resume to bring back.
    pub asleep: bool,
}

#[interface]
pub trait Alerts: Send + Sync {
    fn tell_coordinator<'a>(
        &'a self,
        name: &'a SpaceName,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, ()>;
}

#[interface]
pub trait Forge: Send + Sync {
    fn review_threads<'a>(
        &'a self,
        space: &'a Space,
        pull: &'a ItemRef,
    ) -> BoxFuture<'a, Result<ForgeThreads>>;

    fn post<'a>(
        &'a self,
        space: &'a SpaceId,
        pull: &'a ItemRef,
        review: NewReview,
    ) -> BoxFuture<'a, Result<()>>;

    /// Reply in, or resolve or reopen, the review thread of the PR `pull`
    /// that `change` names, as the agents of the space `space`, recording
    /// the change as the space's own.
    fn change_thread<'a>(
        &'a self,
        space: &'a SpaceId,
        pull: &'a ItemRef,
        change: ThreadChange,
    ) -> BoxFuture<'a, Result<()>>;
}

/// What the forge holds of a PR's review threads, as the agent account
/// reads them.
#[derive(Debug, Clone, Default)]
pub struct ForgeThreads {
    pub reviews: Vec<ForgeReview>,
    /// The login Shoal posts as, whose comments are its own.
    pub agent: String,
    /// The user's own login there, where the user has one.
    pub user: Option<String>,
    /// Whether the forge resolves threads through its API.
    pub resolves: bool,
}

#[interface]
pub trait Machines: Send + Sync {
    fn machines_seen<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vec<Member>>>;

    fn ask_machine<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>>;
}

#[interface]
pub trait Scope: Send + Sync {
    fn reaches<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
        question: Question,
    ) -> BoxFuture<'a, Result<bool>>;
}

#[interface]
pub trait Notices: Send + Sync {
    fn notify(&self, about: About, kind: AlertKind, message: String) -> BoxFuture<'_, ()>;
}

pub struct FindingThread<'a> {
    pub review: ReviewId,
    pub reviewer: &'a SpaceId,
    /// The reviewed workspace, or the reviewer's own for a finding the user
    /// holds.
    pub workspace: &'a SpaceId,
    pub severity: Severity,
    pub title: &'a str,
    pub body: &'a str,
    pub code: &'a [FindingCode],
}

pub struct ForgeCommentThread<'a> {
    pub review: ReviewId,
    pub workspace: &'a SpaceId,
    pub author: &'a str,
    pub body: &'a str,
    /// The opening post, normalized as the forge thread's replies are.
    pub post: &'a str,
    pub code: &'a [FindingCode],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindingCode {
    pub commit: CommitId,
    pub at: CodeAt,
    pub snippet: Option<String>,
}

/// The methods run in the reviews' own transaction, so a review, its
/// workspace and its threads change as one. They run on the store's thread,
/// so they are not futures.
pub trait Records: Send + Sync {
    fn spaces(&self) -> &dyn SpaceRecords;
    fn threads(&self) -> &dyn ThreadRecords;
}

#[interface]
pub trait SpaceRecords: Send + Sync {
    fn thread_space(&self, db: &Read<'_>, id: &SpaceId) -> Result<ThreadSpace>;

    fn workspaces(&self, state: &State, repository: Option<&RepositoryId>) -> Vec<SpaceId>;

    /// The agent the space `id` runs, or last ran, else the one queued to
    /// start there.
    fn agent(&self, state: &State, id: &SpaceId) -> Option<crate::agent::Agent>;
}

#[interface]
pub trait ThreadRecords: Send + Sync {
    /// The thread holds its posts until its review is submitted, and tells
    /// no one: the review's own alert names its threads.
    fn open_finding(&self, tx: &Write<'_>, finding: &FindingThread<'_>) -> Result<i64>;

    fn open_forge_comment(&self, tx: &Write<'_>, comment: &ForgeCommentThread<'_>) -> Result<i64>;

    fn fixed_finding(
        &self,
        read: &Read<'_>,
        workspace: &SpaceId,
        number: ItemNumber,
    ) -> Result<Option<i64>>;

    /// `spaces` holds the reviewed workspace, then the reviewer's space.
    /// Reopens only while [`Self::fixed_finding`] still names the thread,
    /// and tells no one.
    fn reopen_finding(
        &self,
        tx: &Write<'_>,
        spaces: (&SpaceId, &SpaceId),
        thread: i64,
        why: &str,
    ) -> Result<bool>;

    fn drop_review_threads(&self, tx: &Write<'_>, review: ReviewId) -> Result<()>;

    /// Tells no one, since the review's own alert names its threads.
    fn release_review_threads(&self, tx: &Write<'_>, review: ReviewId) -> Result<()>;

    fn review_threads(&self, read: &Read<'_>, review: ReviewId) -> Result<Vec<Thread>>;

    fn threads(&self, read: &Read<'_>, ids: &[i64]) -> Result<Vec<Thread>>;
}
