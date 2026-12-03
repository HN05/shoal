//! The decisions of a repository directory's move: pure functions of where
//! it stands, its record and an event, which return its next state, what
//! its transaction changes and the step that follows.
use anyhow::{Result, bail};

use super::intent::MoveRecord;
use super::steps::MoveState;

/// What happens to a move: a step's result, or what resuming it found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// The directory reached its destination, renamed or copied whole.
    Moved,
    /// What the move's directories hold now.
    Found(Found),
    /// The step its state names ended.
    StepEnded,
}

/// What a move's directories hold, by the identities its record keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Found {
    /// The source is still the repository's directory.
    pub source: bool,
    /// The destination is the source directory, renamed.
    pub renamed: bool,
    /// The destination is the reserved directory, which a copy fills.
    pub reserved: bool,
}

/// What a decision changes, and the step the shell carries out after the
/// commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decision {
    pub next: Next,
    pub change: Option<Change>,
    pub effect: Option<Effect>,
}

/// Where the move goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Stay,
    Move(MoveState),
    /// It is over, its operation forgotten.
    Finish,
}

/// What the transaction changes besides the move's own state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Point the repository's records, and what other subsystems record
    /// inside its directory, at the destination.
    PointAtDestination,
    /// Return each workspace to the state the record keeps for it.
    RestoreStates,
}

/// The step that follows a decision, recorded as the state it moved to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Delete the destination while it is the reserved directory.
    RemoveDestination,
    /// Delete the source while it is the repository's directory, then
    /// reconnect the worktrees and carry the agents' trust over.
    Settle,
}

impl Decision {
    fn stay(effect: Option<Effect>) -> Self {
        Self {
            next: Next::Stay,
            change: None,
            effect,
        }
    }

    fn switch(effect: Option<Effect>) -> Self {
        Self {
            next: Next::Move(MoveState::Switched),
            change: Some(Change::PointAtDestination),
            effect,
        }
    }

    fn finish() -> Self {
        Self {
            next: Next::Finish,
            change: Some(Change::RestoreStates),
            effect: None,
        }
    }
}

/// How `event` changes the move of `record` that stands at `state`. Its
/// point of no return is the switch: until the records name the
/// destination, a source still in place rolls the move back. Nothing
/// deletes the destination unless the source is in place.
pub fn decide(state: MoveState, record: &MoveRecord, event: &Event) -> Result<Decision> {
    use MoveState::{Moving, RollingBack, Switched};
    Ok(match (state, event) {
        (Moving, Event::Moved) => Decision::switch(None),
        // The rename did not happen, or the copy is incomplete.
        (Moving, Event::Found(Found { source: true, .. })) => Decision {
            next: Next::Move(RollingBack),
            change: None,
            effect: Some(Effect::RemoveDestination),
        },
        (Moving, Event::Found(Found { renamed: true, .. })) => {
            Decision::switch(Some(Effect::Settle))
        }
        (Moving, Event::Found(_)) => bail!(
            "repository directory {} is neither in place nor at {}",
            record.source.display(),
            record.destination.display()
        ),
        (RollingBack, Event::Found(Found { source: true, .. })) => {
            Decision::stay(Some(Effect::RemoveDestination))
        }
        // A copy's destination may then hold the only copy.
        (RollingBack, Event::Found(_)) => bail!(
            "repository directory {} went missing while its move rolled back; restore it, \
             then run shoal repo move again",
            record.source.display()
        ),
        // A renamed directory carries the source's identity; a copy fills
        // the reserved one. Without either, the source may be the only
        // copy.
        (
            Switched,
            Event::Found(Found {
                renamed, reserved, ..
            }),
        ) if *renamed || *reserved => Decision::stay(Some(Effect::Settle)),
        (Switched, Event::Found(_)) => bail!(
            "repository directory {} is unavailable; restore it, then run shoal repo move again",
            record.destination.display()
        ),
        (RollingBack | Switched, Event::StepEnded) => Decision::finish(),
        (Moving, Event::StepEnded) | (RollingBack | Switched, Event::Moved) => Decision::stay(None),
    })
}

#[cfg(test)]
mod tests;
