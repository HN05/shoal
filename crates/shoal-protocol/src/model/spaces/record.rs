//! A space's record: what every space has, with the repository it belongs
//! to and the worktree it owns there.
use super::super::{
    AgentStatus, Asleep, Completion, ReviewMark, SpaceHold, SpaceLinks, Workspace, WorkspaceRef,
    Worktree,
};
use super::{ModeSpace, RefWorktree, SpaceMode, SpaceRef, SpaceTask};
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

/// A space, running or stopped: what every space has, with the repository
/// it belongs to and the worktree it owns there. `Space` may have both, and
/// [`Workspace`] has both. Its JSON gives `repository_id` and the
/// worktree's fields beside its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(bound(serialize = "R: RepositoryPart", deserialize = "R: RepositoryPart"))]
#[schemars(bound = "R: RepositoryPart")]
pub struct Space<R: RepositoryPart = Option<SpaceRepository>> {
    pub id: SpaceId,
    /// Unique among the spaces that exist; freed when it goes.
    #[serde(default)]
    pub number: SpaceNumber,
    /// The label people read, which other spaces may share.
    pub name: SpaceName,
    /// The repository it belongs to, with its worktree there; none for a
    /// space that manages the spaces of every repository.
    #[serde(flatten, with = "repository_part")]
    #[schemars(with = "R::Schema")]
    pub repository: R,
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
    /// The worktrees of other spaces it reads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reads: Vec<super::ReadWorktree>,
    /// Where its agent works.
    pub workdir: Workdir,
    /// Its state by region, as the machine it runs on derived it from its
    /// records. Its worktree's own state is `state`.
    pub space_state: SpaceState,
    /// What it may have instead of a worktree, which a [`Workspace`] lacks.
    #[serde(flatten)]
    pub instead: R::Instead,
}

/// The repository a space belongs to, with the worktree it owns there:
/// `SpaceRepository` may have one, and a [`Workspace`]'s has one.
#[derive(Debug, Clone, PartialEq)]
pub struct SpaceRepository<W = Option<Worktree>> {
    pub id: RepositoryId,
    pub worktree: W,
}

impl SpaceRepository {
    /// The repository `id`, in which the space owns no worktree.
    pub fn without_worktree(id: RepositoryId) -> Self {
        Self { id, worktree: None }
    }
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
    /// A workspace's own worktree.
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
        &self.repository.worktree
    }
}

impl std::ops::DerefMut for Workspace {
    fn deref_mut(&mut self) -> &mut Worktree {
        &mut self.repository.worktree
    }
}

impl<R: RepositoryPart> Space<R> {
    /// Whether it is the machine's own work, below the system space. Such
    /// work starts no spaces, so it lies directly below it.
    pub fn is_machine_work(&self) -> bool {
        (self.parent.as_ref()).is_some_and(|parent| parent.id.is_system())
    }

    /// The number that selects it; none for the system space, which has
    /// none, since 0 selects space 0.
    pub fn selecting_number(&self) -> Option<SpaceNumber> {
        (!self.id.is_system()).then_some(self.number)
    }

    /// Its number with its name, as text that names it does.
    pub fn label(&self) -> String {
        crate::space_names::label(self.number, &self.name)
    }

    /// Whether `shoal done` recorded that its work is finished.
    pub fn done(&self) -> bool {
        self.space_state.work.done.is_some()
    }

    /// The space with `repository` and `instead` in place of its own, and
    /// its own.
    fn with_repository<P: RepositoryPart>(
        self,
        repository: P,
        instead: P::Instead,
    ) -> (Space<P>, R, R::Instead) {
        let Space {
            id,
            number,
            name,
            repository: own,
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
            reads,
            workdir,
            space_state,
            instead: own_instead,
        } = self;
        let space = Space {
            id,
            number,
            name,
            repository,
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
            reads,
            workdir,
            space_state,
            instead,
        };
        (space, own, own_instead)
    }
}

/// How messages name a space: its number, then its name, as in
/// `3 (fix-login)`.
impl<R: RepositoryPart> std::fmt::Display for Space<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.number, self.name)
    }
}

/// The repository part of a space: a [`Workspace`]'s, which has a
/// worktree, or a [`Space`]'s, which may have neither.
pub trait RepositoryPart: std::fmt::Debug + Clone + PartialEq + Sized {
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

    /// The repository the space belongs to.
    fn repository_id(&self) -> Option<&RepositoryId>;

    /// The worktree the space owns in its repository.
    fn worktree(&self) -> Option<&Worktree>;

    /// The part of a space in the repository `id` with `worktree`, refusing
    /// a worktree without a repository, and a space without both for a
    /// part that needs them.
    fn from_parts(
        id: Option<RepositoryId>,
        worktree: Option<Worktree>,
    ) -> Result<Self, &'static str>;
}

impl RepositoryPart for SpaceRepository<Worktree> {
    type Schema = repository_part::Owned;
    type Instead = Nothing;

