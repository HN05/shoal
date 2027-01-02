use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path, PathBuf},
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    executions::{Copied, LastSession, StoppedAgent},
    files::{Attacher, FileSource, SessionCopy},
    model::{RemovedSpace, RestoredSpace},
    removal::{RemovalResult, UnsavedWork},
    repository::Selector,
    space_names::{SpaceName, SpaceSelector},
    time::UnixTime,
    transcripts::SessionFile,
};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::member_ids::MemberId;
use shoal_ids::move_tickets::MoveTicket;
use shoal_ids::space_ids::SpaceId;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Manifest {
    pub remote_url: Option<String>,
    #[serde(flatten)]
    pub space: PackagedSpace,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sessions: Option<Sessions>,
    /// The agents' session files, whose contents follow the manifest in
    /// this order, so their sessions continue on any machine.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub session_files: Vec<PackagedSessionFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<Copied>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carried: Vec<CarriedSpace>,
}

/// A session file of the packaged space `space`. Agents served over ACP
/// choose their session IDs, so files of two spaces can share one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PackagedSessionFile {
    pub space: SpaceId,
    #[serde(flatten)]
    pub file: SessionFile,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CarriedSpace {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_url: Option<String>,
    #[serde(flatten)]
    pub space: PackagedSpace,
    pub sessions: Sessions,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Carrying {
    #[default]
    Subtree,
    Selected(Vec<SpaceId>),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PackagedSpace {
    pub notice_sequence: crate::hub::notices::NoticeSequence,
    /// A commit of the default branch the bundle leaves out, which the
    /// importing repository fetches when it lacks it.
    #[serde(default)]
    pub prerequisite: Option<String>,
    /// The length of the Git bundle of a workspace's checkpoint, which
    /// follows the session files, the attached files and the bundles of the
    /// spaces before it; none when the default branch already has the
    /// checkpoint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<u64>,
    pub record: RemovedSpace,
    /// The files attached to the space and to the posts of its threads,
    /// whose contents follow the session files, space by space in this order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<PackagedFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watches: Option<PackedWatches>,
    /// The threads numbered in the space, in the shape their owner keeps
    /// them, which only a package of the same version reads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub threads: Vec<serde_json::Value>,
    /// What the source had heard of each other party of those threads. An
    /// importer that heard of a later state brings the threads to it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub heard: BTreeMap<SpaceId, crate::hub::notices::Heard>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PackagedFile {
    /// Its record's ID where it was packed, by which the posts that carry it
    /// name it.
    pub id: i64,
    /// Where its copy is below its space's attached files, which is the same
    /// on every machine.
    pub place: PathBuf,
    pub source: FileSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub bytes: u64,
    pub created_at: UnixTime,
    pub attached_by: Attacher,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionCopy>,
}

impl PackagedFile {
    /// A copy sits in a directory of its own, below the files attached with
    /// it.
    pub const PLACE_DEPTH: usize = 3;

    pub fn stays_in_its_space(&self) -> bool {
        let mut components = self.place.components();
        components.clone().count() == Self::PLACE_DEPTH
            && components.all(|component| matches!(component, Component::Normal(_)))
    }
}

/// The saved watches of a space with what each last saw, as `shoal-watches`
/// packs them. Only the same release reads them.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct PackedWatches(pub serde_json::Value);

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Sessions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<StoppedAgent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub last_sessions: Vec<LastSession>,
}

impl Sessions {
    pub fn reported(&self) -> impl Iterator<Item = (&crate::agent::Agent, &AgentSessionId)> {
        let stopped = self
            .agents
            .iter()
            .map(|agent| (&agent.record.agent, &agent.record.session));
        let last = self
            .last_sessions
            .iter()
            .map(|last| (&last.agent, &last.session));
        stopped
            .chain(last)
            .filter_map(|(agent, session)| Some((agent, session.as_ref()?)))
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ExportedSpace {
    pub manifest: Manifest,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PackageImport {
    pub package: PackageSource,
    pub parent: Option<SpaceSelector>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<Selector>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sessions: Option<bool>,
    #[serde(default, skip_serializing_if = "Claim::is_plain")]
    pub claim: Claim,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Claim {
    /// As any import does, so this machine's report of a space takes its
    /// ID over without a conflict; a hub that cannot be asked takes none,
    /// and a copy, which takes IDs of its own, claims nothing it had.
    #[default]
    Plain,
    /// For the move through the hub that delivers the package, by its
    /// ticket: the hub's claim of its own space commits the move, so one
    /// the hub refuses records nothing, as once the move's source settled
    /// the move without it.
    Move(MoveTicket),
    /// For the takeover of a space whose machine is offline, from the
    /// package the hub keeps of it, which the hub refuses once that machine
    /// is connected again.
    Takeover,
}

impl Claim {
    fn is_plain(&self) -> bool {
        *self == Self::Plain
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PackageSource {
    File(PathBuf),
    /// The bytes the client sends on the request's connection once the
    /// daemon's first reply asks for them, until it shuts its sending half.
    Stream,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ImportedPackage {
    pub restored: RestoredSpace,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carried: Vec<CarriedRecord>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum CarriedRecord {
    Recorded { name: SpaceName, space: SpaceId },
    Failed { name: SpaceName, error: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MoveDestination {
    Ssh(SshDestination),
    Machine(MachineDestination),
    File {
        path: PathBuf,
    },
    /// A directory, by its absolute path, that takes a new file per space,
    /// named after its ID.
    Directory {
        path: PathBuf,
    },
    Client {
        path: PathBuf,
    },
    Held,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SshDestination {
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shoal: Option<String>,
    pub resume: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MachineDestination {
    pub machine: String,
    /// The machine `machine` named once the daemon took the move. Each later
    /// step goes to it, though another machine come to have that name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<MemberId>,
    pub resume: bool,
}

impl MachineDestination {
    pub fn selector(&self) -> &str {
        self.member.as_ref().map_or(&self.machine, MemberId::as_str)
    }
}

impl MoveDestination {
    pub fn package(&self, id: &SpaceId, staging: &Path) -> PathBuf {
        match self {
            Self::File { path } | Self::Client { path } => path.clone(),
            Self::Directory { path } => path.join(package_name(id)),
            Self::Ssh(_) | Self::Machine(_) | Self::Held => staging.join(package_name(id)),
        }
    }

    pub fn stages_package(&self) -> bool {
        match self {
            Self::Ssh(_) | Self::Machine(_) | Self::Held => true,
            Self::File { .. } | Self::Directory { .. } | Self::Client { .. } => false,
        }
    }

    pub fn read_by_its_starter(&self) -> bool {
        matches!(self, Self::Held | Self::Client { .. })
    }

    pub fn machine(&self) -> Option<&str> {
        match self {
            Self::Ssh(destination) => Some(&destination.host),
            Self::Machine(destination) => Some(&destination.machine),
            Self::File { .. } | Self::Directory { .. } | Self::Client { .. } | Self::Held => None,
        }
    }
}

/// The name of the package file of the space `id`, after its ID, since
/// names repeat and may hold any character.
pub fn package_name(id: &SpaceId) -> String {
    format!("{id}.shoal")
}

pub fn held_copies(staging: &Path) -> PathBuf {
    staging.join("copies")
}

shoal_states::states!(
    /// How far a recorded move got, which tells a daemon restarted during
    /// it how to finish it.
    MovePhase {
        Waiting => "waiting",
        /// The move stops the agents and writes the package; nothing has
        /// left this machine.
        Packing => "packing",
        /// The package is written and goes to another machine, which may
        /// have imported it.
        Delivering => "delivering",
        /// Whether the joined machine it went to claimed the space is
        /// unknown until the hub settles the move.
        Settling => "settling",
        /// The destination has the package, so the spaces end here.
        Delivered => "delivered",
    }
);

/// A move of a space and those it carries, which the daemon records before
/// any agent stops and forgets once the move ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MoveRecord {
    pub space: SpaceId,
    pub destination: MoveDestination,
    /// The ticket a machine's claims of the package's spaces carry, for a
    /// move through the hub, which settling it there refuses.
    pub ticket: MoveTicket,
    pub carrying: Carrying,
    pub unsaved: UnsavedWork,
    pub phase: MovePhase,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub checkpoints: BTreeMap<SpaceId, CheckpointNumber>,
    /// The executions whose stopped work each space saved before the move
    /// stopped its agents, which a move that fails leaves stopped.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub saved_before: StoppedExecutions,
}

pub type StoppedExecutions = BTreeMap<SpaceId, BTreeSet<ExecutionId>>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MoveOrder {
    pub spaces: Vec<SpaceId>,
    pub destination: MoveDestination,
    pub recursive: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<CheckpointNumber>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consent: Option<Consent>,
    /// Whether it only checks its spaces and the consent ending them needs,
    /// moving none, as a move of several machines' spaces asks each
    /// machine before any of them ends.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub check_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Consent {
    Any,
    /// To what the question it asked lists, so a move that would end more
    /// by now asks again.
    Answered(String),
}

impl MoveOrder {
    pub fn carrying(&self) -> Carrying {
        match self.recursive {
            true => Carrying::Subtree,
            false => Carrying::Selected(self.spaces.clone()),
        }
    }

    pub fn consents_to(&self, question: &str) -> bool {
        match &self.consent {
            Some(Consent::Any) => true,
            Some(Consent::Answered(answered)) => answered == question,
            None => false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct MoveReport {
    pub moved: Vec<SpaceMoved>,
    pub failed: Vec<MoveFailure>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SpaceMoved {
    pub id: SpaceId,
    pub name: SpaceName,
    /// The ticket of its move, which what reads its package names when it
    /// ends the space; none for a copy or a removed space's record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket: Option<MoveTicket>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest: Option<Manifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removal: Option<RemovalResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrived: Option<Arrived>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Arrived {
    pub space: crate::model::Space,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queued: Vec<crate::model::QueueEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum ImportedMove {
    Arrived {
        arrived: Box<Arrived>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        carried: Vec<SpaceId>,
    },
    Recorded {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        carried: Vec<SpaceId>,
    },
    /// Nothing was recorded, for `error`, so the spaces stay where they
    /// were.
    Refused { error: String },
    /// The hub took this machine's claim, so the spaces are here, but
    /// opening them failed after it, for `error`.
    Failed { error: String },
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RemovedDelivery {
    pub exported: ExportedSpace,
    pub arrival: RecordArrival,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum RecordArrival {
    /// That machine recorded it, so this one forgot it, with the records it
    /// carried that that machine recorded too.
    Recorded,
    /// That machine recorded none of it, for `error`, so it stays here.
    Refused { error: String },
    /// Whether that machine claimed it is unknown, for `error`, until the
    /// hub settles that.
    Unknown { error: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DeferredMove {
    pub space: SpaceId,
}

shoal_states::states!(
    MoveSettled {
        Arrived => "arrived",
        Kept => "kept",
    }
);

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MoveFailure {
    pub id: SpaceId,
    pub name: SpaceName,
    pub error: String,
}
