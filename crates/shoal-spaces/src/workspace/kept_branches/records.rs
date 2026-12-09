//! The records of the branches removal kept: each repository's branch, with
//! the commit removal kept it at.
use shoal_ids::repository_ids::RepositoryId;
use shoal_refs::BranchName;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::repositories::RepositoryKind;
use shoal_store::{Key, State, Write};

use super::Record;

shoal_store::stored_record! {
    /// A branch removal kept, which goes with its repository.
    pub(crate) KeptKind(Record) kind kept_branches {
        const REFERENCES: &'static [Reference<Record>] = &[Reference::kind::<RepositoryKind>(
            "repository",
            |kept| Some(Key::new(kept.repository_id.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<Record>] = &[BY_REPOSITORY];

        fn key(kept: &Record) -> Key {
            key(&kept.repository_id, &kept.branch)
        }
    }
    schema = crate::SCHEMA;
    writer = KeptWriter;
    samples = tests::kept();
}

/// The kept branches of each repository.
const BY_REPOSITORY: Index<Record> = Index {
    name: "by_repository",
    key: |kept| Some(Key::new(kept.repository_id.as_str())),
};

fn key(repository_id: &RepositoryId, branch: &BranchName) -> Key {
    Key::of(&[repository_id.as_str(), branch.as_str()])
}

/// Record `record`, replacing an earlier record of the same branch.
pub(super) fn save(db: &Write<'_>, record: Record) {
    db.put(&KeptWriter::new(), record);
}

/// The kept branches of the repository `repository_id`, oldest first.
pub(super) fn list(state: &State, repository_id: &RepositoryId) -> Vec<Record> {
    let key = Key::new(repository_id.as_str());
    oldest_first(
        state
            .find::<KeptKind>(&BY_REPOSITORY, &key)
            .cloned()
            .collect(),
    )
}

/// `records` by when removal kept them, then by branch.
fn oldest_first(mut records: Vec<Record>) -> Vec<Record> {
    records.sort_by(|a, b| (a.kept_at, &a.branch).cmp(&(b.kept_at, &b.branch)));
    records
}

/// Forget the kept branch `branch` of the repository `repository_id`.
pub(super) fn forget(db: &Write<'_>, repository_id: &RepositoryId, branch: &BranchName) {
    db.remove(&KeptWriter::new(), &key(repository_id, branch));
}

/// The repositories with a kept branch, in a stable order.
pub(super) fn repositories(state: &State) -> Vec<RepositoryId> {
    let mut ids: Vec<_> = (state.all::<KeptKind>())
        .map(|kept| kept.repository_id.clone())
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// Whether the repository `repository_id` has a kept branch.
pub fn kept_in(state: &State, repository_id: &RepositoryId) -> bool {
    let key = Key::new(repository_id.as_str());
    state
        .find::<KeptKind>(&BY_REPOSITORY, &key)
        .next()
        .is_some()
}

#[cfg(test)]
mod tests;
