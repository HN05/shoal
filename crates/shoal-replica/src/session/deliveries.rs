use shoal_protocol::{
    change_log::Sequence,
    subscriptions::{
        changes::{Change, Member},
        cursors::Cursor,
    },
};

use crate::catch_up::CatchUp;

/// What a peer sends of a source machine's state records.
#[derive(Debug, Clone)]
pub enum Delivery {
    /// Every record of the cursor's machine, as of the cursor.
    Snapshot {
        cursor: Cursor,
        members: Vec<Member>,
    },
    /// The changes of the cursor's machine numbered after `after` and
    /// through the cursor, in the cursor's log.
    Batch {
        after: Sequence,
        cursor: Cursor,
        changes: Vec<Change>,
    },
}

impl Delivery {
    pub fn cursor(&self) -> &Cursor {
        match self {
            Self::Snapshot { cursor, .. } | Self::Batch { cursor, .. } => cursor,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Judgement {
    Apply,
    /// The replica already holds what the delivery brings, or newer.
    Stale,
    /// The delivery does not continue the held cursor, so the replica asks
    /// again.
    Resync(CatchUp),
}

/// A batch applies only where it continues the held cursor in the same log.
/// It may overlap what the replica holds, since a peer sends each record's
/// latest value. A snapshot applies unless it is older than the cursor.
pub(crate) fn judge(held: Option<&Cursor>, delivery: &Delivery) -> Judgement {
    let cursor = delivery.cursor();
    let Some(held) = held.filter(|held| held.log == cursor.log) else {
        return match delivery {
            Delivery::Snapshot { .. } => Judgement::Apply,
            Delivery::Batch { .. } => Judgement::Resync(CatchUp::Snapshot(cursor.machine.clone())),
        };
    };
    match delivery {
        _ if cursor.sequence < held.sequence => Judgement::Stale,
        Delivery::Batch { after, .. } if *after > held.sequence => {
            Judgement::Resync(CatchUp::After(held.clone()))
        }
        Delivery::Snapshot { .. } | Delivery::Batch { .. } => Judgement::Apply,
    }
}

#[cfg(test)]
mod tests;
