use std::{path::Path, time::Duration};

use anyhow::Result;
use futures_util::future::join_all;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::Repository;

use crate::Repositories;

/// A checkout on a stalled volume holds up one pass no longer.
const READ_LIMIT: Duration = Duration::from_secs(30);

/// Startup waits on a checkout's origin no longer, well within the time a
/// client waits for the daemon.
const STARTUP_READ_LIMIT: Duration = Duration::from_secs(3);

/// What a read of a checkout's origin found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Read {
    /// The origin's URL, or none for a checkout without one.
    Found(Option<String>),
    Failed,
}

impl Repositories {
    /// Record every registered repository's origin, as a hub report does
    /// before it first names them.
    pub async fn read_origins(&self) {
        let recorded = self.record_origins(self.list());
        if let Err(error) = self.slow_record.pass("repository origins", recorded).await {
            shoal_daemon_base::log!("repositories: could not record their origins: {error:#}");
        }
    }

    /// Record the origins of the registrations that hold none, as a release
    /// that recorded no origins left them, so that readers after startup
    /// find each origin a read can find.
    pub async fn record_missing_origins(&self) {
        let missing = (self.list().into_iter())
            .filter(|repository| repository.origin.is_none())
            .collect();
        match self
            .record_origins_within(missing, STARTUP_READ_LIMIT)
            .await
        {
            Ok(unread) => {
                for id in unread {
                    shoal_daemon_base::log!(
                        "repositories: could not read the origin of {id} at startup; a later pass records it"
                    );
                }
            }
            Err(error) => {
                shoal_daemon_base::log!(
                    "repositories: could not record missing origins: {error:#}"
                );
            }
        }
    }

    /// Read the origins of `registered`'s checkouts, holding no transaction
    /// meanwhile, and record those that changed.
    async fn record_origins(&self, registered: Vec<Repository>) -> Result<()> {
        (self.record_origins_within(registered, READ_LIMIT).await).map(drop)
    }

    /// [`Self::record_origins`], each read taking at most `limit`, giving
    /// the repositories whose read failed.
    async fn record_origins_within(
        &self,
        registered: Vec<Repository>,
        limit: Duration,
    ) -> Result<Vec<RepositoryId>> {
        let reads = join_all((registered.iter()).map(|repository| read(&repository.path, limit)));
        let reads = reads.await;
        let unread = (registered.iter().zip(&reads))
            .filter(|(_, read)| **read == Read::Failed)
            .map(|(repository, _)| repository.id.clone())
            .collect();
        let changed = changed_origins(registered.iter().zip(reads));
        if !changed.is_empty() {
            let recorded = self.store.write(move |tx| {
                for (id, origin) in changed {
                    crate::records::record_origin(tx, &id, origin);
                }
                Ok(())
            });
            recorded.await?;
        }
        Ok(unread)
    }

    /// [`Self::record_origins`] for the repository `id`, whose failure only
    /// the log shows.
    pub async fn record_origin(&self, id: &RepositoryId) {
        let recorded = async { self.record_origins(vec![self.repository(id).await?]).await };
        if let Err(error) = recorded.await {
            shoal_daemon_base::log!("repositories: could not record the origin of {id}: {error:#}");
        }
    }
}

async fn read(checkout: &Path, limit: Duration) -> Read {
    match tokio::time::timeout(limit, shoal_git::origin_url(checkout)).await {
        Ok(Ok(origin)) => Read::Found(origin),
        Ok(Err(_)) | Err(_) => Read::Failed,
    }
}

/// The repositories whose origin a read found other than recorded. A read
/// that failed changes nothing, so a stalled volume never clears an origin.
pub(crate) fn changed_origins<'a>(
    reads: impl IntoIterator<Item = (&'a Repository, Read)>,
) -> Vec<(RepositoryId, Option<String>)> {
    (reads.into_iter())
        .filter_map(|(repository, read)| match read {
            Read::Found(origin) if origin != repository.origin => {
                Some((repository.id.clone(), origin))
            }
            Read::Found(_) | Read::Failed => None,
        })
        .collect()
}

#[cfg(test)]
mod tests;
