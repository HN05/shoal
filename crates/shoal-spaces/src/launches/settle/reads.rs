//! What settling a start reads for its steps: the repository the launch
//! names, links or inherits, and the options of what it leaves open.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::launches::{
    ItemChoice, Launch, SpaceChoice, StartTarget,
    settling::{BranchOption, OpenChoice},
};

use super::{picked::Picked, repository::Found};
use crate::{
    agent::Agent,
    config::{Effective, modes::ModeShapes},
    forge::{
        ForgeRepo,
        ci::run_view::still_failing,
        items::{list::Search, reference::ItemInput},
    },
    model::{Branch, Workspace},
    repository::{NotRegistered, Selector, UnregisteredRemote},
    scope::Caller,
};
use shoal_core::launches;

impl Spaces {
    /// The repository the arguments name, if they name one, whatever
    /// spaces the start copies, starts in or forks from. A checkout or URL
    /// that no registered repository is comes back as such.
    pub(super) async fn named_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
    ) -> Result<Option<Found>> {
        let Some(named) = named(launch) else {
            return Ok(None);
        };
        let repos = daemon.repositories().all().await?;
        let selector = crate::repository::named_in(named, launch.directory.as_deref())?;
        named_repository(&repos, selector).await.map(Some)
    }

    /// The repository of the workspace `--in` names, else the one the
    /// launch names, else the copied workspace's, else the one its link or
    /// issue URL belongs to, else the one it inherits. A checkout or URL it
    /// names or links that no registered repository is comes back as such.
    pub(super) async fn settling_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Found> {
        if let Some(workspace) = (launch.in_workspace.as_ref()).and_then(SpaceChoice::named) {
            let workspace = self.workspace(workspace).await?;
            return Ok(Found::Repository(Some(workspace.repository_id().clone())));
        }
        let repos = daemon.repositories().all().await?;
        if let Some(named) = named(launch) {
            let selector = crate::repository::named_in(named, launch.directory.as_deref())?;
            return named_repository(&repos, selector).await;
        }
        if let Some(copied) = self.launch_copy(daemon, launch, caller).await? {
            return Ok(Found::Repository(Some(copied.repository)));
        }
        if let Some((linked, retry)) = linked_repository(launch) {
            return remote_repository(&repos, linked, retry).await;
        }
        let state = self.launch_state(daemon, launch, caller).await?;
        let inherited = launches::shape::inherited_repository(&state, launch).await?;
        Ok(Found::Repository(inherited.map(|repository| repository.id)))
    }

    /// The open issues or PRs of `repository`, those carrying the label of
    /// the launch's mode where it has one, or its failing CI runs.
    pub(super) async fn item_options(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        picked: Picked,
        repository: &RepositoryId,
        modes: &ModeShapes,
        caller: &Caller,
    ) -> Result<OpenChoice> {
        let context = self.launch_read_context(repository, caller).await?;
        let Picked::Item(kind) = picked else {
            let runs = daemon.items().list_runs(&context, caller).await?;
            let options = still_failing(runs);
            return Ok(OpenChoice::Run { options });
        };
        let label = (launch.mode.as_ref())
            .and_then(|mode| modes.get(mode.as_str()))
            .and_then(|mode| mode.label.clone());
        let search = label
            .as_deref()
            .map_or_else(Search::picker, Search::labelled);
        let items = daemon.items().list_items(&context, kind, &search, caller);
        let options = items.await?;
        Ok(OpenChoice::Item {
            kind,
            label,
            options,
        })
    }

    /// The branches of `repository`, each with the workspace on it that
    /// `caller` sees.
    pub(super) async fn branch_options(
        &self,
        daemon: &dyn Daemon,
        repository: &RepositoryId,
        caller: &Caller,
    ) -> Result<Vec<BranchOption>> {
        let branches = self.branches(daemon, repository).await?;
        let workspaces = self.launch_workspaces(daemon, caller).await?;
        Ok((branches.into_iter())
            .map(|branch| branch_option(branch, repository, &workspaces))
            .collect())
    }
}

