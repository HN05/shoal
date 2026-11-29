//! What a move's row keeps as JSON: its destination without the kind a
//! column holds, the spaces it carries, the unsaved work it may delete, and
//! the checkpoints and stopped executions it recorded.
use anyhow::{Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{checkpoint_numbers::CheckpointNumber, space_ids::SpaceId};
use shoal_refs::CommitId;
use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::removal::UnsavedWork;
use crate::transfer::{
    Carrying, MachineDestination, MoveDestination, SshDestination, StoppedExecutions,
};

shoal_store::stored_record! {
    /// A move's destination without its kind, as its row keeps it.
    pub(super) DestinationRecord(StoredDestination) in space_moves.destination;
    samples = tests::destinations();
}

shoal_store::stored_record! {
    /// The spaces below a moved space that go with it.
    pub(super) CarryingRecord(StoredCarrying) in space_moves.carrying;
    samples = tests::carrying();
}

shoal_store::stored_record! {
    /// The unsaved work the caller let a move delete.
    pub(super) UnsavedRecord(StoredUnsaved) in space_moves.unsaved;
    samples = tests::unsaved();
}

shoal_store::stored_record! {
    /// The checkpoint a move's package holds of each workspace.
    pub(super) CheckpointsRecord(BTreeMap<SpaceId, CheckpointNumber>) in space_moves.checkpoints;
    samples = vec![[("work".into(), 3.into())].into(), BTreeMap::new()];
}

shoal_store::stored_record! {
    /// The executions whose stopped work each space saved before a move.
    pub(super) SavedBeforeRecord(StoppedExecutions) in space_moves.saved_before;
    samples = vec![[("work".into(), ["run-1".into()].into())].into(), BTreeMap::new()];
}

shoal_states::states!(
    /// The kind of a move's destination, which a query reads.
    DestinationKind {
        Ssh => "ssh",
        Machine => "machine",
        File => "file",
        Directory => "directory",
        Client => "client",
        Held => "held",
    }
);

/// What a destination of each kind holds besides its kind.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub(super) enum StoredDestination {
    Ssh(SshDestination),
    Machine(MachineDestination),
    /// A file or directory's absolute path.
    Path {
        path: PathBuf,
    },
    Held {},
}

impl StoredDestination {
    /// The record of `destination`, and its kind.
    pub(super) fn split(destination: &MoveDestination) -> (Self, DestinationKind) {
        match destination.clone() {
            MoveDestination::Ssh(ssh) => (Self::Ssh(ssh), DestinationKind::Ssh),
            MoveDestination::Machine(machine) => (Self::Machine(machine), DestinationKind::Machine),
            MoveDestination::File { path } => (Self::Path { path }, DestinationKind::File),
            MoveDestination::Directory { path } => {
                (Self::Path { path }, DestinationKind::Directory)
            }
            MoveDestination::Client { path } => (Self::Path { path }, DestinationKind::Client),
            MoveDestination::Held => (Self::Held {}, DestinationKind::Held),
        }
    }

    /// The destination of `kind` this record keeps.
    pub(super) fn destination(self, kind: DestinationKind) -> Result<MoveDestination> {
        Ok(match (kind, self) {
            (DestinationKind::Ssh, Self::Ssh(ssh)) => MoveDestination::Ssh(ssh),
            (DestinationKind::Machine, Self::Machine(machine)) => MoveDestination::Machine(machine),
            (DestinationKind::File, Self::Path { path }) => MoveDestination::File { path },
            (DestinationKind::Directory, Self::Path { path }) => {
                MoveDestination::Directory { path }
            }
            (DestinationKind::Client, Self::Path { path }) => MoveDestination::Client { path },
            (DestinationKind::Held, Self::Held {}) => MoveDestination::Held,
            (kind, record) => bail!("a move's {kind} destination keeps {record:?}"),
        })
    }
}

/// The spaces below a moved space that go with it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum StoredCarrying {
    /// Every space below it.
    Subtree,
    /// Only these.
    Selected(Vec<SpaceId>),
}

impl From<Carrying> for StoredCarrying {
    fn from(carrying: Carrying) -> Self {
        match carrying {
            Carrying::Subtree => Self::Subtree,
            Carrying::Selected(spaces) => Self::Selected(spaces),
        }
    }
}

impl From<StoredCarrying> for Carrying {
    fn from(carrying: StoredCarrying) -> Self {
        match carrying {
            StoredCarrying::Subtree => Self::Subtree,
            StoredCarrying::Selected(spaces) => Self::Selected(spaces),
        }
    }
}

/// The unsaved work the caller let a move delete.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum StoredUnsaved {
    Confirmed {
        files: bool,
        detached_head: Option<CommitId>,
        files_restorable: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        children: Option<Vec<SpaceId>>,
    },
    All,
}

impl From<UnsavedWork> for StoredUnsaved {
    fn from(unsaved: UnsavedWork) -> Self {
        match unsaved {
            UnsavedWork::Confirmed {
                files,
                detached_head,
                files_restorable,
                children,
            } => Self::Confirmed {
                files,
                detached_head,
                files_restorable,
                children,
            },
            UnsavedWork::All => Self::All,
        }
    }
}

impl From<StoredUnsaved> for UnsavedWork {
    fn from(unsaved: StoredUnsaved) -> Self {
        match unsaved {
            StoredUnsaved::Confirmed {
                files,
                detached_head,
                files_restorable,
                children,
            } => Self::Confirmed {
                files,
                detached_head,
                files_restorable,
                children,
            },
            StoredUnsaved::All => Self::All,
        }
    }
}

#[cfg(test)]
mod tests;
