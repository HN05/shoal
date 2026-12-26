use crate::daemon::BelowElsewhere;
use crate::model::EventCause;
use crate::refusal::{Reason, Refusal};
use crate::space_processes::WorktreeTies;
use crate::stops::{HandoverHold, StopPolicy};
use crate::{
    cleanup::{Rule, Snapshot},
    removal::{InspectionPolicy, NOTHING, RemovalCheck, UnsavedWork},
};
use anyhow::{Result, ensure};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletedAncestor {
    pub id: SpaceId,
    pub name: SpaceName,
}

pub use shoal_protocol::target_checks::cleanup::Retention;

#[derive(Clone, Copy)]
pub enum Removal<'a> {
    Merged {
        head: &'a str,
    },
    Completed {
        head: &'a str,
        integrated: bool,
        cause: EventCause,
    },
    Manual {
        unsaved: &'a UnsavedWork,
        inspection: InspectionPolicy,
        release_holds: bool,
        taking: Option<&'a [SpaceId]>,
        /// The repository's removal holds the Git gate, under which no creation
        /// or setup starts, and waited for the creations under way to end.
        for_repository: bool,
        moved: Option<&'a BTreeMap<SpaceId, CheckpointNumber>>,
        /// The space lives on on another machine a move or a takeover gave it,
        /// so what other machines keep of it stays.
        lives_on: bool,
    },
    Automatic {
        snapshot: Snapshot,
        cause: EventCause,
    },
    Deleted,
    Retried {
        cause: EventCause,
        unused_only: bool,
        confirmed: Option<&'a [SpaceId]>,
    },
    UnderCompleted {
        ancestor: &'a CompletedAncestor,
    },
    Parent {
        cause: EventCause,
        refuse_holds: bool,
        confirmed: Option<&'a [SpaceId]>,
        moved: Option<&'a BTreeMap<SpaceId, CheckpointNumber>>,
        lives_on: bool,
        handovers: HandoverHold,
        /// Shoal announces the removal this one is part of.
        announced: bool,
        /// The removal this one is part of deletes any unsaved work.
        deletes_all_unsaved: bool,
    },
    Converted {
        to: ConvertedTo<'a>,
    },
    ForAll,
}

#[derive(Clone, Copy)]
pub enum ConvertedTo<'a> {
    Chat(Chat<'a>),
    Task(crate::model::SpaceTask),
}

#[derive(Clone, Copy)]
pub struct Chat<'a> {
    pub mode: &'a crate::config::modes::ModeName,
    pub narrowing: crate::config::permissions::PermissionsConfig,
    pub restart: Option<&'a shoal_ids::execution_ids::ExecutionId>,
}

impl<'a> Removal<'a> {
    pub fn ends_space(self) -> bool {
        !self.keeps_spaces() && !self.lives_on()
    }

    fn keeps_spaces(self) -> bool {
        matches!(self, Removal::Converted { .. } | Removal::ForAll)
    }

    pub(super) fn lives_on(self) -> bool {
        match self {
            Removal::Manual { lives_on, .. } | Removal::Parent { lives_on, .. } => lives_on,
            _ => false,
        }
    }

