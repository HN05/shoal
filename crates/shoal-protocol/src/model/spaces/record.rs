use super::super::{
    AgentStatus, Asleep, Completion, ReviewMark, SpaceHold, SpaceLinks, Workspace, Worktree,
    WorktreeRef,
};
use super::{RefWorktree, SpaceRef, SpaceTask};
use crate::config::modes::ModeName;
use crate::config::permissions::PermissionsConfig;
use crate::space_names::SpaceName;
use crate::space_state::SpaceState;
use crate::state::AgentState;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_selectors::Selector;
use std::path::{Path, PathBuf};

/// A space's JSON gives `repository_id` and its worktree's fields beside its
/// own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(bound(serialize = "R: RepositoryPart", deserialize = "R: RepositoryPart"))]
#[schemars(bound = "R: RepositoryPart")]
pub struct Space<R: RepositoryPart = Option<SpaceRepository>> {
    #[serde(default, skip_serializing_if = "crate::labels::Labels::is_empty")]
    #[schemars(with = "Vec<String>")]
    pub labels: crate::labels::Labels,
    pub id: SpaceId,
    /// Unique among the spaces that exist; freed when it goes.
    #[serde(default)]
    pub number: SpaceNumber,
    pub name: SpaceName,
    /// The repository it belongs to, with its worktree there; none for a
    /// space that manages the spaces of every repository.
    #[serde(flatten, with = "repository_part")]
    #[schemars(with = "R::Schema")]
    pub repository: R,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModeName>,
    #[serde(default, skip_serializing_if = "PermissionsConfig::is_empty")]
    pub narrowing: PermissionsConfig,
    #[serde(default)]
    pub links: SpaceLinks,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub review: Vec<ReviewMark>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holds: Vec<SpaceHold>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<crate::progress::Progress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sleep: Option<crate::state::Sleep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake_at: Option<crate::time::UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asleep: Option<Asleep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart: Option<super::super::AgentRestart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completion: Option<Completion>,
    #[serde(default)]
    pub disposable: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    pub started_at: crate::time::UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmp_dir: Option<PathBuf>,
    #[serde(default)]
    pub parent: Option<SpaceRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<SpaceRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accesses: Vec<super::super::WorktreeAccess>,
    pub workdir: Workdir,
    /// The worktree's own state is its `state` field.
    pub space_state: SpaceState,
    /// What its processes used at the latest usage sample, where a list
    /// or status shows it: in a workspace, or in a CI job's task space.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<super::super::WorkspaceUsage>,
    /// The CI job the runner runs in it, where a list or status shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<Box<super::super::QueuedJob>>,
    #[serde(flatten)]
    pub instead: R::Instead,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpaceRepository<W = Option<Worktree>> {
    pub id: RepositoryId,
    pub worktree: W,
}

impl SpaceRepository {
    pub fn without_worktree(id: RepositoryId) -> Self {
        Self { id, worktree: None }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Instead {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<SpaceTask>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Nothing {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Workdir {
    Worktree(WorktreeRef),
    Checkout { path: PathBuf },
    RootDir { path: PathBuf },
}

impl Workdir {
    pub fn path(&self) -> &Path {
        match self {
            Self::Worktree(WorktreeRef { path, .. })
            | Self::Checkout { path }
            | Self::RootDir { path } => path,
        }
    }

    pub fn worktree(&self) -> Option<&WorktreeRef> {
        match self {
            Self::Worktree(worktree) => Some(worktree),
            Self::Checkout { .. } | Self::RootDir { .. } => None,
        }
    }

    pub fn root_dir(&self) -> Option<&Path> {
        match self {
            Self::RootDir { path } => Some(path),
            Self::Worktree(_) | Self::Checkout { .. } => None,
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

    pub fn label(&self) -> String {
        crate::space_names::label(self.number, &self.name)
    }

    pub fn done(&self) -> bool {
        self.space_state.work.done.is_some()
    }

    /// Its accesses to worktrees other than the one its agent works in.
    pub fn accesses_elsewhere(&self) -> impl Iterator<Item = &super::super::WorktreeAccess> {
        let own = self.workdir.worktree().map(|own| &own.id);
        (self.accesses.iter()).filter(move |access| Some(&access.worktree.id) != own)
    }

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
            labels,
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
            accesses,
            workdir,
            space_state,
            usage,
            job,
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
            labels,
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
            accesses,
            workdir,
            space_state,
            usage,
            job,
            instead,
        };
        (space, own, own_instead)
    }
}

impl<R: RepositoryPart> std::fmt::Display for Space<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let selector = Selector::from(self.number);
        write!(f, "{selector} ({})", self.name)
    }
}

pub trait RepositoryPart: std::fmt::Debug + Clone + PartialEq + Sized {
    type Schema: JsonSchema;

    type Instead: std::fmt::Debug
        + Clone
        + Default
        + PartialEq
        + Serialize
        + serde::de::DeserializeOwned
        + JsonSchema;

    fn repository_id(&self) -> Option<&RepositoryId>;

    fn worktree(&self) -> Option<&Worktree>;

    fn task(instead: &Self::Instead) -> Option<SpaceTask>;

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

    fn task(_: &Nothing) -> Option<SpaceTask> {
        None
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

    fn task(instead: &Instead) -> Option<SpaceTask> {
        instead.task
    }
}

/// A space's repository in its JSON: `repository_id`, with the worktree's
/// fields beside it for a space that has one.
mod repository_part {
    use super::{RepositoryId, RepositoryPart, Worktree};
    use schemars::JsonSchema;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use serde_json::{Map, Value};

    #[derive(JsonSchema)]
    #[serde(untagged)]
    #[expect(clippy::large_enum_variant, reason = "only its schema is read")]
    pub enum Optional {
        Worktree(WithWorktree),
        Bare(Bare),
    }

    #[derive(JsonSchema)]
    #[serde(untagged)]
    pub enum Owned {
        Worktree(WithWorktree),
    }

    #[derive(JsonSchema)]
    #[expect(dead_code, reason = "only its schema is read")]
    pub struct WithWorktree {
        repository_id: RepositoryId,
        #[serde(flatten)]
        worktree: Worktree,
    }

    #[derive(JsonSchema)]
    #[expect(dead_code, reason = "only its schema is read")]
    pub struct Bare {
        repository_id: Option<RepositoryId>,
    }

    #[derive(Deserialize)]
    struct Read {
        repository_id: Option<RepositoryId>,
        #[serde(flatten)]
        fields: Map<String, Value>,
    }

    /// The fields only a worktree has and always gives, any of which makes
    /// the space's JSON hold one.
    const WORKTREE_FIELDS: [&str; 3] = ["path", "state", "checkout"];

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
    pub fn worktree(&self) -> Option<&Worktree> {
        RepositoryPart::worktree(&self.repository)
    }

    pub fn task(&self) -> Option<SpaceTask> {
        R::task(&self.instead)
    }

    pub fn space_ref(&self) -> SpaceRef {
        SpaceRef {
            id: self.id.clone(),
            name: self.name.clone(),
            worktree: (self.worktree()).map(|worktree| RefWorktree {
                branch: worktree.branch().cloned(),
            }),
        }
    }
}

impl Space {
    pub fn repository_id(&self) -> Option<&RepositoryId> {
        RepositoryPart::repository_id(&self.repository)
    }

    pub fn to_workspace(&self) -> Option<Workspace> {
        self.clone().into_workspace().ok()
    }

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
