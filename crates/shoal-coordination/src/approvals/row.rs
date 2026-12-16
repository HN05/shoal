//! A request's record, and the hold on its space's number that a request
//! its repository owns keeps in core, where the numbering of spaces reads
//! it.
use anyhow::{Context, Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    repository_ids::RepositoryId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::subscriptions::changes::Affected;
use shoal_protocol::{approvals::GateState, config::repo::Lifetime, space_names::SpaceName};
use shoal_store::kinds::{Index, Lifecycle, OnRemove, Reference};
use shoal_store::number_holds::{self, NumberHold, NumberHoldWriter};
use shoal_store::repositories::RepositoryKind;
use shoal_store::transitions::Transition;
use shoal_store::{Key, Read, State, Write, kind_ids};

pub mod pending;

use super::{ApprovalRequest, DecisionStatus, GateStep, Specification, Target};
use crate::{forge::items::reference::ItemRef, item_numbers::ItemNumber, time::UnixTime};

shoal_store::stored_record! {
    /// An approval request. One a space made goes with the space; one its
    /// repository owns, a proposed issue, goes with the repository.
    pub(crate) RequestKind(StoredRequest) kind access_requests {
        const REFERENCES: &'static [Reference<StoredRequest>] = &[
            Reference::kind::<shoal_store::space_records::SpaceKind>("space",
                |request| request.space_id.as_ref().map(|id| Key::new(id.as_str())),
                OnRemove::Cascade,
            ),
            Reference::kind::<RepositoryKind>(
                "repository",
                |request| request.repository_id.as_ref().map(|id| Key::new(id.as_str())),
                OnRemove::Cascade,
            ),
        ];
        const UNIQUE: &'static [Index<StoredRequest>] = &[BY_NUMBER, CURRENT];
        const INDEXES: &'static [Index<StoredRequest>] =
            &[BY_SPACE, BY_PROPOSER, BY_DECIDER, BY_REPOSITORY];
        const LIFECYCLE: Option<Lifecycle<StoredRequest>> = Some(Lifecycle {
            field: "status",
            state: |request| request.status.as_str(),
            // A decided or retired one never waits again; a decided one is
            // outdated once the commit it binds moves on.
            moves: &[
                (DecisionStatus::Pending.as_str(), DecisionStatus::Approved.as_str()),
                (DecisionStatus::Pending.as_str(), DecisionStatus::Denied.as_str()),
                (DecisionStatus::Pending.as_str(), DecisionStatus::Outdated.as_str()),
                (DecisionStatus::Pending.as_str(), DecisionStatus::Withdrawn.as_str()),
                (DecisionStatus::Approved.as_str(), DecisionStatus::Outdated.as_str()),
                (DecisionStatus::Denied.as_str(), DecisionStatus::Outdated.as_str()),
            ],
        });

        fn key(request: &StoredRequest) -> Key {
            Key::new(request.key.as_str())
        }

        fn space(request: &StoredRequest) -> Option<SpaceId> {
            request.space_id.clone().or_else(|| request.proposer_id.clone())
        }

        fn affects(_state: &State, request: &StoredRequest) -> Vec<Affected> {
            let spaces = [&request.space_id, &request.proposer_id].into_iter().flatten();
            let spaces = spaces.cloned().map(Affected::Space);
            [Affected::Approval(request.key.clone())].into_iter().chain(spaces).collect()
        }
    }
    schema = crate::SCHEMA;
    writer = RequestWriter;
    samples = tests::records();
}

/// The request each number names.
const BY_NUMBER: Index<StoredRequest> = Index {
    name: "by_number",
    key: |request| Some(number_key(request.number)),
};

/// The active request of each space, target and name, of which there is
/// one at most.
const CURRENT: Index<StoredRequest> = Index {
    name: "current",
    key: |request| {
        let space = request.space_id.as_ref().filter(|_| request.active)?;
        Some(current_key(space, &request.target, &request.name))
    },
};

/// The requests each space made, but those its repository owns.
const BY_SPACE: Index<StoredRequest> = Index {
    name: "by_space",
    key: |request| request.space_id.as_ref().map(|id| Key::new(id.as_str())),
};

/// The requests each space proposed that its repository owns.
const BY_PROPOSER: Index<StoredRequest> = Index {
    name: "by_proposer",
    key: |request| request.proposer_id.as_ref().map(|id| Key::new(id.as_str())),
};

/// The requests each party decides, space 0 for the user.
const BY_DECIDER: Index<StoredRequest> = Index {
    name: "by_decider",
    key: |request| Some(Key::new(request.decider.as_str())),
};

