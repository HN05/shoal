//! A space's record: what every space has, with the worktree a workspace
//! owns.
use super::super::{
    AgentStatus, Asleep, Completion, ReviewMark, SpaceHold, SpaceLinks, Workspace, WorkspaceRef,
    Worktree,
};
use super::{ModeSpace, RefWorktree, SpaceKind, SpaceMode, SpaceRef, SpaceTask};
use crate::config::modes::ModeName;
use crate::config::permissions::PermissionsConfig;
use crate::space_names::SpaceName;
use crate::space_state::SpaceState;
use crate::state::AgentState;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use std::path::{Path, PathBuf};

/// A space, running or stopped: what every space has, and `worktree`, the
/// worktree a workspace owns. `Space` may have one, and [`Workspace`] has
/// one. Its JSON names the kind in `kind`, beside the worktree's fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(bound(serialize = "W: WorktreePart", deserialize = "W: WorktreePart"))]
#[schemars(bound = "W: WorktreePart")]
pub struct Space<W: WorktreePart = Option<Worktree>> {
    pub id: SpaceId,
    /// Unique among the spaces that exist; freed when it goes.
    #[serde(default)]
    pub number: SpaceNumber,
    /// The label people read, which other spaces may share.
    pub name: SpaceName,
    /// The repository it belongs to; none for a space that manages the
    /// spaces of every repository, which has no worktree.
    pub repository_id: Option<RepositoryId>,
    /// The mode its latest agent started in; none before it had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModeName>,
    /// The permissions `--permission` gave its latest agent, which apply as
    /// given whatever its mode's.
    #[serde(default, skip_serializing_if = "PermissionsConfig::is_empty")]
    pub narrowing: PermissionsConfig,
    /// The issues, PRs and CI runs it links.
    #[serde(default)]
    pub links: SpaceLinks,
    /// Its ready-for-review marks, on its linked items or on itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub review: Vec<ReviewMark>,
    /// What keeps it from cleanup until released.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holds: Vec<SpaceHold>,
    /// The turn state its running agent last reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_state: Option<AgentStatus>,
    /// In a list, the turn state its coordinator's agent reports while no
    /// agent of its own has started here, so that agent does its work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coordinator_state: Option<AgentState>,
    /// Its agent: the one its execution runs, else the one it saved last,
    /// else the one its queued launch starts; none once its saved sessions
    /// were discarded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::agent::Agent>,
    /// Where its agent is in its work, as it last reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<crate::progress::Progress>,
    /// How long its agent sleeps, which keeps Shoal from waking it for
    /// having stayed idle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sleep: Option<crate::state::Sleep>,
    /// When the timer `shoal sleep --for` or `--until` set wakes its agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake_at: Option<crate::time::UnixTime>,
    /// Why Shoal put its stopped agent to sleep and what wakes it, while
    /// Shoal brings that agent back on its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asleep: Option<Asleep>,
    /// How its agent restarts once the daemon acts on the restart it
    /// recorded for later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart: Option<super::super::AgentRestart>,
    /// What `shoal done` recorded, until `shoal done --undo`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completion: Option<Completion>,
    /// Whether every removal deletes it whatever it holds, keeping nothing
    /// for `shoal restore`, as `--disposable` asked.
    #[serde(default)]
    pub disposable: bool,
    /// Whether lists, the inbox and pickers leave it out, as the daemon
    /// records space 0 and a task's space.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// When it was recorded, which a conversion keeps.
    pub started_at: crate::time::UnixTime,
    /// Its own directory for temporary files, which goes with it; none in a
    /// repository without a directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmp_dir: Option<PathBuf>,
    /// The space above this one.
    #[serde(default)]
    pub parent: Option<SpaceRef>,
    /// The spaces below this one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<SpaceRef>,
    /// Where its agent works.
    pub workdir: Workdir,
    /// Its state by region, as the machine it runs on derived it from its
    /// records. Its worktree's own state is `state`.
    pub space_state: SpaceState,
    #[serde(flatten, with = "worktree_part")]
    #[schemars(with = "W::Schema")]
    pub worktree: W,
    /// What it may have instead of a worktree, which a [`Workspace`] lacks.
    #[serde(flatten)]
    pub instead: W::Instead,
}

