//! Whether the space a launch starts in has a worktree and a repository,
//! from what the launch names and the modes the settings that apply to it
//! define.
use anyhow::Result;
use shoal_protocol::launches::{Launch, Setup, SpaceChoice};
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    config::modes::{self, ModeName, ModeShapes},
    model::ModeSpace,
    protocol::ConfigTarget,
};

/// What decides whether the space a launch creates in a mode has a
/// worktree and a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpaceSource<'a> {
    /// The launch alone: a setup starts where [`setup_space`] says, and the
    /// default mode always exists and always opens a worktree, so neither
    /// reads settings.
    Decided(ModeSpace),
    /// The modes of the existing workspace the launch names, which
    /// [`ensure_worktree_mode`] reads.
    Workspace(&'a SpaceSelector),
    /// The modes the launch may start in, as the machine it starts on
    /// defines them, which [`mode_space`] reads.
    Modes,
}

/// What decides the space `launch` creates in `mode`.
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

/// Whether the space `mode`, which `modes` must define, starts has a
/// worktree and a repository.
pub fn mode_space(modes: &ModeShapes, mode: &ModeName) -> Result<ModeSpace> {
    let found = modes::get(modes, mode)?;
    Ok(ModeSpace {
        worktree: found.worktree,
        repository: found.repository,
    })
}

/// The space `setup` starts in: a repository's setup works in a worktree
/// on its setup branch, and the global config's without a repository.
pub fn setup_space(setup: Setup) -> ModeSpace {
    match setup {
        Setup::Repository => ModeSpace::WORKSPACE,
        Setup::Config => ModeSpace {
            worktree: false,
            repository: false,
        },
    }
}

/// Refuses `mode`, which the settings of the existing workspace a launch
/// names define among `modes`, unless it opens a worktree, which the
/// workspace's own agent then works in. A new space reads the workspace
/// instead.
pub fn ensure_worktree_mode(modes: &ModeShapes, mode: &ModeName) -> Result<()> {
    let found = modes::get(modes, mode)?;
    anyhow::ensure!(
        found.worktree,
        "mode {mode} starts a space without a worktree, which --in cannot; start a new space that reads the workspace with --read instead"
    );
    Ok(())
}

/// The target of the existing workspace `launch` starts in, whose
/// settings' modes decide its space, if it names one.
pub fn workspace_target(launch: &Launch) -> Option<ConfigTarget> {
    launch_workspace(launch).map(|workspace| ConfigTarget::Space(workspace.clone()))
}

/// The existing workspace `launch` starts in, once named by ID.
fn launch_workspace(launch: &Launch) -> Option<&SpaceSelector> {
    launch.in_workspace.as_ref().and_then(SpaceChoice::named)
}
