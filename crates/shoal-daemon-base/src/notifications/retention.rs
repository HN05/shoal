//! The expiry of the user's alerts, whose retention
//! `docs/design/coordination.md` states.
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::{Read, State, Write};

use anyhow::Result;
use rusqlite::{Connection, params};

use super::{Notifications, USER};
use crate::{retention::Retention, time::UnixTime};

/// The repository of the space a notification is about, which exists or
/// Shoal can restore.
const REPOSITORY: &str = "COALESCE(
        (SELECT repository_id FROM spaces WHERE id=alerts.space_id),
        (SELECT repository_id FROM removed_spaces WHERE space_id=alerts.space_id))";

impl Notifications {
    /// Delete the notifications recorded longer ago than the retention of
    /// their space's repository, reading each repository's once.
    pub async fn expire(&self, retention: &dyn Retention) -> Result<()> {
        let repositories = self.store.read(repositories).await?;
        let now = UnixTime::now();
        let mut kept_from = Vec::new();
        for repository in repositories {
            let period = retention.of(repository.as_ref()).await;
            kept_from.push((repository, now - period));
        }
        self.store
            .write(move |tx| forget_before(tx, &kept_from))
            .await
    }
}

/// The registered repositories of the spaces notifications are about, with
/// none for those without one.
fn repositories(db: &Read<'_>) -> Result<Vec<Option<RepositoryId>>> {
    let mut registered: Vec<_> = (named(db)?.iter())
        .map(|repository| registered_of(db.state(), repository))
        .collect();
    registered.sort();
    registered.dedup();
    Ok(registered)
}

/// The repository each notification's space names, registered or not.
fn named(db: &Connection) -> Result<Vec<Option<RepositoryId>>> {
    Ok(db
        .prepare(&format!(
            "SELECT DISTINCT {REPOSITORY} FROM alerts WHERE recipient_id='{USER}'"
        ))?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// `repository` while it is registered, whose retention applies; none
/// takes the global retention.
fn registered_of(state: &State, repository: &Option<RepositoryId>) -> Option<RepositoryId> {
    (repository.clone()).filter(|id| shoal_store::repository(state, id).is_some())
}

/// Delete the notifications of each repository recorded before the time
/// given with it. Those of a repository that came up since are kept for the
/// next pass.
fn forget_before(tx: &Write<'_>, kept_from: &[(Option<RepositoryId>, UnixTime)]) -> Result<()> {
    let (state, named) = (tx.state(), named(tx)?);
    for (repository, time) in kept_from {
        let covered = (named.iter()).filter(|name| registered_of(&state, name) == *repository);
        for name in covered {
            tx.execute(
                &format!(
                    "DELETE FROM alerts
                        WHERE recipient_id='{USER}' AND created_at<?2 AND {REPOSITORY} IS ?1"
                ),
                params![name, time],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
