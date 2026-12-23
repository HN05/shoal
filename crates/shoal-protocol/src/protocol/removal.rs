use super::{Forwarding, Target};
use crate::removal::UnsavedWork;
use crate::space_names::SpaceSelector;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::move_tickets::MoveTicket;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum QueuedLaunches {
    /// Cancel them, as `shoal stop` does, so no agent starts in a workspace
    /// the user stopped.
    Cancel,
    /// Leave them queued, as `shoal daemon stop` and `shoal repo move` do,
    /// which start the stopped work again later.
    Keep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UntrackedProcesses {
    /// Stop them, as `shoal stop` does, other than process `requester` and
    /// the processes that started it.
    Stop {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        requester: Option<u32>,
    },
    /// Leave them running, as `shoal repo move` does, which starts only the
    /// stopped agents and commands again.
    Keep,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HeldPackageOf {
    Copy,
    /// That of the move this ticket names, and of no later move of the
    /// space.
    Move(MoveTicket),
}

/// The removal of a space on another machine that takes the spaces below it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Above {
    pub cause: crate::model::EventCause,
    /// Shoal announces it, so the ends of the agents it stops need no alert.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub announced: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RemovalMethod {
    StopTargets,
    StopSpace {
        space: SpaceSelector,
        #[serde(default)]
        acknowledge_unproven: bool,
        launches: QueuedLaunches,
        processes: UntrackedProcesses,
    },
    /// Refuse now what stopping `space` would refuse, so that a batch
    /// checks every target before stopping any.
    CheckStop {
        space: SpaceSelector,
    },
    /// Stop the untracked processes of `space` that `selection` takes,
    /// other than process `requester` and the processes that started it.
    StopProcesses {
        space: SpaceSelector,
        selection: crate::processes::Selection,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        requester: Option<u32>,
    },
    CheckRemoval {
        space: SpaceSelector,
        #[serde(default)]
        include_changes: bool,
    },
    /// Remove `space` after the spaces below it, deleting only the
    /// `unsaved` work the caller saw.
    RemoveSpace {
        space: SpaceSelector,
        unsaved: UnsavedWork,
        /// Leave the spaces the user holds, as when the removal of a space
        /// above it on another machine came from a space's process.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        keep_user_holds: bool,
        /// The removal of the space above it on another machine, which
        /// records this removal as its child.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        above: Option<Above>,
    },
    /// Remove `space` as `RemoveSpace` does, answering once removal has
    /// reserved it and passed its checks. The rest goes on in the
    /// background.
    StartRemoval {
        space: SpaceSelector,
        unsaved: UnsavedWork,
    },
    AbsorbSpace(Box<crate::absorb::Absorb>),
    /// Remove `worktree` for every space with access to it, once a
    /// checkpoint keeps its unsaved files. The agent that works there moves
    /// to the repository's checkout. Answers with
    /// [`super::Body::WorktreeGoes`].
    RemoveWorktree {
        worktree: crate::model::WorktreeSelector,
    },
    /// Open the worktree removed for every space that `worktree` names
    /// again from its record, giving each space left its access back.
    /// Answers with [`super::Body::RestoredWorktree`].
    RestoreWorktree {
        worktree: crate::model::WorktreeSelector,
    },
    Cleanup {
        dry_run: bool,
        #[serde(flatten)]
        selection: crate::cleanup::Selection,
    },
    RemovedSpaces,
    RemovedSpace {
        space: SpaceSelector,
        parent: Option<SpaceSelector>,
    },
    LocateRemovedSpace {
        space: SpaceSelector,
    },
    RestoreSpace {
        space: SpaceSelector,
        parent: Option<SpaceSelector>,
    },
    DropRestoredSessions {
        space: SpaceSelector,
    },
    /// Write the removal record of `space`, with those of the spaces its
    /// removal took that `carrying` carries, to the new file `file`. The
    /// record stays here.
    ExportRemovedSpace {
        space: SpaceSelector,
        file: std::path::PathBuf,
        #[serde(default)]
        carrying: crate::transfer::Carrying,
    },
    /// Write a copy of a space, with copies of the spaces below it that
    /// `carrying` carries, to the new file `file`, leaving them running. A
    /// workspace is copied at its checkpoint `checkpoint`, or at a new one.
    CopySpace {
        space: SpaceSelector,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        checkpoint: Option<shoal_ids::checkpoint_numbers::CheckpointNumber>,
        file: std::path::PathBuf,
        #[serde(default)]
        carrying: crate::transfer::Carrying,
    },
    /// Record the move of `space` and the spaces below it that `carrying`
    /// carries to `destination`, then stop their agents and write their
    /// package. The move may delete the `unsaved` work the caller saw. The
    /// spaces stay here until [`Self::EndMovedSpace`].
    ExportMovingSpace {
        space: SpaceSelector,
        unsaved: UnsavedWork,
        destination: crate::transfer::MoveDestination,
        #[serde(default)]
        carrying: crate::transfer::Carrying,
        /// Pack again under the move's record, as only the move's finisher
        /// does; any other move of a space with one is refused.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        again: bool,
        /// The move's ticket, which its later steps name and its
        /// destination's claims carry.
        ticket: MoveTicket,
        worker: String,
    },
    /// End `space` here with the spaces below it that its move `ticket`
    /// carries, once the destination has their package. The move ends
    /// either way. Refused for another move of the space.
    EndMovedSpace {
        space: SpaceSelector,
        ticket: MoveTicket,
        /// The operation whose worker ends it, which the daemon started;
        /// none for the command or machine that read its package, whose
        /// end the daemon claims the move for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        worker: Option<String>,
    },
    /// Forget the failed move `ticket` of `space`, which stays here for
    /// `reason`, answering with the executions whose work its spaces saved
    /// when the move stopped their agents. Another move of the space stays.
    AbandonMove {
        space: SpaceSelector,
        reason: String,
        ticket: MoveTicket,
        worker: String,
    },
    /// Import a package another Shoal exported. Once the whole package
    /// checks out, its spaces are recorded as removed here and its own space
    /// opens again.
    ImportPackage(Box<crate::transfer::PackageImport>),
    /// Deliver the package of the move `ticket` of `space` to the machine
    /// it goes to, through the hub. Refused when it is unknown whether that
    /// machine claimed the space.
    DeliverMove {
        space: SpaceSelector,
        ticket: MoveTicket,
        worker: String,
    },
    DeliverCopy {
        space: SpaceSelector,
        destination: crate::transfer::MachineDestination,
    },
    /// The package of `space` held here for what started its move or
    /// copy, which `of` names. Answered with its size, then its bytes on the
    /// request's connection.
    ReadHeldPackage {
        space: SpaceSelector,
        of: HeldPackageOf,
    },
    /// Give back the move `ticket` of `space`, whose package the machine
    /// that started it could not take. `space` stays here, its agents'
    /// restores queued. Another move of the space stays.
    ReleaseHeldMove {
        space: SpaceSelector,
        ticket: MoveTicket,
    },
    /// Ask the hub whether the machine the move `ticket` of `space` goes to
    /// claimed the space. When it did not, it no longer can.
    SettleMove {
        space: SpaceSelector,
        ticket: MoveTicket,
        worker: String,
    },
    TakenRecords {
        space: SpaceSelector,
        #[serde(default)]
        carrying: crate::transfer::Carrying,
    },
    /// Deliver the removal record of `space`, with those of the spaces its
    /// removal took that `carrying` carries, to the machine `destination`
    /// names. Their claims at the hub carry `ticket`. This machine forgets
    /// the records that machine recorded.
    DeliverRemovedSpace {
        space: SpaceSelector,
        destination: crate::transfer::MachineDestination,
        #[serde(default)]
        carrying: crate::transfer::Carrying,
        ticket: MoveTicket,
    },
    /// Settle at the hub the move `ticket` of the removal records of
    /// `space` and `carried` to `machine`, whose arrival it could not
    /// report. This machine forgets each record that machine claimed.
    SettleRemovedMove {
        space: SpaceSelector,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        carried: Vec<shoal_ids::space_ids::SpaceId>,
        machine: String,
        ticket: MoveTicket,
    },
    /// Take the package of a move that another machine sends on the
    /// request's connection once the first reply asks for it, and continue
    /// its spaces here as `shoal restore --from -` does. Their claims at the
    /// hub carry `ticket`, which a copy lacks. With `removed`, the package
    /// holds removal records, which are only recorded here.
    ReceiveMove {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ticket: Option<MoveTicket>,
        resume: bool,
        from: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        removed: bool,
    },
}

impl RemovalMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::CheckRemoval { .. }
            | Self::CheckStop { .. }
            | Self::RemovedSpaces
            | Self::RemovedSpace { .. }
            | Self::LocateRemovedSpace { .. } => true,
            Self::StopTargets
            | Self::StopSpace { .. }
            | Self::StopProcesses { .. }
            | Self::RemoveSpace { .. }
            | Self::StartRemoval { .. }
            | Self::AbsorbSpace(_)
            | Self::RemoveWorktree { .. }
            | Self::RestoreWorktree { .. }
            | Self::Cleanup { .. }
            | Self::RestoreSpace { .. }
            | Self::DropRestoredSessions { .. }
            | Self::ExportRemovedSpace { .. }
            | Self::CopySpace { .. }
            | Self::ExportMovingSpace { .. }
            | Self::EndMovedSpace { .. }
            | Self::AbandonMove { .. }
            | Self::ImportPackage(_)
            | Self::DeliverMove { .. }
            | Self::DeliverCopy { .. }
            | Self::ReadHeldPackage { .. }
            | Self::ReleaseHeldMove { .. }
            | Self::SettleMove { .. }
            | Self::TakenRecords { .. }
            | Self::DeliverRemovedSpace { .. }
            | Self::SettleRemovedMove { .. }
            | Self::ReceiveMove { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::CheckRemoval { .. }
            | Self::CheckStop { .. }
            | Self::RemovedSpaces
            | Self::RemovedSpace { .. }
            | Self::LocateRemovedSpace { .. }
            | Self::StopTargets
            | Self::TakenRecords { .. } => true,
            Self::StopSpace { .. }
            | Self::StopProcesses { .. }
            | Self::RemoveSpace { .. }
            | Self::StartRemoval { .. }
            | Self::AbsorbSpace(_)
            | Self::RemoveWorktree { .. }
            | Self::RestoreWorktree { .. }
            | Self::Cleanup { .. }
            | Self::RestoreSpace { .. }
            | Self::DropRestoredSessions { .. }
            | Self::ExportRemovedSpace { .. }
            | Self::CopySpace { .. }
            | Self::ExportMovingSpace { .. }
            | Self::EndMovedSpace { .. }
            | Self::AbandonMove { .. }
            | Self::ImportPackage(_)
            | Self::DeliverMove { .. }
            | Self::DeliverCopy { .. }
            | Self::ReadHeldPackage { .. }
            | Self::ReleaseHeldMove { .. }
            | Self::SettleMove { .. }
            | Self::DeliverRemovedSpace { .. }
            | Self::SettleRemovedMove { .. }
            | Self::ReceiveMove { .. } => false,
        }
    }
}

