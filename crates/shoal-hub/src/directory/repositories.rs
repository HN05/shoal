//! The hub's records of the repositories its machines register, and the
//! numbers it gives them.
use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{Context as _, Result};
use rusqlite::Connection;
use rusqlite::params;
use shoal_ids::member_ids::MemberId;
use shoal_ids::repository_ids::{RepositoryId, RepositoryNumber};
use shoal_protocol::hub::directory::{ListedRepository, RegisteredRepository};
use shoal_protocol::hub::numbering::RepositoryNumbering;
use shoal_store::Write;
use shoal_store::records::Json;

use crate::kept_messages::{self, KeptMessage};
use crate::log;

mod numbering;

use numbering::{Checkout, Key, Numbered};

/// Replace what the hub had of `member`'s repositories with `repositories`,
/// each under the number the hub gives it.
pub(super) fn replace(
    tx: &Write<'_>,
    member: &MemberId,
    repositories: &[RegisteredRepository],
) -> Result<()> {
    // Read before the rows go: a machine that lost the hub's last answer
    // reports its own numbers again, and keeps those the hub gave instead.
    let gave = given_numbers(tx, member)?;
    delete_rows(tx, member)?;
    let held = held(tx)?;
    let keys = keys(member, &held, repositories, &gave);
    let reported = keyed(&keys, repositories, |repository| Some(repository.number));
    let given = keyed(&keys, repositories, |repository| {
        gave.get(&repository.id).copied()
    });
    let numbers = renumber(tx, &held, &reported, &given)?;
    for (repository, number) in repositories.iter().zip(numbers) {
        let numbered = RegisteredRepository {
            number,
            ..repository.clone()
        };
        insert_row(tx, member, &numbered)?;
    }
    Ok(())
}

pub(super) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    delete_rows(tx, member)?;
    renumber(tx, &held(tx)?, &[], &[])?;
    Ok(())
}

/// The number the hub gave each of `member`'s repositories, by its ID.
fn given_numbers(
    tx: &Connection,
    member: &MemberId,
) -> Result<HashMap<RepositoryId, RepositoryNumber>> {
    Ok((numbers_of(tx, member)?.into_iter())
        .map(|numbering| (numbering.repository, numbering.number))
        .collect())
}

/// Each of `repositories` that `number` numbers, under its key of `keys`.
fn keyed(
    keys: &[Key],
    repositories: &[RegisteredRepository],
    number: impl Fn(&RegisteredRepository) -> Option<RepositoryNumber>,
) -> Vec<(Key, RepositoryNumber)> {
    (keys.iter().zip(repositories))
        .filter_map(|(key, repository)| Some((key.clone(), number(repository)?)))
        .collect()
}

