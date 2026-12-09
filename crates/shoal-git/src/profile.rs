use std::path::Path;

use anyhow::Result;

pub(crate) use shoal_core::config::git_profiles::Profile;

/// The first profile in a repository enables Git's `worktreeConfig` extension
/// in the shared config. A shared `core.worktree` or `core.bare = true` would
/// then break the main checkout unless migrated to its config.worktree, so
/// those are refused.
pub async fn apply(worktree: &Path, profile: &Profile) -> Result<()> {
    let settings = profile.settings()?;
    crate::config::apply_worktree_settings(worktree, &settings).await
}

#[cfg(test)]
mod tests;
