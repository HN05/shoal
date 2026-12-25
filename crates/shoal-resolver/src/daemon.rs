use std::path::Path;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::callers::Caller;
use shoal_forge_types::PullRequest;
use shoal_forge_types::activity::status::PrStatus;
use shoal_forge_types::ci::run_action::Run;
use shoal_forge_types::ci::run_view::RunJob;
use shoal_forge_types::items::item::Item;
use shoal_forge_types::items::{
    link::{ItemKind as ForgeKind, LinkKind},
    list::StateFilter,
    reference::ItemRef,
};
use shoal_ids::member_ids::{MemberId, MemberNumber};
use shoal_ids::repository_ids::{RepositoryId, RepositoryNumber};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_interface_derive::interface;
use shoal_protocol::alerts::Alert;
use shoal_protocol::approvals::ApprovalRequest;
use shoal_protocol::item_numbers::{ItemKind, ItemNumber};
use shoal_protocol::list_status::ListStatus;
use shoal_protocol::model::{Relation, SpaceTask};
use shoal_protocol::progress::RecordedBlocker;
use shoal_protocol::reviews::Review;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::space_state::SpaceState;
use shoal_protocol::status_lines::QueuePlace;
use shoal_protocol::threads::Thread;
use shoal_selectors::Selector;

pub trait Daemon: Send + Sync {
    fn spaces(&self) -> &dyn Spaces;
    fn reach(&self) -> &dyn Reach;
    fn machines(&self) -> &dyn Machines;
    fn repositories(&self) -> &dyn Repositories;
    fn numbered_items(&self) -> &dyn NumberedItems;
    fn alerts(&self) -> &dyn Alerts;
    fn reviews(&self) -> &dyn Reviews;
    fn forge(&self) -> &dyn Forge;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundSpace {
    pub id: SpaceId,
    pub number: SpaceNumber,
    pub name: SpaceName,
    pub repository: Option<RepositoryId>,
}

/// A task's space, here or on another machine, which no set, relation
/// or other selector takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskFacts {
    pub id: SpaceId,
    pub name: SpaceName,
    pub task: SpaceTask,
    pub status: ListStatus,
}

#[derive(Debug, Clone)]
pub struct SpaceFacts {
    pub labels: shoal_protocol::labels::Labels,
    pub id: SpaceId,
    pub number: SpaceNumber,
    pub name: SpaceName,
    pub parent: SpaceId,
    pub machine: Option<MemberId>,
    pub repository: Option<RepositoryNumber>,
    pub branch: Option<String>,
    pub state: Option<SpaceState>,
    pub status: ListStatus,
    pub links: Vec<(Relation, ItemRef)>,
    /// Whether it is a chat, which has no worktree.
    pub chat: bool,
    pub mode: Option<shoal_protocol::config::modes::ModeName>,
    pub priority: shoal_protocol::priority::Priority,
    /// The profile its agent runs, or ran last.
    pub agent: Option<shoal_protocol::agent::Agent>,
    /// What its progress records as blocking it or one of its steps.
    pub blockers: Vec<RecordedBlocker>,
    /// None for this machine's spaces, whose threads and approval requests
    /// it reads itself.
    pub reported: Option<Reported>,
}

#[derive(Debug, Clone)]
pub struct Reached<T> {
    pub members: Vec<T>,
    pub unreachable: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Listed<T> {
    pub members: Vec<T>,
    pub complete: bool,
}

#[derive(Debug, Clone)]
pub struct Reported {
    pub threads: Vec<Thread>,
    pub approvals: Vec<ApprovalRequest>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundMachine {
    pub id: MemberId,
    pub name: String,
    pub online: bool,
    pub place: Place,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// A machine of the network, with the figures it last reported.
    Network {
        number: MemberNumber,
        reported: Measured,
    },
    /// This machine, which joined no network, so no number names it, and
    /// which reports its figures to none, so it measures them when they are
    /// read.
    Alone,
}

impl FoundMachine {
    pub fn number(&self) -> Option<MemberNumber> {
        match self.place {
            Place::Network { number, .. } => Some(number),
            Place::Alone => None,
        }
    }

