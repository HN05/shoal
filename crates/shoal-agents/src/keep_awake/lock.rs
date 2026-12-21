//! Which lock the keep-awake loop holds under the level in effect.
//! `docs/design/power.md` says why `handover` holds the lid switch alone.
use shoal_protocol::keep_awake::KeepAwake;

use super::Work;
use crate::away::Presence;

/// Whether the platform's lid switch can be held apart from sleep. A closed
/// lid sleeps a Mac that is not in closed-display mode whatever its locks.
const LID_LOCK: bool = cfg!(not(target_os = "macos"));

/// What the keep-awake loop holds of the platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lock {
    None,
    /// The lid switch alone, so that a closed lid reads as the user walking
    /// away instead of sleeping the machine.
    Lid,
    /// Sleep, idle and the lid switch.
    Full,
}

impl std::fmt::Display for Lock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::None => "no lock",
            Self::Lid => "the lid lock",
            Self::Full => "the full lock",
        })
    }
}

/// What decides the lock under a level, before the loop reads what it
/// depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Wants {
    Lock(Lock),
    /// The full lock while agents have this work.
    Work(Work),
    /// The lid lock while this machine hands work over and a space has
    /// something to do.
    LidUntilHandedOver,
}

/// What decides the lock under `level` while the user is where `presence`
/// says.
pub(super) fn wants(level: KeepAwake, presence: Presence) -> Wants {
    match level {
        KeepAwake::Off => Wants::Lock(Lock::None),
        KeepAwake::Always => Wants::Lock(Lock::Full),
        KeepAwake::Handover if presence.handing_over => Wants::Lock(Lock::Full),
        // Once a hand-over finished, what stayed, such as a space no machine
        // could take, must not hold a laptop awake in a bag.
        KeepAwake::Handover if presence.handed_over || !LID_LOCK => Wants::Lock(Lock::None),
        KeepAwake::Handover => Wants::LidUntilHandedOver,
        KeepAwake::Finish if presence.away => Wants::Work(Work::Turns),
        KeepAwake::Finish | KeepAwake::Work => Wants::Work(Work::TurnsAndWatches),
    }
}

#[cfg(test)]
mod tests;
