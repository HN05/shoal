//! What a machine records of sending each space's packages to the hub: one
//! operation of its operations table per space, whose state says where the
//! sends stand.
use std::collections::HashMap;

use anyhow::{Result, bail, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::claims::ClaimId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::operation_kinds;
use shoal_store::operations::OperationId;
use shoal_store::transitions::Transition;
use shoal_store::{State, Write};

use super::decide::{Event, Standing, decide};
use crate::operations::{
    MemberOperation, MemberOperationKind, MemberOperationRecord, MemberOperations,
};
use crate::time::UnixTime;

shoal_states::states! {
    /// Where sending a space's packages to the hub stands.
    SendState {
        /// The hub keeps a package that holds what the space had at the
        /// last look.
        Current => "current",
        /// The space has changes the hub's package lacks, which its next
        /// send carries.
        Changed => "changed",
        /// A package is on its way, recorded before its stream started. The
        /// hub's package may lack what it carries.
        Sending => "sending",
        /// The last send failed, and the next waits before it tries again.
        Retrying => "retrying",
    }
}

shoal_store::operation_lifecycle! {
    /// Sending a space's packages to the hub.
    pub(crate) PackageSends(SendState) of MemberOperations where kind = MemberOperationKind::Package {
        Current => Changed, Sending;
        Changed => Current, Sending;
        Sending => Current, Changed, Retrying;
        Retrying => Current, Sending;
    }
}

/// What a machine recorded of sending the packages of one of its spaces.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Sends {
    /// The state the last package that reached the hub holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<String>,
    /// When it last began to send one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tried_at: Option<UnixTime>,
    /// Since when the space has changes the hub's package lacks; none
    /// while its sends are current.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsent_since: Option<UnixTime>,
}

/// The records the pins sample.
#[cfg(test)]
pub(crate) fn sends_samples() -> Vec<Sends> {
    vec![
        Sends {
            sent: Some("state-1".to_owned()),
            tried_at: Some(UnixTime::from_seconds(1_700_000_000)),
            unsent_since: Some(UnixTime::from_seconds(1_700_000_060)),
        },
        Sends::default(),
    ]
}

/// A space's operation of sending its packages, as its row holds it.
struct Recorded {
    id: OperationId,
    standing: Standing,
}

/// The operation of sending the packages of the space `id`, none before
/// anything was recorded of it.
fn recorded(state: &State, id: &SpaceId) -> Result<Option<Recorded>> {
    let operations = operation_kinds::of_subject::<MemberOperations>(state, id);
    let mut packages =
        (operations.into_iter()).filter(|operation| operation.kind == MemberOperationKind::Package);
    let recorded = packages.next().map(read).transpose()?;
    ensure!(
        packages.next().is_none(),
        "space {id} has more than one record of sending its packages"
    );
    Ok(recorded)
}

fn read(operation: &MemberOperationRecord) -> Result<Recorded> {
    let state = operation.state()?;
    let MemberOperation::Package(sends) = &operation.record else {
        bail!("operation {} records no package sends", operation.id);
    };
    Ok(Recorded {
        id: operation.id,
        standing: Standing {
            state,
            sends: sends.clone(),
            claimed: operation.claimed(),
        },
    })
}

/// Where the sends of the space `id` stand.
#[cfg(test)]
pub(super) fn standing(state: &State, id: &SpaceId) -> Result<Standing> {
    Ok((recorded(state, id)?).map_or_else(Standing::default, |recorded| recorded.standing))
}

/// Decide where `event` moves the sends of the space `id`, record it, and
/// return where they stand now.
pub(super) fn change(tx: &Write<'_>, id: &SpaceId, event: Event<'_>) -> Result<Standing> {
    Ok(record(tx, id, event)?.1)
}

/// Record that the hub keeps no package of each of the spaces `ids`, as
/// this machine learned at `now`. A space with nothing recorded has no sent
/// package to forget, and its first look sends it anyway; one removed here
/// meanwhile has no row to record it on.
pub(super) fn lacking(tx: &Write<'_>, ids: &[SpaceId], now: UnixTime) -> Result<()> {
    for id in ids {
        if recorded(&tx.state(), id)?.is_some() {
            change(tx, id, Event::Lacking { now })?;
        }
    }
    Ok(())
}

