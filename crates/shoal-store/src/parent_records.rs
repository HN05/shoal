use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{RefWorktree, SpaceRef};
use shoal_protocol::space_names::SpaceName;

use crate::kinds::{Index, OnRemove, Reference};
use crate::{Key, State};
use shoal_protocol::subscriptions::changes::Affected;

crate::stored_record! {
    /// A space's link to its parent, which goes with the space. The parent
    /// may run on another joined machine, so the link names it without a
    /// reference.
    pub ParentKind(ParentLink) kind space_parents {
        const REFERENCES: &'static [Reference<ParentLink>] = &[SPACE];
        const INDEXES: &'static [Index<ParentLink>] = &[BY_PARENT];

        fn key(link: &ParentLink) -> Key {
            Key::new(link.space_id.as_str())
        }

        fn space(link: &ParentLink) -> Option<SpaceId> {
            Some(link.space_id.clone())
        }

        fn built_in() -> Vec<ParentLink> {
            vec![ParentLink::top_level(SpaceId::system())]
        }

        fn affects(_state: &State, link: &ParentLink) -> Vec<Affected> {
            vec![Affected::Space(link.space_id.clone()), Affected::Space(link.parent_id.clone())]
        }
    }
    schema = crate::CORE;
    writer = pub ParentWriter;
    samples = tests::links();
}

const SPACE: Reference<ParentLink> = Reference::kind::<crate::space_records::SpaceKind>(
    "space",
    |link| Some(Key::new(link.space_id.as_str())),
    OnRemove::Cascade,
);

/// The links below each parent.
const BY_PARENT: Index<ParentLink> = Index {
    name: "by_parent",
    key: |link| Some(Key::new(link.parent_id.as_str())),
};

/// A space's link to its parent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ParentLink {
    pub space_id: SpaceId,
    pub parent_id: SpaceId,
    /// A parent another joined machine runs, as the hub listed it when the
    /// link was made; none for a parent here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elsewhere: Option<ListedParent>,
}

impl ParentLink {
    pub fn top_level(space_id: SpaceId) -> Self {
        Self {
            space_id,
            parent_id: SpaceId::root(),
            elsewhere: None,
        }
    }
}

/// A parent on another machine, by the name and worktree the hub lists it
/// with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ListedParent {
    pub name: SpaceName,
    /// None for a chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<RefWorktree>,
}

impl ListedParent {
    pub fn of(listed: &SpaceRef) -> Self {
        Self {
            name: listed.name.clone(),
            worktree: listed.worktree.clone(),
        }
    }

    /// The parent `id` as a record names another space.
    pub fn space_ref(self, id: SpaceId) -> SpaceRef {
        SpaceRef {
            id,
            name: self.name,
            worktree: self.worktree,
        }
    }
}

/// The link of the space `id` to its parent; none for space 0 or a space absent here.
pub fn link<'s>(state: &'s State, id: &SpaceId) -> Option<&'s ParentLink> {
    state.get::<ParentKind>(&Key::new(id.as_str()))
}

pub fn parent_id(state: &State, id: &SpaceId) -> anyhow::Result<SpaceId> {
    link(state, id)
        .map(|link| link.parent_id.clone())
        .ok_or_else(|| anyhow::anyhow!("no parent link for space {id}"))
}

/// Every link, by its space's ID.
pub fn links(state: &State) -> impl Iterator<Item = &ParentLink> {
    state.all::<ParentKind>()
}

/// The links of the spaces right below `parent`, by their spaces' IDs.
pub fn children<'s>(state: &'s State, parent: &SpaceId) -> impl Iterator<Item = &'s ParentLink> {
    state.find::<ParentKind>(&BY_PARENT, &Key::new(parent.as_str()))
}

/// The parent `link` names: the space here, else the one another joined
/// machine runs, as the link keeps it.
pub fn parent_ref(state: &State, link: &ParentLink) -> Option<SpaceRef> {
    match crate::tree::space_ref_of(state, &link.parent_id) {
        Some(here) => Some(here),
        None => (link.elsewhere.clone()).map(|listed| listed.space_ref(link.parent_id.clone())),
    }
}

/// The parent of the space `id` as its link names it; none if the link or its name is unavailable.
pub fn named_parent(state: &State, id: &SpaceId) -> Option<SpaceRef> {
    parent_ref(state, link(state, id)?)
}

#[cfg(test)]
mod tests;
