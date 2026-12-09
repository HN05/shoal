use anyhow::{Result, bail, ensure};
use shoal_protocol::launches::{ItemChoice, Launch, StartTarget};
use shoal_protocol::space_names::SpaceName;

use crate::forge::{
    ForgeRepo,
    ci::run_action::Run,
    items::{
        link::LinkKind,
        reference::{ItemInput, ItemRef},
    },
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunStart {
    Pull(ItemRef),
    Branch(String),
    /// The default branch, a tag or no branch names no work of its own.
    Unbranched,
}

impl RunStart {
    /// The PR's URL takes the route of the forge the host was resolved as,
    /// which the run's own link may not name.
    pub fn of(forge: &ForgeRepo, run: &Run, branch: Option<String>) -> Result<Self> {
        Ok(match (run.pull, branch) {
            (Some(pull), _) => Self::Pull(ItemRef::numbered(forge, LinkKind::Pr, pull.get())?),
            (None, Some(branch)) => Self::Branch(branch),
            (None, None) => Self::Unbranched,
        })
    }

    /// A forge reports a tag in the branch's place.
    pub fn other_ref<'a>(run: &'a Run, default: &str) -> Option<&'a str> {
        let branch = run.branch.as_deref().filter(|_| run.pull.is_none());
        branch.filter(|branch| *branch != default)
    }
}

pub(crate) fn names_run(launch: &Launch) -> bool {
    launch.ci.is_some() || matches!(launch.target, Some(StartTarget::Run(_)))
}

pub fn named_run(launch: &Launch) -> Result<Option<ItemInput>> {
    let flagged = match &launch.ci {
        None => None,
        Some(ItemChoice::Pick) => {
            bail!("--ci needs a CI run's number or URL; a terminal picks one without it")
        }
        Some(ItemChoice::Named(run)) => Some(run),
    };
    if let Some(ItemInput::Url(run)) = flagged {
        run.run()?;
    }
    let positional = match &launch.target {
        Some(StartTarget::Run(run)) => Some(ItemInput::Url(run.clone())),
        _ => None,
    };
    Ok(flagged.cloned().or(positional))
}

pub fn settled_run(launch: &Launch) -> Option<&ItemRef> {
    match launch.ci.as_ref()?.named()? {
        ItemInput::Url(run) => Some(run),
        ItemInput::Number(_) => None,
    }
}

pub fn ensure_run_fits(launch: &Launch) -> Result<()> {
    if !names_run(launch) {
        return Ok(());
    }
    let linked =
        (launch.target.as_ref()).is_some_and(|target| target.linked_repository().is_some());
    ensure!(
        launch.ci.is_none() || !linked,
        "--ci cannot be combined with a positional link; name the work once"
    );
    let others = [
        ("--issue", launch.issue.is_some()),
        ("--pr", launch.pr.is_some()),
        ("--branch", launch.branch.is_some()),
        (
            "--copy",
            launch.copy.is_some() || launch.checkpoint.is_some(),
        ),
        ("--in", launch.in_workspace.is_some()),
    ];
    if let Some((flag, _)) = others.iter().find(|(_, set)| *set) {
        bail!("{flag} cannot be combined with a CI run, which says where the work is");
    }
    Ok(())
}

/// The run says nothing of the mode, so a launch that names none takes the
/// default rather than one its PR's labels call for.
pub fn settle(
    launch: &mut Launch,
    (url, run): (ItemRef, &Run),
    start: RunStart,
    repository: String,
) -> Result<()> {
    launch.target = None;
    match start {
        RunStart::Pull(pull) => launch.target = Some(StartTarget::Pull(pull)),
        RunStart::Branch(branch) => launch.branch = Some(branch),
        RunStart::Unbranched => {
            let title = run.title(url.run()?);
            (launch.name).get_or_insert_with(|| SpaceName::derive(&title, "CI run"));
        }
    }
    launch.repository = Some(repository);
    let mode = launch
        .mode
        .take()
        .unwrap_or_else(|| super::default_mode(launch));
    launch.mode = Some(mode);
    launch.ci = Some(ItemChoice::Named(ItemInput::Url(url)));
    Ok(())
}

#[cfg(test)]
mod tests;
