//! Writing a named Git identity into a worktree's own Git config, so the
//! shared repository config and the other worktrees keep theirs.
use std::path::Path;

use anyhow::Result;

pub(crate) use shoal_core::config::git_profiles::Profile;

/// Write `profile` into the worktree's own config. The first profile in a
/// repository enables Git's `worktreeConfig` extension in the shared config;
/// a shared `core.worktree` or `core.bare = true` would then break the main
/// checkout unless migrated to its config.worktree, so those are refused.
pub async fn apply(worktree: &Path, profile: &Profile) -> Result<()> {
    let settings = profile.settings()?;
    crate::config::apply_worktree_settings(worktree, &settings).await
}

#[cfg(test)]
mod tests;