/// A local branch as the launch names it is its name, and a remote's its
/// whole ref, which keeps the remote it was picked from.
fn branch_option(
    branch: Branch,
    repository: &RepositoryId,
    workspaces: &[Workspace],
) -> BranchOption {
    let workspace = (workspaces.iter())
        .find(|workspace| {
            workspace.repository_id() == repository && workspace.branch() == Some(&branch.name)
        })
        .map(|workspace| workspace.name.to_string());
    let named = match &branch.remote {
        Some(remote) => crate::git::remote_ref(remote, branch.name.as_str()),
        None => branch.name.to_string(),
    };
    BranchOption {
        branch: named,
        name: branch.name.to_string(),
        remote: branch.remote,
        workspace,
    }
}

/// The agents installed on the search path of the caller's environment,
/// else of the daemon's.
pub(super) fn installed_agents(settings: &Effective, launch: &Launch) -> Vec<Agent> {
    let path = (caller_path(launch)).unwrap_or_else(|| shoal_core::env::inherited_path().into());
    crate::agents::installed_agents(settings, &path)
}

/// The search path of the caller whose environment the launch carries.
pub(super) fn caller_path(launch: &Launch) -> Option<std::ffi::OsString> {
    let env = launch.setup_env.as_ref()?;
    env.get("PATH").map(std::ffi::OsString::from)
}

/// The repository `--repo` or the positional argument names.
fn named(launch: &Launch) -> Option<String> {
    let positional = match &launch.target {
        Some(StartTarget::Repository(named)) => Some(named.clone()),
        _ => None,
    };
    launch.repository.clone().or(positional)
}

/// Only a checkout or URL that could be registered is offered; an ID names
/// a registered repository.
async fn named_repository(repos: &[crate::model::Repository], selector: Selector) -> Result<Found> {
    let error = match crate::repository::select(repos, selector.clone()).await {
        Ok(repository) => return Ok(Found::Repository(Some(repository.id.clone()))),
        Err(error) => error,
    };
    let source = match &selector {
        Selector::Id(_) => None,
        selector => selector.source().ok().map(str::to_owned),
    };
    match source
        .filter(|source| NotRegistered::refused(&error) && crate::repository::registrable(source))
    {
        Some(source) => Ok(Found::Unregistered {
            source,
            refusal: error,
        }),
        None => Err(error),
    }
}

/// The forge repository of the PR, branch or CI run the launch links, else
/// of the issue it names by URL, with the spelling that selects one among
/// several registered repositories of it.
fn linked_repository(launch: &Launch) -> Option<(ForgeRepo, &'static str)> {
    let flagged = [&launch.pr, &launch.ci]
        .into_iter()
        .find_map(|item| match item {
            Some(ItemChoice::Named(ItemInput::Url(item))) => Some(item.repository()),
            _ => None,
        });
    let positional = (launch.target.as_ref()).and_then(StartTarget::linked_repository);
    if let Some(linked) = positional.or(flagged) {
        return Some((linked.clone(), "shoal start <link> --repo <repository>"));
    }
    match &launch.issue {
        Some(ItemChoice::Named(ItemInput::Url(issue))) => Some((
            issue.repository().clone(),
            "shoal start <repository> --issue <url>",
        )),
        _ => None,
    }
}

async fn remote_repository(
    repos: &[crate::model::Repository],
    linked: ForgeRepo,
    retry: &str,
) -> Result<Found> {
    let url = linked.repository_url();
    match crate::repository::with_remote(repos, linked, retry).await {
        Ok(repository) => Ok(Found::Repository(Some(repository.id.clone()))),
        Err(error) if error.is::<UnregisteredRemote>() => Ok(Found::Unregistered {
            source: url,
            refusal: error,
        }),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests;
