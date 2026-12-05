//! The spaces a package carries with its space: those below it that its
//! export carries, which go where it goes and open again after it, parents
//! first.
use crate::model::{RemovedSpace, Space};
use shoal_ids::space_ids::SpaceId;

use super::{CarriedSpace, Carrying, PackagedSpace};

/// Where a space sits, as the walk down from a package's space reads it:
/// below its parent.
#[derive(Debug, Clone, Copy)]
pub struct Placed<'a> {
    pub(crate) id: &'a SpaceId,
    pub(crate) parent: Option<&'a SpaceId>,
}

impl<'a> Placed<'a> {
    /// Where the existing `space` sits.
    pub fn space(space: &'a Space) -> Self {
        Self {
            id: &space.id,
            parent: space.parent.as_ref().map(|parent| &parent.id),
        }
    }

    /// Where the space `removed` records sat when it was removed.
    pub fn removed(removed: &'a RemovedSpace) -> Self {
        Self {
            id: &removed.space_id,
            parent: removed.parent.as_ref().map(|parent| &parent.id),
        }
    }
}

/// The IDs of the `spaces` that go with the space `id`, each after its
/// parent among them: those below it that `carrying` carries, where their
/// parent goes too.
pub fn carried_spaces(spaces: &[Placed<'_>], id: &SpaceId, carrying: &Carrying) -> Vec<SpaceId> {
    let selected = |space: &Placed<'_>| match carrying {
        Carrying::Subtree => true,
        Carrying::Selected(selected) => selected.contains(space.id),
    };
    let goes = |space: &Placed<'_>, carried: &[SpaceId]| {
        let with = (space.parent).is_some_and(|parent| parent == id || carried.contains(parent));
        space.id != id && with && selected(space)
    };
    // A space joins once its parent did, so each comes after its parent.
    let mut carried: Vec<SpaceId> = Vec::new();
    while let Some(space) =
        (spaces.iter()).find(|space| !carried.contains(space.id) && goes(space, &carried))
    {
        carried.push(space.id.clone());
    }
    carried
}

/// Operations on the client type [`CarriedSpace`] that only the `shoal`
/// command uses.
pub trait CarriedSpaceExt: Sized {
    /// The space `removed` records, of the repository with the origin
    /// `remote_url`, whose agents' sessions `machine` recorded, carried to
    /// another machine.
    fn of(remote_url: Option<String>, machine: Option<String>, removed: RemovedSpace) -> Self;
}

impl CarriedSpaceExt for CarriedSpace {
    fn of(remote_url: Option<String>, machine: Option<String>, removed: RemovedSpace) -> Self {
        Self {
            remote_url,
            sessions: super::recorded_sessions(machine, &removed),
            space: <PackagedSpace as super::PackagedSpaceExt>::of(removed),
        }
    }
}

#[cfg(test)]
mod tests;
