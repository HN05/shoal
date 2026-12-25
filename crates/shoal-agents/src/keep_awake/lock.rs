use shoal_protocol::keep_awake::KeepAwake;

use super::Work;
use crate::away::Presence;

/// A closed lid sleeps a Mac that is not in closed-display mode whatever its
/// locks.
const LID_LOCK: bool = cfg!(not(target_os = "macos"));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lock {
    None,
    /// Lets a closed lid read as the user walking away instead of sleeping the
    /// machine.
    Lid,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Wants {
    Lock(Lock),
    Work(Work),
    LidUntilHandedOver,
}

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
