use shoal_ids::repository_ids::RepositoryId;
use shoal_store::{Key, State};

use super::{Observed, Runs, Scope};
use crate::run_usage::calibration::Measure;
use crate::run_usage::{
    BY_FAMILY, BY_REPOSITORY, RunKind, RunsKind, StoredRuns, UnixTime, family_key,
};

/// The runs the store keeps of a repository.
pub(in crate::run_usage) struct Stored<'a> {
    pub(in crate::run_usage) state: &'a State,
    pub(in crate::run_usage) repository: &'a RepositoryId,
}

impl Runs for Stored<'_> {
    fn observed(&self, scope: Scope<'_>, measure: Measure) -> Vec<Observed> {
        let (state, repository) = (self.state, self.repository);
        let of_repository =
            || state.find::<RunsKind>(&BY_REPOSITORY, &Key::new(repository.as_str()));
        let keys: Vec<&StoredRuns> = match &scope {
            Scope::Key(key) => key.runs(state, repository).into_iter().collect(),
            Scope::Family(family) => {
                (state.find::<RunsKind>(&BY_FAMILY, &family_key(repository, family))).collect()
            }
            Scope::Commands => of_repository()
                .filter(|runs| runs.kind == RunKind::Command)
                .collect(),
            Scope::Fallback(key) => of_repository()
                .filter(|runs| key.borrows_from(&runs.key))
                .collect(),
        };
        let mut observed: Vec<(UnixTime, Observed)> = Vec::new();
        for runs in keys {
            let key = (runs.kind.as_str().to_owned(), runs.key.text());
            let earliest_first = runs.runs.iter().rev();
            observed.extend(earliest_first.filter_map(|run| {
                let observation = run.observation(measure)?;
                Some((
                    run.ended_at,
                    Observed {
                        key: key.clone(),
                        observation,
                        jobs: run.curve.most_jobs(),
                        request: run.request.clone(),
                    },
                ))
            }));
        }
        observed.sort_by_key(|(ended_at, _)| *ended_at);
        observed.into_iter().map(|(_, run)| run).collect()
    }
}
