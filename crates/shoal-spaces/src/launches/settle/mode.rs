//! The mode of a start: the one it names or its labels call for, else the
//! one its caller picks among those that fit, and what that mode refuses.
use anyhow::{Result, bail};
use shoal_protocol::launches::{
    LabelledMode, Launch, SeveralModes,
    settling::{ModeOption, OpenChoice},
};

use super::step::Step;
use crate::config::modes::{ModeName, ModeShape, ModeShapes};
use shoal_core::launches::{
    self,
    fit::{self, ModeFit},
};

/// The mode of the start: the named one, which `modes` must define unless
/// a setup settles it, else one the caller picks among those that fit.
pub(super) fn chosen(
    launch: &Launch,
    choice: ModeChoice,
    modes: &ModeShapes,
) -> Result<Step<ModeName>> {
    match choice {
        ModeChoice::Named(mode) => {
            configured(launch, &mode, modes)?;
            Ok(Step::Settled(mode))
        }
        ModeChoice::Pick(several) => picked_mode(modes, fit::fit(launch)?, several.as_ref()),
    }
}

/// The mode a start takes before the daemon checks the rest: the one it
/// names, else the one its item's labels call for, else one picked where
/// the caller picks, else the default. Several labelled modes refuse a
/// start whose caller does not pick.
pub(super) fn choice(
    named: Option<ModeName>,
    labelled: LabelledMode,
    picks: bool,
    default: ModeName,
) -> Result<ModeChoice> {
    if let Some(mode) = named {
        return Ok(ModeChoice::Named(mode));
    }
    Ok(match (labelled, picks) {
        (LabelledMode::Called(mode), _) => ModeChoice::Named(mode),
        (LabelledMode::Several(several), true) => ModeChoice::Pick(Some(several)),
        (LabelledMode::Several(several), false) => return Err(several.into()),
        (LabelledMode::Unlabelled, true) => ModeChoice::Pick(None),
        (LabelledMode::Unlabelled, false) => ModeChoice::Named(default),
    })
}

/// The mode a start takes, or the modes the caller picks among.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ModeChoice {
    Named(ModeName),
    /// Among those that fit, only those of the labels that call for
    /// several where they do.
    Pick(Option<SeveralModes>),
}

impl ModeChoice {
    pub(super) fn named(&self) -> Option<&ModeName> {
        match self {
            Self::Named(mode) => Some(mode),
            Self::Pick(_) => None,
        }
    }
}

/// The mode among `modes` that fit `fit`, and the labelled ones of
/// `several`: the only one without asking, else open in [`usual_first`]
/// order.
fn picked_mode(
    modes: &ModeShapes,
    fit: ModeFit,
    several: Option<&SeveralModes>,
) -> Result<Step<ModeName>> {
    let labelled = |name: &str| {
        several.is_none_or(|several| several.modes.iter().any(|(mode, _)| mode.as_str() == name))
    };
    // A reviewer starts for the review its start names, so no start offers
    // its mode.
    let offered = |name: &str| name != ModeName::REVIEW.as_str();
    let options = (modes.iter())
        .filter(|(name, mode)| fit.admits(mode) && labelled(name) && offered(name))
        .map(|(name, mode)| ModeOption {
            name: name.as_str().into(),
            worktree: mode.worktree,
            repository: mode.repository,
        })
        .collect();
    let mut options = usual_first(options, fit);
    match options.len() {
        0 => bail!("no mode starts this space"),
        1 => Ok(Step::Settled(options.remove(0).name)),
        _ => Ok(Step::Open(OpenChoice::Mode { options })),
    }
}

/// `options` with the usual mode of the space `fit` calls for first, so the
/// default stays the picker's first entry.
pub(super) fn usual_first(mut options: Vec<ModeOption>, fit: ModeFit) -> Vec<ModeOption> {
    let usual = match fit.worktree {
        Some(false) => ModeName::CHAT,
        _ => ModeName::DEFAULT,
    };
    options.sort_by_key(|option| option.name != usual);
    options
}

/// The definition of `mode` among `modes`; none for a setup's mode, which
/// its setup settles.
pub(super) fn configured<'a>(
    launch: &Launch,
    mode: &ModeName,
    modes: &'a ModeShapes,
) -> Result<Option<&'a ModeShape>> {
    match launch.setup {
        Some(_) => Ok(None),
        None => crate::config::modes::get(modes, mode).map(Some),
    }
}

/// Whether a mode so defined starts its agent as a workspace's worker; a
/// setup's mode, which its setup settles, does not here.
pub(super) fn starts_workspace(configured: Option<&ModeShape>) -> bool {
    configured.is_some_and(|mode| mode.worktree)
}

/// Whether a mode so defined starts a new workspace on a branch, which the
/// caller may pick, rather than at a commit.
pub(super) fn picks_branch(configured: Option<&ModeShape>) -> bool {
    configured.is_some_and(|mode| mode.worktree && mode.branch)
}

/// Refuse what the space `mode` starts cannot take.
pub(super) fn ensure_fits(launch: &Launch, mode: &ModeName, modes: &ModeShapes) -> Result<()> {
    match configured(launch, mode, modes)? {
        Some(configured) => {
            let space = (configured.worktree, configured.branch);
            launches::ensure_fits(launch, space, Some(mode))
        }
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests;
