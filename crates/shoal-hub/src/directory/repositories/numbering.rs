use shoal_protocol::repository::OriginKey;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    member_ids::MemberId,
    repository_ids::{RepositoryId, RepositoryNumber},
};

#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub(super) enum Key {
    Origin(String),
    Lone {
        member: MemberId,
        repository: RepositoryId,
    },
}

pub(super) struct Checkout<'a> {
    pub repository: &'a RepositoryId,
    pub origin: Option<&'a OriginKey>,
    pub number: RepositoryNumber,
    /// The machine may not have had this number when it reported.
    pub given: Option<RepositoryNumber>,
}

/// The key of each of `member`'s `checkouts`. One checkout of an origin on
/// the machine stands for the origin: the one the hub gave the number
/// `held` gives the origin, else the one its machine reports with that
/// number, so neither the machine's order nor a report that crossed the
/// hub's answer moves it, else the first. Any other checkout of it there
/// takes a number of its own, since a machine holds each number once.
pub(super) fn keys(
    member: &MemberId,
    held: &BTreeMap<Key, RepositoryNumber>,
    checkouts: &[Checkout<'_>],
) -> Vec<Key> {
    let holds_origin = |checkout: &Checkout<'_>, number: Option<RepositoryNumber>| {
        let origin = checkout
            .origin
            .map(|origin| Key::Origin(origin.to_string()));
        number.is_some() && origin.and_then(|origin| held.get(&origin).copied()) == number
    };
    let given = (checkouts.iter()).filter(|checkout| holds_origin(checkout, checkout.given));
    let reported =
        (checkouts.iter()).filter(|checkout| holds_origin(checkout, Some(checkout.number)));
    let mut standing: HashMap<&OriginKey, &RepositoryId> = HashMap::new();
    for checkout in given.chain(reported).chain(checkouts) {
        if let Some(origin) = checkout.origin {
            standing.entry(origin).or_insert(checkout.repository);
        }
    }
    (checkouts.iter())
        .map(|checkout| match checkout.origin {
            Some(origin) if standing.get(origin) == Some(&checkout.repository) => {
                Key::Origin(origin.to_string())
            }
            _ => Key::Lone {
                member: member.clone(),
                repository: checkout.repository.clone(),
            },
        })
        .collect()
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Numbered {
    pub freed: Vec<RepositoryNumber>,
    pub taken: Vec<(Key, RepositoryNumber)>,
    pub numbers: Vec<RepositoryNumber>,
}

/// The keys of `held` whose numbers stay held through a report: those a
/// repository row holds (`in_rows`), those `reported` gives back with the
/// same number, and those of `given`, which the hub gave the same
/// repositories before, so a report that crossed its answer keeps them.
/// Any other key the report names counts as new, so it keeps its machine's
/// number while that is free, as a checkout does that stood apart from an
/// origin no other machine registers.
pub(super) fn still_held(
    held: &BTreeMap<Key, RepositoryNumber>,
    in_rows: &HashSet<RepositoryNumber>,
    reported: &[(Key, RepositoryNumber)],
    given: &[(Key, RepositoryNumber)],
) -> HashSet<Key> {
    let reported_as_held = (reported.iter().chain(given))
        .filter(|(key, number)| held.get(key) == Some(number))
        .map(|(key, _)| key.clone());
    (held.iter())
        .filter(|(_, number)| in_rows.contains(*number))
        .map(|(key, _)| key.clone())
        .chain(reported_as_held)
        .collect()
}

/// A new key takes the number its machine gave it while no key holds that,
/// so a repository registered
/// while the hub knew its machine's numbers keeps the one it took; else it
/// takes the smallest number free.
pub(super) fn number(
    held: &BTreeMap<Key, RepositoryNumber>,
    listed: &HashSet<Key>,
    reported: &[(Key, RepositoryNumber)],
) -> Numbered {
    let mut kept: BTreeMap<Key, RepositoryNumber> = (held.iter())
        .filter(|(key, _)| listed.contains(*key))
        .map(|(key, number)| (key.clone(), *number))
        .collect();
    let freed = (held.iter())
        .filter(|(key, _)| !listed.contains(*key))
        .map(|(_, number)| *number)
        .collect();
    let mut in_use: BTreeSet<RepositoryNumber> = kept.values().copied().collect();
    let mut taken = Vec::new();
    let mut numbers = Vec::new();
    for (key, given) in reported {
        let number = match kept.get(key) {
            Some(number) => *number,
            None => {
                let number = match given.get() > 0 && !in_use.contains(given) {
                    true => *given,
                    false => RepositoryNumber::smallest_free(in_use.iter().copied()),
                };
                kept.insert(key.clone(), number);
                in_use.insert(number);
                taken.push((key.clone(), number));
                number
            }
        };
        numbers.push(number);
    }
    Numbered {
        freed,
        taken,
        numbers,
    }
}

#[cfg(test)]
mod tests;
