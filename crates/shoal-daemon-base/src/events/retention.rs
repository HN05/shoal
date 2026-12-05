//! The expiry of journal events, whose retention `docs/design/daemon.md`
//! states.
use super::{EventItem, EventKind, newest};
use crate::log;
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::journal::{self, bound};

use anyhow::Result;
use rusqlite::Connection;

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
/// write.
pub async fn expire(store: &Store, retention: &dyn Retention) -> Result<()> {
    let gone = store.read(gone).await?;
    let expired = expired(gone, retention).await;
    let shoal_kept_from = UnixTime::now() - retention.of(None).await;
    for id in expired {
        loop {
            let space = id.clone();
            if !store
                .write(move |tx| journal::forget_space(tx, &space))
                .await?
            {
                break;
            }
        }
        store
            .write(move |tx| super::forget_started(tx, &id))
            .await?;
    }
    while (store)
        .write(move |tx| journal::forget_shoal_before(tx, shoal_kept_from))
        .await?
    {}
    Ok(())
}

/// A space whose journal reached the bound for the first time, with the
/// kind of event it passed it in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reached {
    pub space: SpaceId,
    pub kind: EventKind,
}

/// Drop each space's events past the journal's bound, a batch in each
/// write, and return the spaces that reached it for the first time. Each
/// pass that drops events logs it.
pub async fn bound(store: &Store) -> Result<Vec<Reached>> {
    let past = store
        .read_log(|db| bound::past_bound(db, bound::BOUND))
        .await?;
    let mut reached = Vec::new();
    for past in past {
        log!(
            "the journal of {} holds more than {} {} events; dropping the oldest {}",
            past.space,
            bound::BOUND,
            past.kind,
            past.dropped.len()
        );
        for batch in past.dropped.chunks(journal::BATCH as usize) {
            let batch = batch.to_vec();
            store.write(move |tx| bound::drop_past(tx, &batch)).await?;
        }
        let space = past.space.clone();
        if store
            .write(move |tx| bound::mark_reached(tx, &space))
            .await?
        {
            reached.push(Reached {
                space: past.space,
                kind: past.kind,
            });
        }
    }
    Ok(reached)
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
fn gone(db: &Connection) -> Result<Vec<Gone>> {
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
            Some(repository) if is_registered(db, &repository)? => Some(repository),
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

/// Whether the store still registers `repository`.
fn is_registered(db: &Connection, repository: &RepositoryId) -> Result<bool> {
    crate::store::exists(db, "SELECT 1 FROM repositories WHERE id=?1", [repository])
}

#[cfg(test)]
mod tests;
