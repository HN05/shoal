//! The modes a launch may take whatever labels say: those that start the
//! space its arguments other than the mode fit, with a worktree and in a
//! repository where they call for them.
use anyhow::Result;
use shoal_protocol::launches::Launch;

use super::{fitting_worktree, named_issue, names_repository, numbers_issue_blocker};
use crate::config::modes::ModeShape;

/// The spaces a mode must start: with a worktree or not as `worktree` says,
/// and in a repository or not as `repository` says; either when `None`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ModeFit {
    pub worktree: Option<bool>,
    pub repository: Option<bool>,
}

impl ModeFit {
    /// Whether a mode that starts the space `shape` describes fits.
    pub fn admits(&self, shape: &ModeShape) -> bool {
        self.worktree
            .is_none_or(|worktree| worktree == shape.worktree)
            && self
                .repository
                .is_none_or(|repository| repository == shape.repository)
    }
}

impl From<ModeFit> for shoal_schedule::placement::snapshot::Fit {
    fn from(fit: ModeFit) -> Self {
        Self {
            worktree: fit.worktree,
            repository: fit.repository,
        }
    }
}

/// The spaces a mode of `launch` must start: with a worktree where its
/// arguments other than the mode call for one, and in a repository where
/// they [require](requires_repository) one.
pub fn fit(launch: &Launch) -> Result<ModeFit> {
    Ok(ModeFit {
        worktree: fitting_worktree(launch),
        repository: requires_repository(launch)?.then_some(true),
    })
}

/// Whether the arguments of `launch` call for a repository whatever its
/// mode: they name one, an existing workspace, an issue, which only a
/// space in a repository starts on or reads by number as a blocker, or
/// what only a workspace takes.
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
