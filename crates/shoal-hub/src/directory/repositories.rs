use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{Context as _, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_ids::repository_ids::{RepositoryId, RepositoryNumber};
use shoal_protocol::hub::directory::{ListedRepository, RegisteredRepository};
use shoal_protocol::hub::numbering::RepositoryNumbering;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{State, Write};

use crate::kept_messages::{self, Kept};
use crate::log;

mod numbering;

use crate::members::record::HubMemberKind;
use numbering::{Checkout, Key, Numbered};

shoal_store::stored_record! {
    pub(crate) RepositoryKind(StoredRepository) kind hub_repositories {
        const REFERENCES: &'static [Reference<StoredRepository>] = &[
            Reference::kind::<HubMemberKind>(
                "member",
                |repository| Some(shoal_store::Key::new(repository.member_id.as_str())),
                OnRemove::Refuse,
            ),
            Reference::kind::<RepositoryNumberKind>(
                "number",
                |repository| repository.number.map(number_key),
                OnRemove::Refuse,
            ),
        ];
        const INDEXES: &'static [Index<StoredRepository>] = &[REGISTERED_BY];

        fn key(repository: &StoredRepository) -> shoal_store::Key {
            repository_key(&repository.member_id, &repository.repository_id)
        }
    }
    schema = crate::SCHEMA;
    writer = RepositoryWriter;
    samples = tests::repositories();
}

shoal_store::stored_record! {
    pub(crate) RepositoryNumberKind(HeldNumber) kind hub_repository_numbers {
        const REFERENCES: &'static [Reference<HeldNumber>] = &[Reference::kind::<HubMemberKind>(
            "member",
            |held| match &held.stands_for {
                Key::Lone { member, .. } => Some(shoal_store::Key::new(member.as_str())),
                Key::Origin(_) => None,
            },
            OnRemove::Refuse,
        )];
        const UNIQUE: &'static [Index<HeldNumber>] = &[BY_ORIGIN, BY_LONE];

        fn key(held: &HeldNumber) -> shoal_store::Key {
            number_key(held.number)
        }
    }
    schema = crate::SCHEMA;
    writer = RepositoryNumberWriter;
    samples = tests::held_numbers();
}

const REGISTERED_BY: Index<StoredRepository> = Index {
    name: "by_member",
    key: |repository| Some(shoal_store::Key::new(repository.member_id.as_str())),
};

const BY_ORIGIN: Index<HeldNumber> = Index {
    name: "by_origin",
    key: |held| match &held.stands_for {
        Key::Origin(origin) => Some(shoal_store::Key::new(origin.as_str())),
        Key::Lone { .. } => None,
    },
};

const BY_LONE: Index<HeldNumber> = Index {
    name: "by_lone",
    key: |held| match &held.stands_for {
        Key::Lone { member, repository } => Some(repository_key(member, repository)),
        Key::Origin(_) => None,
    },
};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredRepository {
    member_id: MemberId,
    repository_id: RepositoryId,
    /// Read whichever release wrote the summary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    number: Option<RepositoryNumber>,
    summary: Kept,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct HeldNumber {
    number: RepositoryNumber,
    stands_for: Key,
}

fn number_key(number: RepositoryNumber) -> shoal_store::Key {
    shoal_store::Key::new(number.get().to_string())
}

fn repository_key(member: &MemberId, repository: &RepositoryId) -> shoal_store::Key {
    shoal_store::Key::of(&[member.as_str(), repository.as_str()])
}

fn registered_by<'s>(state: &'s State, member: &MemberId) -> Vec<&'s StoredRepository> {
    let member = shoal_store::Key::new(member.as_str());
    state
        .find::<RepositoryKind>(&REGISTERED_BY, &member)
        .collect()
}

pub(super) fn replace(
    tx: &Write<'_>,
    member: &MemberId,
    repositories: &[RegisteredRepository],
) -> Result<()> {
    // Read before the rows go: a machine that lost the hub's last answer
    // reports its own numbers again, and keeps those the hub gave instead.
    let gave = given_numbers(&tx.state(), member);
    delete_rows(tx, member);
    let held = held(&tx.state());
    let keys = keys(member, &held, repositories, &gave);
    let reported = keyed(&keys, repositories, |repository| Some(repository.number));
    let given = keyed(&keys, repositories, |repository| {
        gave.get(&repository.id).copied()
    });
    let numbers = renumber(tx, &held, &reported, &given);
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
    delete_rows(tx, member);
    renumber(tx, &held(&tx.state()), &[], &[]);
    Ok(())
}

