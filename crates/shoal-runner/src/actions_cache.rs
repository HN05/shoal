//! The server that keeps this machine's jobs' `actions/cache` entries, as
//! `docs/design/runner.md` describes under "One cache server per machine".
use std::sync::Mutex;

use anyhow::Result;
use shoal_core::caches::{ACTIONS_CACHE, Layout};
use shoal_forge::ci::runner::JobCache;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::model::Repository;

use entries::Entries;
use scopes::Scopes;

mod access;
mod endpoint;
mod entries;
mod routes;
mod scopes;
mod selection;
mod server;
mod signed;

pub use selection::EntryId;
pub use server::run as serve;

/// What the runner keeps of the cache server: where it listens, once it
/// does.
#[derive(Default)]
pub struct ActionsCache {
    endpoint: Mutex<Option<endpoint::Endpoint>>,
}

impl ActionsCache {
    fn publish(&self, endpoint: endpoint::Endpoint) {
        *self
            .endpoint
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(endpoint);
    }

    /// The server the runner of `claim`'s job forwards its cache requests
    /// to, with the job's secret it signs them with; none until the server
    /// listens.
    pub fn job_cache(&self, claim: &QueueEntryId) -> Option<JobCache> {
        let endpoint = self
            .endpoint
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        endpoint.as_ref().map(|endpoint| JobCache {
            server: endpoint.url(),
            secret: endpoint.secret.for_job(claim).expose().to_owned(),
        })
    }
}

/// A job's view of the entries: its repository's, through its scopes.
struct Job {
    entries: Entries,
    scopes: Scopes,
}

/// An entry of a repository's that eviction may delete.
#[derive(Debug, Clone)]
pub struct Evictable {
    entries: Entries,
    id: EntryId,
}

impl Evictable {
    pub fn delete(&self) -> Result<()> {
        self.entries.delete(self.id)
    }
}

/// The entries of `repositories` that eviction may delete, in the order it
/// deletes them: each repository's own directory, read without creating
/// it.
pub fn eviction_order(repositories: &[Repository]) -> Result<Vec<Evictable>> {
    let mut listed = Vec::new();
    for repository in repositories {
        let Some(directory) = Layout::of(repository).owned(ACTIONS_CACHE) else {
            continue;
        };
        let entries = Entries::new(directory);
        for (id, entry) in entries.list()? {
            listed.push((
                Evictable {
                    entries: entries.clone(),
                    id,
                },
                entry,
            ));
        }
    }
    let order = selection::eviction_order(listed, crate::time::UnixTime::now());
    Ok(order.into_iter().map(|(evictable, _)| evictable).collect())
}

#[cfg(feature = "test-support")]
pub(crate) fn save_entry(
    repository: &Repository,
    key: &str,
    used_at: crate::time::UnixTime,
) -> Result<std::path::PathBuf> {
    let entries = Entries::new(Layout::of(repository).actions()?);
    let entry = selection::Entry {
        key: key.to_owned(),
        version: "v1".to_owned(),
        scope: "refs/heads/main".to_owned(),
        created_at: used_at,
        used_at,
        complete: false,
    };
    let id = entries.reserve(&entry)?;
    entries.commit(id, entry)?;
    Ok(entries.entry_dir(id))
}