    pub fn selector(&self) -> Selector {
        self.number()
            .map_or(Selector::ThisMachine, Selector::Machine)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Measured {
    /// The bytes of memory new work may use, where it reads them.
    pub memory_free: Option<u64>,
    pub paused: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredRepository {
    pub repository: FoundRepository,
    pub origin: Option<String>,
    pub machines: Vec<MemberId>,
    pub here: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundRepository {
    pub id: RepositoryId,
    pub number: RepositoryNumber,
    pub name: String,
}

#[interface]
pub trait Spaces: Send + Sync {
    fn readable<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Reached<SpaceFacts>>>;

    fn numbered(&self, number: SpaceNumber) -> BoxFuture<'_, Result<Option<FoundSpace>>>;

    fn space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<FoundSpace>>>;

    fn facts<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<SpaceFacts>>>;

    /// None where `number` names no task's space.
    fn task(&self, number: SpaceNumber) -> BoxFuture<'_, Result<Option<TaskFacts>>>;

    fn at_directory<'a>(&'a self, directory: &'a Path)
    -> BoxFuture<'a, Result<Option<FoundSpace>>>;
}

#[interface]
pub trait Reach: Send + Sync {
    /// Refuses a space its command may ask to read, where its
    /// `read_any_space` proposes, as one to ask about.
    fn ensure_reads<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
        message: String,
    ) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Machines: Send + Sync {
    fn numbered(&self, number: MemberNumber) -> BoxFuture<'_, Result<Option<FoundMachine>>>;

    fn machines(&self) -> BoxFuture<'_, Result<Vec<FoundMachine>>>;

    /// This machine's ID among the machines that selectors number.
    fn here(&self) -> BoxFuture<'_, Result<MemberId>>;

    /// What this machine measures now.
    fn measure(&self) -> BoxFuture<'_, Result<Measured>>;
}

#[interface]
pub trait Repositories: Send + Sync {
    fn registered(&self) -> BoxFuture<'_, Result<Reached<RegisteredRepository>>>;

    fn numbered(&self, number: RepositoryNumber) -> BoxFuture<'_, Result<Option<FoundRepository>>>;

    fn at_directory<'a>(
        &'a self,
        directory: &'a Path,
    ) -> BoxFuture<'a, Result<Option<FoundRepository>>>;

    fn repository<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Option<FoundRepository>>>;

    fn item_at<'a>(
        &'a self,
        origin: &'a str,
        kind: LinkKind,
        number: u64,
    ) -> BoxFuture<'a, Result<ItemRef>>;

    fn item<'a>(
        &'a self,
        id: &'a RepositoryId,
        kind: LinkKind,
        number: u64,
    ) -> BoxFuture<'a, Result<ItemRef>>;
}

#[interface]
pub trait NumberedItems: Send + Sync {
    fn readable_kind<'a>(
        &'a self,
        caller: &'a Caller,
        number: ItemNumber,
    ) -> BoxFuture<'a, Result<Option<ItemKind>>>;

    fn threads<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Listed<Thread>>>;

    /// The thread `number`, which `caller` reads.
    fn thread<'a>(
        &'a self,
        caller: &'a Caller,
        number: ItemNumber,
    ) -> BoxFuture<'a, Result<Thread>>;

    fn approvals<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<ApprovalRequest>>>;

    /// The approval request `number`, which outlives the space that made
    /// it.
    fn approval(&self, number: ItemNumber) -> BoxFuture<'_, Result<ApprovalRequest>>;
}

#[interface]
pub trait Alerts: Send + Sync {
    fn holds<'a>(&'a self, caller: &'a Caller, number: u64) -> BoxFuture<'a, Result<bool>>;

    fn held<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vec<Alert>>>;
}

#[interface]
pub trait Reviews: Send + Sync {
    /// The review numbered `number` among the workspace `space`'s, with
    /// only the comments `caller` reads.
    fn numbered<'a>(
        &'a self,
        caller: &'a Caller,
        space: &'a SpaceId,
        number: u32,
    ) -> BoxFuture<'a, Result<Numbered>>;
}

/// A workspace's review by its number, as this machine finds it.
#[derive(Debug, Clone, PartialEq)]
pub enum Numbered {
    Here(Box<Review>),
    Absent,
    /// Another machine keeps the workspace and its reviews.
    Elsewhere,
}

#[interface]
pub trait Forge: Send + Sync {
    fn items<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        kind: ForgeKind,
        state: StateFilter,
    ) -> BoxFuture<'a, Result<Listed<Item>>>;

    fn item<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        kind: ForgeKind,
        number: u64,
    ) -> BoxFuture<'a, Result<Item>>;

    fn pull<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        number: u64,
    ) -> BoxFuture<'a, Result<PullRequest>>;

    fn runs<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        pull: Option<u64>,
    ) -> BoxFuture<'a, Result<Listed<Run>>>;

    fn run<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        number: u64,
    ) -> BoxFuture<'a, Result<Run>>;

    fn run_jobs<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        number: u64,
    ) -> BoxFuture<'a, Result<Vec<RunJob>>>;

    /// The sub-issues of the issue `number`, as its forge records them.
    fn sub_issues<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        number: u64,
    ) -> BoxFuture<'a, Result<Vec<ItemRef>>>;

    /// The issues whose sub-issue the issue `number` is.
    fn parent_issues<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        number: u64,
    ) -> BoxFuture<'a, Result<Vec<ItemRef>>>;

    /// The state, checks and review of the PR `number`.
    fn pr_status<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        number: u64,
    ) -> BoxFuture<'a, Result<PrStatus>>;

    /// The PRs the repository's merge queue holds, in queue order; none
    /// where its queue is off.
    fn queued_prs<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Vec<u64>>>;

    /// Where the repository's merge queue holds the PR `item`, if it does.
    fn pr_queue_place<'a>(
        &'a self,
        id: &'a RepositoryId,
        item: &'a Item,
    ) -> BoxFuture<'a, Result<Option<QueuePlace>>>;
}