    pub fn below_elsewhere(self) -> Option<BelowElsewhere<'a>> {
        (!self.keeps_spaces()).then(|| BelowElsewhere {
            refuse_holds: self.refuses_holds(),
            confirmed: self.confirmed_children(),
            cause: self.root_cause(),
            announced: self.ends_announced(),
        })
    }

    pub(super) fn cause(self) -> EventCause {
        match self {
            Self::Manual {
                for_repository: true,
                ..
            } => EventCause::Repository,
            Self::Manual { .. } => EventCause::Manual,
            Self::Automatic { cause, .. } => cause,
            Self::Merged { .. } => EventCause::Pr,
            Self::Completed { cause, .. } => cause,
            Self::Deleted => EventCause::MissingDirectory,
            Self::Parent {
                cause: EventCause::Repository,
                ..
            } => EventCause::Repository,
            Self::Parent { .. } => EventCause::Parent,
            Self::UnderCompleted { .. } => EventCause::ParentCompletion,
            Self::Retried { cause, .. } => cause,
            Self::Converted { .. } | Self::ForAll => EventCause::Manual,
        }
    }

    pub(super) fn unsaved(self) -> &'a UnsavedWork {
        match self {
            Removal::Manual { unsaved, .. } => unsaved,
            Removal::Automatic { .. }
            | Removal::Deleted
            | Removal::Parent { .. }
            | Removal::UnderCompleted { .. }
            | Removal::Merged { .. }
            | Removal::Completed { .. }
            | Removal::Retried { .. }
            | Removal::Converted { .. }
            | Removal::ForAll => &NOTHING,
        }
    }

    pub fn inspection(self) -> InspectionPolicy {
        match self {
            Removal::Manual { inspection, .. } => inspection,
            Removal::Parent { .. }
            | Removal::UnderCompleted { .. }
            | Removal::Retried {
                unused_only: false, ..
            }
            | Removal::Converted { .. }
            | Removal::ForAll => InspectionPolicy::GitOnly,
            Removal::Retried {
                unused_only: true, ..
            }
            | Removal::Automatic { .. }
            | Removal::Deleted
            | Removal::Merged { .. }
            | Removal::Completed { .. } => InspectionPolicy::IncludeDirectoryProcesses,
        }
    }

    pub fn stop_policy(self) -> StopPolicy {
        match self {
            Removal::Manual { .. }
            | Removal::Merged { .. }
            | Removal::Completed { .. }
            | Removal::UnderCompleted { .. }
            | Removal::Parent { .. }
            | Removal::Retried { .. }
            | Removal::Converted { .. }
            | Removal::ForAll => StopPolicy::ForRemoval,
            Removal::Automatic { .. } | Removal::Deleted => StopPolicy::RequireCompleteProof,
        }
    }

    /// Automatic removal and its retries take only unused workspaces, so a
    /// process working in one is activity that retains it, while a program
    /// built there and left running elsewhere is not.
    pub(super) fn worktree_ties(self) -> WorktreeTies {
        match self {
            Removal::Automatic { .. }
            | Removal::Retried {
                unused_only: true, ..
            } => WorktreeTies::Programs,
            _ => WorktreeTies::All,
        }
    }

    pub(super) fn discards_archived_files(self) -> bool {
        matches!(
            self,
            Removal::Automatic {
                snapshot: Snapshot {
                    rule: Rule::Merged,
                    ..
                },
                ..
            } | Removal::Parent { .. }
                | Removal::UnderCompleted { .. }
                | Removal::Retried { .. }
                | Removal::Converted { .. }
                | Removal::ForAll
        )
    }

    pub(super) fn waits_for_grace(self) -> bool {
        match self {
            Removal::Merged { .. } | Removal::Completed { .. } | Removal::UnderCompleted { .. } => {
                true
            }
            Removal::Automatic { cause, .. } => {
                !matches!(cause, EventCause::DiskSpace | EventCause::Manual)
            }
            Removal::Manual { .. }
            | Removal::Deleted
            | Removal::Parent { .. }
            | Removal::Retried { .. }
            | Removal::Converted { .. }
            | Removal::ForAll => false,
        }
    }

    pub(super) fn carried_through(self) -> bool {
        match self {
            Removal::Manual {
                for_repository,
                moved,
                lives_on,
                ..
            } => !for_repository && moved.is_none() && !lives_on,
            Removal::Merged { .. }
            | Removal::Completed { .. }
            | Removal::Automatic { .. }
            | Removal::UnderCompleted { .. }
            | Removal::Retried { .. } => true,
            Removal::Deleted
            | Removal::Parent { .. }
            | Removal::Converted { .. }
            | Removal::ForAll => false,
        }
    }

    pub(super) fn unattended(self) -> bool {
        matches!(
            self,
            Removal::Automatic { .. }
                | Removal::Merged { .. }
                | Removal::Completed { .. }
                | Removal::UnderCompleted { .. }
        )
    }

    pub(super) fn converts(self) -> bool {
        matches!(self, Removal::Converted { .. })
    }

    pub(super) fn keeps_branch(self) -> bool {
        matches!(self, Removal::Converted { .. } | Removal::ForAll)
    }

    pub(super) fn takes_worktree_for_all(self) -> bool {
        matches!(
            self,
            Removal::Converted {
                to: ConvertedTo::Chat(_)
            }
        )
    }

    pub(super) fn keeps_agents_place(self) -> bool {
        self.converts()
    }

    pub(super) fn skips_stalled(self) -> bool {
        self.unattended() || matches!(self, Removal::Deleted | Removal::Retried { .. })
    }

    pub fn refuses_holds(self) -> bool {
        match self {
            Removal::Manual { release_holds, .. } => !release_holds,
            Removal::Parent { refuse_holds, .. } => refuse_holds,
            Removal::Converted { .. } | Removal::ForAll => true,
            _ => false,
        }
    }

    pub fn of_child(self) -> Removal<'a> {
        Removal::Parent {
            cause: match self {
                Removal::Parent { cause, .. } => cause,
                removal => removal.cause(),
            },
            refuse_holds: self.refuses_holds(),
            confirmed: self.confirmed_children(),
            moved: self.moved(),
            lives_on: self.lives_on(),
            handovers: self.handover_hold(),
            announced: self.ends_announced(),
            deletes_all_unsaved: self.deletes_all_unsaved(),
        }
    }

    fn deletes_all_unsaved(self) -> bool {
        match self {
            Removal::Parent {
                deletes_all_unsaved,
                ..
            } => deletes_all_unsaved,
            removal => *removal.unsaved() == UnsavedWork::All,
        }
    }

    /// Shoal announces this removal, or the one it is part of, so the ends
    /// of the agents it stops need no alert of their own.
    pub(super) fn ends_announced(self) -> bool {
        match self {
            Removal::Merged { .. }
            | Removal::Completed { .. }
            | Removal::UnderCompleted { .. }
            | Removal::Deleted => true,
            Removal::Parent { announced, .. } => announced,
            Removal::Automatic { .. } => self.announces_children(),
            Removal::Manual { .. }
            | Removal::Retried { .. }
            | Removal::Converted { .. }
            | Removal::ForAll => false,
        }
    }

    pub(super) fn handover_hold(self) -> HandoverHold {
        match self {
            Removal::Converted {
                to: ConvertedTo::Chat(_),
            }
            | Removal::Manual {
                for_repository: true,
                ..
            } => HandoverHold::Held,
            Removal::Parent { handovers, .. } => handovers,
            _ => HandoverHold::Free,
        }
    }

    /// The last check refuses a workspace that no longer has what its own
    /// keeps, which only the other machine has.
    pub(super) fn moved(self) -> Option<&'a BTreeMap<SpaceId, CheckpointNumber>> {
        match self {
            Removal::Manual { moved, .. } | Removal::Parent { moved, .. } => moved,
            _ => None,
        }
    }

    pub(super) fn confirmed_children(self) -> Option<&'a [SpaceId]> {
        match self {
            Removal::Manual {
                unsaved, taking, ..
            } => taking.or(unsaved.children()),
            Removal::Parent { confirmed, .. } | Removal::Retried { confirmed, .. } => confirmed,
            _ => None,
        }
    }

    pub(super) fn announces_children(self) -> bool {
        !matches!(
            self.root_cause(),
            EventCause::Manual | EventCause::Repository
        )
    }

    fn root_cause(self) -> EventCause {
        match self {
            Removal::Parent { cause, .. } => cause,
            removal => removal.cause(),
        }
    }

    pub(super) fn verify(self, check: &RemovalCheck, stage: Stage) -> Result<()> {
        self.verified(check, stage)
            .map_err(super::refused::as_refusal)
    }

    /// A replica keeps no record to restore, so a removal takes one with
    /// work its home lacks only once the user confirms deleting that work.
    /// Removing a space that reads it confirms only the space's own work, as
    /// its check shows no other.
    pub(super) fn verify_replica(self, check: &RemovalCheck, path: &Path) -> Result<()> {
        let unsaved = match self.deletes_all_unsaved() {
            true => &UnsavedWork::All,
            false => self.unsaved(),
        };
        let uncovered = unsaved.uncovered(check);
        ensure!(
            uncovered.is_empty(),
            Refusal::new(
                Reason::UnsavedWork,
                format!(
                    "the replica {} holds {}, which its home lacks; retaining it until that work is discarded there",
                    path.display(),
                    uncovered.join(" and ")
                )
            )
        );
        Ok(())
    }

    fn verified(self, check: &RemovalCheck, stage: Stage) -> Result<()> {
        match (self, stage) {
            (Removal::Completed { integrated, .. }, _) => {
                ensure!(
                    !check.dirty,
                    "workspace has uncommitted or untracked work; retaining it"
                );
                ensure!(
                    integrated || check.commits_kept(),
                    "workspace has commits neither pushed nor on the local default branch or the branch it builds on; retaining it"
                );
            }
            (Removal::Merged { .. }, _) => ensure!(
                !check.dirty,
                "workspace has uncommitted or untracked work; retaining it"
            ),
            (Removal::Automatic { snapshot, .. }, Stage::Initial) => ensure!(
                snapshot.rule.allows(check),
                "workspace is no longer {}",
                snapshot.rule.describe()
            ),
            (Removal::Automatic { snapshot, .. }, _) => ensure!(
                snapshot.rule.allows(check),
                "workspace changed {}",
                stage.change()
            ),
            (
                Removal::Retried {
                    unused_only: true, ..
                },
                _,
            ) => ensure!(
                check.unused(),
                "commands or processes work in the workspace; retaining it"
            ),
            (Removal::Manual { unsaved, .. }, Stage::Initial) => ensure!(
                unsaved.uncovered(check).is_empty(),
                Refusal::new(
                    Reason::UnsavedWork,
                    format!(
                        "removal would delete {}; confirm it or pass --yes",
                        unsaved.uncovered(check).join(" and ")
                    )
                )
            ),
            (Removal::Manual { unsaved, .. }, _) => ensure!(
                unsaved.uncovered(check).is_empty(),
                Refusal::new(
                    Reason::UnsavedWork,
                    format!(
                        "workspace changed {}; removal would delete {} as well",
                        stage.change(),
                        unsaved.uncovered(check).join(" and ")
                    )
                )
            ),
            (
                Removal::Deleted
                | Removal::Parent { .. }
                | Removal::UnderCompleted { .. }
                | Removal::Retried { .. }
                | Removal::Converted { .. }
                | Removal::ForAll,
                _,
            ) => {}
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(super) enum Stage {
    Initial,
    AfterStop,
    Final,
}

impl Stage {
    pub(super) fn change(self) -> &'static str {
        match self {
            Stage::Initial => "before removal",
            Stage::AfterStop => "while stopping commands",
            Stage::Final => "during removal hooks",
        }
    }
}

#[cfg(test)]
mod tests;
