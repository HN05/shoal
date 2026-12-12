//! The space a bare `--copy`, `--in` or `--fork` names: the one the start
//! was made in, else one the caller picks.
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
/// with whether it is a workspace, and the caller's `own` space. The
/// user's terminal makes a start in no space, whatever its directory.
pub(super) struct MadeIn<'a> {
    pub spaces: &'a [(SpaceId, bool)],
    pub own: &'a SpaceId,
}

impl MadeIn<'_> {
    /// The space a bare flag for `purpose` names: the caller's own space,
    /// as a command's target falls back. `--in` and `--copy` take only a
    /// workspace; `--fork` forks any space's session, a chat's too.
    pub(super) fn space_for(&self, purpose: SpacePurpose) -> Option<SpaceId> {
        let takes = |workspace: bool| purpose == SpacePurpose::Fork || workspace;
        (self.spaces.iter())
            .find(|(id, workspace)| id == self.own && takes(*workspace))
            .map(|(id, _)| id.clone())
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
