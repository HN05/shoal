use shoal_protocol::{
    change_log::Sequence,
    subscriptions::{catch_up::CatchUp, cursors::LogId},
};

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
