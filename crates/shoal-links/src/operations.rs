use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::operation_kinds::StoredOperation;
use shoal_store::repositories::RepositoryKind;

use crate::pull_opening::PullOpeningRecord;
pub use crate::pull_opening::operation::assign as assign_pull_opening;
use crate::revert::RevertRecord;
pub use crate::revert::operation::assign as assign_revert;

shoal_states::states! {
    LinkOperationKind {
        Revert => "revert",
        PullOpening => "pull_opening",
    }
}

shoal_store::operations_kind! {
    pub LinkOperations(RepositoryId, LinkOperationKind, LinkOperation) kind link_operations;
    subjects = kind(RepositoryKind);
    schema = crate::SCHEMA;
    writer = LinkOperationWriter;
    samples = tests::operations();
}

pub type LinkOperationRecord = StoredOperation<RepositoryId, LinkOperationKind, LinkOperation>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LinkOperation {
    Revert(RevertRecord),
    PullOpening(PullOpeningRecord),
}

impl LinkOperation {
    pub fn kind(&self) -> LinkOperationKind {
        match self {
            Self::Revert(_) => LinkOperationKind::Revert,
            Self::PullOpening(_) => LinkOperationKind::PullOpening,
        }
    }
}

pub(crate) mod active;
pub(crate) mod resumed;

#[cfg(test)]
pub(crate) mod tests;
