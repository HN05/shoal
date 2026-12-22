use shoal_protocol::subscriptions::{
    catch_up::{CatchUp, Delivery},
    cursors::Cursor,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Judgement {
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
pub fn judge(held: Option<&Cursor>, delivery: &Delivery) -> Judgement {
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
