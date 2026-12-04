//! What a [`Launch`] decides without reading Shoal's state: the space its
//! arguments fit, the mode its issue's labels call for, and the arguments a
//! space without a worktree or another argument refuses, which a start
//! checks before it asks or creates anything. Only what opens or shapes a
//! worktree needs one.
use anyhow::{Result, ensure};
use shoal_protocol::launches::{ItemChoice, Launch, StartTarget};
use shoal_protocol::progress::Blocker;
use shoal_refs::BranchName;

use crate::{
    config::{self, modes::ModeName},
    forge::items::reference::{ItemInput, ItemRef},
    model::Workspace,
};

/// Refuse the arguments the space `mode`, or the other arguments, start
/// cannot use, before anything is asked or created: for a space without a
/// worktree, as `worktree` says, what opens one, and `--replace`, since its
/// new agent replaces no other.
pub fn ensure_fits(launch: &Launch, worktree: bool, mode: Option<&ModeName>) -> Result<()> {
    // A space with a worktree takes every argument one without does, but an
    // existing one none that names what a new space starts as.
    if worktree {
        return ensure_worker_fits(launch);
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

/// Refuse what a start in the existing workspace `--in` names takes in no
/// role, before its picker opens: a setup, which starts in a space of its
/// own, a mode no start takes, a repository, which is the workspace's, or
/// what the worker mode, which always starts the workspace's own agent,
/// takes only for a new space.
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
    if launch.mode == Some(ModeName::DEFAULT) {
        ensure_worker_fits(launch)?;
    }
    let repository =
        launch.repository.is_some() || matches!(launch.target, Some(StartTarget::Repository(_)));
    ensure!(
        !repository,
        "a start with --in starts in the workspace's repository; drop the repository"
    );
    Ok(())
}

/// Refuse what only a new space takes in a start of the worker of the
/// existing workspace `--in` names, picked or yet to be.
fn ensure_worker_fits(launch: &Launch) -> Result<()> {
    let Some(workspace) = &launch.in_workspace else {
        return Ok(());
    };
    let workspace =
        (workspace.named()).map_or_else(|| "<workspace>".to_owned(), ToString::to_string);
    if let Some(ItemChoice::Named(issue)) = &launch.issue {
        anyhow::bail!(
            "--issue names a new space's issue; link it to the workspace with `shoal link issue {issue} assigned --space {workspace}`"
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

/// The flags the launch sets that open or shape a worktree, which only a
/// workspace has.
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

/// Refuse what only a new workspace's branch takes in `launch`, which
/// names no branch, so it begins as a chat.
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

/// Whether the arguments other than the mode fit only a space with a
/// worktree: a flag that opens or shapes one, a PR or branch link, or
/// `--replace`, which only a workspace's worker takes; none when they fit
/// either.
pub(crate) fn fitting_worktree(launch: &Launch) -> Option<bool> {
    let worktree = links_branch(launch) || launch.replace || !worktree_flags(launch).is_empty();
    worktree.then_some(true)
}

/// Whether `launch` names an issue blocker by number, which only a
/// repository reads.
pub(crate) fn numbers_issue_blocker(launch: &Launch) -> bool {
    (launch.blockers.iter())
        .any(|named| matches!(named.parse(), Ok(Blocker::Issue(ItemInput::Number(_)))))
}

/// Whether `launch` decides the space it starts: it names its mode, starts
/// a setup, or names what opens or shapes a worktree, which the default
/// mode opens. One whose mode a terminal has yet to pick decides none.
pub fn decides_space(launch: &Launch) -> bool {
    launch.mode.is_some() || launch.setup.is_some() || fitting_worktree(launch).is_some()
}

/// Whether the arguments name a PR, positionally or with `--pr`, or link
/// a branch, which only a workspace starts on.
fn links_branch(launch: &Launch) -> bool {
    let linked = matches!(
        launch.target,
        Some(StartTarget::Pull(_) | StartTarget::Branch { .. })
    );
    linked || launch.pr.is_some()
}

/// Refuse what the arguments of `launch` alone refuse, before anything is
/// looked up or asked: a repository named twice, an item named beside a
/// branch or issue, a PR named twice, a copy or CI run beside what it
/// cannot take, a branch that is not a literal Git branch name, what `--in`
/// takes in no role, and a named mode no start of it takes.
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
        crate::git::check_branch_name(branch)?;
    }
    ensure_in_fits(launch)?;
    match &launch.mode {
        Some(mode) => ensure_mode_fits(launch, mode),
        None => Ok(()),
    }
}

/// Refuse a copy beside a PR or branch link or `--pr`, which would open
/// that branch instead, before anything is asked or looked up.
pub fn ensure_copy_fits(launch: &Launch) -> Result<()> {
    let copies = launch.copy.is_some() || launch.checkpoint.is_some();
    ensure!(
        !copies || !links_branch(launch),
        "a copy starts from the workspace it copies, not a PR or branch link or --pr"
    );
    Ok(())
}

/// The positional argument once the launch says whether a number names an
/// issue: beside a branch, issue, PR or CI run of its own, it names a
/// repository.
pub fn decided_target(launch: &Launch) -> Result<Option<StartTarget>> {
    let names_branch = launch.branch.is_some()
        || launch.issue.is_some()
        || launch.pr.is_some()
        || launch.ci.is_some();
    (launch.target.clone())
        .map(|target| target.decided(names_branch))
        .transpose()
}

/// Whether `launch` names the repository it starts in: by name, with a link
/// into it, a CI run's included, or with a copy of one of its workspaces; a
/// bare issue number names none.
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

/// The mode without one named: setup for a setup, else the worker.
pub fn default_mode(launch: &Launch) -> ModeName {
    setup_mode(launch).unwrap_or(ModeName::DEFAULT)
}

/// The mode a setup starts in, which nobody picks, since it starts in no
/// other.
pub fn setup_mode(launch: &Launch) -> Option<ModeName> {
    launch.setup.as_ref().map(|_| ModeName::SETUP)
}

/// Refuse `mode` for `launch` where it cannot start in it: the setup mode
/// outside a setup, which starts in no other.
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

/// The issue `--issue` or the positional argument names by number or URL.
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

/// The repository the positional argument may name: a repository's, or a
/// number, which names a repository of that name until the start decides it
/// names an issue.
pub(crate) fn positional_repository(launch: &Launch) -> Option<&str> {
    match &launch.target {
        Some(StartTarget::Repository(named) | StartTarget::Number(named)) => Some(named),
        _ => None,
    }
}

/// The PR `--pr` or the positional argument names by number or URL.
pub fn named_pull(launch: &Launch) -> Option<ItemInput> {
    match (&launch.pr, &launch.target) {
        (Some(ItemChoice::Named(pull)), _) => Some(pull.clone()),
        (_, Some(StartTarget::Pull(pull))) => Some(ItemInput::Url(pull.clone())),
        _ => None,
    }
}

/// The issue, PR and CI run the arguments name by URL.
pub(crate) fn linked_items(launch: &Launch) -> impl Iterator<Item = &ItemRef> {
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

/// The workspace among `workspaces` on the local branch `name` selects: its
/// own name, or the branch of the `remote` one it names.
pub fn on_branch<'a>(
    workspaces: &'a [Workspace],
    name: &str,
    remote: Option<&(String, BranchName)>,
) -> Option<&'a Workspace> {
    let local = remote.map_or(name, |(_, branch)| branch.as_str());
    (workspaces.iter()).find(|workspace| workspace.branch().map(BranchName::as_str) == Some(local))
}

/// Refuse a repository or issue the launch names for `mode`, which starts a
/// chat without a repository.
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

/// The repository and issue a chat starts on, from the positional argument,
/// `--repo` and `--issue`: a positional issue number or URL is the issue, as
/// it is for a workspace, and a positional repository is the repository. A
/// PR or branch link, two of the same, or a repository beside `--in`, whose
/// workspace has one, is refused.
pub fn chat_target(
    positional: Option<StartTarget>,
    repository: Option<String>,
    issue: Option<ItemChoice>,
    in_workspace: bool,
) -> Result<(Option<String>, Option<ItemChoice>)> {
    let (repository, issue) = match positional {
        Some(positional) => positional_target(positional, repository, issue)?,
        None => (repository, issue),
    };
    ensure!(
        !in_workspace || repository.is_none(),
        "a chat with --in starts in the workspace's repository; drop the repository"
    );
    Ok((repository, issue))
}

/// [`chat_target`] with a `positional` argument, before the check against
/// `--in`.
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
