use std::{path::Path, time::Duration};

use anyhow::Result;
use futures_util::future::join_all;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::Repository;

use crate::Repositories;

/// A checkout on a stalled volume holds up one pass no longer.
const READ_LIMIT: Duration = Duration::from_secs(30);

/// What a read of a checkout's origin found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Read {
    /// The origin's URL, or none for a checkout without one.
    Found(Option<String>),
    Failed,
}

impl Repositories {
    /// Read the origins of `registered`'s checkouts, holding no transaction
    /// meanwhile, and record those that changed.
    async fn record_origins(&self, registered: Vec<Repository>) -> Result<()> {
        let reads = join_all(registered.iter().map(|repository| read(&repository.path))).await;
        let changed = changed_origins(registered.iter().zip(reads));
        if changed.is_empty() {
            return Ok(());
        }
        (self.store)
            .write(move |tx| {
                for (id, origin) in changed {
                    crate::records::record_origin(tx, &id, origin);
                }
                Ok(())
            })
            .await
    }

    /// [`Self::record_origins`] for the repository `id`, whose failure only
    /// the log shows.
    pub(crate) async fn record_origin(&self, id: &RepositoryId) {
        let recorded = async { self.record_origins(vec![self.repository(id).await?]).await };
        if let Err(error) = recorded.await {
            shoal_daemon_base::log!("repositories: could not record the origin of {id}: {error:#}");
        }
    }
}

async fn read(checkout: &Path) -> Read {
    match tokio::time::timeout(READ_LIMIT, shoal_git::origin_url(checkout)).await {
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
