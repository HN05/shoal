//! A worktree's identity, and the access spaces have to it.
use crate::space_names::SpaceName;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_ids::worktree_ids::{WorktreeId, WorktreeNumber};
use shoal_refs::BranchName;
use std::path::PathBuf;

/// A worktree another record refers to, with where it is and its branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorktreeRef {
    pub id: WorktreeId,
    #[serde(default)]
    pub number: WorktreeNumber,
    pub path: PathBuf,
    /// None for a worktree at a commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<BranchName>,
}

impl WorktreeRef {
    /// How text for people names it, as in `worktree 3`.
    pub fn label(&self) -> String {
        format!("worktree {}", self.number)
    }
}

/// A removed worktree its restore opened again, with what went wrong on the
/// way.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RestoredWorktree {
    pub worktree: WorktreeRef,
    /// The space that works there again, whose setup is still to run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<Box<super::Space>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub returning: Option<ReturningWorker>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// The space that worked in a restored worktree and moves back into it from
/// a fork of its agent's session: at once when its agent was stopped, else
/// once its agent's turn ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReturningWorker {
    pub number: SpaceNumber,
    pub name: SpaceName,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub after_turn: bool,
}

/// Who sets a worktree up: `workspace` is the worktree as the space that
/// runs its setup reaches it, and `worktree` is what that space's
/// preparation names, none when the space works there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WorktreeSetup {
    pub workspace: Box<super::Workspace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<WorktreeId>,
    /// The worktree's home, where the space is, when the machine asked had
    /// to ask it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<crate::hub::Machine>,
}

/// A worktree a request names: by its number, which a command takes as
/// `w12` or `12`, or by its ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeSelector {
    Number(WorktreeNumber),
    Id(WorktreeId),
}

impl std::str::FromStr for WorktreeSelector {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> anyhow::Result<Self> {
        let digits = text.strip_prefix('w').unwrap_or(text);
        if let Ok(number) = digits.parse::<WorktreeNumber>() {
            return Ok(Self::Number(number));
        }
        anyhow::ensure!(
            !text.is_empty() && !text.contains(char::is_whitespace),
            "{text:?} names no worktree; pass its number, as w12"
        );
        Ok(Self::Id(WorktreeId::from(text.to_owned())))
    }
}

impl std::fmt::Display for WorktreeSelector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Number(number) => write!(f, "w{number}"),
            Self::Id(id) => write!(f, "{id}"),
        }
    }
}

/// The command that runs the setup of worktree `number` on `machine`, which
/// has the worktree or a replica of it, else where it is found.
pub fn setup_command(number: WorktreeNumber, machine: Option<&crate::hub::Machine>) -> String {
    match machine {
        Some(machine) => format!(
            "shoal setup w{number} --machine {}",
            machine_argument(machine)
        ),
        None => format!("shoal setup w{number}"),
    }
}

/// The machine's name as one shell word, else its ID for a name no shell
/// quotes.
fn machine_argument(machine: &crate::hub::Machine) -> String {
    shlex::try_quote(&machine.name)
        .map_or_else(|_| machine.id.to_string(), std::borrow::Cow::into_owned)
}

/// A worktree another names, such as the base a worktree builds on, with
/// the spaces that write it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WrittenWorktree {
    #[serde(flatten)]
    pub worktree: WorktreeRef,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub writers: Vec<Writer>,
}

impl WrittenWorktree {
    /// The space that commands about it act through until they take a
    /// worktree: the first that writes it.
    pub fn writer(&self) -> Option<&Writer> {
        self.writers.first()
    }

    /// Its number, branch and writers, as text for people names it:
    /// `3 on fix-login, written by s12 fix-login`.
    pub fn described(&self) -> String {
        let worktree = &self.worktree;
        let on = match &worktree.branch {
            Some(branch) => format!("{} on {branch}", worktree.number),
            None => worktree.number.to_string(),
        };
        let writers: Vec<String> = self.writers.iter().map(Writer::label).collect();
        match writers.is_empty() {
            true => on,
            false => format!("{on}, written by {}", writers.join(", ")),
        }
    }
}

