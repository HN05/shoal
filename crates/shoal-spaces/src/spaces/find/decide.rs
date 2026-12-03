//! Which spaces an item belongs to, from this machine's spaces and the hub's
//! directory of the others.
use anyhow::{Result, ensure};
use shoal_protocol::{
    hub::directory::{HubView, Listed},
    list_status::ListStatus,
    model::{FoundSpace, ItemRole, OwnedItem, Space},
};

use crate::forge::{
    ForgeRepo,
    items::{
        link::LinkKind,
        reference::{ItemInput, ItemRef},
    },
};

/// The item a lookup asks for: its kind and number, and its repository when
/// a URL named it.
pub(super) struct Wanted<'a> {
    kind: LinkKind,
    input: &'a ItemInput,
    number: u64,
    repository: Option<&'a ForgeRepo>,
}

impl<'a> Wanted<'a> {
    /// Refuses a URL of another kind than `kind`.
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

    /// Whether the other machines' summaries can list the item: they carry
    /// issues and PRs, never CI runs.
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

    /// The role of the item in `owned`, when it is there.
    fn role_in<'o>(&self, owned: impl IntoIterator<Item = &'o OwnedItem>) -> Option<Owned> {
        (owned.into_iter())
            .find(|item| self.names(&item.url))
            .map(|item| Owned {
                role: item.role,
                repository: item.url.repository().clone(),
            })
    }
}

/// What the wanted item is to a space's work, and the repository of the
/// item it matched.
struct Owned {
    role: ItemRole,
    repository: ForgeRepo,
}

/// A space whose own work is the wanted item.
pub(super) struct Owner {
    space: FoundSpace,
    repository: ForgeRepo,
}

/// This machine's `spaces` whose own work is the wanted item, as `machine`
/// runs them.
pub(super) fn owners_here(wanted: &Wanted<'_>, spaces: &[Space], machine: &str) -> Vec<Owner> {
    (spaces.iter())
        .filter_map(|space| {
            let owned = wanted.role_in(&space.links.owned())?;
            Some(Owner {
                space: found_here(space, machine, Some(owned.role)),
                repository: owned.repository,
            })
        })
        .collect()
}

/// This machine's `space`, which `machine` runs, found as `relation` has it.
pub(super) fn found_here(space: &Space, machine: &str, relation: Option<ItemRole>) -> FoundSpace {
    FoundSpace {
        id: space.id.clone(),
        number: space.number,
        name: space.name.clone(),
        machine: machine.to_owned(),
        state: ListStatus::of(space),
        relation,
    }
}

/// The other machines' spaces in `view` whose own work is the wanted item.
pub(super) fn owners_elsewhere(wanted: &Wanted<'_>, view: &HubView) -> Vec<Owner> {
    (view.directory.shown_spaces())
        .filter_map(|listed| {
            let owned = wanted.role_in(&listed.space.items)?;
            Some(Owner {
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

/// The spaces of `owners`, the assigned ones first. Refuses none, and a
/// number that items of several repositories have.
pub(super) fn found(wanted: &Wanted<'_>, owners: Vec<Owner>) -> Result<Vec<FoundSpace>> {
    let (noun, input) = (wanted.kind.noun(), wanted.input);
    ensure!(
        !owners.is_empty(),
        "no space is assigned or opened {noun} {input}"
    );
    ensure!(
        (owners.iter()).all(|owner| owner.repository == owners[0].repository),
        "{noun} {input} belongs to spaces in several repositories; pass its URL"
    );
    let mut spaces: Vec<FoundSpace> = owners.into_iter().map(|owner| owner.space).collect();
    spaces.sort_by_key(|space| space.relation);
    Ok(spaces)
}

#[cfg(test)]
mod tests;
