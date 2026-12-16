//! Telling other machines what became of a space whose threads they keep,
//! such as its comments on their reviews. See `docs/design/reviews.md`.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::notices::{Notice, ThreadChange},
    threads::CloseCause,
};

use crate::{
    Spaces,
    daemon::{Daemon, Records},
    events,
    follow_ups::{FollowUp, FollowUps},
    model::Space,
    threads,
};
use anyhow::Result;
use shoal_protocol::events::EventKind;
use shoal_store::{Write, space_records};

pub(crate) fn record_change(
    tx: &Write<'_>,
    records: &dyn Records,
    opener: &SpaceId,
    change: ThreadChange,
) -> Result<FollowUps> {
    records.notices().record_notice(
        tx,
        Notice::Threads {
            order: None,
            opener: opener.clone(),
            change,
        },
    )
}

pub(crate) fn record_restore(
    tx: &Write<'_>,
    records: &dyn Records,
    opener: &SpaceId,
) -> Result<FollowUps> {
    let reopened = reopen_opened(tx, records, opener, CloseCause::Removal)?;
    let local = match records.notices().take_carried_completion(tx, opener) {
        Some(change) => apply_effect(tx, records, opener, change)?,
        None => FollowUps::default(),
    };
    let broadcast = record_change(tx, records, opener, ThreadChange::Restored)?;
    Ok(reopened.and(local).and(broadcast))
}

impl Spaces {
    /// Whether the space is disposable and no agent ever started in it, as a
    /// CI job's workspace: then it wrote no review and opened no thread on
    /// another machine. A failed read counts as a start.
    pub(crate) async fn wrote_nothing_elsewhere(&self, space: &Space) -> bool {
        space.disposable && matches!(self.agent_started(&space.id).await, Ok(false))
    }

    /// Whether an agent ever started in the space: the journal keeps every
    /// start while the space is recorded, and the space's record those
    /// before its restore here.
    pub(crate) async fn agent_started(&self, id: &SpaceId) -> Result<bool> {
        let id = id.clone();
        (self.store)
            .read(move |db| {
                let recorded = space_records::of(db.state(), &id);
                Ok(recorded.is_some_and(|space| space.agent_started)
                    || events::newest_of(db, &id, &[EventKind::AgentStarted])?.is_some())
            })
            .await
    }

    pub async fn apply_thread_change(
        &self,
        daemon: &dyn Daemon,
        order: u64,
        opener: SpaceId,
        change: ThreadChange,
    ) -> Result<()> {
        let records = self.records.clone();
        let follow_ups = self
            .store
            .write(move |tx| {
                change
                    .ordered(order)
                    .try_fold(FollowUps::default(), |pending, (number, step)| {
                        let follow_ups = apply_change(tx, &*records, &opener, number, step)?;
                        Ok(pending.and(follow_ups))
                    })
            })
            .await?;
        self.follow_up(daemon, follow_ups).await
    }

    /// Closes the threads the other machine's space opened here, and those
    /// it holds, telling their other openers. A removal also cancels its
    /// pending reviews here with their comments.
    pub async fn close_opened(
        &self,
        daemon: &dyn Daemon,
        opener: &SpaceId,
        cause: CloseCause,
    ) -> Result<()> {
        let (id, records) = (opener.clone(), self.records.clone());
        let follow_ups = (self.store)
            .write(move |tx| close_opened(tx, &*records, &id, cause))
            .await?;
        self.follow_up(daemon, follow_ups).await
    }
}

fn apply_change(
    tx: &Write<'_>,
    records: &dyn Records,
    opener: &SpaceId,
    number: u64,
    change: ThreadChange,
) -> Result<FollowUps> {
    if !records
        .notices()
        .take_thread_change(tx, opener, number, change)?
    {
        return Ok(FollowUps::default());
    }
    apply_effect(tx, records, opener, change)
}

fn apply_effect(
    tx: &Write<'_>,
    records: &dyn Records,
    opener: &SpaceId,
    change: ThreadChange,
) -> Result<FollowUps> {
    match change {
        ThreadChange::Completed => close_opened(tx, records, opener, CloseCause::Completion),
        ThreadChange::Removed { .. } => close_opened(tx, records, opener, CloseCause::Removal),
        ThreadChange::Undone => reopen_opened(tx, records, opener, CloseCause::Completion),
        ThreadChange::Restored => reopen_opened(tx, records, opener, CloseCause::Removal),
    }
}

fn reopen_opened(
    tx: &Write<'_>,
    records: &dyn Records,
    opener: &SpaceId,
    cause: CloseCause,
) -> Result<FollowUps> {
    let (_, reopening) = threads::reopen(tx, records.coordination(), opener, cause)?;
    Ok(FollowUps::call(FollowUp::Coordination(reopening)))
}

/// Closing the threads tells their other openers.
fn close_opened(
    tx: &Write<'_>,
    records: &dyn Records,
    opener: &SpaceId,
    cause: CloseCause,
) -> Result<FollowUps> {
    if cause == CloseCause::Removal {
        records.reviews().drop_pending_reviews(tx, opener)?;
    }
    let (_, closing) = threads::close(tx, records.coordination(), opener, cause)?;
    Ok(FollowUps::call(FollowUp::Coordination(closing)))
}

#[cfg(test)]
mod tests;
