//! What resolving needs of the rest of the daemon, one interface per
//! capability of the subsystem that provides it.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::callers::Caller;
use shoal_forge_types::PullRequest;
use shoal_forge_types::ci::run_action::Run;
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
use shoal_protocol::model::Relation;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::space_state::SpaceState;
use shoal_protocol::threads::Thread;

/// The rest of the daemon, as one interface per capability.
pub trait Daemon: Send + Sync {
    fn spaces(&self) -> &dyn Spaces;
    fn reach(&self) -> &dyn Reach;
    fn machines(&self) -> &dyn Machines;
    fn repositories(&self) -> &dyn Repositories;
    fn numbered_items(&self) -> &dyn NumberedItems;
    fn alerts(&self) -> &dyn Alerts;
    fn forge(&self) -> &dyn Forge;
}

/// A space a selector or a context names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundSpace {
    pub id: SpaceId,
    pub number: SpaceNumber,
    pub name: SpaceName,
    /// Its repository; none for a chat without one.
    pub repository: Option<RepositoryId>,
}

/// A space the caller reads, wherever it runs, with what a set reads of
/// it.
#[derive(Debug, Clone)]
pub struct SpaceFacts {
    pub id: SpaceId,
    pub number: SpaceNumber,
    pub name: SpaceName,
    pub parent: Option<SpaceId>,
    /// The machine it runs on; none on a machine in no hub.
    pub machine: Option<MemberId>,
    pub repository: Option<RepositoryNumber>,
    /// Its branch, while it is a workspace on one.
    pub branch: Option<String>,
    /// Its state, where its machine reported one, and its status.
    pub state: Option<SpaceState>,
    pub status: ListStatus,
    /// The issues, PRs and CI runs it links, each with its relation.
    pub links: Vec<(Relation, ItemRef)>,
    /// What its machine reported to the hub of its threads and approval
    /// requests, for a space of another machine; none for this machine's,
    /// which it reads itself.
    pub reported: Option<Reported>,
}

/// What a list holds of this machine and the other machines of the hub,
/// with why it holds only this machine's where the hub could not be asked.
#[derive(Debug, Clone)]
pub struct Reached<T> {
    pub members: Vec<T>,
    pub unreachable: Option<String>,
}

/// What a provider listed: every member, or only its newest where the
/// listing reached its cap.
#[derive(Debug, Clone)]
pub struct Listed<T> {
    pub members: Vec<T>,
    pub complete: bool,
}

/// The open threads and pending approval requests another machine
/// reported of a space.
#[derive(Debug, Clone)]
pub struct Reported {
    pub threads: Vec<Thread>,
    pub approvals: Vec<ApprovalRequest>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundMachine {
    pub id: MemberId,
    pub number: MemberNumber,
    pub name: String,
    pub online: bool,
}

/// A repository registered on a machine of the hub, or on this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredRepository {
    pub repository: FoundRepository,
    /// The URL it is cloned from, which its forge's items name.
    pub origin: Option<String>,
    /// The machines it is registered on; none named on a machine in no hub.
    pub machines: Vec<MemberId>,
    /// Whether this machine registers it, so its forge is read here.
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
    /// Every space `caller` reads, on this machine and the others of the
    /// hub.
    fn readable<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Reached<SpaceFacts>>>;

    /// The space numbered `number`, on this machine or another of the hub.
    fn numbered(&self, number: SpaceNumber) -> BoxFuture<'_, Result<Option<FoundSpace>>>;

    /// The space `id`, on this machine or another of the hub.
    fn space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<FoundSpace>>>;
}

#[interface]
pub trait Reach: Send + Sync {
    /// Whether `caller` reads the space `id`.
    fn reads<'a>(&'a self, caller: &'a Caller, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>>;
}

#[interface]
pub trait Machines: Send + Sync {
    /// The machine of the hub numbered `number`.
    fn numbered(&self, number: MemberNumber) -> BoxFuture<'_, Result<Option<FoundMachine>>>;

    /// Every machine of the hub; none on a machine in no hub.
    fn machines(&self) -> BoxFuture<'_, Result<Vec<FoundMachine>>>;

    /// This machine's ID at the hub; none on a machine in no hub.
    fn here(&self) -> BoxFuture<'_, Result<Option<MemberId>>>;
}

#[interface]
pub trait Repositories: Send + Sync {
    /// Every repository registered on this machine or another of the hub.
    fn registered(&self) -> BoxFuture<'_, Result<Reached<RegisteredRepository>>>;

    /// The registered repository numbered `number`.
    fn numbered(&self, number: RepositoryNumber) -> BoxFuture<'_, Result<Option<FoundRepository>>>;

    /// The registered repository `id`.
    fn repository<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Option<FoundRepository>>>;

    /// The `kind` item numbered `number` on the forge of the repository
    /// cloned from `origin`, which only another machine registers.
    fn item_at<'a>(
        &'a self,
        origin: &'a str,
        kind: LinkKind,
        number: u64,
    ) -> BoxFuture<'a, Result<ItemRef>>;

    /// The `kind` item numbered `number` on the forge of the repository
    /// `id`.
    fn item<'a>(
        &'a self,
        id: &'a RepositoryId,
        kind: LinkKind,
        number: u64,
    ) -> BoxFuture<'a, Result<ItemRef>>;
}

#[interface]
pub trait NumberedItems: Send + Sync {
    /// Whether `number` is a thread or an approval request that `caller`
    /// reads; none when it is neither, or one it does not read.
    fn readable_kind<'a>(
        &'a self,
        caller: &'a Caller,
        number: ItemNumber,
    ) -> BoxFuture<'a, Result<Option<ItemKind>>>;

    /// The threads the space `id` numbers that `caller` reads, open and
    /// resolved.
    fn threads<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Listed<Thread>>>;

    /// The approval requests the space `id` numbers.
    fn approvals<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<ApprovalRequest>>>;
}

#[interface]
pub trait Alerts: Send + Sync {
    /// Whether `caller` sent or received the alert numbered `number`.
    fn holds<'a>(&'a self, caller: &'a Caller, number: u64) -> BoxFuture<'a, Result<bool>>;

    /// The alerts `caller` sent or received.
    fn held<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vec<Alert>>>;
}

/// What the forge of a repository this machine registers reports, read as
/// the caller.
#[interface]
pub trait Forge: Send + Sync {
    /// The issues or PRs of the repository `id` in `state`, newest first.
    fn items<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        kind: ForgeKind,
        state: StateFilter,
    ) -> BoxFuture<'a, Result<Listed<Item>>>;

    /// The issue or PR of `kind` numbered `number` in the repository `id`,
    /// as the forge reports it now.
    fn item<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        kind: ForgeKind,
        number: u64,
    ) -> BoxFuture<'a, Result<Item>>;

    /// The PR numbered `number` in the repository `id`, with where its head
    /// is: a branch of that repository, or of a fork.
    fn pull<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        number: u64,
    ) -> BoxFuture<'a, Result<PullRequest>>;

    /// The CI runs of the repository `id`, of the PR numbered `pull` or
    /// else of every branch, newest first.
    fn runs<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        pull: Option<u64>,
    ) -> BoxFuture<'a, Result<Listed<Run>>>;

    /// The CI run numbered `number` in the repository `id`.
    fn run<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a RepositoryId,
        number: u64,
    ) -> BoxFuture<'a, Result<Run>>;
}
