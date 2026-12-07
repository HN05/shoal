//! What the hub records of each package it keeps: one operation of its
//! directory's operations kind per space, whose state says whether a
//! hand-over sent the package, and whose record says which machine sent
//! it, when it was built and what continues its space.
use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_store::operation_kinds;
use shoal_store::operations::OperationId;
use shoal_store::transitions::Transition;
use shoal_store::{State, Write};

use crate::kept_messages::Kept as KeptMessage;
use crate::operations::{
    DirectoryOperation, DirectoryOperationKind, DirectoryOperationRecord, DirectoryOperations,
};
use crate::time::UnixTime;

mod decide;

pub(crate) use decide::Change;
use decide::{arrived, keeps};

shoal_states::states! {
    /// How the hub keeps a space's package.
    KeptState {
        /// The latest package of the space its machine sent.
        Kept => "kept",
        /// A package a hand-over sent, or a later one of the same machine,
        /// which stays while its machine is out of risk, since the hub may
        /// still continue the space from it.
        HandedOver => "handed_over",
    }
}

shoal_store::operation_lifecycle! {
    /// Keeping a space's package on the hub.
    pub(crate) KeptPackages(KeptState) of DirectoryOperations
    where kind = DirectoryOperationKind::Package {
        Kept => HandedOver;
    }
}

/// What the hub keeps of a package beside its file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct KeptPackage {
    /// The machine that sent it, which the directory lists its space under.
    pub member: MemberId,
    /// When that machine built it, by its clock.
    pub built_at: UnixTime,
    /// Its size in bytes.
    pub size: u64,
    pub kept_at: UnixTime,
    /// The start its agent would make elsewhere, which places a takeover,
    /// as the machine sent it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<KeptMessage>,
}

/// The records the pins sample.
#[cfg(test)]
pub(crate) fn kept_samples() -> Vec<KeptPackage> {
    let package = |start| KeptPackage {
        member: MemberId::from("laptop".to_owned()),
        built_at: UnixTime::from_seconds(1_700_000_000),
        size: 4096,
        kept_at: UnixTime::from_seconds(1_700_000_060),
        start,
    };
    let start = |release| {
        let message = serde_json::json!({"name": "repo"});
        Some(crate::kept_messages::kept_by(release, &message))
    };
    vec![
        package(None),
        package(start(Some("0.22.1"))),
        // As a release before Shoal recorded releases kept it.
        package(start(None)),
    ]
}

/// A package the hub keeps, as its operation's row holds it.
pub(crate) struct Recorded {
    pub id: OperationId,
    pub space: SpaceId,
    pub state: KeptState,
    pub package: KeptPackage,
}

fn read(operation: &DirectoryOperationRecord) -> Result<Recorded> {
    let state = operation.state()?;
    let DirectoryOperation::Package(package) = &operation.record;
    Ok(Recorded {
        id: operation.id,
        space: operation.subject.clone(),
        state,
        package: package.clone(),
    })
}

/// The package the hub keeps of the space `id`.
pub(crate) fn of_space(state: &State, id: &SpaceId) -> Result<Option<Recorded>> {
    let operations = operation_kinds::of_subject::<DirectoryOperations>(state, id);
    let mut packages = (operations.into_iter())
        .filter(|operation| operation.kind == DirectoryOperationKind::Package);
    let recorded = packages.next().map(read).transpose()?;
    ensure!(
        packages.next().is_none(),
        "the hub keeps more than one package of space {id}"
    );
    Ok(recorded)
}

/// Every package the hub keeps.
pub(crate) fn all(state: &State) -> Result<Vec<Recorded>> {
    let kind = DirectoryOperationKind::Package;
    (operation_kinds::of_kind::<DirectoryOperations>(state, kind).into_iter())
        .map(read)
        .collect()
}

/// The packages the hub keeps that `member` sent.
pub(crate) fn of_member(state: &State, member: &MemberId) -> Result<Vec<Recorded>> {
    let all = all(state)?.into_iter();
    Ok(all.filter(|kept| &kept.package.member == member).collect())
}

/// Keep `package` of the space `id`, a hand-over's or not, in place of the
/// one the hub keeps. Refuses a package its machine built before the one
/// the hub keeps of that machine.
pub(crate) fn keep(
    tx: &Write<'_>,
    id: &SpaceId,
    package: KeptPackage,
    handed_over: bool,
) -> Result<()> {
    let kept = of_space(&tx.state(), id)?;
    let before = (kept.as_ref()).map(|kept| (kept.state, &kept.package));
    let state = arrived(before, (&package.member, package.built_at), handed_over)?;
    let member = package.member.clone();
    let record = DirectoryOperation::Package(package);
    let kept = match kept {
        Some(kept) if kept.package.member == member => kept,
        other => {
            if let Some(other) = other {
                DirectoryOperations::finish(tx, other.id);
            }
            let kind = DirectoryOperationKind::Package;
            DirectoryOperations::start(tx, id, kind, state, record);
            return Ok(());
        }
    };
    if kept.state != state {
        let moved = KeptPackages::transition(tx, &kept.id, &[kept.state], state)?;
        ensure!(
            moved == Transition::Moved,
            "the package of space {id} changed while the hub kept another"
        );
    }
    DirectoryOperations::rewrite(tx, kept.id, record)
}

/// Drop the package the hub keeps of the space `id` when `change` ends it,
/// returning whether it did.
pub(crate) fn change(tx: &Write<'_>, id: &SpaceId, change: Change<'_>) -> Result<bool> {
    match of_space(&tx.state(), id)? {
        Some(kept) => settle(tx, &kept, change),
        None => Ok(false),
    }
}

/// Drop the package the hub keeps of the space `id` unless the directory
/// now lists the space under its machine, `owner`, returning whether it
/// did.
pub(crate) fn listed(tx: &Write<'_>, id: &SpaceId, owner: Option<&MemberId>) -> Result<bool> {
    change(tx, id, Change::Listed(owner))
}

/// Drop each package the hub keeps that `member` sent when `change` ends
/// it, returning how many it dropped.
pub(crate) fn change_of(tx: &Write<'_>, member: &MemberId, change: Change<'_>) -> Result<usize> {
    let mut dropped = 0;
    for kept in of_member(&tx.state(), member)? {
        dropped += usize::from(settle(tx, &kept, change)?);
    }
    Ok(dropped)
}

/// Drop `kept` when `change` ends it, returning whether it did.
fn settle(tx: &Write<'_>, kept: &Recorded, change: Change<'_>) -> Result<bool> {
    if keeps(kept.state, &kept.package, change) {
        return Ok(false);
    }
    DirectoryOperations::finish(tx, kept.id);
    Ok(true)
}

#[cfg(test)]
mod tests;
