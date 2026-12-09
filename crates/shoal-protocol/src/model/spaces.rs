use super::Workspace;
use shoal_selectors::Selector;

mod hidden;
mod record;
use crate::space_names::{SpaceName, SpaceSelector};
pub use hidden::HiddenSpaces;
pub use record::{Instead, Nothing, RepositoryPart, Space, SpaceRepository, Workdir};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_refs::BranchName;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Located {
    Here(Box<Space>),
    Elsewhere {
        space: Box<crate::hub::directory::Listed>,
        machine: Box<crate::hub::Member>,
    },
}

impl Located {
    pub fn id(&self) -> &SpaceId {
        match self {
            Self::Here(space) => &space.id,
            Self::Elsewhere { space, .. } => &space.space.id,
        }
    }

    pub fn number(&self) -> SpaceNumber {
        match self {
            Self::Here(space) => space.number,
            Self::Elsewhere { space, .. } => space.space.number,
        }
    }
}

#[derive(Debug, Default)]
pub struct Everywhere {
    pub here: Spaces,
    pub elsewhere: Option<crate::hub::directory::HubView>,
    pub unreachable: Option<String>,
    pub offers: std::collections::HashMap<SpaceId, Offer>,
    /// The listed spaces the caller controls, here and elsewhere.
    pub controlled: std::collections::HashSet<SpaceId>,
}

