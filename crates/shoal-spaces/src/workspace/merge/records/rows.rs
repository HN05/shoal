use std::collections::HashMap;

use anyhow::{Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_refs::{BranchName, CommitId};
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::repositories::RepositoryKind;
use shoal_store::{Key, State, Write};

use super::{LocalMerge, RecordedMerge};
use crate::forge::items::action::MergeMethod;
use crate::time::UnixTime;

shoal_store::stored_record! {
    pub(crate) MergeKind(StoredMerge) kind merges {
        const REFERENCES: &'static [Reference<StoredMerge>] = &[Reference::kind::<RepositoryKind>(
            "repository",
            |merge| Some(Key::new(merge.repository_id.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredMerge>] = &[BY_REPOSITORY];

        fn key(merge: &StoredMerge) -> Key {
            key(merge.id)
        }
    }
    schema = crate::SCHEMA;
    writer = MergeWriter;
    samples = tests::merges();
}

const BY_REPOSITORY: Index<StoredMerge> = Index {
    name: "by_repository",
    key: |merge| Some(Key::new(merge.repository_id.as_str())),
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredMerge {
    id: i64,
    repository_id: RepositoryId,
    method: MergeMethod,
    default_branch: BranchName,
    workspace_id: SpaceId,
    workspace: String,
    branch: BranchName,
    source_commit: CommitId,
    previous_commit: CommitId,
    result_commit: CommitId,
    merged_at: UnixTime,
}

impl StoredMerge {
    fn recorded(&self) -> RecordedMerge {
        RecordedMerge {
            id: self.id,
            merge: LocalMerge {
                repository_id: self.repository_id.clone(),
                default_branch: self.default_branch.clone(),
                workspace_id: self.workspace_id.clone(),
                workspace: self.workspace.clone(),
                branch: self.branch.clone(),
                source: self.source_commit.clone(),
                previous: self.previous_commit.clone(),
                result: self.result_commit.clone(),
                method: self.method,
            },
        }
    }
}

/// Padded so that the kind holds the merges in the order they merged.
fn key(id: i64) -> Key {
    Key::new(format!("{id:020}"))
}

pub(super) fn insert(db: &Write<'_>, merge: &LocalMerge) {
    let stored = StoredMerge {
        id: shoal_store::kind_ids::next(db, &MergeWriter::new()),
        repository_id: merge.repository_id.clone(),
        method: merge.method,
        default_branch: merge.default_branch.clone(),
        workspace_id: merge.workspace_id.clone(),
        workspace: merge.workspace.clone(),
        branch: merge.branch.clone(),
        source_commit: merge.source.clone(),
        previous_commit: merge.previous.clone(),
        result_commit: merge.result.clone(),
        merged_at: UnixTime::now(),
    };
    db.put(&MergeWriter::new(), stored);
}

pub(super) fn list(
    state: &State,
    repository_id: &RepositoryId,
    default: &BranchName,
) -> Vec<RecordedMerge> {
    let repository = Key::new(repository_id.as_str());
    let merges = state.find::<MergeKind>(&BY_REPOSITORY, &repository);
    into(merges.map(StoredMerge::recorded).collect(), default)
}

fn into(merges: Vec<RecordedMerge>, default: &BranchName) -> Vec<RecordedMerge> {
    (merges.into_iter())
        .filter(|recorded| recorded.merge.default_branch == *default)
        .collect()
}

#[cfg(any(test, feature = "test-support"))]
pub(super) fn all(state: &State) -> Vec<RecordedMerge> {
    state
        .all::<MergeKind>()
        .map(StoredMerge::recorded)
        .collect()
}

pub(super) fn rewrite(
    db: &Write<'_>,
    recorded: &RecordedMerge,
    rewritten: &HashMap<CommitId, CommitId>,
) -> Result<()> {
    let commit = |commit: &CommitId| rewritten.get(commit).unwrap_or(commit).clone();
    let state = db.state();
    let stored = (state.get::<MergeKind>(&key(recorded.id)))
        .with_context(|| format!("no merge {} is recorded", recorded.id))?;
    let (previous, result) = (
        commit(&stored.previous_commit),
        commit(&stored.result_commit),
    );
    if (&previous, &result) == (&stored.previous_commit, &stored.result_commit) {
        return Ok(());
    }
    let rewritten = StoredMerge {
        previous_commit: previous,
        result_commit: result,
        ..stored.clone()
    };
    db.put(&MergeWriter::new(), rewritten);
    Ok(())
}

pub(super) fn delete(db: &Write<'_>, ids: &[i64]) {
    for id in ids {
        db.remove(&MergeWriter::new(), &key(*id));
    }
}

#[cfg(test)]
mod tests;
