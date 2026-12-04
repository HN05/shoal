//! How the caller of a creation without an agent enters the workspace it
//! made, which the daemon decides from what the caller's terminal reports.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_core::launches::placing::{Calling, Start, placing};
use shoal_protocol::launches::{
    Launch,
    placing::{Placing, Terminal},
};
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    config::{Effective, modes::ModeName},
    model::Workspace,
    protocol::ConfigTarget,
    scope::{Caller, Requester as _},
};

/// A workspace a creation recorded, `reused` where it reopened one, with
/// the launch that made it and what its caller's terminal reports.
pub struct Created<'a> {
    pub workspace: &'a SpaceSelector,
    pub reused: bool,
    pub launch: &'a Launch,
    pub terminal: &'a Terminal,
}

impl Spaces {
    /// How the caller of `created` enters its workspace, as a start without
    /// an agent would place it.
    pub async fn entering(
        &self,
        daemon: &dyn Daemon,
        created: Created<'_>,
        caller: &Caller,
    ) -> Result<Placing> {
        let workspace = self.workspace(created.workspace).await?;
        let target = settings_target(&workspace, created.reused);
        let settings = (daemon.settings())
            .target_settings_with_templates(target)
            .await?;
        entering_placing(&settings, &created, caller.starts_in_its_terminal())
    }
}

/// A new workspace's worktree may not exist yet, so its repository's
/// settings place it, as they place a start's.
fn settings_target(workspace: &Workspace, reused: bool) -> ConfigTarget {
    match reused {
        true => ConfigTarget::Space(SpaceSelector::id(&workspace.id)),
        false => ConfigTarget::Repository(workspace.repository_id().into()),
    }
}

/// A workspace's shell leaves nothing to the daemon's background start, so
/// no host is probed for one.
fn entering_placing(
    settings: &Effective,
    created: &Created<'_>,
    starts_in_its_terminal: bool,
) -> Result<Placing> {
    let mode = (created.launch.mode.clone()).unwrap_or(ModeName::DEFAULT);
    let start = Start {
        launch: created.launch,
        mode: &mode,
        agent: None,
        issue_linked: false,
    };
    let calling = Calling {
        terminal: created.terminal,
        starts_in_its_terminal,
        background_refused: None,
    };
    placing(settings, calling, start)
}

#[cfg(test)]
mod tests;
