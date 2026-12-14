use std::collections::HashSet;

use anyhow::{Result, ensure};
use shoal_forge_types::branches::OpenPull;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    branches::{BranchPlanDigest, ListedBranch},
    model::BranchTarget,
};
use shoal_refs::BranchName;

pub(super) struct Plan<'a> {
    pub(super) targets: Vec<BranchTarget>,
    branches: Vec<&'a ListedBranch>,
}

impl<'a> Plan<'a> {
    pub(super) fn confirmed(self, digest: &BranchPlanDigest) -> Result<Vec<&'a ListedBranch>> {
        ensure!(
            &BranchPlanDigest::of(&self.targets)? == digest,
            "deleted no branches because the selection or a branch head changed. Run shoal branch delete --merged again"
        );
        Ok(self.branches)
    }
}

pub(super) fn eligible(branch: &ListedBranch, pulls: &[OpenPull]) -> bool {
    branch.merged == Some(true)
        && branch.space.is_none()
        && super::protection(branch, pulls).is_none()
}

pub(super) fn plan<'a>(
    repository: &RepositoryId,
    listed: &'a [ListedBranch],
    pulls: &[OpenPull],
    used: &HashSet<BranchName>,
) -> Plan<'a> {
    let mut branches: Vec<_> = listed
        .iter()
        .filter(|row| eligible(row, pulls) && !used.contains(&row.branch.name))
        .collect();
    branches.sort_unstable_by_key(|row| &row.branch.name);
    let targets = branches
        .iter()
        .map(|row| BranchTarget {
            repository_id: repository.clone(),
            branch: row.branch.name.clone(),
            head: row.branch.head.clone(),
        })
        .collect();
    Plan { targets, branches }
}

#[cfg(test)]
mod tests;
