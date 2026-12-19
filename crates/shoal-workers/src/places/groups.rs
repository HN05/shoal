//! The group a new place joins.
use std::path::Path;

use anyhow::{Context as _, Result};

use crate::{
    caller::Caller,
    client::connection::CommandPaths,
    model::Repository,
    terminal::{
        self, Configured, GroupSpace,
        groups::{Group, fallbacks},
    },
};
use shoal_core::config::Effective;
use shoal_terminal::sessions::Origin;

/// What a configured group's name takes its name from. For a repository,
/// it is looked up only once a name is needed. For a chat without one, it
/// is the directory name of the `root_dir` the chat runs in.
pub enum Repo<'a> {
    Selected(crate::repository::Selector),
    Id(&'a str),
    Known(&'a Repository),
    Root(&'a Path),
}

impl<'a> Repo<'a> {
    /// The repository of a chat, or the `root_dir` of a chat without one.
    pub fn of_chat(repository: Option<&'a Repository>, root: &'a Path) -> Self {
        match repository {
            Some(repository) => Self::Known(repository),
            None => Self::Root(root),
        }
    }

    /// The repository of `space`, or the `root_dir` of a chat without one.
    pub fn of_space(space: &'a crate::model::Space) -> Self {
        match space.repository_id() {
            Some(id) => Self::Id(id.as_str()),
            None => Self::Root(space.workdir.path()),
        }
    }

    async fn name(&self, paths: &CommandPaths) -> Result<String> {
        let repos = match self {
            Self::Known(repo) => return Ok(repo.display_name().to_owned()),
            Self::Root(root) => {
                let name = root.file_name().unwrap_or(root.as_os_str());
                return Ok(name.to_string_lossy().into_owned());
            }
            Self::Selected(_) | Self::Id(_) => crate::client::repositories::list(paths).await?,
        };
        let repo = match self {
            Self::Selected(selector) => {
                crate::repository::select(&repos, selector.clone(), &shoal_git::origins()).await?
            }
            _ => repos
                .iter()
                .find(|repo| matches!(self, Self::Id(id) if repo.id == *id))
                .context("repository is no longer registered")?,
        };
        Ok(repo.display_name().to_owned())
    }
}

/// The group `host`'s config names for `repo`, on the server of `near` or
/// this machine's; `None` for a host without configured groups.
async fn configured(
    caller: Caller<'_>,
    host: &Configured,
    near: Option<&Origin>,
    (space, repo): (GroupSpace<'_>, &Repo<'_>),
    cwd: &Path,
) -> Result<Option<Origin>> {
    let paths = caller.paths;
    let Some(template) = &host.options.group_template else {
        return Ok(None);
    };
    let label = shoal_core::placeholders::render(template, &[("{repo}", &repo.name(paths).await?)]);
    terminal::labelled_group(
        &paths.state,
        host,
        near,
        space,
        (&label, cwd),
        caller.env,
        caller.http,
    )
    .await
}

/// The place `space`'s start beside this terminal joins in `host`: the one
/// `host` serves, otherwise its configured group.
pub async fn beside(
    caller: Caller<'_>,
    host: &Configured,
    (space, repo): (GroupSpace<'_>, &Repo<'_>),
    cwd: &Path,
) -> Result<Option<Origin>> {
    let near = host
        .host
        .places()
        .and_then(|places| places.origin(caller.env));
    if let Some(origin) = &near
        && let Some(local) = host
            .launch_origin(&caller.paths.state, origin, space, caller.env, caller.http)
            .await?
    {
        return Ok(Some(local));
    }
    configured(caller, host, near.as_ref(), (space, repo), cwd).await
}

/// Run `start`, of `space`, in the first host that opens a queued start from `origin`,
/// trying the next one while they fail or `start` passes them over with
/// `None`. Returns the last failure when none started it, and `None` when
/// every host was passed over.
pub async fn first_queued<T>(
    caller: Caller<'_>,
    settings: &Effective,
    origin: Option<&Origin>,
    (space, repo): (GroupSpace<'_>, &Repo<'_>),
    cwd: &Path,
    mut start: impl AsyncFnMut(&Configured, Option<&Origin>) -> Result<Option<T>>,
) -> Result<Option<T>> {
    let mut failure = None;
    let mut tried = Vec::new();
    for fallback in fallbacks(settings, origin) {
        let group = match &fallback.group {
            Group::Origin(origin) => {
                let Some(local) = fallback
                    .host
                    .launch_origin(&caller.paths.state, origin, space, caller.env, caller.http)
                    .await?
                else {
                    continue;
                };
                Some(local)
            }
            Group::Configured(near) => {
                match configured(caller, &fallback.host, *near, (space, repo), cwd).await {
                    Ok(group) => group,
                    Err(error) if !fallback.host.host.retry_elsewhere(&error) => return Err(error),
                    Err(error) => {
                        failure = Some(error);
                        continue;
                    }
                }
            }
        };
        let key = (
            fallback.host.host.name(),
            group.as_ref().and_then(|origin| origin.group.clone()),
        );
        if tried.contains(&key) {
            continue;
        }
        tried.push(key);
        match start(&fallback.host, group.as_ref()).await {
            Ok(Some(started)) => return Ok(Some(started)),
            Ok(None) => {}
            Err(error) if !fallback.host.host.retry_elsewhere(&error) => return Err(error),
            Err(error) => failure = Some(error),
        }
    }
    failure.map_or(Ok(None), Err)
}