/// The requests each repository owns.
const BY_REPOSITORY: Index<StoredRequest> = Index {
    name: "by_repository",
    key: |request| {
        request
            .repository_id
            .as_ref()
            .map(|id| Key::new(id.as_str()))
    },
};

fn number_key(number: ItemNumber) -> Key {
    Key::of(&[&number.space.get().to_string(), &number.item.to_string()])
}

fn current_key(space: &SpaceId, target: &Target, name: &str) -> Key {
    Key::of(&[space.as_str(), &target.to_string(), name])
}

/// What a request's record holds: each field of the request but those
/// derived from other records, with its place among the requests.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredRequest {
    key: String,
    /// Its place in the order requests were made.
    order: i64,
    number: ItemNumber,
    /// The space that made it, none for one its repository owns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    space_id: Option<SpaceId>,
    /// The space that proposed one its repository owns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    proposer_id: Option<SpaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repository_id: Option<RepositoryId>,
    target: Target,
    name: String,
    status: DecisionStatus,
    /// The party that decides it, space 0 for the user.
    decider: SpaceId,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    space: Option<SpaceName>,
    specification: Specification,
    lifetime: Lifetime,
    reason: String,
    created_at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    decided_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    routed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<ItemRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    operation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gate: Option<StoredGate>,
}

impl StoredRequest {
    /// `request` as its record keeps it at `order`. One its repository
    /// owns names its space as the proposer instead of the owner, so it
    /// stays when the space goes.
    fn of(request: &ApprovalRequest, order: i64) -> Self {
        // Destructured whole, so that a new field is placed in the record
        // or derived.
        let ApprovalRequest {
            number,
            key,
            space_id,
            space,
            space_removed: _,
            repository_id,
            target,
            name,
            specification,
            lifetime,
            reason,
            status,
            created_at,
            decided_at,
            active,
            routed,
            decider,
            decidable: _,
            url,
            warnings,
            operation,
            gate,
            order: _,
        } = request.clone();
        let (owner, proposer) = match repository_id {
            Some(_) => (None, Some(space_id)),
            None => (Some(space_id), None),
        };
        Self {
            key,
            order,
            number,
            space_id: owner,
            proposer_id: proposer,
            repository_id,
            target,
            name,
            status,
            decider: SpaceId::or_root(decider.as_ref()),
            active,
            space,
            specification,
            lifetime,
            reason,
            created_at,
            decided_at,
            routed,
            url,
            warnings,
            operation,
            gate: gate.as_ref().map(StoredGate::of),
        }
    }

    /// The request this keeps, whose space is gone when `space_removed`.
    fn request(&self, space_removed: bool) -> Result<ApprovalRequest> {
        let number = self.number;
        let invalid = || {
            format!(
                "approval request {number} has an invalid record",
                number = number.approval()
            )
        };
        let gate = (self.gate.clone())
            .map(StoredGate::step)
            .transpose()
            .with_context(invalid)?;
        Ok(ApprovalRequest {
            number,
            key: self.key.clone(),
            space_id: (self.space_id.clone().or_else(|| self.proposer_id.clone())).with_context(
                || {
                    format!(
                        "approval request {number} names no space",
                        number = number.approval()
                    )
                },
            )?,
            space: self.space.clone(),
            space_removed,
            repository_id: self.repository_id.clone(),
            target: self.target.clone(),
            name: self.name.clone(),
            specification: self.specification.clone(),
            lifetime: self.lifetime,
            reason: self.reason.clone(),
            status: self.status,
            created_at: self.created_at,
            decided_at: self.decided_at,
            active: self.active,
            routed: self.routed,
            decider: self.decider.clone().unless_root(),
            decidable: false,
            url: self.url.clone(),
            warnings: self.warnings.clone(),
            operation: self.operation.clone(),
            gate,
            order: self.order,
        })
    }
}

/// The gate's step as a request's record keeps it: its state, and what
/// the step says beside it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct StoredGate {
    state: GateState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rule: Option<String>,
}

impl StoredGate {
    fn of(step: &GateStep) -> Self {
        let (error, reason, rule) = match step.clone() {
            GateStep::Deciding | GateStep::Allowed => (None, None, None),
            GateStep::Unapplied { error } => (Some(error), None, None),
            GateStep::Unjudged { reason } => (None, Some(reason), None),
            GateStep::Escalated { reason, rule } => (None, Some(reason), Some(rule)),
        };
        Self {
            state: step.state(),
            error,
            reason,
            rule,
        }
    }

