use std::collections::BTreeMap;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::notices::{CarriedParty, Notice, ThreadChange},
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
    let carried = records.notices().take_carried(tx, opener);
    let reopened = match &carried {
        Some(parties) => reopen_on_arrival(tx, records, opener, parties)?,
        None => reopen_opened(tx, records, opener, CloseCause::Removal)?,
    };
    let local = match records.notices().take_carried_completion(tx, opener) {
        Some(change) => apply_effect(tx, records, opener, change)?,
        None => FollowUps::default(),
    };
    let caught_up = catch_up_carried(tx, records, opener, carried.unwrap_or_default())?;
    let broadcast = record_change(tx, records, opener, ThreadChange::Restored)?;
    Ok(reopened.and(local).and(caught_up).and(broadcast))
}

/// The threads a package carried here missed what this machine heard of
/// their other parties since the source packed them.
fn catch_up_carried(
    tx: &Write<'_>,
    records: &dyn Records,
    space: &SpaceId,
    parties: BTreeMap<SpaceId, CarriedParty>,
) -> Result<FollowUps> {
    let mut follow_ups = FollowUps::default();
    let later = (parties.into_iter()).filter(|(_, party)| party.changed);
    for (party, CarriedParty { state, .. }) in later {
        let outside = records.coordination();
        let caught_up = threads::carried::catch_up(tx, outside, (space, &party), state)?;
        follow_ups = follow_ups.and(FollowUps::call(FollowUp::Coordination(caught_up)));
    }
    Ok(follow_ups)
}

/// An arriving space's own threads came as their source left them, closings
/// by its other parties included, and a party removed where they come from
/// keeps them closed.
fn reopen_on_arrival(
    tx: &Write<'_>,
    records: &dyn Records,
    space: &SpaceId,
    parties: &BTreeMap<SpaceId, CarriedParty>,
) -> Result<FollowUps> {
    let gone = (parties.iter())
        .filter(|(_, party)| party.state.is_removed())
        .map(|(id, _)| id.clone())
        .collect();
    let outside = records.coordination();
    let cause = (space, CloseCause::Removal);
    let (_, reopening) = threads::reopen_on_arrival(tx, outside, cause, &gone)?;
    Ok(FollowUps::call(FollowUp::Coordination(reopening)))
}

impl Spaces {
    pub(crate) async fn wrote_nothing_elsewhere(&self, space: &Space) -> bool {
        space.disposable && matches!(self.agent_started(&space.id).await, Ok(false))
    }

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
