use anyhow::{Result, ensure};
use shoal_protocol::launches::{ItemChoice, Launch, StartTarget};
use shoal_protocol::progress::NamedBlocker;
use shoal_refs::BranchName;

use crate::{
    config::{self, modes::ModeName},
    forge::items::reference::{ItemInput, ItemRef},
    model::Workspace,
};

/// Refuses what the space of a mode with `worktree`, on a `branch` or at a
/// commit, cannot take.
pub fn ensure_fits(
    launch: &Launch,
    (worktree, branch): (bool, bool),
    mode: Option<&ModeName>,
) -> Result<()> {
    // A space with a worktree takes every argument one without does, but an
    // existing one none that names what a new space starts as.
    if worktree {
        ensure_worker_fits(launch)?;
        return match branch || launch.in_workspace.is_some() {
            true => Ok(()),
            false => ensure_commit_fits(launch, mode),
        };
    }
    let replaces = launch.replace.then_some("--replace");
    let hint = "start it in a mode that opens a worktree, such as -m worker";
    let Some(flag) = worktree_flags(launch).first().copied().or(replaces) else {
        return Ok(());
    };
    match mode {
        Some(mode) => anyhow::bail!(
            "{flag} does not apply to a space without a worktree, which mode {mode} starts; {hint}"
        ),
        None => anyhow::bail!("{flag} does not apply to a space without a worktree; {hint}"),
    }
}

pub fn ensure_in_fits(launch: &Launch) -> Result<()> {
    if launch.in_workspace.is_none() {
        return Ok(());
    }
    ensure!(
        launch.setup.is_none(),
        "a setup starts in a space of its own, not in the workspace --in names"
    );
    if let Some(mode) = &launch.mode {
        config::modes::ensure_startable(mode)?;
    }
    ensure_worker_fits(launch)?;
    let repository =
        launch.repository.is_some() || matches!(launch.target, Some(StartTarget::Repository(_)));
    ensure!(
        !repository,
        "a start with --in starts in the workspace's repository; drop the repository"
    );
    Ok(())
}

/// A new workspace at a commit takes `--base` as its commit, and nothing
/// that names or places a branch.
fn ensure_commit_fits(launch: &Launch, mode: Option<&ModeName>) -> Result<()> {
    let Some(flag) = branch_flags(launch).first().copied() else {
        return Ok(());
    };
    let mode = mode.map_or_else(String::new, |mode| format!(" {mode}"));
    anyhow::bail!(
        "{flag} does not apply to a workspace at a commit, which mode{mode} starts; name the commit with --base"
    )
}

/// What names or places a new workspace's branch, which a workspace at a
/// commit cannot take.
pub(crate) fn branch_flags(launch: &Launch) -> Vec<&'static str> {
    [
        ("--branch", launch.branch.is_some()),
        ("--issue", launch.issue.is_some()),
        ("--pr", launch.pr.is_some()),
        ("--ci", launch.ci.is_some()),
        (
            "an issue",
            named_issue(launch).is_ok_and(|issue| issue.is_some()),
        ),
        ("a PR or branch link", links_branch(launch)),
        (
            "a CI run link",
            matches!(launch.target, Some(StartTarget::Run(_))),
        ),
        ("--path", launch.path.is_some()),
        ("--git-profile", launch.git_profile.is_some()),
        ("--copy", launch.copy.is_some()),
        ("--checkpoint", launch.checkpoint.is_some()),
    ]
    .into_iter()
    .filter_map(|(flag, set)| set.then_some(flag))
    .collect()
}

fn ensure_worker_fits(launch: &Launch) -> Result<()> {
    let Some(workspace) = &launch.in_workspace else {
        return Ok(());
    };
    let workspace =
        (workspace.named()).map_or_else(|| "<workspace>".to_owned(), ToString::to_string);
    if let Some(ItemChoice::Named(issue)) = &launch.issue {
        anyhow::bail!(
            "--issue names a new space's issue; link it to the workspace with `shoal link {} assigned --space {workspace}`",
            shoal_protocol::entities::item_text(crate::forge::items::link::LinkKind::Issue, issue)
        );
    }
    let new_space = [
        ("<repository>", launch.target.is_some()),
        ("--repo", launch.repository.is_some()),
        ("--issue", launch.issue.is_some()),
        ("--pr", launch.pr.is_some()),
        ("--parent", launch.parent.is_some()),
        ("--name", launch.name.is_some()),
        // `shoal priority` sets an existing workspace's.
        ("--priority", launch.priority.is_some()),
    ];
    if let Some((flag, _)) = new_space.iter().find(|(_, set)| *set) {
        anyhow::bail!(
            "{flag} applies to a new space, and --in starts the worker of an existing workspace"
        );
    }
    Ok(())
}

