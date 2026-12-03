//! The operation that records a repository's removal: its record, and how
//! each decision changes it.
use std::path::PathBuf;

use anyhow::{Result, bail, ensure};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::claims::ClaimId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::state::RepositoryOperationKind;
use shoal_store::Write;
use shoal_store::operations::{self, Operation, OperationId};
use shoal_store::transitions::Transition;

use super::decide::{self, Decision, Event, Next};
use super::steps::{RemovalState, RemovalSteps};
use crate::operations::{RepositoryOperation, RepositoryOperations};

/// What a repository's removal records before it removes the repository's
/// spaces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RemovalRecord {
    /// Identity of the checkout directory when removal began; `None` when
    /// it was already missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory_id: Option<String>,
    /// The paths of the repository's workspaces, which the removal deletes.
    pub workspace_paths: Vec<PathBuf>,
    /// Cleanup started it, as it removes a contribution nothing is left of,
    /// rather than someone asking.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unattended: bool,
}

/// A repository's removal as its operation records it.
pub(super) struct Removal {
    id: OperationId,
    pub(super) state: RemovalState,
    pub(super) record: RemovalRecord,
}

impl Removal {
    /// Refuses a state the kind lacks, and a record of another kind.
    fn read(operation: Operation<RepositoryOperations>) -> Result<Self> {
        let state = operation.state()?;
        let id = operation.id;
        match operation.record {
            RepositoryOperation::Removal(record) => Ok(Self { id, state, record }),
            other => bail!("the record of the removal {id} is a {}'s", other.kind()),
        }
    }
}

/// The repository's removal, once it began.
pub(super) fn recorded(db: &Connection, id: &RepositoryId) -> Result<Option<Removal>> {
    let operations = operations::of_subject::<RepositoryOperations>(db, id)?;
    (operations.into_iter())
        .find(|operation| operation.kind == RepositoryOperationKind::Removal)
        .map(Removal::read)
        .transpose()
}

/// A removal that began and has yet to finish.
pub(super) struct Pending {
    pub(super) repository: RepositoryId,
    pub(super) unattended: bool,
}

/// The removals that began and have yet to finish.
pub(super) fn pending(db: &Connection) -> Result<Vec<Pending>> {
    let kind = RepositoryOperationKind::Removal;
    let removals = operations::of_kind::<RepositoryOperations>(db, kind)?;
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

/// Record the removal of the repository `id` as `event` changes it, or
/// begin it with what `event` checked, `claim` carrying out its step.
pub(super) fn record(
    tx: &Write<'_>,
    id: &RepositoryId,
    event: &Event<'_>,
    claim: ClaimId,
) -> Result<()> {
    let Some(removal) = recorded(tx, id)? else {
        let record = RepositoryOperation::Removal(decide::first(event)?);
        let (kind, first) = (
            RepositoryOperationKind::Removal,
            RemovalState::RemovingSpaces,
        );
        let operation = operations::start::<RepositoryOperations>(tx, id, kind, &first, record)?;
        return operations::claim::<RepositoryOperations>(tx, operation, &claim);
    };
    let decision = decide::decide(removal.state, &removal.record, event)?;
    if decision.next == Next::Forget {
        return operations::finish::<RepositoryOperations>(tx, removal.id);
    }
    apply(tx, &removal, decision)?;
    operations::claim::<RepositoryOperations>(tx, removal.id, &claim)
}

/// Begin cleanup's removal of the repository `id`, whose checkout has
/// `directory_id`, unless one began already.
pub(crate) fn begin(
    tx: &Write<'_>,
    id: &RepositoryId,
    directory_id: Option<&str>,
    claim: ClaimId,
) -> Result<()> {
    if recorded(tx, id)?.is_some() {
        return Ok(());
    }
    let checked = Event::Checked {
        directory_id,
        workspace_paths: &[],
        unattended: true,
    };
    record(tx, id, &checked, claim)
}

/// Withdraw cleanup's removal of the repository `id`, which found something
/// of it left, while it has deleted nothing yet.
pub(crate) fn withdraw(tx: &Write<'_>, id: &RepositoryId, claim: ClaimId) -> Result<()> {
    match recorded(tx, id)? {
        Some(_) => record(tx, id, &Event::Withdrawn, claim),
        None => Ok(()),
    }
}

/// Records what `decision` changed of `removal`.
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
            operations::rewrite::<RepositoryOperations>(tx, id, record)
        }
        None => Ok(()),
    }
}
