use crate::model::{RemovedSpace, Space};
use shoal_ids::space_ids::SpaceId;

use super::{CarriedSpace, Carrying, PackagedSpace};

#[derive(Debug, Clone, Copy)]
pub struct Placed<'a> {
    pub(crate) id: &'a SpaceId,
    pub(crate) parent: Option<&'a SpaceId>,
}

impl<'a> Placed<'a> {
    pub fn space(space: &'a Space) -> Self {
        Self {
            id: &space.id,
            parent: space.parent.as_ref().map(|parent| &parent.id),
        }
    }

    pub fn removed(removed: &'a RemovedSpace) -> Self {
        Self {
            id: &removed.space_id,
            parent: removed.parent.as_ref().map(|parent| &parent.id),
        }
    }
}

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

pub trait CarriedSpaceExt: Sized {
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