    /// The step this says, refused when its state takes other details.
    fn step(self) -> Result<GateStep> {
        Ok(match self {
            Self {
                state: GateState::Deciding,
                error: None,
                reason: None,
                rule: None,
            } => GateStep::Deciding,
            Self {
                state: GateState::Allowed,
                error: None,
                reason: None,
                rule: None,
            } => GateStep::Allowed,
            Self {
                state: GateState::Unapplied,
                error: Some(error),
                reason: None,
                rule: None,
            } => GateStep::Unapplied { error },
            Self {
                state: GateState::Unjudged,
                error: None,
                reason: Some(reason),
                rule: None,
            } => GateStep::Unjudged { reason },
            Self {
                state: GateState::Escalated,
                error: None,
                reason: Some(reason),
                rule: Some(rule),
            } => GateStep::Escalated { reason, rule },
            Self { state, .. } => {
                bail!("the gate's step {state} does not take the details recorded")
            }
        })
    }
}

/// The requests a read of records selects, before their records are read
/// into requests.
pub(super) struct Selected<'a> {
    requests: Vec<&'a StoredRequest>,
}

impl<'a> Selected<'a> {
    /// The requests `index` maps `key` to.
    fn found(state: &'a State, index: &Index<StoredRequest>, key: &Key) -> Self {
        Self {
            requests: state.find::<RequestKind>(index, key).collect(),
        }
    }

    /// No request.
    pub(super) fn none() -> Self {
        Self {
            requests: Vec::new(),
        }
    }

    /// Every request.
    pub(super) fn every(state: &'a State) -> Self {
        Self {
            requests: state.all::<RequestKind>().collect(),
        }
    }

    /// The requests the space `id` made, but those its repository owns.
    pub(super) fn of_space(state: &'a State, id: &SpaceId) -> Self {
        Self::found(state, &BY_SPACE, &Key::new(id.as_str()))
    }

    /// The requests the space `id` proposed that its repository owns.
    pub(super) fn proposed_by(state: &'a State, id: &SpaceId) -> Self {
        Self::found(state, &BY_PROPOSER, &Key::new(id.as_str()))
    }

    /// The requests routed to the party `id`, space 0 for the user.
    pub(super) fn decided_by(state: &'a State, id: &SpaceId) -> Self {
        Self::found(state, &BY_DECIDER, &Key::new(id.as_str()))
    }

    /// The requests the repository `id` owns.
    pub(super) fn of_repository(state: &'a State, id: &RepositoryId) -> Self {
        Self::found(state, &BY_REPOSITORY, &Key::new(id.as_str()))
    }

    /// These and `other`'s requests, each once.
    pub(super) fn and(mut self, other: Self) -> Self {
        for request in other.requests {
            if !self.requests.iter().any(|held| held.key == request.key) {
                self.requests.push(request);
            }
        }
        self
    }

    /// Those of these requests whose record `keep` keeps.
    pub(super) fn filter(mut self, keep: impl Fn(&Filtered<'_>) -> bool) -> Self {
        self.requests.retain(|request| keep(&Filtered(request)));
        self
    }

    /// What `read` reads of each of these records, in the order the
    /// requests were made, whether or not the record decodes into a request.
    pub(super) fn map<T>(mut self, read: impl Fn(&Filtered<'_>) -> T) -> Vec<T> {
        self.requests.sort_by_key(|request| request.order);
        (self.requests.into_iter())
            .map(|request| read(&Filtered(request)))
            .collect()
    }

    /// The requests these records keep, in the order they were made. One
    /// whose record does not decode is left out, so that one bad record
    /// fails no list of the others; the daemon logs it as it starts.
    pub(super) fn requests(mut self, read: &Read<'_>) -> Result<Vec<ApprovalRequest>> {
        self.requests.sort_by_key(|request| request.order);
        let mut requests = Vec::new();
        for stored in self.requests {
            if let Ok(request) = stored.request(space_removed(read, stored)?) {
                requests.push(request);
            }
        }
        Ok(requests)
    }
}

/// What a filter of [`Selected`] reads of a request's record.
pub(super) struct Filtered<'a>(&'a StoredRequest);

impl Filtered<'_> {
    pub(super) fn key(&self) -> &str {
        &self.0.key
    }

    pub(super) fn number(&self) -> ItemNumber {
        self.0.number
    }

    pub(super) fn proposer_id(&self) -> Option<&SpaceId> {
        self.0.proposer_id.as_ref()
    }

    pub(super) fn target(&self) -> &Target {
        &self.0.target
    }

    pub(super) fn name(&self) -> &str {
        &self.0.name
    }