impl RemovalMethod {
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::StopSpace { .. } => Forwarding::Queued,
            Self::CheckStop { .. }
            | Self::StopProcesses { .. }
            | Self::CheckRemoval { .. }
            | Self::RemoveSpace { .. }
            | Self::StartRemoval { .. }
            | Self::EndMovedSpace { .. }
            | Self::ReleaseHeldMove { .. }
            | Self::RemovedSpace { .. }
            | Self::RestoreSpace { .. } => Forwarding::Online,
            // Raw bytes follow its answer, which only a duplex stream carries.
            Self::ReceiveMove { .. } | Self::ReadHeldPackage { .. } => Forwarding::Duplex,
            Self::StopTargets
            | Self::AbsorbSpace(_)
            | Self::RemoveWorktree { .. }
            | Self::RestoreWorktree { .. }
            | Self::Cleanup { .. }
            | Self::RemovedSpaces
            | Self::LocateRemovedSpace { .. }
            | Self::DropRestoredSessions { .. }
            | Self::ExportRemovedSpace { .. }
            | Self::CopySpace { .. }
            | Self::ExportMovingSpace { .. }
            | Self::AbandonMove { .. }
            | Self::ImportPackage(_)
            | Self::DeliverMove { .. }
            | Self::DeliverCopy { .. }
            | Self::SettleMove { .. }
            | Self::TakenRecords { .. }
            | Self::DeliverRemovedSpace { .. }
            | Self::SettleRemovedMove { .. } => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::StopSpace { space, .. }
            | Self::CheckStop { space }
            | Self::StopProcesses { space, .. }
            | Self::CheckRemoval { space, .. }
            | Self::RemoveSpace { space, .. }
            | Self::StartRemoval { space, .. }
            | Self::CopySpace { space, .. }
            | Self::ExportMovingSpace { space, .. }
            | Self::EndMovedSpace { space, .. }
            | Self::AbandonMove { space, .. }
            | Self::DeliverMove { space, .. }
            | Self::DeliverCopy { space, .. }
            | Self::ReleaseHeldMove { space, .. }
            | Self::SettleMove { space, .. } => Some(Target::Space(space)),
            // A removed space's record exports where it is kept.
            Self::ReadHeldPackage { space, .. } => Some(Target::Removable(space)),
            Self::AbsorbSpace(absorb) => Some(Target::Space(&absorb.space)),
            Self::RemovedSpace { space, .. } | Self::RestoreSpace { space, .. } => {
                Some(Target::Record(space))
            }
            Self::DropRestoredSessions { .. }
            | Self::ExportRemovedSpace { .. }
            | Self::TakenRecords { .. }
            | Self::DeliverRemovedSpace { .. }
            | Self::SettleRemovedMove { .. } => None,
            // It asks the machine that keeps the record itself.
            Self::LocateRemovedSpace { .. } => None,
            // The hub sends it to the machine a move goes to.
            Self::ReceiveMove { .. }
            | Self::StopTargets
            | Self::Cleanup { .. }
            | Self::RemovedSpaces
            | Self::ImportPackage(_) => None,
            // A worktree lies on this machine, outside every space.
            Self::RemoveWorktree { .. } | Self::RestoreWorktree { .. } => None,
        }
    }
}
