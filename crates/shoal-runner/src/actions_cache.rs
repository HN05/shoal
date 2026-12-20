use std::sync::Mutex;

use anyhow::Result;
use shoal_core::caches::{ACTIONS_CACHE, Layout};
use shoal_forge::ci::runner::JobCache;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::model::Repository;

use crate::{log, time::UnixTime};

use entries::Entries;
use scopes::Scopes;
use selection::Entry;

mod access;
mod endpoint;
mod entries;
mod routes;
mod scopes;
mod selection;
mod server;
mod signed;

pub(crate) use endpoint::records::EndpointKind;
pub use selection::EntryId;
pub use server::run as serve;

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

    /// None until the server listens.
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

struct Job {
    entries: Entries,
    scopes: Scopes,
}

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

/// Entries whose record no job can read come first. A repository whose entries
/// cannot be listed is left out.
pub fn eviction_order(repositories: &[Repository]) -> Vec<Evictable> {
    let (mut unreadable, mut listed) = (Vec::new(), Vec::new());
    for repository in repositories {
        match evictable(repository) {
            Ok(found) => {
                unreadable.extend(found.unreadable);
                listed.extend(found.listed);
            }
            Err(error) => log!(
                "actions cache: eviction skips {}: {error:#}",
                repository.display_name()
            ),
        }
    }
    let order = selection::eviction_order(listed, UnixTime::now());
    (unreadable.into_iter())
        .chain(order.into_iter().map(|(evictable, _)| evictable))
        .collect()
}

#[derive(Default)]
struct Evictables {
    unreadable: Vec<Evictable>,
    listed: Vec<(Evictable, Entry)>,
}

/// Reads the repository's directory without creating it.
fn evictable(repository: &Repository) -> Result<Evictables> {
    let Some(directory) = Layout::of(repository).owned(ACTIONS_CACHE) else {
        return Ok(Evictables::default());
    };
    let entries = Entries::new(directory);
    let listing = entries.list()?;
    let entry = |id| Evictable {
        entries: entries.clone(),
        id,
    };
    Ok(Evictables {
        unreadable: listing.unreadable.into_iter().map(entry).collect(),
        listed: (listing.entries.into_iter())
            .map(|(id, record)| (entry(id), record))
            .collect(),
    })
}

#[cfg(feature = "test-support")]
pub(crate) fn save_entry(
    repository: &Repository,
    key: &str,
    used_at: UnixTime,
) -> Result<std::path::PathBuf> {
    let entries = Entries::new(Layout::of(repository).actions()?);
    let entry = Entry {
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

#[cfg(test)]
mod tests;