/// The daemon of the space's machine decides it with the request's own
/// check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "offer", rename_all = "snake_case")]
pub enum Offer {
    Accepted,
    Refused {
        reason: String,
    },
    /// It lacks what the request acts on, such as an agent to stop, so a
    /// picker leaves it out.
    Lacking,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpaceOffer {
    pub space: SpaceId,
    #[serde(flatten)]
    pub offer: Offer,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[expect(clippy::large_enum_variant, reason = "a page holds a few spaces")]
pub enum EverywherePart {
    Here(Space),
    Elsewhere(crate::hub::directory::ViewPart),
    Unreachable(String),
    Offer(SpaceOffer),
    /// A listed space the caller controls.
    Controlled(SpaceId),
}

impl Everywhere {
    pub fn from_parts(parts: Vec<EverywherePart>) -> anyhow::Result<Self> {
        let (mut here, mut view, mut unreachable) = (Vec::new(), Vec::new(), None);
        let mut offers = std::collections::HashMap::new();
        let mut controlled = std::collections::HashSet::new();
        for part in parts {
            match part {
                EverywherePart::Here(space) => here.push(space),
                EverywherePart::Elsewhere(part) => view.push(part),
                EverywherePart::Unreachable(error) => unreachable = Some(error),
                EverywherePart::Offer(offer) => {
                    offers.insert(offer.space, offer.offer);
                }
                EverywherePart::Controlled(space) => {
                    controlled.insert(space);
                }
            }
        }
        Ok(Self {
            here: Spaces(here),
            elsewhere: crate::hub::directory::HubView::from_parts(view)?,
            unreachable,
            offers,
            controlled,
        })
    }

    pub fn controls(&self, id: &SpaceId) -> bool {
        self.controlled.contains(id)
    }

    pub fn into_parts(self) -> Vec<EverywherePart> {
        let here = (self.here.0.into_iter()).map(EverywherePart::Here);
        let view = self
            .elsewhere
            .into_iter()
            .flat_map(|view| view.into_parts());
        let offers = (self.offers.into_iter()).map(|(space, offer)| SpaceOffer { space, offer });
        here.chain(view.map(EverywherePart::Elsewhere))
            .chain(self.unreachable.map(EverywherePart::Unreachable))
            .chain(offers.map(EverywherePart::Offer))
            .chain(self.controlled.into_iter().map(EverywherePart::Controlled))
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpaceRef {
    pub id: SpaceId,
    pub name: SpaceName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<RefWorktree>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RefWorktree {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<BranchName>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReadWorktree {
    pub id: SpaceId,
    #[serde(default)]
    pub number: SpaceNumber,
    pub name: SpaceName,
    pub path: std::path::PathBuf,
}

impl ReadWorktree {
    pub fn label(&self) -> String {
        crate::space_names::label(self.number, &self.name)
    }
}

impl SpaceRef {
    pub fn branch(&self) -> Option<&BranchName> {
        self.worktree.as_ref()?.branch.as_ref()
    }
}

shoal_states::states!(
    /// The task the daemon runs for a space it records without a worktree
    /// or an agent, so the task has a number while it waits or runs.
    SpaceTask {
        SeedBuild => "seed_build",
        CiJob => "ci_job",
    }
);

impl SpaceTask {
    pub fn label(self) -> &'static str {
        match self {
            Self::SeedBuild => "seed build",
            Self::CiJob => "CI job",
        }
    }

    pub fn refusal(self, number: SpaceNumber) -> anyhow::Error {
        let number = Selector::from(number);
        anyhow::anyhow!(
            "space {number} is a {}'s task space, which only shoal status, shoal log and shoal \
             queue act on",
            self.label()
        )
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SpaceMode<'a> {
    pub name: &'a crate::config::modes::ModeName,
    pub space: ModeSpace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeSpace {
    pub worktree: bool,
    pub repository: bool,
}

impl ModeSpace {
    pub const WORKSPACE: Self = Self {
        worktree: true,
        repository: true,
    };
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RenamedSpace {
    pub space: Space,
    pub previous_name: SpaceName,
}

/// A parent of none stands for the top level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Reparented {
    pub space: SpaceRef,
    pub from: Option<SpaceRef>,
    pub to: Option<SpaceRef>,
    pub changed: bool,
}

#[derive(Debug)]
pub enum Renamed {
    Space(Box<RenamedSpace>),
    Pooled(Box<crate::hub::pool::PoolAnswer>),
}

impl TryFrom<crate::protocol::Body> for Renamed {
    type Error = anyhow::Error;

    fn try_from(body: crate::protocol::Body) -> anyhow::Result<Self> {
        match body {
            crate::protocol::Body::RenamedSpace(renamed) => Ok(Self::Space(Box::new(renamed))),
            crate::protocol::Body::PooledSpace(pooled) => Ok(Self::Pooled(pooled)),
            body => Err(body.unexpected("RenamedSpace")),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Reads {
    pub reader: Box<Space>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpaceTarget {
    Item {
        kind: crate::forge::items::link::LinkKind,
        input: crate::forge::items::reference::ItemInput,
    },
    Resource {
        name: String,
    },
}

#[derive(Debug, Clone, Default)]
pub struct Spaces(pub Vec<Space>);

impl std::ops::Deref for Spaces {
    type Target = [Space];

    fn deref(&self) -> &[Space] {
        &self.0
    }
}

impl FromIterator<Space> for Spaces {
    fn from_iter<I: IntoIterator<Item = Space>>(spaces: I) -> Self {
        Self(spaces.into_iter().collect())
    }
}

impl Spaces {
    pub fn find(&self, selector: &SpaceSelector) -> Option<Space> {
        (self.iter())
            .find(|space| selector.selects(&space.id, space.number))
            .cloned()
    }

    pub fn workspaces(&self) -> Vec<Workspace> {
        (self.iter().cloned())
            .filter_map(|space| space.into_workspace().ok())
            .collect()
    }

    pub fn shown(self, hidden: HiddenSpaces) -> Self {
        let mut spaces = self.0;
        hidden.retain(&mut spaces);
        Self(spaces)
    }

    pub fn without_worktree(&self) -> Vec<Space> {
        (self.iter())
            .filter(|space| space.worktree().is_none())
            .cloned()
            .collect()
    }

    pub fn chats(&self) -> Vec<Space> {
        (self.iter())
            .filter(|space| space.is_chat())
            .cloned()
            .collect()
    }

    pub fn into_workspaces(self) -> Vec<Workspace> {
        (self.0.into_iter())
            .filter_map(|space| space.into_workspace().ok())
            .collect()
    }

    pub fn into_chats(self) -> Vec<Space> {
        let mut chats = self.0;
        chats.retain(Space::is_chat);
        chats
    }

    pub fn into_running_chats(self) -> Vec<Space> {
        let mut chats = self.into_chats();
        chats.retain(|chat| chat.space_state.live());
        chats
    }

    fn children(&self, id: &SpaceId) -> Vec<SpaceRef> {
        (self.iter().find(|space| space.id == *id))
            .map(|space| space.children.clone())
            .unwrap_or_default()
    }

    pub fn below(&self, id: &SpaceId) -> Vec<SpaceRef> {
        let mut below = self.children(id);
        let mut next = 0;
        while let Some(space) = below.get(next) {
            let id = space.id.clone();
            below.extend(self.children(&id));
            next += 1;
        }
        below
    }
}

#[cfg(test)]
mod tests;
