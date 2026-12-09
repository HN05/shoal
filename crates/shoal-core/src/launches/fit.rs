use anyhow::Result;
use shoal_protocol::launches::Launch;

use super::{fitting_worktree, named_issue, names_repository, numbers_issue_blocker};
use crate::config::modes::ModeShape;

#[derive(Debug, Clone, Copy, Default)]
pub struct ModeFit {
    pub worktree: Option<bool>,
    pub repository: Option<bool>,
}

impl ModeFit {
    pub fn admits(&self, shape: &ModeShape) -> bool {
        self.worktree
            .is_none_or(|worktree| worktree == shape.worktree)
            && self
                .repository
                .is_none_or(|repository| repository == shape.repository)
    }
}

impl From<ModeFit> for shoal_protocol::placement::snapshot::Fit {
    fn from(fit: ModeFit) -> Self {
        Self {
            worktree: fit.worktree,
            repository: fit.repository,
        }
    }
}

pub fn fit(launch: &Launch) -> Result<ModeFit> {
    Ok(ModeFit {
        worktree: fitting_worktree(launch),
        repository: requires_repository(launch)?.then_some(true),
    })
}

pub fn requires_repository(launch: &Launch) -> Result<bool> {
    Ok(launch.in_workspace.is_some()
        || launch.issue.is_some()
        || numbers_issue_blocker(launch)
        || fitting_worktree(launch).is_some()
        || names_repository(launch)?
        || named_issue(launch)?.is_some())
}

#[cfg(test)]
mod tests;