pub(crate) fn worktree_flags(launch: &Launch) -> Vec<&'static str> {
    [
        ("--branch", launch.branch.is_some()),
        ("--pr", launch.pr.is_some()),
        ("--path", launch.path.is_some()),
        ("--base", launch.base.is_some()),
        ("--git-profile", launch.git_profile.is_some()),
        ("--copy", launch.copy.is_some()),
        ("--checkpoint", launch.checkpoint.is_some()),
        ("--skip-setup", launch.skip_setup),
    ]
    .into_iter()
    .filter_map(|(flag, set)| set.then_some(flag))
    .collect()
}

pub fn ensure_begins_as_chat(launch: &Launch) -> Result<()> {
    ensure!(
        !launch.replace,
        "--replace replaces the stopped agent of an existing workspace; name it with --in"
    );
    if let Some(flag) = worktree_flags(launch).first() {
        anyhow::bail!(
            "{flag} applies to a new workspace's branch; name the branch with --branch, since a start without one begins as a chat"
        );
    }
    Ok(())
}

pub(crate) fn fitting_worktree(launch: &Launch) -> Option<bool> {
    let worktree = links_branch(launch) || launch.replace || !worktree_flags(launch).is_empty();
    worktree.then_some(true)
}

/// Whether a blocker names an item by number alone, which the launch's
/// repository gives.
pub(crate) fn numbers_item_blocker(launch: &Launch) -> bool {
    (launch.blockers.iter())
        .any(|named| NamedBlocker::parse(named).is_ok_and(|named| named.numbered().is_some()))
}

pub fn decides_space(launch: &Launch) -> bool {
    launch.mode.is_some() || launch.setup.is_some() || fitting_worktree(launch).is_some()
}

fn links_branch(launch: &Launch) -> bool {
    let linked = matches!(
        launch.target,
        Some(StartTarget::Pull(_) | StartTarget::Branch { .. })
    );
    linked || launch.pr.is_some()
}

pub fn ensure_arguments_fit(launch: &Launch) -> Result<()> {
    let positional = decided_target(launch)?;
    ensure!(
        launch.repository.is_none() || !matches!(positional, Some(StartTarget::Repository(_))),
        "a positional repository cannot be combined with --repo"
    );
    let links = !matches!(positional, None | Some(StartTarget::Repository(_)));
    ensure!(
        !(links || launch.pr.is_some()) || (launch.branch.is_none() && launch.issue.is_none()),
        "an item or branch link, or --pr, cannot be combined with --branch or --issue"
    );
    ensure!(
        !links || launch.pr.is_none(),
        "--pr cannot be combined with an item or branch link; name the PR once"
    );
    ensure_copy_fits(launch)?;
    run::ensure_run_fits(launch)?;
    if let Some(branch) = &launch.branch {
        shoal_refs::check_branch_name(branch)?;
    }
    ensure_in_fits(launch)?;
    match &launch.mode {
        Some(mode) => ensure_mode_fits(launch, mode),
        None => Ok(()),
    }
}

pub fn ensure_copy_fits(launch: &Launch) -> Result<()> {
    let copies = launch.copy.is_some() || launch.checkpoint.is_some();
    ensure!(
        !copies || !links_branch(launch),
        "a copy starts from the workspace it copies, not a PR or branch link or --pr"
    );
    Ok(())
}

pub fn decided_target(launch: &Launch) -> Result<Option<StartTarget>> {
    let names_branch = launch.branch.is_some()
        || launch.issue.is_some()
        || launch.pr.is_some()
        || launch.ci.is_some();
    (launch.target.clone())
        .map(|target| target.decided(names_branch))
        .transpose()
}

pub fn names_repository(launch: &Launch) -> Result<bool> {
    let run = matches!(launch.ci, Some(ItemChoice::Named(ItemInput::Url(_))));
    if launch.repository.is_some() || launch.copy.is_some() || run {
        return Ok(true);
    }
    Ok(match decided_target(launch)? {
        Some(StartTarget::Repository(_)) => true,
        Some(target) => target.linked_repository().is_some(),
        None => false,
    })
}

pub fn default_mode(launch: &Launch) -> ModeName {
    setup_mode(launch).unwrap_or(ModeName::DEFAULT)
}

