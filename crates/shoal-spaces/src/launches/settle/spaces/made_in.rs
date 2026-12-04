//! The space a bare `--copy`, `--in` or `--fork` names: the one the start
//! was made in, else one the caller picks.
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::launches::{
    Launch, SpaceChoice,
    settling::{OpenChoice, SpacePurpose},
};
use shoal_protocol::space_names::SpaceSelector;

use super::super::step::Step;

/// The copy a launch asks for: the one `--copy` names, else, for a
/// `--checkpoint` alone, the workspace it is made in.
pub(super) fn copy_source(launch: &Launch) -> Option<SpaceChoice> {
    (launch.copy.clone()).or_else(|| launch.checkpoint.as_ref().map(|_| SpaceChoice::Current))
}

/// Where a start was made: the `spaces` its caller's scope reaches, each
/// with its worktree where it is a workspace, its directory's worktree
/// `root`, and the caller's `own` space.
pub(super) struct MadeIn<'a> {
    pub spaces: &'a [(SpaceId, Option<PathBuf>)],
    pub root: Option<&'a Path>,
    pub own: &'a SpaceId,
}

impl MadeIn<'_> {
    /// The space a bare flag for `purpose` names: the workspace whose
    /// worktree is the start's directory, else the caller's own space, as a
    /// command's target falls back. `--in` and `--copy` take only a
    /// workspace; `--fork` forks any space's session, a chat's too.
    pub(super) fn space_for(&self, purpose: SpacePurpose) -> Option<SpaceId> {
        let at_root = self.root.and_then(|root| {
            (self.spaces.iter()).find(|(_, worktree)| worktree.as_deref() == Some(root))
        });
        let takes =
            |worktree: &Option<PathBuf>| purpose == SpacePurpose::Fork || worktree.is_some();
        let own = || (self.spaces.iter()).find(|(id, worktree)| id == self.own && takes(worktree));
        at_root.or_else(own).map(|(id, _)| id.clone())
    }
}

/// The space a bare flag for `purpose` names: the one the start was
/// `made_in`, else one the caller picks, else refused, naming the flag.
pub(super) fn made_in_space(
    made_in: Option<SpaceId>,
    purpose: SpacePurpose,
    picks: bool,
) -> Result<Step<SpaceSelector>> {
    if let Some(space) = made_in {
        return Ok(Step::Settled(SpaceSelector::Id(space)));
    }
    if picks {
        return Ok(Step::Open(OpenChoice::Space { purpose }));
    }
    let named = match purpose {
        SpacePurpose::In => "the workspace to start in with --in <workspace>",
        SpacePurpose::Copy => "the one to copy with --copy <workspace>",
        SpacePurpose::Fork => "the space whose agent it forks with --parent <space>",
    };
    bail!("the start was made in no workspace; name {named}")
}

#[cfg(test)]
mod tests;
