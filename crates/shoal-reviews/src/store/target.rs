use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::BranchName;

use crate::{forge::items::reference::ItemRef, reviews::ReviewTarget};

/// What a review's record keeps of its [`ReviewTarget`].
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Stored {
    Workspace,
    Pr {
        url: ItemRef,
        head: BranchName,
        base: BranchName,
        post: bool,
    },
}

/// What a review's record keeps of `target`.
pub(super) fn stored(target: &ReviewTarget) -> Stored {
    match target.clone() {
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
    }
}

/// The target a review's record keeps as `stored`.
pub(super) fn read(stored: &Stored) -> ReviewTarget {
    match stored.clone() {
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
