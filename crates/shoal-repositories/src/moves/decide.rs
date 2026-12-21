use anyhow::{Result, bail};

use super::intent::MoveRecord;
use super::steps::MoveState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Renamed or copied whole.
    Moved,
    Found(Found),
    StepEnded,
}

/// What the move's directories hold, by the identities its record keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Found {
    pub source: bool,
    pub renamed: bool,
    /// A copy fills the reserved directory.
    pub reserved: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decision {
    pub next: Next,
    pub change: Option<Change>,
    pub effect: Option<Effect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Stay,
    Move(MoveState),
    Finish,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Point the repository's records, and what other subsystems record
    /// inside its directory, at the destination.
    PointAtDestination,
    RestoreStates,
}

/// Recorded as the state it moved to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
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

/// Its point of no return is the switch: until the records name the
/// destination, a source still in place rolls the move back. Nothing deletes
/// the destination unless the source is in place.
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
