//! The expiry of the user's alerts, whose retention
//! `docs/design/coordination.md` states.
use rusqlite::OptionalExtension;
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::{Read, State, Write};

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;

use super::Notifications;
use crate::{alerts, retention::Retention, time::UnixTime};

impl Notifications {
    /// Delete the notifications recorded longer ago than the retention of
    /// their space's repository, reading each repository's once.
    pub async fn expire(&self, retention: &dyn Retention) -> Result<()> {
        let repositories = self.store.read(repositories).await?;
        let now = UnixTime::now();
        let mut kept_from: HashMap<Option<RepositoryId>, UnixTime> = HashMap::new();
        for repository in repositories.values().cloned().collect::<HashSet<_>>() {
            let period = retention.of(repository.as_ref()).await;
            kept_from.insert(repository, now - period);
        }
        self.store
            .write(move |tx| {
                forget_before(tx, &repositories, &kept_from);
                Ok(())
            })
            .await
    }
}

/// The registered repository of each space the user's alerts are about,
/// which exists or Shoal can restore, none for a space without one and for
/// no space.
fn repositories(db: &Read<'_>) -> Result<HashMap<Option<SpaceId>, Option<RepositoryId>>> {
    let mut removed =
        db.prepare_cached("SELECT repository_id FROM removed_spaces WHERE space_id=?1")?;
    let mut repositories = HashMap::new();
    for kept in alerts::of_recipient(db.state(), None) {
        let space = kept.space_id.clone();
        if repositories.contains_key(&space) {
            continue;
        }
        let named = match &space {
            Some(id) => {
                match shoal_store::spaces::named(db.state(), id).and_then(|named| named.repository)
                {
                    Some(repository) => Some(repository),
                    None => removed
                        .query_row([id], |row| row.get(0))
                        .optional()?
                        .flatten(),
                }
            }
            None => None,
        };
        repositories.insert(space, registered_of(db.state(), &named));
    }
    Ok(repositories)
}

/// `repository` while it is registered, whose retention applies; none
/// takes the global retention.
fn registered_of(state: &State, repository: &Option<RepositoryId>) -> Option<RepositoryId> {
    (repository.clone()).filter(|id| shoal_store::repository(state, id).is_some())
}

/// Delete the notifications recorded before the time `kept_from` gives
/// the repository of their space, as `repositories` found it. Those of a
/// space whose repository was not found then are kept for the next pass.
fn forget_before(
    tx: &Write<'_>,
    repositories: &HashMap<Option<SpaceId>, Option<RepositoryId>>,
    kept_from: &HashMap<Option<RepositoryId>, UnixTime>,
) {
    let state = tx.state();
    let expired = (alerts::of_recipient(&state, None).into_iter()).filter(|kept| {
        let repository = repositories.get(&kept.space_id);
        let from = repository.and_then(|repository| kept_from.get(repository));
        from.is_some_and(|from| kept.created_at < *from)
    });
    alerts::delete(tx, expired.map(|kept| kept.id));
}

#[cfg(test)]
mod tests;
