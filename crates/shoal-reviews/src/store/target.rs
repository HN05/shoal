//! A review's target as its row keeps it.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::BranchName;
use shoal_store::records::Json;

use crate::{forge::items::reference::ItemRef, reviews::ReviewTarget};

shoal_store::stored_record! {
    /// What a review's row keeps of its target.
    pub TargetRecord(Stored) in reviews.target;
    schema = crate::SCHEMA;
    samples = tests::targets();
}

/// What the `target` column holds of a [`ReviewTarget`].
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Stored {
    Workspace,
    Pr {
        url: ItemRef,
        head: BranchName,
        base: BranchName,
        post: bool,
    },
}

/// The `target` column of `target`.
pub(super) fn column(target: &ReviewTarget) -> Json<TargetRecord> {
    Json::new(match target.clone() {
        ReviewTarget::Workspace => Stored::Workspace,
        ReviewTarget::Pr {
            url,
            head,
            base,
            post,
        } => Stored::Pr {
            url,
            head,
            base,
            post,
        },
    })
}

/// The target the `target` column holds.
pub(super) fn read(target: Json<TargetRecord>) -> ReviewTarget {
    match target.into_inner() {
        Stored::Workspace => ReviewTarget::Workspace,
        Stored::Pr {
            url,
            head,
            base,
            post,
        } => ReviewTarget::Pr {
            url,
            head,
            base,
            post,
        },
    }
}

#[cfg(test)]
mod tests;
