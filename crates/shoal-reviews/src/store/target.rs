//! A review's target as its row keeps it: a PR's URL in the `target_url`
//! column, which joins the reviews of one subject, and the rest as JSON.
use anyhow::{Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::BranchName;
use shoal_store::records::Json;

use crate::{forge::items::reference::ItemRef, reviews::ReviewTarget};

shoal_store::stored_record! {
    /// What a review's row keeps of its target beside the PR's URL.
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
        head: BranchName,
        base: BranchName,
        post: bool,
    },
}

/// The `target_url` and `target` columns of `target`.
pub(super) fn columns(target: &ReviewTarget) -> (Option<&ItemRef>, Json<TargetRecord>) {
    let (url, stored) = match target {
        ReviewTarget::Workspace => (None, Stored::Workspace),
        ReviewTarget::Pr {
            url,
            head,
            base,
            post,
        } => (
            Some(url),
            Stored::Pr {
                head: head.clone(),
                base: base.clone(),
                post: *post,
            },
        ),
    };
    (url, Json::new(stored))
}

/// The target the `target_url` and `target` columns hold.
pub(super) fn read(url: Option<ItemRef>, target: Json<TargetRecord>) -> Result<ReviewTarget> {
    Ok(match (target.into_inner(), url) {
        (Stored::Workspace, None) => ReviewTarget::Workspace,
        (Stored::Pr { head, base, post }, Some(url)) => ReviewTarget::Pr {
            url,
            head,
            base,
            post,
        },
        (Stored::Workspace, Some(url)) => bail!("a review of the workspace names the PR {url}"),
        (Stored::Pr { .. }, None) => bail!("a review of a PR names no PR"),
    })
}

#[cfg(test)]
mod tests;
