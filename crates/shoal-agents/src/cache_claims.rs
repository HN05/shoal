//! A claim outlives the daemon and goes with the record of the execution that
//! holds it, which stays until its processes are proven gone.
use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    cache_claim_ids::CacheClaimId, execution_ids::ExecutionId, repository_ids::RepositoryId,
    space_ids::SpaceId,
};
use shoal_protocol::{
    cache_claims::{Claim, Directory},
    model::CacheHolder,
};
use shoal_schedule::exclusive::{self, Granted, Need, WhenBusy};
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, RecordedExecutionKind, State, Write};

shoal_store::stored_record! {
    pub(crate) ClaimedKind(StoredClaim) kind cache_claims {
        const REFERENCES: &'static [Reference<StoredClaim>] =
            &[Reference::kind::<RecordedExecutionKind>("execution", execution_key, OnRemove::Cascade)];

        fn key(claim: &StoredClaim) -> Key {
            Key::new(claim.id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = ClaimWriter;
    samples = vec![
        StoredClaim {
            id: "admitted".into(),
            repository: "repository".into(),
            space: Some("space".into()),
            holder: Holder::Admission,
            caches: BTreeMap::from([("release".into(), Directory::Held)]),
        },
        StoredClaim {
            id: "running".into(),
            repository: "repository".into(),
            space: Some("space".into()),
            holder: Holder::Execution { execution: "command".into() },
            caches: BTreeMap::from([("release".into(), Directory::Temporary)]),
        },
        StoredClaim {
            id: "warming".into(),
            repository: "repository".into(),
            space: None,
            holder: Holder::Warming { cache: "docs".into() },
            caches: BTreeMap::from([("docs".into(), Directory::Held)]),
        },
        StoredClaim {
            id: "left".into(),
            repository: "repository".into(),
            space: None,
            holder: Holder::LeftWarming { cache: "site".into() },
            caches: BTreeMap::from([("site".into(), Directory::Held)]),
        },
    ];
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredClaim {
    id: CacheClaimId,
    repository: RepositoryId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    space: Option<SpaceId>,
    holder: Holder,
    caches: BTreeMap<String, Directory>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Holder {
    Admission,
    Execution {
        execution: ExecutionId,
    },
    Warming {
        cache: String,
    },
    /// Its steps, which an earlier daemon ran, may still write.
    LeftWarming {
        cache: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Claimant {
    Space(Option<SpaceId>),
    Warming(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub repository: RepositoryId,
    pub claimant: Claimant,
    pub needs: Vec<Need<String>>,
}

impl Request {
    pub fn awaited(&self) -> Vec<String> {
        (self.needs.iter())
            .filter(|need| need.when_busy == WhenBusy::Wait)
            .map(|need| need.cache.clone())
            .collect()
    }
}

fn execution_key(claim: &StoredClaim) -> Option<Key> {
    match &claim.holder {
        Holder::Execution { execution } => Some(Key::new(execution.as_str())),
        Holder::Admission | Holder::Warming { .. } | Holder::LeftWarming { .. } => None,
    }
}

fn holding<'a>(
    state: &'a State,
    repository: &RepositoryId,
) -> impl Iterator<Item = (&'a String, &'a StoredClaim)> {
    (state.all::<ClaimedKind>())
        .filter(move |claim| claim.repository == *repository)
        .flat_map(|claim| claim.caches.iter().map(move |cache| (claim, cache)))
        .filter(|(_, (_, directory))| **directory == Directory::Held)
        .map(|(claim, (cache, _))| (cache, claim))
}

pub fn held(state: &State, repository: &RepositoryId) -> HashSet<String> {
    holding(state, repository)
        .map(|(cache, _)| cache.clone())
        .collect()
}

pub fn holder(state: &State, repository: &RepositoryId, cache: &str) -> Option<CacheHolder> {
    let (_, claim) = holding(state, repository).find(|(held, _)| *held == cache)?;
    Some(match (warmed(claim), &claim.space) {
        (Some(cache), _) => CacheHolder::Warming {
            cache: cache.to_owned(),
        },
        (None, Some(space)) => CacheHolder::Space {
            number: shoal_store::spaces::number(state, space),
        },
        (None, None) => CacheHolder::Space { number: None },
    })
}

pub fn warmings_holding(
    state: &State,
    repository: &RepositoryId,
    caches: &[String],
) -> Vec<String> {
    let mut warmings: Vec<String> = holding(state, repository)
        .filter(|(cache, _)| caches.contains(cache))
        .filter_map(|(_, claim)| warmed(claim).map(str::to_owned))
        .collect();
    warmings.sort();
    warmings.dedup();
    warmings
}

pub fn holding_any(
    state: &State,
    repository: &RepositoryId,
    caches: &[String],
) -> HashSet<CacheClaimId> {
    holding(state, repository)
        .filter(|(cache, _)| caches.contains(cache))
        .map(|(_, claim)| claim.id.clone())
        .collect()
}

pub fn claims_in(state: &State, repository: &RepositoryId) -> HashSet<CacheClaimId> {
    (state.all::<ClaimedKind>())
        .filter(|claim| claim.repository == *repository)
        .map(|claim| claim.id.clone())
        .collect()
}

pub fn left_warmings(state: &State, repository: &RepositoryId) -> HashMap<CacheClaimId, String> {
    (state.all::<ClaimedKind>())
        .filter(|claim| claim.repository == *repository)
        .filter_map(|claim| match &claim.holder {
            Holder::LeftWarming { cache } => Some((claim.id.clone(), cache.clone())),
            Holder::Admission | Holder::Execution { .. } | Holder::Warming { .. } => None,
        })
        .collect()
}

pub fn warmings_among(state: &State, claims: &[CacheClaimId]) -> HashSet<CacheClaimId> {
    let warming = |id: &&CacheClaimId| {
        let stored = state.get::<ClaimedKind>(&key(id));
        stored.and_then(warmed).is_some()
    };
    claims.iter().filter(warming).cloned().collect()
}

fn warmed(claim: &StoredClaim) -> Option<&str> {
    match &claim.holder {
        Holder::Warming { cache } | Holder::LeftWarming { cache } => Some(cache),
        Holder::Admission | Holder::Execution { .. } => None,
    }
}

pub fn claim(tx: &Write<'_>, request: &Request) -> Option<Claim> {
    let needs = &request.needs;
    let granted = exclusive::grant(&held(&tx.state(), &request.repository), needs)?;
    let caches: BTreeMap<String, Directory> = (needs.iter().zip(granted))
        .map(|(need, granted)| {
            let directory = match granted {
                Granted::Held => Directory::Held,
                Granted::Temporary => Directory::Temporary,
            };
            (need.cache.clone(), directory)
        })
        .collect();
    let id = CacheClaimId::generate();
    let (space, holder) = match &request.claimant {
        Claimant::Space(space) => (space.clone(), Holder::Admission),
        Claimant::Warming(cache) => {
            let cache = cache.clone();
            (None, Holder::Warming { cache })
        }
    };
    let stored = StoredClaim {
        id: id.clone(),
        repository: request.repository.clone(),
        space,
        holder,
        caches: caches.clone(),
    };
    tx.put(&ClaimWriter::new(), stored);
    Some(Claim { id, caches })
}

/// Refused where the claim went, as when the daemon restarted before the work
/// registered: another may hold its caches now.
pub fn give_to_execution(
    tx: &Write<'_>,
    id: &CacheClaimId,
    execution: &ExecutionId,
) -> Result<Claim> {
    let stored = tx.state().get::<ClaimedKind>(&key(id)).cloned();
    let stored = stored
        .filter(|claim| claim.holder == Holder::Admission)
        .context(
            "the command's turn at its exclusive caches ended before it started; run it again",
        )?;
    let claim = Claim {
        id: id.clone(),
        caches: stored.caches.clone(),
    };
    let holder = Holder::Execution {
        execution: execution.clone(),
    };
    tx.put(&ClaimWriter::new(), StoredClaim { holder, ..stored });
    Ok(claim)
}

pub fn of_execution(state: &State, execution: &ExecutionId) -> Option<Claim> {
    let holder = Holder::Execution {
        execution: execution.clone(),
    };
    (state.all::<ClaimedKind>())
        .find(|claim| claim.holder == holder)
        .map(|claim| Claim {
            id: claim.id.clone(),
            caches: claim.caches.clone(),
        })
}

/// An execution that holds the claim releases it with its record.
pub fn end(tx: &Write<'_>, id: &CacheClaimId) {
    let by_execution = |claim: &StoredClaim| matches!(claim.holder, Holder::Execution { .. });
    let stored = tx.state().get::<ClaimedKind>(&key(id)).map(by_execution);
    if stored == Some(false) {
        tx.remove(&ClaimWriter::new(), &key(id));
    }
}

/// Warmings keep their claims until their steps are gone.
pub fn take_over(tx: &Write<'_>) {
    let earlier: Vec<StoredClaim> = (tx.state().all::<ClaimedKind>()).cloned().collect();
    for claim in earlier {
        match &claim.holder {
            Holder::Admission => end(tx, &claim.id),
            Holder::Warming { cache } => {
                let holder = Holder::LeftWarming {
                    cache: cache.clone(),
                };
                tx.put(&ClaimWriter::new(), StoredClaim { holder, ..claim });
            }
            Holder::Execution { .. } | Holder::LeftWarming { .. } => {}
        }
    }
}

fn key(id: &CacheClaimId) -> Key {
    Key::new(id.as_str())
}

#[cfg(test)]
mod tests;
