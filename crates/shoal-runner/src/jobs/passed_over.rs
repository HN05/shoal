use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::repositories::RepositoryKind;
use shoal_store::{Key, State, Write};

shoal_store::stored_record! {
    /// A job of a repository the runner left to other runners, while the
    /// forge lists it.
    pub(crate) PassedJobKind(PassedJob) kind ci_passed_jobs {
        const REFERENCES: &'static [Reference<PassedJob>] = &[Reference::kind::<RepositoryKind>(
            "repository",
            |job| Some(Key::new(job.repository_id.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<PassedJob>] = &[BY_REPOSITORY];

        fn key(job: &PassedJob) -> Key {
            job_key(&job.repository_id, &job.handle)
        }
    }
    schema = crate::SCHEMA;
    writer = PassedJobWriter;
    samples = tests::passed();
}

const BY_REPOSITORY: Index<PassedJob> = Index {
    name: "by_repository",
    key: |job| Some(Key::new(job.repository_id.as_str())),
};

fn job_key(repository: &RepositoryId, handle: &str) -> Key {
    Key::of(&[repository.as_str(), handle])
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PassedJob {
    repository_id: RepositoryId,
    handle: String,
}

/// Leave `repository`'s job `handle` to other runners.
pub(super) fn pass(tx: &Write<'_>, repository: &RepositoryId, handle: &str) {
    let job = PassedJob {
        repository_id: repository.clone(),
        handle: handle.to_owned(),
    };
    tx.put(&PassedJobWriter::new(), job);
}

/// Whether the runner left `repository`'s job `handle` to other runners.
pub(super) fn passed(state: &State, repository: &RepositoryId, handle: &str) -> bool {
    state
        .get::<PassedJobKind>(&job_key(repository, handle))
        .is_some()
}

/// The handles of the jobs of `repository` the runner left to others.
pub(super) fn handles(state: &State, repository: &RepositoryId) -> Vec<String> {
    let key = Key::new(repository.as_str());
    let jobs = state.find::<PassedJobKind>(&BY_REPOSITORY, &key);
    jobs.map(|job| job.handle.clone()).collect()
}

/// Forget `repository`'s job `handle`, which the forge no longer lists.
pub(super) fn forget(tx: &Write<'_>, repository: &RepositoryId, handle: &str) {
    tx.remove(&PassedJobWriter::new(), &job_key(repository, handle));
}

#[cfg(test)]
mod tests;
