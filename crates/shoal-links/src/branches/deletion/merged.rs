use std::collections::HashMap;

use anyhow::{Context, Result, ensure};
use shoal_forge_types::branches::OpenPull;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{branches::ListedBranch, model::BranchTarget};

fn eligible(branch: &ListedBranch, pulls: &[OpenPull]) -> bool {
    branch.merged == Some(true)
        && branch.space.is_none()
        && super::protection(branch, pulls).is_none()
}

pub(super) fn plan(
    repository: &RepositoryId,
    listed: &[ListedBranch],
    pulls: &[OpenPull],
) -> Vec<BranchTarget> {
    listed
        .iter()
        .filter(|branch| eligible(branch, pulls))
        .map(|branch| BranchTarget {
            repository_id: repository.clone(),
            branch: branch.branch.name.clone(),
            head: branch.branch.head.clone(),
        })
        .collect()
}

pub(super) fn checked<'a>(
    repository: &RepositoryId,
    listed: &'a [ListedBranch],
    pulls: &[OpenPull],
    plan: &[BranchTarget],
) -> Result<Vec<&'a ListedBranch>> {
    let mut current: HashMap<_, _> = listed.iter().map(|row| (&row.branch.name, row)).collect();
    let mut checked = Vec::new();
    for target in plan {
        let name = &target.branch;
        let branch = current
            .remove(name)
            .with_context(|| format!("deleted no branch because {name} is missing or repeated"))?;
        ensure!(
            &target.repository_id == repository
                && branch.branch.head == target.head
                && eligible(branch, pulls),
            "deleted no branch because the plan for {name} changed. Run shoal branch delete --merged again"
        );
        checked.push(branch);
    }
    Ok(checked)
}

#[cfg(test)]
mod tests;
