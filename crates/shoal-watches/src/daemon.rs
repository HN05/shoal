//! What the watches ask of the rest of the daemon.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_interface_derive::interface;
use shoal_protocol::alerts::MarkedAlert;
use shoal_protocol::following::Pace;
use shoal_selectors::{Path, Root};
use shoal_store::{State, Write};

use crate::identity::Identity;
use crate::observe::{Access, Reading};
use crate::records::Member;

pub trait Daemon: Send + Sync {
    fn entities(&self) -> &dyn Entities;
    fn roots(&self) -> &dyn Roots;
    fn agents(&self) -> &dyn Agents;
}

/// What a watch reads.
pub struct Wanted {
    pub path: Path,
    /// Those the watch last saw.
    pub members: Vec<Member>,
}

/// A read of the watches of a space, all from one look at each entity, so
/// that watches that overlap see the same.
pub struct Reads {
    /// In the order they were wanted, each with why it could not be read.
    pub watches: Vec<Result<Reading>>,
    /// Whether the space reads each entity the watches found, missed or
    /// have changes of to tell, decided after everything else was read.
    pub access: Vec<(Identity, Access)>,
    pub pace: Pace,
}

#[interface]
pub trait Entities: Send + Sync {
    /// Read `wanted` as the space `owner` may, whose changes of `untold`
    /// wait to be told.
    fn read<'a>(
        &'a self,
        owner: &'a SpaceId,
        wanted: Vec<Wanted>,
        untold: Vec<Identity>,
    ) -> BoxFuture<'a, Reads>;
}

/// Where the entity a path starts from is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    At(Root),
    Gone,
    /// What numbers it does not answer.
    Unknown,
}

#[interface]
pub trait Roots: Send + Sync {
    fn identify(&self, root: Root) -> BoxFuture<'_, Result<Identity>>;

    fn place<'a>(&'a self, root: &'a Identity) -> BoxFuture<'a, Place>;
}

/// The records of other subsystems that the watches read and write in their
/// own transactions.
#[interface]
pub trait Records: Send + Sync {
    fn is_done(&self, state: &State, id: &SpaceId) -> bool;

    /// Queue `message` for the space `owner`, or for the user of space 0;
    /// none where it takes no alert now.
    fn offer(
        &self,
        tx: &Write<'_>,
        owner: &SpaceId,
        message: String,
    ) -> Result<Option<MarkedAlert>>;
}

#[interface]
pub trait Agents: Send + Sync {
    /// Deliver what [`Records::offer`] queued, once it is committed.
    fn announce(&self, owner: &SpaceId);
}