    fn from_parts(
        id: Option<RepositoryId>,
        worktree: Option<Worktree>,
    ) -> Result<Self, &'static str> {
        match (id, worktree) {
            (Some(id), Some(worktree)) => Ok(Self { id, worktree }),
            _ => Err("a workspace has a repository and a worktree there"),
        }
    }

    fn repository_id(&self) -> Option<&RepositoryId> {
        Some(&self.id)
    }

    fn worktree(&self) -> Option<&Worktree> {
        Some(&self.worktree)
    }
}

impl RepositoryPart for Option<SpaceRepository> {
    type Schema = repository_part::Optional;
    type Instead = Instead;

    fn from_parts(
        id: Option<RepositoryId>,
        worktree: Option<Worktree>,
    ) -> Result<Self, &'static str> {
        match (id, worktree) {
            (Some(id), worktree) => Ok(Some(SpaceRepository { id, worktree })),
            (None, None) => Ok(None),
            (None, Some(_)) => Err("a worktree belongs to a repository"),
        }
    }

    fn repository_id(&self) -> Option<&RepositoryId> {
        Some(&self.as_ref()?.id)
    }

    fn worktree(&self) -> Option<&Worktree> {
        self.as_ref()?.worktree.as_ref()
    }
}

/// A space's repository in its JSON: `repository_id`, with the worktree's
/// fields beside it for a space that has one.
mod repository_part {
    use super::{RepositoryId, RepositoryPart, Worktree};
    use schemars::JsonSchema;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use serde_json::{Map, Value};

    /// The schema of a space's repository, which may have a worktree.
    #[derive(JsonSchema)]
    #[serde(untagged)]
    #[expect(clippy::large_enum_variant, reason = "only its schema is read")]
    pub enum Optional {
        Worktree(WithWorktree),
        Bare(Bare),
    }

    /// The schema of a workspace's repository, which has a worktree.
    #[derive(JsonSchema)]
    #[serde(untagged)]
    pub enum Owned {
        Worktree(WithWorktree),
    }

    /// A repository with the worktree a space owns there, which both
    /// schemas share.
    #[derive(JsonSchema)]
    #[expect(dead_code, reason = "only its schema is read")]
    pub struct WithWorktree {
        repository_id: RepositoryId,
        #[serde(flatten)]
        worktree: Worktree,
    }

    /// A repository without a worktree, or none.
    #[derive(JsonSchema)]
    #[expect(dead_code, reason = "only its schema is read")]
    pub struct Bare {
        repository_id: Option<RepositoryId>,
    }

    /// What a space's JSON gives of its repository: its ID, beside the
    /// fields its worktree has, if it has one, among the space's others.
    #[derive(Deserialize)]
    struct Read {
        repository_id: Option<RepositoryId>,
        #[serde(flatten)]
        fields: Map<String, Value>,
    }

    /// The fields only a worktree has and always gives, any of which makes
    /// the space's JSON hold one.
    const WORKTREE_FIELDS: [&str; 3] = ["path", "state", "checkout"];

    /// The worktree `fields` give; none where they give none of its own.
    /// A worktree that fails to decode is refused, never taken as absent.
    fn worktree(fields: Map<String, Value>) -> serde_json::Result<Option<Worktree>> {
        if !WORKTREE_FIELDS
            .iter()
            .any(|field| fields.contains_key(*field))
        {
            return Ok(None);
        }
        serde_json::from_value(Value::Object(fields)).map(Some)
    }

    #[derive(Serialize)]
    struct Shown<'a> {
        repository_id: Option<&'a RepositoryId>,
        #[serde(flatten)]
        worktree: Option<&'a Worktree>,
    }

    pub fn serialize<R: RepositoryPart, S: Serializer>(part: &R, s: S) -> Result<S::Ok, S::Error> {
        let shown = Shown {
            repository_id: part.repository_id(),
            worktree: part.worktree(),
        };
        shown.serialize(s)
    }

    pub fn deserialize<'de, R: RepositoryPart, D: Deserializer<'de>>(d: D) -> Result<R, D::Error> {
        let Read {
            repository_id,
            fields,
        } = Read::deserialize(d)?;
        let worktree = worktree(fields).map_err(serde::de::Error::custom)?;
        R::from_parts(repository_id, worktree).map_err(serde::de::Error::custom)
    }
}

impl<R: RepositoryPart> Space<R> {
    /// The worktree it owns in its repository.
    pub fn worktree(&self) -> Option<&Worktree> {
        RepositoryPart::worktree(&self.repository)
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
            repository: self.repository.repository_id().is_some(),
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
    /// The repository it belongs to; none for a space that manages the
    /// spaces of every repository.
    pub fn repository_id(&self) -> Option<&RepositoryId> {
        RepositoryPart::repository_id(&self.repository)
    }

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
        match self.repository.take() {
            Some(SpaceRepository {
                id,
                worktree: Some(worktree),
            }) => Ok(self
                .with_repository(SpaceRepository { id, worktree }, Nothing {})
                .0),
            repository => {
                self.repository = repository;
                Err(self)
            }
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
        let (mut space, SpaceRepository { id, worktree }, Nothing {}) =
            workspace.with_repository(None, Instead::default());
        space.repository = Some(SpaceRepository {
            id,
            worktree: Some(worktree),
        });
        space
    }
}
