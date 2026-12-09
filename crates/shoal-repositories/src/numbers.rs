//! The numbers the hub gives this machine's repositories.
use std::collections::{BTreeSet, HashMap};

use anyhow::Result;
use shoal_ids::repository_ids::{RepositoryId, RepositoryNumber};
use shoal_store::{State, Write};

use crate::Repositories;

impl Repositories {
    /// Give each repository of `given` the number the hub gave it.
    pub async fn take_numbers(&self, given: Vec<(RepositoryId, RepositoryNumber)>) -> Result<()> {
        self.store
            .write(move |tx| {
                let state = tx.state();
                apply(tx, &state, &renumbering(&held(&state), &given))
            })
            .await
    }
}

/// The number of each repository here.
fn held(state: &State) -> Vec<(RepositoryId, RepositoryNumber)> {
    (shoal_store::repositories(state).into_iter())
        .map(|repository| (repository.id, repository.number))
        .collect()
}

/// The repositories of `held` whose number changes, each with its new one:
/// those `given` names take the hub's number, and one the hub has not
/// numbered yet whose number another takes moves to the smallest free.
fn renumbering(
    held: &[(RepositoryId, RepositoryNumber)],
    given: &[(RepositoryId, RepositoryNumber)],
) -> Vec<(RepositoryId, RepositoryNumber)> {
    let given: HashMap<&RepositoryId, RepositoryNumber> =
        given.iter().map(|(id, number)| (id, *number)).collect();
    let taken: BTreeSet<RepositoryNumber> = (held.iter())
        .filter_map(|(id, _)| given.get(id).copied())
        .collect();
    let mut in_use = taken.clone();
    in_use.extend(
        (held.iter())
            .filter(|(id, number)| !given.contains_key(id) && !taken.contains(number))
            .map(|(_, number)| *number),
    );
    let mut changed = Vec::new();
    for (id, number) in held {
        let new = match given.get(id) {
            Some(given) => *given,
            None if taken.contains(number) => {
                let free = RepositoryNumber::smallest_free(in_use.iter().copied());
                in_use.insert(free);
                free
            }
            None => continue,
        };
        if new != *number {
            changed.push((id.clone(), new));
        }
    }
    changed
}

/// Give each repository of `changed` its new number. The commit checks
/// that no two hold one number once all of them have theirs.
fn apply(
    tx: &Write<'_>,
    state: &State,
    changed: &[(RepositoryId, RepositoryNumber)],
) -> Result<()> {
    for (id, number) in changed {
        let mut repository = crate::records::one(state, id)?;
        repository.number = *number;
        crate::records::write(tx, &repository)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