pub fn setup_mode(launch: &Launch) -> Option<ModeName> {
    launch.setup.as_ref().map(|_| ModeName::SETUP)
}

pub fn ensure_mode_fits(launch: &Launch, mode: &ModeName) -> Result<()> {
    if launch.setup.is_none() {
        return config::modes::ensure_startable(mode);
    }
    ensure!(
        *mode == ModeName::SETUP,
        "a setup starts in mode {}",
        ModeName::SETUP
    );
    Ok(())
}

pub fn named_issue(launch: &Launch) -> Result<Option<ItemInput>> {
    Ok(match (&launch.issue, &launch.target) {
        (Some(ItemChoice::Named(issue)), _) => Some(issue.clone()),
        (_, Some(positional)) => match positional.clone().decided(false)? {
            StartTarget::Issue(issue) => Some(issue),
            _ => None,
        },
        _ => None,
    })
}

/// A number names a repository of that name until the start decides it names an
/// issue.
pub fn positional_repository(launch: &Launch) -> Option<&str> {
    match &launch.target {
        Some(StartTarget::Repository(named) | StartTarget::Number(named)) => Some(named),
        _ => None,
    }
}

pub fn named_pull(launch: &Launch) -> Option<ItemInput> {
    match (&launch.pr, &launch.target) {
        (Some(ItemChoice::Named(pull)), _) => Some(pull.clone()),
        (_, Some(StartTarget::Pull(pull))) => Some(ItemInput::Url(pull.clone())),
        _ => None,
    }
}

pub fn linked_items(launch: &Launch) -> impl Iterator<Item = &ItemRef> {
    let flagged = [&launch.issue, &launch.pr, &launch.ci]
        .into_iter()
        .filter_map(|item| match item {
            Some(ItemChoice::Named(ItemInput::Url(item))) => Some(item),
            _ => None,
        });
    let positional = match &launch.target {
        Some(
            StartTarget::Issue(ItemInput::Url(item))
            | StartTarget::Pull(item)
            | StartTarget::Run(item),
        ) => Some(item),
        _ => None,
    };
    flagged.chain(positional)
}

pub fn on_branch<'a>(
    workspaces: &'a [Workspace],
    name: &str,
    remote: Option<&(String, BranchName)>,
) -> Option<&'a Workspace> {
    let local = remote.map_or(name, |(_, branch)| branch.as_str());
    (workspaces.iter()).find(|workspace| workspace.branch().map(BranchName::as_str) == Some(local))
}

pub fn ensure_no_repository(launch: &Launch, mode: &ModeName) -> Result<()> {
    let names = [
        ("<repository>", launch.target.is_some()),
        ("--repo", launch.repository.is_some()),
        ("--issue", launch.issue.is_some()),
    ];
    if let Some((flag, _)) = names.iter().find(|(_, set)| *set) {
        anyhow::bail!(
            "{flag} does not apply to mode {mode}, which starts a chat without a repository"
        );
    }
    Ok(())
}

pub fn chat_target(
    positional: Option<StartTarget>,
    repository: Option<String>,
    issue: Option<ItemChoice>,
) -> Result<(Option<String>, Option<ItemChoice>)> {
    match positional {
        Some(positional) => positional_target(positional, repository, issue),
        None => Ok((repository, issue)),
    }
}

fn positional_target(
    positional: StartTarget,
    repository: Option<String>,
    issue: Option<ItemChoice>,
) -> Result<(Option<String>, Option<ItemChoice>)> {
    // A chat takes a positional number as its issue.
    match positional.decided(false)? {
        StartTarget::Pull(_) | StartTarget::Branch { .. } => anyhow::bail!(
            "a chat starts on an issue, not a PR or branch link; start it in a mode that starts in a workspace, such as -m worker"
        ),
        StartTarget::Run(_) => anyhow::bail!("a CI run is read before its start is placed"),
        StartTarget::Issue(positional) => {
            ensure!(
                issue.is_none(),
                "name the issue once, positionally or with --issue"
            );
            Ok((repository, Some(ItemChoice::Named(positional))))
        }
        StartTarget::Repository(positional) | StartTarget::Number(positional) => {
            ensure!(
                repository.is_none(),
                "a positional repository cannot be combined with --repo"
            );
            Ok((Some(positional), issue))
        }
    }
}

pub mod fit;
pub mod labels;
pub mod placing;
mod reads;
pub mod run;
pub mod shape;
pub mod source;
pub mod workspace;

pub use reads::{LaunchState, SpaceRepository};

#[cfg(test)]
mod tests;
