//! The expiry of journal events, whose retention `docs/design/daemon.md`
//! states.
use super::{EventItem, EventKind, newest};
use crate::log;
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::Read;
use shoal_store::journal::{self, bound};

use anyhow::Result;

use crate::{
    retention::{Periods, Retention},
    store::Store,
    time::UnixTime,
};
use shoal_ids::space_ids::SpaceId;

/// A space that is gone, with its repository and when it went.
struct Gone {
    id: SpaceId,
    repository_id: Option<RepositoryId>,
    removed_at: UnixTime,
}

/// Forget the events of each space gone for longer than its `retention`,
/// and Shoal's own events older than the global retention, a batch in each
/// write, and return the spaces whose events it forgot.
pub async fn expire(store: &Store, retention: &dyn Retention) -> Result<Vec<SpaceId>> {
    let gone = store.read(gone).await?;
    let expired = expired(gone, retention).await;
    let shoal_kept_from = UnixTime::now() - retention.of(None).await;
    for id in &expired {
        loop {
            let space = id.clone();
            if !store
                .write(move |tx| journal::forget_space(tx, &space))
                .await?
            {
                break;
            }
        }
        let id = id.clone();
        store
            .write(move |tx| {
                super::started::forget(tx, &id);
                Ok(())
            })
            .await?;
    }
    while (store)
        .write(move |tx| journal::forget_shoal_before(tx, shoal_kept_from))
        .await?
    {}
    Ok(expired)
}

/// Drop each space's events past the journal's bound, a batch in each
/// write, and return the spaces whose user has not heard yet that they
/// reached it. Each pass that drops events logs it.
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

/// Record that the user heard that the space `id` reached the bound.
pub async fn alerted(store: &Store, id: SpaceId) -> Result<()> {
    store
        .write(move |tx| {
            bound::mark_alerted(tx, &id);
            Ok(())
        })
        .await
}

/// The IDs of the `gone` spaces whose retention after their removal has
/// passed, reading each repository's retention once.
async fn expired(gone: Vec<Gone>, retention: &dyn Retention) -> Vec<SpaceId> {
    let now = UnixTime::now();
    let mut periods = Periods::new(retention);
    let mut expired = Vec::new();
    for space in gone {
        if space.removed_at + periods.of(space.repository_id.as_ref()).await <= now {
            expired.push(space.id);
        }
    }
    expired
}

/// The spaces with events that are gone without a removal record or
/// unexpired attached files, each with when it was removed, or recorded
/// last when its removal is not in the journal. A space whose repository
/// is no longer registered takes the global retention.
fn gone(db: &Read<'_>) -> Result<Vec<Gone>> {
    let mut gone = Vec::new();
    for id in journal::gone_spaces(db)? {
        let last = match newest(db, &id, Some(&[EventKind::Removed]))? {
            Some(removal) => Some(removal),
            None => newest(db, &id, None)?,
        };
        let Some((repository, removed_at)) = last.as_ref().and_then(repository_and_time) else {
            continue;
        };
        let repository_id = match repository {
            Some(repository) if shoal_store::repository(db.state(), &repository).is_some() => {
                Some(repository)
            }
            _ => None,
        };
        gone.push(Gone {
            id,
            repository_id,
            removed_at,
        });
    }
    Ok(gone)
}

/// The repository of the space whose event `item` is, and when it was
/// recorded; none for a gap.
fn repository_and_time(item: &EventItem) -> Option<(Option<RepositoryId>, UnixTime)> {
    match item {
        EventItem::Event(event) => Some((event.details.repository_id.clone(), event.created_at)),
        EventItem::File(event) => Some((event.details.repository_id.clone(), event.created_at)),
        EventItem::Shoal(event) => Some((None, event.created_at)),
        EventItem::Gap { .. } => None,
    }
}

#[cfg(test)]
mod tests;