/// What a space without a worktree may have instead of one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Instead {
    /// The task the daemon records it for, which has no agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<SpaceTask>,
}

/// What a [`Workspace`] has instead of its worktree: nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Nothing {}

/// Where a space's agent works, which the daemon finds when it reads the
/// space.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Workdir {
    /// A workspace's own worktree, or the one a chat runs in.
    Worktree {
        workspace: WorkspaceRef,
        path: PathBuf,
    },
    /// The repository's registered checkout.
    Checkout { path: PathBuf },
    /// The `root_dir` a chat without a repository started in.
    RootDir { path: PathBuf },
}

impl Workdir {
    /// The directory itself.
    pub fn path(&self) -> &Path {
        match self {
            Self::Worktree { path, .. } | Self::Checkout { path } | Self::RootDir { path } => path,
        }
    }

    /// The workspace whose worktree it is.
    pub fn workspace(&self) -> Option<&WorkspaceRef> {
        match self {
            Self::Worktree { workspace, .. } => Some(workspace),
            Self::Checkout { .. } | Self::RootDir { .. } => None,
        }
    }

    /// The `root_dir` it is, for a chat without a repository.
    pub fn root_dir(&self) -> Option<&Path> {
        match self {
            Self::RootDir { path } => Some(path),
            Self::Worktree { .. } | Self::Checkout { .. } => None,
        }
    }
}

impl std::ops::Deref for Workspace {
    type Target = Worktree;

    fn deref(&self) -> &Worktree {
        &self.worktree
    }
}

impl std::ops::DerefMut for Workspace {
    fn deref_mut(&mut self) -> &mut Worktree {
        &mut self.worktree
    }
}

impl<W: WorktreePart> Space<W> {
    /// Its number with its name, as text that names it does.
    pub fn label(&self) -> String {
        crate::space_names::label(self.number, &self.name)
    }

    /// Whether `shoal done` recorded that its work is finished.
    pub fn done(&self) -> bool {
        self.space_state.work.done.is_some()
    }

    /// The space with `worktree` and `instead` in place of its own, and its
    /// own.
    fn with_worktree<V: WorktreePart>(
        self,
        worktree: V,
        instead: V::Instead,
    ) -> (Space<V>, W, W::Instead) {
        let Space {
            id,
            number,
            name,
            repository_id,
            mode,
            narrowing,
            links,
            review,
            holds,
            agent_state,
            coordinator_state,
            agent,
            progress,
            sleep,
            wake_at,
            asleep,
            restart,
            completion,
            disposable,
            hidden,
            started_at,
            tmp_dir,
            parent,
            children,
            workdir,
            space_state,
            worktree: own,
            instead: own_instead,
        } = self;
        let space = Space {
            id,
            number,
            name,
            repository_id,
            mode,
            narrowing,
            links,
            review,
            holds,
            agent_state,
            coordinator_state,
            agent,
            progress,
            sleep,
            wake_at,
            asleep,
            restart,
            completion,
            disposable,
            hidden,
            started_at,
            tmp_dir,
            parent,
            children,
            workdir,
            space_state,
            worktree,
            instead,
        };
        (space, own, own_instead)
    }
}

/// How messages name a space: its number, then its name, as in
/// `3 (fix-login)`.
impl<W: WorktreePart> std::fmt::Display for Space<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.number, self.name)
    }
}

/// The worktree part of a space: a [`Workspace`]'s, or a [`Space`]'s that
/// may have one.
pub trait WorktreePart: Sized {
    /// The schema of the part beside the space's other fields.
    type Schema: JsonSchema;

    /// What a space with this part may have instead of a worktree.
    type Instead: std::fmt::Debug
        + Clone
        + Default
        + PartialEq
        + Serialize
        + serde::de::DeserializeOwned
        + JsonSchema;

    /// The worktree the space owns, which only a workspace has.
    fn worktree(&self) -> Option<&Worktree>;

    /// The part a space with `worktree` takes, refusing a space without one
    /// for a part that needs it.
    fn from_worktree(worktree: Option<Worktree>) -> Result<Self, &'static str>;
}

impl WorktreePart for Worktree {
    type Schema = worktree_part::Owned<Worktree>;
    type Instead = Nothing;

    fn worktree(&self) -> Option<&Worktree> {
        Some(self)
    }