    pub(super) fn status(&self) -> DecisionStatus {
        self.0.status
    }

    pub(super) fn active(&self) -> bool {
        self.0.active
    }

    pub(super) fn space_id(&self) -> Option<&SpaceId> {
        self.0.space_id.as_ref()
    }
}

/// Whether the space of `stored`, a request its repository owns, is gone,
/// which only a proposed issue outlives.
fn space_removed(read: &Read<'_>, stored: &StoredRequest) -> Result<bool> {
    if stored.repository_id.is_none() {
        return Ok(false);
    }
    Ok(!shoal_store::spaces::holds_number(
        read.state(),
        stored.number.space,
    ))
}

/// The keys of every request, which subscriptions and listings show.
pub fn shown_keys(state: &State) -> Vec<String> {
    (state.all::<RequestKind>())
        .map(|stored| stored.key.clone())
        .collect()
}

/// The request stored under `key` as subscriptions and listings show it,
/// with the spaces a listing of a space's requests finds it by: the space
/// that made it or proposed it, and the one it is routed to.
pub fn shown(read: &Read<'_>, key: &str) -> Result<Option<(ApprovalRequest, Vec<SpaceId>)>> {
    let Some(stored) = read.state().get::<RequestKind>(&Key::new(key)) else {
        return Ok(None);
    };
    // A record that no longer reads is left out, as a listing leaves it.
    let Ok(request) = stored.request(space_removed(read, stored)?) else {
        return Ok(None);
    };
    let decider = Some(&stored.decider).filter(|decider| !decider.is_root());
    let spaces = [
        stored.space_id.as_ref(),
        stored.proposer_id.as_ref(),
        decider,
    ];
    let mut spaces: Vec<SpaceId> = spaces.into_iter().flatten().cloned().collect();
    spaces.dedup();
    Ok(Some((request, spaces)))
}

/// The request stored under `key`.
pub(crate) fn by_key(read: &Read<'_>, key: &str) -> Result<Option<ApprovalRequest>> {
    let Some(stored) = read.state().get::<RequestKind>(&Key::new(key)) else {
        return Ok(None);
    };
    Ok(Some(stored.request(space_removed(read, stored)?)?))
}

/// The request numbered `number`.
pub(crate) fn by_number(read: &Read<'_>, number: ItemNumber) -> Result<Option<ApprovalRequest>> {
    let found = read
        .state()
        .find::<RequestKind>(&BY_NUMBER, &number_key(number));
    let Some(stored) = found.into_iter().next() else {
        return Ok(None);
    };
    Ok(Some(stored.request(space_removed(read, stored)?)?))
}

/// The active request of the space `owner` for `target` and `name`.
pub(crate) fn current(
    read: &Read<'_>,
    owner: &SpaceId,
    target: &Target,
    name: &str,
) -> Result<Option<ApprovalRequest>> {
    let key = current_key(owner, target, name);
    let found = read.state().find::<RequestKind>(&CURRENT, &key);
    let Some(stored) = found.into_iter().next() else {
        return Ok(None);
    };
    Ok(Some(stored.request(space_removed(read, stored)?)?))
}

/// The numbers the requests of the space numbered `space` hold.
pub(crate) fn numbers_of(state: &State, space: SpaceNumber) -> Vec<u32> {
    (state.all::<RequestKind>())
        .filter(|request| request.number.space == space)
        .map(|request| request.number.item)
        .collect()
}

/// The number the request stored under `key` holds, whether or not its
/// record gives a request back.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn number_of(state: &State, key: &str) -> Option<ItemNumber> {
    Some(state.get::<RequestKind>(&Key::new(key))?.number)
}

/// Make the request numbered `number` the space `space`'s.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn give_to(tx: &Write<'_>, number: ItemNumber, space: &SpaceId) -> Result<()> {
    let state = tx.state();
    let found = state.find::<RequestKind>(&BY_NUMBER, &number_key(number));
    if let Some(stored) = found.into_iter().next().cloned() {
        let given = StoredRequest {
            space_id: Some(space.clone()),
            ..stored
        };
        tx.put(&RequestWriter::new(), given);
    }
    Ok(())
}

/// Whether a request holds `number`.
pub(crate) fn holds_number(state: &State, number: ItemNumber) -> bool {
    (state.find::<RequestKind>(&BY_NUMBER, &number_key(number)))
        .next()
        .is_some()
}

/// Whether an active request, such as a pending issue proposal, is of the
/// repository `id`.
pub fn active_in_repository(state: &State, id: &RepositoryId) -> bool {
    (state.find::<RequestKind>(&BY_REPOSITORY, &Key::new(id.as_str())))
        .any(|request| request.active)
}

