//! Spaces, with a worktree or without: the spaces a caller sees and
//! references to them.
use super::Workspace;

mod hidden;
mod record;
use crate::space_names::{SpaceName, SpaceSelector};
pub use hidden::HiddenSpaces;
pub use record::{Instead, Nothing, Space, Workdir, WorktreePart};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_refs::BranchName;

/// Where the space a request names runs, among those the caller sees.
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

/// The spaces the caller sees on every machine, with how the request a
/// picker offers them for judges each. Without a hub there are only this
/// machine's.
#[derive(Debug, Default)]
pub struct Everywhere {
    pub here: Spaces,
    pub elsewhere: Option<crate::hub::directory::HubView>,
    pub unreachable: Option<String>,
    pub offers: std::collections::HashMap<SpaceId, Offer>,
}

/// How the request a picker offers spaces for judges one of them. The
/// daemon of the space's machine decides it with the request's own check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "offer", rename_all = "snake_case")]
pub enum Offer {
    /// The request acts on it.
    Accepted,
    /// The request refuses it with `reason`, which the command prints.
    Refused { reason: String },
    /// It lacks what the request acts on, such as an agent to stop, so a
    /// picker leaves it out.
    Lacking,
}

/// How the request a picker offers spaces for judges the space `space`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpaceOffer {
    pub space: SpaceId,
    #[serde(flatten)]
    pub offer: Offer,
}

/// A piece of [`Everywhere`], which a response carries in pages: this
/// machine's spaces, then the pieces of the hub's view, or why the hub
/// could not be asked.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[expect(clippy::large_enum_variant, reason = "a page holds a few spaces")]
pub enum EverywherePart {
    Here(Space),
    Elsewhere(crate::hub::directory::ViewPart),
    Unreachable(String),
    Offer(SpaceOffer),
}

impl Everywhere {
    /// The spaces of `parts`, in the order [`Self::into_parts`] gives them.
    pub fn from_parts(parts: Vec<EverywherePart>) -> anyhow::Result<Self> {
        let (mut here, mut view, mut unreachable) = (Vec::new(), Vec::new(), None);
        let mut offers = std::collections::HashMap::new();
        for part in parts {
            match part {
                EverywherePart::Here(space) => here.push(space),
                EverywherePart::Elsewhere(part) => view.push(part),
                EverywherePart::Unreachable(error) => unreachable = Some(error),
                EverywherePart::Offer(offer) => {
                    offers.insert(offer.space, offer.offer);
                }
            }
        }
        Ok(Self {
            here: Spaces(here),
            elsewhere: crate::hub::directory::HubView::from_parts(view)?,
            unreachable,
            offers,
        })
    }

    /// The listing in pieces, this machine's spaces first.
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
            .collect()
    }
}

/// Another space a record refers to, with its current name, and its
/// worktree's branch when it has one. Its JSON names its kind in `kind`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpaceRef {
    pub id: SpaceId,
    pub name: SpaceName,
    #[serde(flatten, with = "ref_worktree")]
    #[schemars(with = "ref_worktree::Tagged<RefWorktree>")]
    pub worktree: Option<RefWorktree>,
}

/// What a [`SpaceRef`] tells of the worktree its space has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RefWorktree {
    /// None for a workspace at a commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<BranchName>,
}

/// A reference's worktree in its JSON: `kind`, with the worktree's branch
/// for a workspace.
pub mod ref_worktree {
    use super::RefWorktree;
    use schemars::JsonSchema;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    /// The schema of a reference's worktree beside its other fields.
    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    pub enum Tagged<T> {
        Workspace(T),
        Chat,
    }

    pub fn serialize<S: Serializer>(
        worktree: &Option<RefWorktree>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        match worktree {
            Some(worktree) => Tagged::Workspace(worktree).serialize(s),
            None => Tagged::<&RefWorktree>::Chat.serialize(s),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<RefWorktree>, D::Error> {
        Ok(match Tagged::<RefWorktree>::deserialize(d)? {
            Tagged::Workspace(worktree) => Some(worktree),
            Tagged::Chat => None,
        })
    }
}

impl SpaceRef {
    pub fn kind(&self) -> SpaceKind {
        SpaceKind::of(self.worktree.is_some())
    }

    /// The branch of a workspace on one.
    pub fn branch(&self) -> Option<&BranchName> {
        self.worktree.as_ref()?.branch.as_ref()
    }
}

shoal_states::states!(
    /// The kind people read of a space: a workspace, with a worktree, or a
    /// chat. Code asks the space what it has instead of its kind.
    SpaceKind {
        Workspace => "workspace",
        Chat => "chat",
    }
);

impl SpaceKind {
    /// The kind people read of a space that has a worktree or not.
    pub fn of(worktree: bool) -> Self {
        match worktree {
            true => Self::Workspace,
            false => Self::Chat,
        }
    }
}

impl From<SpaceKind> for shoal_schedule::placement::snapshot::Kind {
    fn from(kind: SpaceKind) -> Self {
        match kind {
            SpaceKind::Workspace => Self::Workspace,
            SpaceKind::Chat => Self::Chat,
        }
    }
}

shoal_states::states!(
    /// The task the daemon runs for a space it records without a worktree
    /// or an agent, so the task has a number while it waits or runs.
    SpaceTask {
        SeedBuild => "seed_build",
    }
);

impl SpaceTask {
    /// What text for people calls a space of the task.
    pub fn label(self) -> &'static str {
        match self {
            Self::SeedBuild => "seed build",
        }
    }

    /// Why a request for a workspace or a chat refuses the space `number`,
    /// which the task holds.
    pub fn refusal(self, number: SpaceNumber) -> anyhow::Error {
        anyhow::anyhow!(
            "space {number} is a {}'s task space, which only shoal status, shoal log and shoal \
             queue act on",
            self.label()
        )
    }
}

/// The mode an agent of a space started in, which resolves for the space
/// `space` describes.
#[derive(Debug, Clone, Copy)]
pub struct SpaceMode<'a> {
    pub name: &'a crate::config::modes::ModeName,
    pub space: ModeSpace,
}