/// The number the hub gave each of `member`'s repositories. It reads the
/// rows' columns, so a row whose summary another release wrote gives its
/// number too.
pub(super) fn numbers_of(tx: &Connection, member: &MemberId) -> Result<Vec<RepositoryNumbering>> {
    let mut statement = tx.prepare(
        "SELECT repository_id, number FROM hub_repositories
            WHERE member_id=?1 AND number IS NOT NULL ORDER BY repository_id",
    )?;
    let rows = statement.query_map([member], |row| {
        Ok(RepositoryNumbering {
            repository: row.get(0)?,
            number: row.get(1)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Number the `reported` repositories, each its key with the number its
/// machine gives it, among the numbers the hub's other rows hold, and free
/// the numbers no row holds any more. `held` is the hub's numbers before,
/// and `given` the keys of the numbers it gave the reported repositories
/// before. Returns each reported repository's number.
fn renumber(
    tx: &Write<'_>,
    held: &BTreeMap<Key, RepositoryNumber>,
    reported: &[(Key, RepositoryNumber)],
    given: &[(Key, RepositoryNumber)],
) -> Result<Vec<RepositoryNumber>> {
    let listed = numbering::still_held(held, &numbers_in_rows(tx)?, reported, given);
    let numbered = numbering::number(held, &listed, reported);
    record(tx, &numbered)?;
    Ok(numbered.numbers)
}

fn numbers_in_rows(tx: &Connection) -> Result<HashSet<RepositoryNumber>> {
    let mut statement =
        tx.prepare("SELECT DISTINCT number FROM hub_repositories WHERE number IS NOT NULL")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The key the hub numbers each of `member`'s `repositories` by, `given`
/// the number it gave each before, by its ID.
fn keys(
    member: &MemberId,
    held: &BTreeMap<Key, RepositoryNumber>,
    repositories: &[RegisteredRepository],
    given: &HashMap<RepositoryId, RepositoryNumber>,
) -> Vec<Key> {
    let checkouts: Vec<_> = (repositories.iter())
        .map(|repository| Checkout {
            repository: &repository.id,
            origin: repository.repository.origin.as_deref(),
            number: repository.number,
            given: given.get(&repository.id).copied(),
        })
        .collect();
    numbering::keys(member, held, &checkouts)
}

/// Record what `numbered` changes in the hub's numbers.
fn record(tx: &Write<'_>, numbered: &Numbered) -> Result<()> {
    for number in &numbered.freed {
        free_number(tx, *number)?;
    }
    for (key, number) in &numbered.taken {
        hold_number(tx, key, *number)?;
    }
    Ok(())
}

fn free_number(tx: &Write<'_>, number: RepositoryNumber) -> Result<()> {
    tx.execute(
        "DELETE FROM hub_repository_numbers WHERE number=?1",
        [number],
    )?;
    Ok(())
}

fn hold_number(tx: &Write<'_>, key: &Key, number: RepositoryNumber) -> Result<()> {
    let (origin, lone) = match key {
        Key::Origin(origin) => (Some(origin), None),
        Key::Lone { member, repository } => (None, Some((member, repository))),
    };
    tx.execute(
        "INSERT INTO hub_repository_numbers(number, origin, member_id, repository_id)
            VALUES (?1,?2,?3,?4)",
        params![
            number,
            origin,
            lone.map(|(member, _)| member),
            lone.map(|(_, repository)| repository)
        ],
    )?;
    Ok(())
}

fn delete_rows(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    tx.execute("DELETE FROM hub_repositories WHERE member_id=?1", [member])?;
    Ok(())
}

fn insert_row(tx: &Write<'_>, member: &MemberId, repository: &RegisteredRepository) -> Result<()> {
    let summary = kept_messages::column(repository).context("write a repository summary")?;
    tx.execute(
        "INSERT INTO hub_repositories(member_id, repository_id, number, summary)
            VALUES (?1,?2,?3,?4)",
        params![member, repository.id, repository.number, summary],
    )?;
    Ok(())
}

/// The numbers the hub holds, by what each stands for.
fn held(tx: &Connection) -> Result<BTreeMap<Key, RepositoryNumber>> {
    let mut statement =
        tx.prepare("SELECT number, origin, member_id, repository_id FROM hub_repository_numbers")?;
    let rows = statement.query_map([], |row| {
        let origin: Option<String> = row.get(1)?;
        let member: Option<MemberId> = row.get(2)?;
        let repository: Option<RepositoryId> = row.get(3)?;
        Ok((row.get(0)?, origin, member.zip(repository)))
    })?;
    let mut held = BTreeMap::new();
    for row in rows {
        let (number, origin, lone) = row?;
        let key = match (origin, lone) {
            (Some(origin), _) => Key::Origin(origin),
            (None, Some((member, repository))) => Key::Lone { member, repository },
            (None, None) => continue,
        };
        held.insert(key, number);
    }
    Ok(held)
}

/// Every repository in the directory, by machine, then name.
pub(super) fn read(tx: &Connection) -> Result<Vec<ListedRepository>> {
    let mut listed: Vec<ListedRepository> = (registered(tx)?.into_iter())
        .map(|(machine, repository)| ListedRepository {
            machine,
            repository,
        })
        .collect();
    listed.sort_by(|a: &ListedRepository, b| {
        let name = |listed: &ListedRepository| listed.repository.repository.name.clone();
        (&a.machine, name(a)).cmp(&(&b.machine, name(b)))
    });
    Ok(listed)
}

/// Every repository in the directory, with the machine that registers it.
fn registered(tx: &Connection) -> Result<Vec<(MemberId, RegisteredRepository)>> {
    let mut statement =
        tx.prepare("SELECT member_id, summary FROM hub_repositories ORDER BY member_id")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get(0)?, row.get::<_, Json<KeptMessage>>(1)?))
    })?;
    let mut registered = Vec::new();
    for row in rows {
        let (machine, summary): (MemberId, _) = row?;
        // The machine's next report replaces one this release no longer reads.
        match kept_messages::read(summary) {
            Ok(repository) => registered.push((machine, repository)),
            Err(error) => log!("hub: left out a repository of {machine}: {error:#}"),
        }
    }
    Ok(registered)
}

#[cfg(test)]
mod tests;
