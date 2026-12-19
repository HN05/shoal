//! Removal policy: who removes a space, what that removal checks at each
//! stage, and what keeps a space from every unattended removal.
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

/// The nearest space above a space whose completion with cleanup takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletedAncestor {
    pub id: SpaceId,
    pub name: SpaceName,
}

pub use shoal_protocol::target_checks::cleanup::Retention;

/// Decides how strict the checks are.
#[derive(Clone, Copy)]
pub enum Removal<'a> {
    /// Stops tracked agents without waiting for them to go idle.
    Merged { head: &'a str },
    /// All commits must already be kept, unless another branch has them
    /// under other commits.
    Completed {
        head: &'a str,
        integrated: bool,
        cause: EventCause,
    },
    /// Work no branch or remote keeps needs the user's consent. A workspace
    /// process's request also leaves the user's holds in place.
    Manual {
        unsaved: &'a UnsavedWork,
        inspection: InspectionPolicy,
        release_holds: bool,
        /// The only spaces it may take first, when the caller narrows what
        /// `unsaved` confirms.
        taking: Option<&'a [SpaceId]>,
        /// The space goes with its repository. That removal holds the Git
        /// gate, under which no creation or setup starts, and waited for the
        /// creations under way to end.
        for_repository: bool,
        /// By workspace, when the removal ends a space another machine
        /// imported.
        moved: Option<&'a BTreeMap<SpaceId, CheckpointNumber>>,
        /// It ends the space here only. The space lives on on another
        /// machine a move or a takeover gave it, so what other machines keep
        /// of it stays.
        lives_on: bool,
    },
    /// Idle, merged or disk-space cleanup, or the user's request to clean
    /// up. Only safe, unchanged spaces may go.
    Automatic {
        snapshot: Snapshot,
        cause: EventCause,
    },
    /// The directory was deleted outside Shoal. Forgets the workspace and
    /// releases what it owned, keeping its branch.
    Deleted,
    /// Another attempt at a removal for `cause` that passed its first
    /// checks and then failed or stopped. The space goes as with its
    /// parent's removal: a worktree goes with its unsaved files once a
    /// checkpoint keeps them. One of automatic cleanup, `unused_only`, still
    /// takes only a worktree nothing works in.
    Retried {
        cause: EventCause,
        unused_only: bool,
        /// The spaces below it a manual removal's caller confirmed.
        confirmed: Option<&'a [SpaceId]>,
    },
    /// An ancestor's completion with cleanup takes the space whatever its own
    /// work, while it stands. A worktree goes with its unsaved files once a
    /// checkpoint keeps them.
    UnderCompleted { ancestor: &'a CompletedAncestor },
    /// Nothing about the space keeps it. A worktree goes with its unsaved
    /// files once a checkpoint keeps them. The fields are the parent
    /// removal's.
    Parent {
        cause: EventCause,
        refuse_holds: bool,
        confirmed: Option<&'a [SpaceId]>,
        moved: Option<&'a BTreeMap<SpaceId, CheckpointNumber>>,
        lives_on: bool,
        handovers: HandoverHold,
    },
    /// The worktree goes once a checkpoint keeps its unsaved files. Its
    /// branch, its record under the kind it becomes and the spaces below
    /// it stay. The user's holds refuse it.
    Converted { to: ConvertedTo<'a> },
    /// `shoal worktree rm` of a worktree no space works in: it goes for
    /// every space with access once a checkpoint keeps its unsaved files,
    /// and no space goes with it. As for a conversion, its branch stays and
    /// a worktree that builds on it refuses it. The user's holds on its
    /// worker or on a space that holds it refuse it.
    ForAll,
}

/// What a workspace becomes once a conversion removed its worktree.
#[derive(Clone, Copy)]
pub enum ConvertedTo<'a> {
    /// A chat in the repository's checkout.
    Chat(Chat<'a>),
    /// The task space its task waits in again, as a CI job's whose claim
    /// gave way before the job started.
    Task(crate::model::SpaceTask),
}

/// The chat a workspace becomes: its mode, the permissions given to its
/// agent and the execution its agent restarts as there, if it has one.
#[derive(Clone, Copy)]
pub struct Chat<'a> {
    pub mode: &'a crate::config::modes::ModeName,
    pub narrowing: crate::config::permissions::PermissionsConfig,
    pub restart: Option<&'a shoal_ids::execution_ids::ExecutionId>,
}

impl<'a> Removal<'a> {
    /// A conversion keeps the space, and so does the end here of one that
    /// lives on on another machine. `shoal worktree rm` takes none.
    pub fn ends_space(self) -> bool {
        !self.keeps_spaces() && !self.lives_on()
    }

    /// A conversion keeps its space and the spaces below it, and `shoal
    /// worktree rm` takes no space.
    fn keeps_spaces(self) -> bool {
        matches!(self, Removal::Converted { .. } | Removal::ForAll)
    }

    pub(super) fn lives_on(self) -> bool {
        match self {
            Removal::Manual { lives_on, .. } | Removal::Parent { lives_on, .. } => lives_on,
            _ => false,
        }
    }

    /// As of the children here. None for a removal that keeps them.
    pub fn below_elsewhere(self) -> Option<BelowElsewhere<'a>> {
        (!self.keeps_spaces()).then(|| BelowElsewhere {
            refuse_holds: self.refuses_holds(),
            confirmed: self.confirmed_children(),
            cause: self.root_cause(),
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
            // A space below one its repository's removal takes goes with the
            // repository too.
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
    /// built there and left running elsewhere is not. The others stop both.
    pub(super) fn worktree_ties(self) -> WorktreeTies {
        match self {
            Removal::Automatic { .. }
            | Removal::Retried {
                unused_only: true, ..
            } => WorktreeTies::Programs,
            _ => WorktreeTies::All,
        }
    }

    /// Merged cleanup, an ancestor's completion, a parent's removal, a
    /// retry, a conversion and `shoal worktree rm` remove unsaved files once
    /// a checkpoint keeps them.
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

    /// Unattended removals wait out the grace period, except to free disk
    /// space. A user's request does not.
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

    /// Whether Shoal carries the removal through once it passes its first
    /// checks, retrying it until the space goes. A parent's removal is
    /// carried through as its parent's is, and the sweep forgets a deleted
    /// directory on every pass. A conversion and `shoal worktree rm` keep the
    /// space, and the removals for a repository or a move end with them.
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

    /// Unattended removals retain a space that is held or has a thread that
    /// waits, whenever it was recorded. A user's request and its parent's
    /// removal override them.
    pub(super) fn unattended(self) -> bool {
        matches!(
            self,
            Removal::Automatic { .. }
                | Removal::Merged { .. }
                | Removal::Completed { .. }
                | Removal::UnderCompleted { .. }
        )
    }

    /// Keeps the workspace's record, as a space without a worktree, and the
    /// spaces below it.
    pub(super) fn converts(self) -> bool {
        matches!(self, Removal::Converted { .. })
    }

    /// The worktree goes but its branch stays, so a worktree that builds on
    /// the branch refuses it.
    pub(super) fn keeps_branch(self) -> bool {
        matches!(self, Removal::Converted { .. } | Removal::ForAll)
    }

    /// A conversion to a chat removes the worktree for every space with
    /// access to it, as `shoal worktree rm` asks, and a removal record
    /// keyed by the worktree keeps it.
    pub(super) fn takes_worktree_for_all(self) -> bool {
        matches!(
            self,
            Removal::Converted {
                to: ConvertedTo::Chat(_)
            }
        )
    }

    /// A conversion's stop keeps the agent's place, where the chat it makes
    /// restarts the agent.
    pub(super) fn keeps_agents_place(self) -> bool {
        self.converts()
    }

    /// The cleanup sweep, which makes such removals, skips spaces in a
    /// stalled directory.
    pub(super) fn skips_stalled(self) -> bool {
        self.unattended() || matches!(self, Removal::Deleted | Removal::Retried { .. })
    }

    /// A workspace process's manual removal leaves the user's holds in
    /// place, below the space too.
    pub fn refuses_holds(self) -> bool {
        match self {
            Removal::Manual { release_holds, .. } => !release_holds,
            Removal::Parent { refuse_holds, .. } => refuse_holds,
            Removal::Converted { .. } | Removal::ForAll => true,
            _ => false,
        }
    }

    /// A removal the user asked for is theirs, not the parent's, whatever its
    /// children.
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
        }
    }

    /// Whether it runs within a hold of the conversions' hand-overs: a
    /// conversion to a chat and a repository's removal take them first, and
    /// the removals of the spaces they take run within.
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

    /// By workspace. The last check refuses a workspace that no longer has
    /// what its own keeps, which only the other machine has.
    pub(super) fn moved(self) -> Option<&'a BTreeMap<SpaceId, CheckpointNumber>> {
        match self {
            Removal::Manual { moved, .. } | Removal::Parent { moved, .. } => moved,
            _ => None,
        }
    }

    /// The only ones a manual removal takes. `None` takes whatever is below.
    pub(super) fn confirmed_children(self) -> Option<&'a [SpaceId]> {
        match self {
            Removal::Manual {
                unsaved, taking, ..
            } => taking.or(unsaved.children()),
            Removal::Parent { confirmed, .. } | Removal::Retried { confirmed, .. } => confirmed,
            _ => None,
        }
    }

    /// The user hears of the children of any removal they did not ask for,
    /// themselves or through the space's repository.
    pub(super) fn announces_children(self) -> bool {
        !matches!(
            self.root_cause(),
            EventCause::Manual | EventCause::Repository
        )
    }

    /// Its own, or for a child's, the cause of the removal of the space
    /// above it.
    fn root_cause(self) -> EventCause {
        match self {
            Removal::Parent { cause, .. } => cause,
            removal => removal.cause(),
        }
    }

    /// Automatic removal needs a safe worktree, and its retries an unused
    /// one, manual removal consent to delete unsaved work. Each error is a
    /// [refusal](super::refused).
    pub(super) fn verify(self, check: &RemovalCheck, stage: Stage) -> Result<()> {
        self.verified(check, stage)
            .map_err(super::refused::as_refusal)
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

/// Removal rechecks at each stage, after operations that can change the
/// space.
#[derive(Clone, Copy)]
pub(super) enum Stage {
    Initial,
    AfterStop,
    /// Once the spaces below are gone and, in a worktree, its removal hooks
    /// ran, just before the space goes.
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
