use super::{Verdict, not_ready_verdict, ready_space};
use crate::model::Space;
use crate::space_state::Presence;
use crate::state::WorkspaceState;
use crate::time::UnixTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifecycleEvent {
    Remove,
    Restore,
    Move { again: bool },
    Absorb { force: bool },
    Receive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreStatus {
    Available,
    Live,
    Expired,
}

pub fn restore(expires_at: UnixTime, live: bool, now: UnixTime) -> RestoreStatus {
    if live {
        RestoreStatus::Live
    } else if expires_at <= now {
        RestoreStatus::Expired
    } else {
        RestoreStatus::Available
    }
}

pub fn reservable(state: WorkspaceState, awaiting_setup: bool) -> bool {
    matches!(state, WorkspaceState::Ready | WorkspaceState::Failed)
        || (state == WorkspaceState::Preparing && awaiting_setup)
}

pub fn absorb_done(space: &Space, done: bool, force: bool) -> anyhow::Result<()> {
    anyhow::ensure!(
        done || force,
        "not done: {}; finish the work with shoal done first, or pass --force to stop its agent and absorb it as it is",
        space.label()
    );
    Ok(())
}

impl LifecycleEvent {
    pub fn judge(self, space: &Space) -> Verdict {
        if matches!(self, Self::Move { again: false } | Self::Remove)
            && matches!(
                space.space_state.presence,
                Presence::Moving { .. } | Presence::Removing | Presence::Restoring
            )
        {
            return Verdict::Lacking(None);
        }
        match self {
            Self::Restore => return Verdict::Lacking(None),
            Self::Move { again: true } => return Verdict::CheckEffects,
            Self::Move { again: false } => return ready_space(space),
            Self::Absorb { force } => {
                if let Err(error) = absorb_done(space, space.done(), force) {
                    return Verdict::Refused(super::StateReason::Unfinished, error);
                }
            }
            Self::Remove | Self::Receive => {}
        }
        let Some(worktree) = space.worktree() else {
            return Verdict::Accepted;
        };
        if reservable(
            worktree.state,
            self == Self::Remove && worktree.preparation_waits.is_some(),
        ) {
            Verdict::Accepted
        } else if self == Self::Remove && worktree.state == WorkspaceState::Preparing {
            Verdict::CheckEffects
        } else {
            not_ready_verdict(space, worktree.state)
        }
    }
}
