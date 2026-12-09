//! What resolving needs of the rest of the daemon, one interface per
//! capability of the subsystem that provides it.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::callers::Caller;
use shoal_forge_types::items::{link::LinkKind, reference::ItemRef};
use shoal_ids::member_ids::{MemberId, MemberNumber};
use shoal_ids::repository_ids::{RepositoryId, RepositoryNumber};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_interface_derive::interface;
use shoal_protocol::item_numbers::{ItemKind, ItemNumber};
use shoal_protocol::space_names::SpaceName;

/// The rest of the daemon, as one interface per capability.
pub trait Daemon: Send + Sync {
    fn spaces(&self) -> &dyn Spaces;
    fn reach(&self) -> &dyn Reach;
    fn machines(&self) -> &dyn Machines;
    fn repositories(&self) -> &dyn Repositories;
    fn numbered_items(&self) -> &dyn NumberedItems;
    fn alerts(&self) -> &dyn Alerts;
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundMachine {
    pub id: MemberId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundRepository {
    pub id: RepositoryId,
    pub number: RepositoryNumber,
    pub name: String,
}

#[interface]
pub trait Spaces: Send + Sync {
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
}

#[interface]
pub trait Repositories: Send + Sync {
    /// The registered repository numbered `number`.
    fn numbered(&self, number: RepositoryNumber) -> BoxFuture<'_, Result<Option<FoundRepository>>>;

    /// The registered repository `id`.
    fn repository<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Option<FoundRepository>>>;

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
}

#[interface]
pub trait Alerts: Send + Sync {
    /// Whether `caller` sent or received the alert numbered `number`.
    fn holds<'a>(&'a self, caller: &'a Caller, number: u64) -> BoxFuture<'a, Result<bool>>;
}
