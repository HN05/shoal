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

pub(super) fn chosen(
    launch: &Launch,
    choice: ModeChoice,
    modes: &ModeShapes,
) -> Result<Step<ModeName>> {
    match choice {
        ModeChoice::Named(mode) => {
            configured(&mode, modes)?;
            Ok(Step::Settled(mode))
        }
        ModeChoice::Pick(several) => picked_mode(modes, fit::fit(launch)?, several.as_ref()),
    }
}

pub(super) fn choice(
    named: Option<ModeName>,
    labelled: LabelledMode,
    picks: bool,
) -> Result<ModeChoice> {
    if let Some(mode) = named {
        return Ok(ModeChoice::Named(mode));
    }
    Ok(match (labelled, picks) {
        (LabelledMode::Called(mode), _) => ModeChoice::Named(mode),
        (LabelledMode::Several(several), true) => ModeChoice::Pick(Some(several)),
        (LabelledMode::Several(several), false) => return Err(several.into()),
        (LabelledMode::Unlabelled, true) => ModeChoice::Pick(None),
        (LabelledMode::Unlabelled, false) => ModeChoice::Named(ModeName::DEFAULT),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ModeChoice {
    Named(ModeName),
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

/// `shoal-schedule`'s `open_modes` offers the hub's machines' modes by the same
/// rule.
fn picked_mode(
    modes: &ModeShapes,
    fit: ModeFit,
    several: Option<&SeveralModes>,
) -> Result<Step<ModeName>> {
    let labelled = |name: &str| {
        several.is_none_or(|several| several.modes.iter().any(|(mode, _)| mode.as_str() == name))
    };
    let options = (modes.iter())
        .filter(|(name, mode)| fit.admits(mode) && labelled(name))
        .filter(|(name, _)| ModeName::offered_to_pick(name.as_str()))
        .map(|(name, mode)| ModeOption {
            name: name.as_str().into(),
            worktree: mode.worktree,
            branch: mode.branch,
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

/// The default stays the picker's first entry.
pub(super) fn usual_first(mut options: Vec<ModeOption>, fit: ModeFit) -> Vec<ModeOption> {
    let usual = match fit.worktree {
        Some(false) => ModeName::CHAT,
        _ => ModeName::DEFAULT,
    };
    options.sort_by_key(|option| option.name != usual);
    options
}

pub(super) fn configured<'a>(mode: &ModeName, modes: &'a ModeShapes) -> Result<&'a ModeShape> {
    crate::config::modes::get(modes, mode)
}

pub(super) fn picks_branch(configured: &ModeShape) -> bool {
    configured.worktree && configured.branch
}

pub(super) fn ensure_fits(launch: &Launch, mode: &ModeName, modes: &ModeShapes) -> Result<()> {
    let configured = configured(mode, modes)?;
    let space = (configured.worktree, configured.branch);
    launches::ensure_fits(launch, space, Some(mode))
}

#[cfg(test)]
mod tests;