    fn from_worktree(worktree: Option<Worktree>) -> Result<Self, &'static str> {
        worktree.ok_or("a workspace has a worktree")
    }
}

impl WorktreePart for Option<Worktree> {
    type Schema = worktree_part::Tagged<Worktree>;
    type Instead = Instead;

    fn worktree(&self) -> Option<&Worktree> {
        self.as_ref()
    }

    fn from_worktree(worktree: Option<Worktree>) -> Result<Self, &'static str> {
        Ok(worktree)
    }
}

/// A space's worktree in its JSON: `kind`, with the worktree's fields for a
/// workspace.
mod worktree_part {
    use super::{Worktree, WorktreePart};
    use schemars::JsonSchema;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    /// A space's worktree beside its other fields, which a chat lacks.
    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    pub enum Tagged<T> {
        Workspace(T),
        Chat,
    }

    /// The schema of a workspace's worktree, which every workspace has.
    #[derive(JsonSchema)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    pub enum Owned<T> {
        Workspace(T),
    }

    pub fn serialize<W: WorktreePart, S: Serializer>(part: &W, s: S) -> Result<S::Ok, S::Error> {
        match part.worktree() {
            Some(worktree) => Tagged::Workspace(worktree).serialize(s),
            None => Tagged::<&Worktree>::Chat.serialize(s),
        }
    }

    pub fn deserialize<'de, W: WorktreePart, D: Deserializer<'de>>(d: D) -> Result<W, D::Error> {
        let worktree = match Tagged::<Worktree>::deserialize(d)? {
            Tagged::Workspace(worktree) => Some(worktree),
            Tagged::Chat => None,
        };
        W::from_worktree(worktree).map_err(serde::de::Error::custom)
    }
}

impl<W: WorktreePart> Space<W> {
    /// The worktree it owns, which only a workspace has.
    pub fn worktree(&self) -> Option<&Worktree> {
        self.worktree.worktree()
    }

    /// The kind people read: whether it has a worktree.
    pub fn kind(&self) -> SpaceKind {
        SpaceKind::of(self.worktree().is_some())
    }

    /// The workspace whose worktree a space without one runs in.
    pub fn within(&self) -> Option<&SpaceId> {
        (self.workdir.workspace())
            .filter(|_| self.worktree().is_none())
            .map(|workspace| &workspace.id)
    }

    /// The reference other records give to it.
    pub fn space_ref(&self) -> SpaceRef {
        SpaceRef {
            id: self.id.clone(),
            name: self.name.clone(),
            worktree: (self.worktree()).map(|worktree| RefWorktree {
                branch: worktree.branch().cloned(),
            }),
        }
    }

    /// What it has that decides how a mode resolves in it.
    pub fn mode_space(&self) -> ModeSpace {
        ModeSpace {
            worktree: self.worktree().is_some(),
            repository: self.repository_id.is_some(),
        }
    }

    /// The mode its agent started in, with what the space has; none for a
    /// space that has had no agent.
    pub fn space_mode(&self) -> Option<SpaceMode<'_>> {
        (self.mode.as_ref()).map(|name| SpaceMode {
            name,
            space: self.mode_space(),
        })
    }
}

impl Space {
    /// A copy of the workspace it is, for a caller that holds it only by
    /// reference.
    pub fn to_workspace(&self) -> Option<Workspace> {
        self.clone().into_workspace().ok()
    }

    /// The workspace it is, or else the space itself, which has no
    /// worktree.
    #[expect(
        clippy::result_large_err,
        reason = "the space comes back whole for its caller to read"
    )]
    pub fn into_workspace(mut self) -> Result<Workspace, Space> {
        match self.worktree.take() {
            Some(worktree) => Ok(self.with_worktree(worktree, Nothing {}).0),
            None => Err(self),
        }
    }

    /// The task the daemon records it for, which has neither a worktree nor
    /// an agent.
    pub fn task(&self) -> Option<SpaceTask> {
        self.instead.task
    }

    /// Whether it is a chat: a space with neither a worktree nor a task.
    pub fn is_chat(&self) -> bool {
        self.worktree().is_none() && self.task().is_none()
    }
}

impl From<Workspace> for Space {
    fn from(workspace: Workspace) -> Self {
        let (mut space, worktree, Nothing {}) = workspace.with_worktree(None, Instead::default());
        space.worktree = Some(worktree);
        space
    }
}
