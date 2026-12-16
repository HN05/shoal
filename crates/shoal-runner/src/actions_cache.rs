//! The server that keeps this machine's jobs' `actions/cache` entries, as
//! `docs/design/runner.md` describes under "One cache server per machine".
use anyhow::Result;
use shoal_core::caches::{ACTIONS_CACHE, Layout};
use shoal_protocol::model::Repository;

use entries::Entries;

mod entries;
mod routes;
mod scopes;
mod selection;
mod signed;

pub use selection::EntryId;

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
