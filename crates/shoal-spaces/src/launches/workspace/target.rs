//! Where a launch's new space starts: its repository, and for a worktree
//! what the positional argument starts on, an issue or a PR's or branch
//! link's branch.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result, ensure};
use shoal_protocol::launches::{ItemChoice, Launch, StartTarget};

use crate::{
    forge::{
        PullRequest,
        items::reference::{ItemInput, ItemRef},
    },
    model::{Repository, Workspace},
    scope::Caller,
    start_plan::Creation,
};
use shoal_core::launches::{LaunchState, workspace};

pub(in crate::launches) struct Target {
    pub repo: Repository,
    pub issue: Option<ItemInput>,
}

impl Spaces {
    /// The positional argument classifies as a repository, an issue, or a PR
    /// or branch link, which completes `creation`. Fetches a PR's branches
    /// where it `fetches`. A copy goes in the copied workspace's repository
    /// unless the launch names one.
    pub(super) async fn workspace_target(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        creation: &mut Creation,
        copied: Option<&Repository>,
        (state, fetches, caller): (&LaunchState, bool, &Caller),
    ) -> Result<Target> {
        let issue = match &launch.issue {
            Some(ItemChoice::Pick) => {
                anyhow::bail!("--issue needs a number or URL; a terminal picks one without it")
            }
            Some(ItemChoice::Named(issue)) => Some(issue.clone()),
            None => None,
        };
        if let Some(pull) = &launch.pr {
            let reading = (state, fetches, caller);
            return self
                .flagged_pull_target(daemon, launch, pull, creation, reading)
                .await;
        }
        let Some(positional) = shoal_core::launches::decided_target(launch)? else {
            let named = launch
                .repository
                .clone()
                .or(copied.map(|repo| repo.id.to_string()));
            return self.target(daemon, launch, named, issue, state).await;
        };
        let names_branch = creation.branch.is_some() || issue.is_some();
        if let StartTarget::Repository(named) = positional {
            ensure!(
                launch.repository.is_none(),
                "a positional repository cannot be combined with --repo"
            );
            return self.target(daemon, launch, Some(named), issue, state).await;
        }
        ensure!(
            !names_branch,
            "an item or branch link cannot be combined with --branch or --issue"
        );
        if let StartTarget::Issue(issue) = positional {
            let named = launch.repository.clone();
            return self.target(daemon, launch, named, Some(issue), state).await;
        }
        let repo = self
            .linked_repository(daemon, launch, &positional, state)
            .await?;
        crate::launches::repository::ensure_link_in(&repo, positional.linked_repository()).await?;
        match positional {
            StartTarget::Pull(pull) => {
                let reading = (state.workspaces.as_slice(), fetches, caller);
                (self.pull_target(daemon, &repo, pull.into(), creation, reading)).await?
            }
            StartTarget::Branch { branch, .. } => {
                super::branch::branch_creation(&branch, creation).await?
            }
            StartTarget::Run(_) => anyhow::bail!("a CI run is read before its start is placed"),
            StartTarget::Repository(_) | StartTarget::Number(_) | StartTarget::Issue(_) => {
                unreachable!("returned above")
            }
        }
        Ok(Target { repo, issue: None })
    }

    /// Completes `creation` as a positional PR link does, and refuses what
    /// that link refuses beside it.
    async fn flagged_pull_target(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        pull: &ItemChoice,
        creation: &mut Creation,
        (state, fetches, caller): (&LaunchState, bool, &Caller),
    ) -> Result<Target> {
        let Some(pull) = pull.named() else {
            anyhow::bail!(
                "specify a PR number or URL after --pr, or run in a terminal to choose a PR"
            );
        };
        ensure!(
            creation.branch.is_none() && launch.issue.is_none(),
            "--pr cannot be combined with --branch or --issue"
        );
        let repo = self
            .flagged_pull_repository(daemon, launch, pull, state)
            .await?;
        let reading = (state.workspaces.as_slice(), fetches, caller);
        (self.pull_target(daemon, &repo, pull.clone(), creation, reading)).await?;
        Ok(Target { repo, issue: None })
    }

