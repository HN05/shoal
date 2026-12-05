//! The numbers the hub gives this machine's repositories.
use std::collections::{BTreeSet, HashMap};

use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_ids::repository_ids::{RepositoryId, RepositoryNumber};
use shoal_store::Write;

use crate::Repositories;

impl Repositories {
    /// Give each repository of `given` the number the hub gave it.
    pub async fn take_numbers(&self, given: Vec<(RepositoryId, RepositoryNumber)>) -> Result<()> {
        self.store
            .write(move |tx| {
                let held = held(tx)?;
                apply(tx, &renumbering(&held, &given))
            })
            .await
    }
}

/// The number of each repository here.
fn held(tx: &Connection) -> Result<Vec<(RepositoryId, RepositoryNumber)>> {
    let mut statement = tx.prepare("SELECT id, number FROM repositories")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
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
                let free = smallest_free(&in_use);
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

fn smallest_free(in_use: &BTreeSet<RepositoryNumber>) -> RepositoryNumber {
    let free = (1..).find(|number| !in_use.contains(&RepositoryNumber::new(*number)));
    RepositoryNumber::new(free.unwrap_or_default())
}

/// Give each repository of `changed` its new number. Each first takes a
/// negative one of its own, so no two hold one number between the updates.
fn apply(tx: &Write<'_>, changed: &[(RepositoryId, RepositoryNumber)]) -> Result<()> {
    for (place, (id, _)) in (1_i64..).zip(changed) {
        tx.execute(
            "UPDATE repositories SET number=?2 WHERE id=?1",
            params![id, -place],
        )?;
    }
    for (id, number) in changed {
        tx.execute(
            "UPDATE repositories SET number=?2 WHERE id=?1",
            params![id, number],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