/// Record that this machine begins to send a package of the space `id` at
/// `now`, which `claim` carries out, before its stream starts. Returns the operation the send belongs to.
pub(super) fn begin(
    tx: &Write<'_>,
    id: &SpaceId,
    now: UnixTime,
    claim: ClaimId,
) -> Result<OperationId> {
    let Some(operation) = record(tx, id, Event::Began { now })?.0 else {
        bail!("space {id} began a send it did not record");
    };
    MemberOperations::claim(tx, operation, claim.into())?;
    Ok(operation)
}

/// Record how the send that `operation` of the space `id` began ended, as
/// `event` says. A space that left this machine meanwhile took that
/// operation with it, and one that came back has another, which the send
/// no longer speaks for.
pub(super) fn end(
    tx: &Write<'_>,
    id: &SpaceId,
    operation: OperationId,
    event: Event<'_>,
) -> Result<()> {
    if recorded(&tx.state(), id)?.is_some_and(|recorded| recorded.id == operation) {
        change(tx, id, event)?;
    }
    Ok(())
}

/// [`change`], returning the operation too, none while nothing is
/// recorded of the space.
fn record(
    tx: &Write<'_>,
    id: &SpaceId,
    event: Event<'_>,
) -> Result<(Option<OperationId>, Standing)> {
    let recorded = recorded(&tx.state(), id)?;
    let before =
        (recorded.as_ref()).map_or_else(Standing::default, |recorded| recorded.standing.clone());
    let after = decide(&before, event);
    let operation = match recorded {
        Some(recorded) => {
            apply(tx, &recorded, &after)?;
            Some(recorded.id)
        }
        None if after != before => Some(start(tx, id, &after)?),
        None => None,
    };
    Ok((operation, after))
}

/// Record where the sends of the space `id` stand from now on, its first
/// record.
fn start(tx: &Write<'_>, id: &SpaceId, standing: &Standing) -> Result<OperationId> {
    let record = MemberOperation::Package(standing.sends.clone());
    let kind = MemberOperationKind::Package;
    Ok(MemberOperations::start(
        tx,
        id,
        kind,
        standing.state,
        record,
    ))
}

/// Record that the sends of `recorded` stand at `after`.
fn apply(tx: &Write<'_>, recorded: &Recorded, after: &Standing) -> Result<()> {
    let (id, before) = (recorded.id, &recorded.standing);
    if after.state != before.state {
        let moved = PackageSends::transition(tx, &id, &[before.state], after.state)?;
        ensure!(
            moved == Transition::Moved,
            "the package sends {id} changed while their decision was recorded"
        );
    }
    if after.sends != before.sends {
        let record = MemberOperation::Package(after.sends.clone());
        MemberOperations::rewrite(tx, id, record)?;
    }
    Ok(())
}

/// The state the last package of the space `id` that reached the hub
/// holds, none before one did.
pub(in crate::packages) fn sent_state(state: &State, id: &SpaceId) -> Result<Option<String>> {
    Ok(recorded(state, id)?.and_then(|recorded| recorded.standing.sends.sent))
}

/// Since when each space has changes the hub's package lacks, of those
/// that have.
pub(in crate::packages) fn unsent(state: &State) -> Result<HashMap<SpaceId, UnixTime>> {
    let operations =
        operation_kinds::of_kind::<MemberOperations>(state, MemberOperationKind::Package);
    let sends = (operations.into_iter()).map(|operation| {
        let subject = operation.subject.clone();
        Ok((subject, read(operation)?.standing.sends))
    });
    Ok(unsent_of(sends.collect::<Result<_>>()?))
}

/// Since when each space of `sends` has changes the hub's package lacks,
/// of those that have.
fn unsent_of(sends: Vec<(SpaceId, Sends)>) -> HashMap<SpaceId, UnixTime> {
    (sends.into_iter())
        .filter_map(|(id, sends)| Some((id, sends.unsent_since?)))
        .collect()
}

#[cfg(test)]
mod tests;
