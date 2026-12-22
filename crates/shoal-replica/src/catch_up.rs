use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    change_log::Sequence,
    subscriptions::cursors::{Cursor, LogId},
};

/// What a replica asks of a source machine's state records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatchUp {
    /// The changes numbered after the cursor.
    After(Cursor),
    /// Every record of the machine.
    Snapshot(Option<MemberId>),
}

impl CatchUp {
    pub fn machine(&self) -> Option<&MemberId> {
        match self {
            Self::After(cursor) => cursor.machine.as_ref(),
            Self::Snapshot(machine) => machine.as_ref(),
        }
    }
}

/// How a peer numbers the changes of a source machine it serves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Served {
    pub log: LogId,
    /// The peer has forgotten the machine's removals numbered up to here.
    pub expired_through: Sequence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// The changes numbered after this sequence number.
    After(Sequence),
    Snapshot,
}

/// A cursor resumes only in the peer's own log, and only where the peer
/// still knows every removal after it.
pub fn answer(catch_up: &CatchUp, served: &Served) -> Answer {
    match catch_up {
        CatchUp::After(cursor)
            if cursor.log == served.log && cursor.sequence >= served.expired_through =>
        {
            Answer::After(cursor.sequence)
        }
        CatchUp::After(_) | CatchUp::Snapshot(_) => Answer::Snapshot,
    }
}

#[cfg(test)]
mod tests;
