use anyhow::{Result, ensure};
use shoal_protocol::{
    hub::directory::{HubView, Listed},
    list_status::ListStatus,
    model::{FoundSpace, ItemRole, OwnedItem, QueueEntry, Space},
};

use crate::forge::{
    ForgeRepo,
    items::{
        link::LinkKind,
        reference::{ItemInput, ItemRef},
    },
};

pub(super) struct Wanted<'a> {
    kind: LinkKind,
    input: &'a ItemInput,
    number: u64,
    repository: Option<&'a ForgeRepo>,
}

impl<'a> Wanted<'a> {
    pub(super) fn of(kind: LinkKind, input: &'a ItemInput) -> Result<Self> {
        let (number, repository) = match input {
            ItemInput::Url(item) => {
                item.of_kind(kind)?;
                (item.number().get(), Some(item.repository()))
            }
            ItemInput::Number(number) => (*number, None),
        };
        Ok(Self {
            kind,
            input,
            number,
            repository,
        })
    }

    /// The other machines' summaries carry issues and PRs, never CI runs.
    pub(super) fn listed_elsewhere(&self) -> bool {
        self.kind.item().is_some()
    }

    fn names(&self, url: &ItemRef) -> bool {
        url.kind() == self.kind
            && url.number().get() == self.number
            && self
                .repository
                .is_none_or(|wanted| wanted == url.repository())
    }

    /// A number may name an item in several repositories.
    fn matches_in<'o>(&self, owned: impl IntoIterator<Item = &'o OwnedItem>) -> Vec<Owned> {
        (owned.into_iter())
            .filter(|item| self.names(&item.url))
            .map(|item| Owned {
                role: item.role,
                repository: item.url.repository().clone(),
            })
            .collect()
    }
}

struct Owned {
    role: ItemRole,
    repository: ForgeRepo,
}

pub(super) struct Owner {
    space: FoundSpace,
    repository: ForgeRepo,
}

pub(super) struct Here<'a> {
    pub(super) spaces: &'a [Space],
    pub(super) machine: &'a str,
    pub(super) queued: &'a [QueueEntry],
}

impl Here<'_> {
    pub(super) fn found(&self, space: &Space, relation: Option<ItemRole>) -> FoundSpace {
        let state = match space.worktree().is_some() {
            true => ListStatus::of_queued(space, self.queued),
            false => ListStatus::of(space),
        };
        FoundSpace {
            id: space.id.clone(),
            number: space.number,
            name: space.name.clone(),
            machine: self.machine.to_owned(),
            state,
            relation,
        }
    }
}

pub(super) fn owners_here(wanted: &Wanted<'_>, here: &Here<'_>) -> Vec<Owner> {
    (here.spaces.iter())
        .flat_map(|space| {
            (wanted.matches_in(&space.links.owned()).into_iter()).map(|owned| Owner {
                space: here.found(space, Some(owned.role)),
                repository: owned.repository,
            })
        })
        .collect()
}

pub(super) fn owners_elsewhere(wanted: &Wanted<'_>, view: &HubView) -> Vec<Owner> {
    (view.directory.spaces.iter().chain(&view.directory.pooled))
        .flat_map(|listed| {
            (wanted.matches_in(&listed.space.items).into_iter()).map(|owned| Owner {
                space: listed_space(view, listed, owned.role),
                repository: owned.repository,
            })
        })
        .collect()
}

fn listed_space(view: &HubView, listed: &Listed, role: ItemRole) -> FoundSpace {
    let space = &listed.space;
    let machine = view.directory.machine(&listed.machine).map_or_else(
        || listed.machine.to_string(),
        |machine| machine.name.clone(),
    );
    FoundSpace {
        id: space.id.clone(),
        number: space.number,
        name: space.name.clone(),
        machine,
        state: space.status,
        relation: Some(role),
    }
}

pub(super) fn found(wanted: &Wanted<'_>, owners: Vec<Owner>) -> Result<Vec<FoundSpace>> {
    let item = shoal_protocol::entities::item_text(wanted.kind, wanted.input);
    ensure!(!owners.is_empty(), "no space is assigned or opened {item}");
    ensure!(
        (owners.iter()).all(|owner| owner.repository == owners[0].repository),
        "{item} belongs to spaces in several repositories; pass its URL"
    );
    let mut spaces: Vec<FoundSpace> = owners.into_iter().map(|owner| owner.space).collect();
    spaces.sort_by_key(|space| space.relation);
    Ok(spaces)
}

#[cfg(test)]
mod tests;
