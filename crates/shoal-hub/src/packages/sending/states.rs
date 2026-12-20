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
    SendState {
        Current => "current",
        Changed => "changed",
        /// Recorded before the package's stream started.
        Sending => "sending",
        Retrying => "retrying",
    }
}

shoal_store::operation_lifecycle! {
    pub(crate) PackageSends(SendState) of MemberOperations where kind = MemberOperationKind::Package {
        Current => Changed, Sending;
        Changed => Current, Sending;
        Sending => Current, Changed, Retrying;
        Retrying => Current, Sending;
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Sends {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tried_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsent_since: Option<UnixTime>,
}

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

struct Recorded {
    id: OperationId,
    standing: Standing,
}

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

#[cfg(test)]
pub(super) fn standing(state: &State, id: &SpaceId) -> Result<Standing> {
    Ok((recorded(state, id)?).map_or_else(Standing::default, |recorded| recorded.standing))
}

pub(super) fn change(tx: &Write<'_>, id: &SpaceId, event: Event<'_>) -> Result<Standing> {
    Ok(record(tx, id, event)?.1)
}

/// A space with nothing recorded has no sent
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

/// A space that left this machine meanwhile took that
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

pub(in crate::packages) fn sent_state(state: &State, id: &SpaceId) -> Result<Option<String>> {
    Ok(recorded(state, id)?.and_then(|recorded| recorded.standing.sends.sent))
}

pub(in crate::packages) fn unsent_since(state: &State, id: &SpaceId) -> Result<Option<UnixTime>> {
    Ok(recorded(state, id)?.and_then(|recorded| recorded.standing.sends.unsent_since))
}

pub(in crate::packages) fn unsent(state: &State) -> Result<HashMap<SpaceId, UnixTime>> {
    let operations =
        operation_kinds::of_kind::<MemberOperations>(state, MemberOperationKind::Package);
    let sends = (operations.into_iter()).map(|operation| {
        let subject = operation.subject.clone();
        Ok((subject, read(operation)?.standing.sends))
    });
    Ok(unsent_of(sends.collect::<Result<_>>()?))
}

fn unsent_of(sends: Vec<(SpaceId, Sends)>) -> HashMap<SpaceId, UnixTime> {
    (sends.into_iter())
        .filter_map(|(id, sends)| Some((id, sends.unsent_since?)))
        .collect()
}

#[cfg(test)]
mod tests;