    /// The one `launch` names, else that of the PR's URL, else as for an
    /// issue number. A URL must be a PR's in it.
    async fn flagged_pull_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        pull: &ItemInput,
        state: &LaunchState,
    ) -> Result<Repository> {
        let named = match shoal_core::launches::decided_target(launch)? {
            Some(StartTarget::Repository(named)) => {
                ensure!(
                    launch.repository.is_none(),
                    "a positional repository cannot be combined with --repo"
                );
                Some(named)
            }
            Some(_) => anyhow::bail!("--pr cannot be combined with an item or branch link"),
            None => launch.repository.clone(),
        };
        let repo = match (named, pull) {
            (None, ItemInput::Url(link)) => {
                let positional = StartTarget::Pull(link.clone());
                self.linked_repository(daemon, launch, &positional, state)
                    .await?
            }
            (named, _) => self.target(daemon, launch, named, None, state).await?.repo,
        };
        if let ItemInput::Url(link) = pull {
            link.of_kind(crate::forge::items::link::ItemKind::Pr.into())?;
            crate::launches::repository::ensure_link_in(&repo, Some(link.repository())).await?;
        }
        Ok(repo)
    }

    /// The repository `named` names, else that of `issue`'s URL, else that of
    /// the space the launch goes below, which a child shares, else that of
    /// the checkout or worktree the start was made in.
    pub(in crate::launches) async fn target(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        named: Option<String>,
        issue: Option<ItemInput>,
        state: &LaunchState,
    ) -> Result<Target> {
        let repos = &state.repositories;
        let repo = match (named, &issue) {
            (Some(named), _) => {
                let selector = crate::repository::named_in(named, launch.directory.as_deref())?;
                crate::repository::select(repos, selector, &shoal_git::origins())
                    .await?
                    .clone()
            }
            (None, Some(ItemInput::Url(item))) => item_repository(repos, item).await?.clone(),
            (None, issue) => {
                let hint = match issue {
                    Some(_) => {
                        "pass --repo <repository> or a forge URL, or run it in a registered checkout"
                    }
                    None => "pass --repo <repository>, or run it in a registered checkout",
                };
                match state.parent.clone().here()? {
                    Some(repository) => {
                        daemon
                            .repositories()
                            .repository(crate::repository::Selector::from(repository))
                            .await?
                    }
                    None => self.current_repository(daemon, launch, state, hint).await?,
                }
            }
        };
        Ok(Target { repo, issue })
    }

    /// The one `--repo` names, else its remote's, else the current one.
    async fn linked_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        positional: &StartTarget,
        state: &LaunchState,
    ) -> Result<Repository> {
        let repos = &state.repositories;
        if let Some(named) = &launch.repository {
            let directory = launch.directory.as_deref();
            let selector = crate::repository::named_in(named.clone(), directory)?;
            return Ok(
                crate::repository::select(repos, selector, &shoal_git::origins())
                    .await?
                    .clone(),
            );
        }
        match positional.linked_repository() {
            Some(linked) => {
                let retry = "shoal start <link> --repo <repository>";
                let repo = crate::repository::with_remote(
                    repos,
                    linked.clone(),
                    retry,
                    &shoal_git::origins(),
                )
                .await?;
                Ok(repo.clone())
            }
            None => {
                let hint = "pass --repo <repository> or a forge URL";
                self.current_repository(daemon, launch, state, hint).await
            }
        }
    }

    /// Refused with `hint` when there is none.
    async fn current_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        state: &LaunchState,
        hint: &str,
    ) -> Result<Repository> {
        let (repos, workspaces) = (&state.repositories, &state.workspaces);
        let id = (crate::launches::repository::directory_repository(launch, repos, workspaces)
            .await?)
            .with_context(|| format!("no current registered repository; {hint}"))?;
        daemon
            .repositories()
            .repository(crate::repository::Selector::from(id))
            .await
    }

    /// Reads the PR as `caller`, among the `workspaces` it sees. Fetches its
    /// branches where it `fetches`.
    async fn pull_target(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        pull: ItemInput,
        creation: &mut Creation,
        (workspaces, fetches, caller): (&[Workspace], bool, &Caller),
    ) -> Result<()> {
        let context = self.launch_read_context(&repo.id, caller).await?;
        let pull = daemon.items().pull_request(&context, &pull, caller).await?;
        match fetches {
            true => {
                crate::launches::workspace::pulls::pull_creation(workspaces, repo, pull, creation)
                    .await
            }
            false => pull_settled(workspaces, repo, &pull, creation),
        }
    }
}

/// As [`crate::launches::workspace::pulls::pull_creation`] does, short of fetching its branches: a
/// fork's head refuses what only a branch takes, and another PR opens its
/// head branch, in the workspace that owns it if any.
fn pull_settled(
    workspaces: &[Workspace],
    repo: &Repository,
    pull: &PullRequest,
    creation: &mut Creation,
) -> Result<()> {
    if pull.fork {
        return workspace::ensure_fork_opens(pull, creation);
    }
    crate::launches::workspace::pulls::pull_head_settled(workspaces, repo, pull, creation);
    Ok(())
}

/// Refuses unless exactly one registered repository's origin has the issue.
async fn item_repository<'a>(repos: &'a [Repository], item: &ItemRef) -> Result<&'a Repository> {
    item.of_kind(crate::forge::items::link::ItemKind::Issue.into())?;
    let retry = "shoal start <repository> --issue <url>";
    crate::repository::with_remote(
        repos,
        item.repository().clone(),
        retry,
        &shoal_git::origins(),
    )
    .await
}
