use anyhow::Result;
use shoal_protocol::launches::{Launch, Setup, SpaceChoice};
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    config::modes::{self, ModeName, ModeShapes},
    model::ModeSpace,
    protocol::ConfigTarget,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpaceSource<'a> {
    /// The default mode always exists and always opens a worktree, so it reads
    /// no settings.
    Decided(ModeSpace),
    Workspace(&'a SpaceSelector),
    Modes,
}

pub fn space_source<'a>(launch: &'a Launch, mode: &ModeName) -> SpaceSource<'a> {
    if let Some(setup) = launch.setup {
        return SpaceSource::Decided(setup_space(setup));
    }
    if let Some(workspace) = launch_workspace(launch) {
        return SpaceSource::Workspace(workspace);
    }
    match *mode == ModeName::DEFAULT {
        true => SpaceSource::Decided(ModeSpace::WORKSPACE),
        false => SpaceSource::Modes,
    }
}

pub fn mode_space(modes: &ModeShapes, mode: &ModeName) -> Result<ModeSpace> {
    let found = modes::get(modes, mode)?;
    Ok(ModeSpace {
        worktree: found.worktree,
        repository: found.repository,
    })
}

pub fn setup_space(setup: Setup) -> ModeSpace {
    match setup {
        Setup::Repository => ModeSpace::WORKSPACE,
        Setup::Config => ModeSpace {
            worktree: false,
            repository: false,
        },
    }
}

pub fn ensure_worktree_mode(modes: &ModeShapes, mode: &ModeName) -> Result<()> {
    let found = modes::get(modes, mode)?;
    anyhow::ensure!(
        found.worktree,
        "mode {mode} starts a space without a worktree, which --in cannot; start a new space that reads the workspace with --read instead"
    );
    Ok(())
}

pub fn workspace_target(launch: &Launch) -> Option<ConfigTarget> {
    launch_workspace(launch).map(|workspace| ConfigTarget::Space(workspace.clone()))
}

fn launch_workspace(launch: &Launch) -> Option<&SpaceSelector> {
    launch.in_workspace.as_ref().and_then(SpaceChoice::named)
}
