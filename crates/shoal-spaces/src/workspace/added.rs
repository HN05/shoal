//! A worktree a space adds beside the one its agent works in, which it
//! writes and holds.
use anyhow::{Context as _, Result};
use shoal_protocol::space_names::SpaceSelector;

use super::creation::{Holder, NewWorkspace};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::model::Workspace;
use crate::protocol::CreationOptions;

impl Spaces {
    /// Adds a worktree on a new branch `name`, from `base`, that the space
    /// `selector` names writes and holds, while its agent goes on working
    /// where it does. The worktree waits for its preparation, which its
    /// setup runs, unless `options` skip setup.
    pub async fn add_held_worktree(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        name: String,
        base: Option<String>,
        options: CreationOptions,
    ) -> Result<Workspace> {
        let space = self.space(selector).await?;
        let worker = (space.to_workspace()).with_context(|| {
            format!(
                "{} works in no worktree; shoal convert workspace gives it one",
                space.name
            )
        })?;
        let new = NewWorkspace {
            held_by: Some(Holder {
                space: space.id.clone(),
                access: crate::model::Access::Write,
                builds_on: None,
            }),
            pending: !options.skip_setup,
            options,
            ..Default::default()
        };
        let repository = worker.repository_id().clone();
        (self.create_workspace_with(daemon, repository, name, base, new)).await
    }
}

#[cfg(test)]
mod tests;