/// What a space has that decides how a mode resolves there: the setup
/// mode takes its base from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeSpace {
    pub worktree: bool,
    pub repository: bool,
}

impl ModeSpace {
    /// A workspace's, which has a worktree in its repository.
    pub const WORKSPACE: Self = Self {
        worktree: true,
        repository: true,
    };
}

/// A space after it took a new name, with the name it had before, which
/// the places shown for it may still show.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RenamedSpace {
    pub space: Space,
    pub previous_name: SpaceName,
}

/// Something a space links or a workspace holds, for finding that space.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpaceTarget {
    /// An issue, PR or CI run number or URL.
    Item {
        kind: crate::forge::items::link::LinkKind,
        input: crate::forge::items::reference::ItemInput,
    },
    /// A resource pool or member with a lease.
    Resource { name: String },
}

/// The spaces a caller sees, workspaces and chats, running or stopped.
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
    /// The space `selector` names, by number or ID.
    pub fn find(&self, selector: &SpaceSelector) -> Option<Space> {
        (self.iter())
            .find(|space| selector.selects(&space.id, space.number))
            .cloned()
    }

    /// The workspaces among them.
    pub fn workspaces(&self) -> Vec<Workspace> {
        (self.iter().cloned())
            .filter_map(|space| space.into_workspace().ok())
            .collect()
    }

    /// Those among them that a list showing `hidden` shows.
    pub fn shown(self, hidden: HiddenSpaces) -> Self {
        let mut spaces = self.0;
        spaces.retain(|space| hidden.shows(space.hidden));
        Self(spaces)
    }

    /// The spaces among them without a worktree: the chats and tasks'
    /// spaces.
    pub fn without_worktree(&self) -> Vec<Space> {
        (self.iter())
            .filter(|space| space.worktree().is_none())
            .cloned()
            .collect()
    }

    /// The chats among them.
    pub fn chats(&self) -> Vec<Space> {
        (self.iter())
            .filter(|space| space.is_chat())
            .cloned()
            .collect()
    }

    /// The workspaces among them, given up.
    pub fn into_workspaces(self) -> Vec<Workspace> {
        (self.0.into_iter())
            .filter_map(|space| space.into_workspace().ok())
            .collect()
    }

    /// The chats among them, running or stopped, given up.
    pub fn into_chats(self) -> Vec<Space> {
        let mut chats = self.0;
        chats.retain(Space::is_chat);
        chats
    }

    /// The chats among them that are [live](crate::space_state::SpaceState::live), given up.
    pub fn into_running_chats(self) -> Vec<Space> {
        let mut chats = self.into_chats();
        chats.retain(|chat| chat.space_state.live());
        chats
    }

    /// The spaces right below the space `id`.
    fn children(&self, id: &SpaceId) -> Vec<SpaceRef> {
        (self.iter().find(|space| space.id == *id))
            .map(|space| space.children.clone())
            .unwrap_or_default()
    }

    /// The spaces below the space `id`, nearest first.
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

    /// Every space a removal of the space `id` takes before it, nearest
    /// first: the spaces below it, and the other spaces that work in the
    /// worktree of each workspace among them and of `id` itself.
    pub fn taken_with(&self, id: &SpaceId) -> Vec<SpaceRef> {
        let first = |id: &SpaceId| -> Vec<SpaceRef> {
            let mut resident: Vec<SpaceRef> = (self.iter())
                .filter(|space| space.id != *id)
                .filter(|space| (space.workdir.workspace()).is_some_and(|w| w.id == *id))
                .map(Space::space_ref)
                .collect();
            resident.sort_by(|a, b| a.name.cmp(&b.name));
            resident.extend(self.children(id));
            resident
        };
        let mut taken = first(id);
        let mut next = 0;
        while let Some(space) = taken.get(next) {
            let id = space.id.clone();
            taken.extend(first(&id));
            next += 1;
        }
        taken
    }
}

#[cfg(test)]
mod tests;