shoal_states::states!(
    /// What a space may do in a worktree it has access to: read its files,
    /// or also change them and act there.
    Access {
        Read => "read",
        Write => "write",
    }
);

/// A space's hold on a worktree, which keeps the worktree from cleanup.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorktreeHold {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// A space's access to a worktree, and its hold on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorktreeAccess {
    pub worktree: WorktreeRef,
    pub access: Access,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<WorktreeHold>,
    /// The spaces with write access to the worktree, which commands about
    /// it name until they take a worktree.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub writers: Vec<Writer>,
}

impl WorktreeAccess {
    /// How text for people names the worktree: by the spaces that write
    /// it, else by its number.
    pub fn name(&self) -> String {
        match self.writers.is_empty() {
            true => self.worktree.label(),
            false => {
                let names: Vec<&str> = self
                    .writers
                    .iter()
                    .map(|writer| writer.name.as_str())
                    .collect();
                names.join(", ")
            }
        }
    }

    /// The worktree, where it is and the spaces that write it, as text for
    /// people lists it: `worktree 3 at /work/fix, of s12 fix`.
    pub fn described(&self) -> String {
        let worktree = &self.worktree;
        let at = format!("{} at {}", worktree.label(), worktree.path.display());
        let writers: Vec<String> = self.writers.iter().map(Writer::label).collect();
        match writers.is_empty() {
            true => at,
            false => format!("{at}, of {}", writers.join(", ")),
        }
    }
}

/// A worktree with the spaces that have access to it, as `shoal worktree ls`
/// lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ListedWorktree {
    pub worktree: WorktreeRef,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accessors: Vec<WorktreeAccessor>,
}

/// A worktree whose directory a command enters, with the space that acts in
/// it there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EnteredWorktree {
    pub space: SpaceId,
    pub worktree: WorktreeRef,
}

/// A space's access to a worktree, as `shoal worktree read` or `write` left
/// it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GivenAccess {
    pub worktree: WorktreeRef,
    pub accessor: WorktreeAccessor,
}

/// A space with access to a listed worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorktreeAccessor {
    pub id: SpaceId,
    pub number: SpaceNumber,
    pub name: SpaceName,
    pub access: Access,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<WorktreeHold>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub works_there: bool,
}

impl WorktreeAccessor {
    pub fn label(&self) -> String {
        crate::space_names::label(self.number, &self.name)
    }
}

/// A space with write access to a worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Writer {
    pub id: SpaceId,
    pub number: SpaceNumber,
    pub name: SpaceName,
}

impl Writer {
    /// Its number with its name, as text that names it does.
    pub fn label(&self) -> String {
        crate::space_names::label(self.number, &self.name)
    }
}

#[cfg(test)]
mod tests;

/// The worktree a machine asks its home a replica of, and the access a space
/// gets to the replica.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AskedReplica {
    /// Read access to the worktree a space works in.
    OfSpace(crate::space_names::SpaceSelector),
    OfWorktree {
        worktree: WorktreeId,
        access: AskedAccess,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AskedAccess {
    /// Write access where the caller gives it without an approval, else read
    /// access.
    Widest,
    Exactly {
        access: Access,
        hold: bool,
    },
}

/// What a worktree's home answers a machine that asks for a replica of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SentReplica {
    pub worktree: WorktreeId,
    /// The access the space gets to the replica.
    pub access: Access,
    /// None when that machine has a replica of it already.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<ReplicaSnapshot>,
}

/// The home's worktree as it was when the home sent its commits to the
/// machine that makes the replica.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReplicaSnapshot {
    /// The URL a machine without the repository clones it from.
    pub origin: String,
    pub number: WorktreeNumber,
    /// The space working there or holding it, whose name the replica takes.
    pub name: SpaceName,
    pub head: shoal_refs::CommitId,
    /// None for a worktree at a commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<BranchName>,
    /// The commit over `head` with the home's uncommitted and untracked
    /// files, which came in the commits it sent.
    pub files: shoal_refs::CommitId,
    /// The home's sequence number of the changes `files` holds.
    pub synced: crate::file_sync::Version,
}
