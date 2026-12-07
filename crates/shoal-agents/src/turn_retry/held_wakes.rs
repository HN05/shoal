//! Updates held back from waking an agent whose turn retry waits for a
//! limit to lift: a turn they started would fail as the last one did, so
//! they stay unread until the retry's message, or an alert from the user or
//! another agent, wakes the agent, and arrive with it.
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;

use super::RESET_MARGIN;
use crate::{Agents, messages, state::TurnFailure, time::UnixTime};

impl Agents {
    /// Whether the agent of the space `id` gets no wake for its updates
    /// for now: its turn retry waits for a limit to lift, and no alert from
    /// the user or another agent waits for it.
    pub async fn wakes_held(&self, id: &SpaceId) -> Result<bool> {
        let (id, now) = (id.to_owned(), UnixTime::now());
        self.store
            .read(move |db| {
                let party_waits = messages::party_alert_unread(db.state(), &id);
                Ok(!party_waits && waits_for_lift(db, &id, now)?)
            })
            .await
    }
}

/// Whether the space's turn retry, not delivered yet, waits at `now` for a
/// limit to lift.
fn waits_for_lift(db: &Connection, id: &SpaceId, now: UnixTime) -> Result<bool> {
    Ok(super::store::get(db, id)?.is_some_and(|recorded| waits_for_limit(&recorded, now)))
}

/// Whether `recorded`, not delivered yet, waits at `now` for a limit to
/// lift: for its key's limit until the retry is due, or for a rate limit's
/// known reset until [`RESET_MARGIN`] past it. After that, an update may
/// start a turn as the retry would.
fn waits_for_limit(recorded: &super::store::Recorded, now: UnixTime) -> bool {
    let retry = &recorded.retry;
    let waits = match retry.limit {
        Some(_) => retry.due_at > now,
        None => {
            retry.failure == TurnFailure::RateLimited
                && (retry.resets_at).is_some_and(|reset| reset > now - RESET_MARGIN)
        }
    };
    !recorded.delivered && waits
}

#[cfg(test)]
mod tests;
