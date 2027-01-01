use std::sync::Arc;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::journal::{
    self, bound,
    expiry::{Expired, Pruned, candidates},
};
use shoal_store::{State, Store};

use crate::{
    log,
    retention::{Periods, Retention},
    time::UnixTime,
};

pub struct Expiry {
    pub spaces: Vec<Expired>,
    pub shoal_kept_from: UnixTime,
}

pub async fn plan(state: Arc<State>, retention: &dyn Retention, now: UnixTime) -> Expiry {
    let mut periods = Periods::new(retention);
    let mut spaces = Vec::new();
    for removed in candidates(&state, now) {
        let period = periods.of(removed.repository()).await;
        spaces.extend(removed.expired(period, now));
    }
    Expiry {
        spaces,
        shoal_kept_from: now - periods.of(None).await,
    }
}

pub async fn forget_batch(store: &Store, space: &Expired) -> Result<Option<SpaceId>> {
    let space = space.clone();
    store
        .write(move |tx| {
            match space.forget_batch(tx, UnixTime::now())? {
                Pruned::Changed(id) => return Ok(Some(id)),
                Pruned::Finished(id) => super::started::forget(tx, &id),
                Pruned::Stale => {}
            }
            Ok(None)
        })
        .await
}

pub async fn expire_shoal(store: &Store, kept_from: UnixTime) -> Result<()> {
    while store
        .write(move |tx| journal::forget_shoal_before(tx, kept_from))
        .await?
    {}
    Ok(())
}

pub async fn bound(store: &Store) -> Result<Vec<bound::Reached>> {
    let past = store
        .read_log(|db| bound::past_bound(db, bound::BOUND))
        .await?;
    for past in past {
        log!(
            "the journal of {} holds more than {} {} events; dropping the oldest {}",
            past.space,
            bound::BOUND,
            past.kind,
            past.dropped.len()
        );
        for batch in past.batches(journal::BATCH as usize) {
            store.write(move |tx| bound::drop_past(tx, &batch)).await?;
        }
    }
    Ok(bound::unalerted(&store.state()))
}

pub async fn alerted(store: &Store, id: SpaceId) -> Result<()> {
    store
        .write(move |tx| {
            bound::mark_alerted(tx, &id);
            Ok(())
        })
        .await
}

#[cfg(test)]
mod tests;