/// Why each stored request whose record does not decode fails, by its key.
pub(super) fn undecodable(state: &State) -> Vec<(String, anyhow::Error)> {
    let failing = state.all::<RequestKind>().filter_map(|stored| {
        let error = stored.request(false).err()?;
        Some((stored.key.clone(), error))
    });
    failing.collect()
}

/// Record the new `request`, after every request made before it.
pub fn insert(tx: &Write<'_>, request: &ApprovalRequest) -> Result<()> {
    let order = kind_ids::next(tx, &RequestWriter::new());
    let stored = StoredRequest::of(request, order);
    if let Some(repository) = &stored.repository_id {
        hold_number(tx, &stored.key, repository, stored.number);
    }
    tx.put(&RequestWriter::new(), stored);
    Ok(())
}

/// Have the request stored under `key` hold a gate's step whose details
/// its state does not take, so its record gives no request back, as a
/// test of what lists past such a record needs.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn corrupt_gate(tx: &Write<'_>, key: &str) -> Result<()> {
    let stored = recorded(tx, key)?;
    let gate = Some(StoredGate {
        state: GateState::Allowed,
        error: Some("an allowed step takes no error".into()),
        reason: None,
        rule: None,
    });
    tx.put(&RequestWriter::new(), StoredRequest { gate, ..stored });
    Ok(())
}

/// Store what `request` says now in place of the record under its key;
/// its owner, target, name, number, status and place stay. Its status
/// moves only through [`transition`].
pub fn write(tx: &Write<'_>, request: &ApprovalRequest) -> Result<()> {
    let stored = recorded(tx, &request.key)?;
    let changed = StoredRequest {
        key: stored.key.clone(),
        order: stored.order,
        number: stored.number,
        space_id: stored.space_id.clone(),
        proposer_id: stored.proposer_id.clone(),
        repository_id: stored.repository_id.clone(),
        target: stored.target.clone(),
        name: stored.name.clone(),
        status: stored.status,
        ..StoredRequest::of(request, stored.order)
    };
    tx.put(&RequestWriter::new(), changed);
    Ok(())
}

/// The record stored under `key`.
fn recorded(tx: &Write<'_>, key: &str) -> Result<StoredRequest> {
    (tx.state().get::<RequestKind>(&Key::new(key)))
        .cloned()
        .with_context(|| format!("approval request {key} was removed meanwhile"))
}

/// Move the request stored under `key` from one of `from` to `to`; what
/// the move found.
pub(super) fn transition(
    tx: &Write<'_>,
    key: &str,
    from: &[DecisionStatus],
    to: DecisionStatus,
) -> Result<Transition<DecisionStatus>> {
    let Some(stored) = tx.state().get::<RequestKind>(&Key::new(key)).cloned() else {
        return Ok(Transition::Gone);
    };
    if !from.contains(&stored.status) {
        return Ok(Transition::Stale(stored.status));
    }
    let moved = StoredRequest {
        status: to,
        ..stored
    };
    tx.put(&RequestWriter::new(), moved);
    Ok(Transition::Moved)
}

/// Forget the request stored under `key`, with the hold on its space's
/// number.
pub(crate) fn remove(tx: &Write<'_>, key: &str) -> Result<()> {
    if tx.remove(&RequestWriter::new(), &Key::new(key)) {
        tx.remove(&NumberHoldWriter::new(), &Key::new(key));
    }
    Ok(())
}

/// Number the request stored under `key` after its space's new number
/// `space`, its hold included.
pub(crate) fn renumber(tx: &Write<'_>, key: &str, space: SpaceNumber) -> Result<()> {
    let stored = recorded(tx, key)?;
    if let Some(hold) = number_holds::hold(&tx.state(), key).cloned() {
        let number = space;
        tx.put(&NumberHoldWriter::new(), NumberHold { number, ..hold });
    }
    let number = ItemNumber {
        space,
        ..stored.number
    };
    tx.put(&RequestWriter::new(), StoredRequest { number, ..stored });
    Ok(())
}

/// Keep the number of the space that proposed the request `key`, which
/// the repository `repository` owns, from another space while the request
/// lasts.
fn hold_number(tx: &Write<'_>, key: &str, repository: &RepositoryId, number: ItemNumber) {
    let hold = NumberHold {
        request_id: key.to_owned(),
        repository_id: repository.clone(),
        number: number.space,
    };
    tx.put(&NumberHoldWriter::new(), hold);
}

#[cfg(test)]
mod tests;