fn given_numbers(state: &State, member: &MemberId) -> HashMap<RepositoryId, RepositoryNumber> {
    (numbers_of(state, member).into_iter())
        .map(|numbering| (numbering.repository, numbering.number))
        .collect()
}

fn keyed(
    keys: &[Key],
    repositories: &[RegisteredRepository],
    number: impl Fn(&RegisteredRepository) -> Option<RepositoryNumber>,
) -> Vec<(Key, RepositoryNumber)> {
    (keys.iter().zip(repositories))
        .filter_map(|(key, repository)| Some((key.clone(), number(repository)?)))
        .collect()
}

/// Reads the records' numbers, so a record whose summary another release wrote gives
/// its number too.
pub(super) fn numbers_of(state: &State, member: &MemberId) -> Vec<RepositoryNumbering> {
    let mut numbers: Vec<RepositoryNumbering> = (registered_by(state, member).into_iter())
        .filter_map(|repository| {
            Some(RepositoryNumbering {
                repository: repository.repository_id.clone(),
                number: repository.number?,
            })
        })
        .collect();
    numbers.sort_by(|a, b| a.repository.cmp(&b.repository));
    numbers
}

fn renumber(
    tx: &Write<'_>,
    held: &BTreeMap<Key, RepositoryNumber>,
    reported: &[(Key, RepositoryNumber)],
    given: &[(Key, RepositoryNumber)],
) -> Vec<RepositoryNumber> {
    let listed = numbering::still_held(held, &numbers_in_records(&tx.state()), reported, given);
    let numbered = numbering::number(held, &listed, reported);
    record(tx, &numbered);
    numbered.numbers
}

fn numbers_in_records(state: &State) -> HashSet<RepositoryNumber> {
    (state.all::<RepositoryKind>())
        .filter_map(|repository| repository.number)
        .collect()
}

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

fn record(tx: &Write<'_>, numbered: &Numbered) {
    for number in &numbered.freed {
        tx.remove(&RepositoryNumberWriter::new(), &number_key(*number));
    }
    for (key, number) in &numbered.taken {
        hold_number(tx, key, *number);
    }
}

fn hold_number(tx: &Write<'_>, key: &Key, number: RepositoryNumber) {
    let held = HeldNumber {
        number,
        stands_for: key.clone(),
    };
    tx.put(&RepositoryNumberWriter::new(), held);
}

fn delete_rows(tx: &Write<'_>, member: &MemberId) {
    for repository in registered_by(&tx.state(), member) {
        let key = repository_key(member, &repository.repository_id);
        tx.remove(&RepositoryWriter::new(), &key);
    }
}

fn insert_row(tx: &Write<'_>, member: &MemberId, repository: &RegisteredRepository) -> Result<()> {
    let summary = kept_messages::keep(repository).context("write a repository summary")?;
    let stored = StoredRepository {
        member_id: member.clone(),
        repository_id: repository.id.clone(),
        number: Some(repository.number),
        summary,
    };
    tx.put(&RepositoryWriter::new(), stored);
    Ok(())
}

fn held(state: &State) -> BTreeMap<Key, RepositoryNumber> {
    let mut held = BTreeMap::new();
    for number in state.all::<RepositoryNumberKind>() {
        held.insert(number.stands_for.clone(), number.number);
    }
    held
}

pub(super) fn read(state: &State) -> Vec<ListedRepository> {
    let mut listed: Vec<ListedRepository> = (registered(state).into_iter())
        .map(|(machine, repository)| ListedRepository {
            machine,
            repository,
        })
        .collect();
    listed.sort_by(|a: &ListedRepository, b| {
        let name = |listed: &ListedRepository| listed.repository.repository.name.clone();
        (&a.machine, name(a)).cmp(&(&b.machine, name(b)))
    });
    listed
}

fn registered(state: &State) -> Vec<(MemberId, RegisteredRepository)> {
    let mut registered = Vec::new();
    for stored in state.all::<RepositoryKind>() {
        let machine = &stored.member_id;
        // The machine's next report replaces one this release no longer reads.
        match kept_messages::take(&stored.summary) {
            Ok(repository) => registered.push((machine.clone(), repository)),
            Err(error) => log!("hub: left out a repository of {machine}: {error:#}"),
        }
    }
    registered
}

#[cfg(test)]
mod tests;
