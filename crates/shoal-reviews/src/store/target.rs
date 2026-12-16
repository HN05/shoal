use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::BranchName;

use crate::{forge::items::reference::ItemRef, reviews::ReviewTarget};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Stored {
    Workspace,
    Pr {
        url: ItemRef,
        head: BranchName,
        base: BranchName,
        publish: bool,
    },
}

pub(super) fn stored(target: &ReviewTarget) -> Stored {
    match target.clone() {
        ReviewTarget::Workspace => Stored::Workspace,
        ReviewTarget::Pr {
            url,
            head,
            base,
            publish,
        } => Stored::Pr {
            url,
            head,
            base,
            publish,
        },
    }
}

pub(super) fn read(stored: &Stored) -> ReviewTarget {
    match stored.clone() {
        Stored::Workspace => ReviewTarget::Workspace,
        Stored::Pr {
            url,
            head,
            base,
            publish,
        } => ReviewTarget::Pr {
            url,
            head,
            base,
            publish,
        },
    }
}

#[cfg(test)]
mod tests;
