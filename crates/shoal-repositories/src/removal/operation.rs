use std::path::PathBuf;

use anyhow::{Result, bail, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::claims::ClaimId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::state::RepositoryOperationKind;
use shoal_store::operation_kinds;
use shoal_store::operations::OperationId;
use shoal_store::repositories::RepositoryState;
use shoal_store::transitions::Transition;
use shoal_store::{State, Write};

use super::decide::{self, Decision, Event, Next};
use super::steps::{RemovalState, RemovalSteps};
use crate::operations::{RepositoryOperation, RepositoryOperationRecord, RepositoryOperations};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RemovalRecord {
    /// `None` when the checkout was already missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory_id: Option<String>,
    pub workspace_paths: Vec<PathBuf>,
    /// Cleanup started it, as it removes a contribution nothing is left of.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unattended: bool,
}

pub(super) struct Removal {
    id: OperationId,
    pub(super) state: RemovalState,
    pub(super) record: RemovalRecord,
}

impl Removal {
    fn read(operation: &RepositoryOperationRecord) -> Result<Self> {
        let state = operation.state()?;
        let id = operation.id;
        match &operation.record {
            RepositoryOperation::Removal(record) => Ok(Self {
                id,
                state,
                record: record.clone(),
            }),
            other => bail!("the record of the removal {id} is a {}'s", other.kind()),
        }
    }
}

pub(super) fn recorded(state: &State, id: &RepositoryId) -> Result<Option<Removal>> {
    let operations = operation_kinds::of_subject::<RepositoryOperations>(state, id);
    (operations.into_iter())
        .find(|operation| operation.kind == RepositoryOperationKind::Removal)
        .map(Removal::read)
        .transpose()
}

pub(super) struct Pending {
    pub(super) repository: RepositoryId,
    pub(super) unattended: bool,
}

pub(super) fn pending(state: &State) -> Result<Vec<Pending>> {
    let kind = RepositoryOperationKind::Removal;
    let removals = operation_kinds::of_kind::<RepositoryOperations>(state, kind);
    (removals.into_iter())
        .map(|operation| {
            let repository = operation.subject.clone();
            let unattended = Removal::read(operation)?.record.unattended;
            Ok(Pending {
                repository,
                unattended,
            })
        })
        .collect()
}

pub(super) fn record(
    tx: &Write<'_>,
    id: &RepositoryId,
    event: &Event<'_>,
    claim: ClaimId,
) -> Result<()> {
    let Some(removal) = recorded(&tx.state(), id)? else {
        let record = RepositoryOperation::Removal(decide::first(event)?);
        let (kind, first) = (
            RepositoryOperationKind::Removal,
            RemovalState::RemovingSpaces,
        );
        crate::records::stand(tx, id, RepositoryState::Removing)?;
        let operation = RepositoryOperations::start(tx, id, kind, first, record);
        return RepositoryOperations::claim(tx, operation, claim.into());
    };
    let decision = decide::decide(removal.state, &removal.record, event)?;
    if decision.next == Next::Forget {
        crate::records::stand(tx, id, RepositoryState::Registered)?;
        RepositoryOperations::finish(tx, removal.id);
        return Ok(());
    }
    apply(tx, &removal, decision)?;
    RepositoryOperations::claim(tx, removal.id, claim.into())
}

pub(crate) fn begin(
    tx: &Write<'_>,
    id: &RepositoryId,
    directory_id: Option<&str>,
    claim: ClaimId,
) -> Result<()> {
    if recorded(&tx.state(), id)?.is_some() {
        return Ok(());
    }
    let checked = Event::Checked {
        directory_id,
        workspace_paths: &[],
        unattended: true,
    };
    record(tx, id, &checked, claim)
}

pub(crate) fn withdraw(tx: &Write<'_>, id: &RepositoryId, claim: ClaimId) -> Result<()> {
    match recorded(&tx.state(), id)? {
        Some(_) => record(tx, id, &Event::Withdrawn, claim),
        None => Ok(()),
    }
}

fn apply(tx: &Write<'_>, removal: &Removal, decision: Decision) -> Result<()> {
    let id = removal.id;
    if let Next::Move(to) = decision.next {
        let moved = RemovalSteps::transition(tx, &id, &[removal.state], to)?;
        ensure!(
            moved == Transition::Moved,
            "repository removal {id} changed while its decision was recorded"
        );
    }
    match decision.record {
        Some(record) => {
            let record = RepositoryOperation::Removal(record);
            RepositoryOperations::rewrite(tx, id, record)
        }
        None => Ok(()),
    }
}
