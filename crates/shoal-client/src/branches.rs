use anyhow::Result;

use crate::connection::{Daemon, PreparedPages, pages};
use shoal_protocol::{
    branches::{BranchDeletion, DeletedBranch, ListedBranch},
    model::BranchTarget,
    protocol::{BranchMethod, RepoTarget},
};

pub fn list(target: RepoTarget, merged: Option<bool>) -> PreparedPages<ListedBranch> {
    PreparedPages::new(BranchMethod::ListForgeBranches { target, merged })
}

pub async fn plan_merged_deletion(
    daemon: &impl Daemon,
    target: RepoTarget,
) -> Result<Vec<BranchTarget>> {
    pages(daemon, BranchMethod::PlanMergedBranchDeletion { target }).await
}

pub async fn delete(
    daemon: &impl Daemon,
    target: RepoTarget,
    deletion: BranchDeletion,
) -> Result<Vec<DeletedBranch>> {
    pages(
        daemon,
        BranchMethod::DeleteForgeBranches { target, deletion },
    )
    .await
}
