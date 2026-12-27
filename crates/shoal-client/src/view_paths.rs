//! Resolve what a view's paths leave to where the client runs.
use std::path::{Path as Directory, PathBuf};

use anyhow::Result;
use shoal_protocol::{labels, repository, space_names::SpaceSelector};
use shoal_selectors::{Current, Entities, Path, Query, Refusal, Selector};

use crate::{
    connection::{Daemon, not_found},
    spaces::{locate, resolve_current},
};

pub struct ViewPlace {
    pub space: Option<SpaceSelector>,
    pub repository: Option<repository::Selector>,
    pub directory: Option<PathBuf>,
}

impl ViewPlace {
    pub async fn paths(&self, daemon: &impl Daemon, mut paths: Vec<Path>) -> Result<Vec<Path>> {
        for path in &mut paths {
            let selector = match path.entities {
                Entities::Current(current) => {
                    current_selector(daemon, current, self.directory.as_deref()).await?
                }
                Entities::Acting => match &self.space {
                    Some(space) => Selector::Space(locate(daemon, space.clone()).await?.number()),
                    None => return Err(Refusal::Spaceless(path.to_string()).into()),
                },
                Entities::Query(Query::One(selector)) => self.selector(daemon, selector).await?,
                Entities::Query(Query::Set(ref set)) => {
                    if let Some(from) = set.from() {
                        let from = self.selector(daemon, from).await?;
                        path.entities = Entities::Query(Query::Set(set.starting(from)));
                    }
                    continue;
                }
            };
            path.check(selector.kind())?;
            path.entities = Entities::Query(Query::One(selector));
        }
        Ok(paths)
    }

    /// A bare item takes its repository from the checkout only when
    /// neither a space nor a repository supplies it.
    pub async fn selector(&self, daemon: &impl Daemon, selector: Selector) -> Result<Selector> {
        if self.space.is_none() && self.repository.is_none() {
            in_current_repository(daemon, selector, self.directory.as_deref()).await
        } else {
            Ok(selector)
        }
    }
}

/// Keep a current PR in its own repository even when the request names
/// another space or repository.
pub async fn current_selector(
    daemon: &impl Daemon,
    current: Current,
    directory: Option<&Directory>,
) -> Result<Selector> {
    let resolved = resolve_current(daemon, current, directory.map(ToOwned::to_owned)).await?;
    in_current_repository(daemon, resolved.selector, directory).await
}

async fn in_current_repository(
    daemon: &impl Daemon,
    mut selector: Selector,
    directory: Option<&Directory>,
) -> Result<Selector> {
    if let Selector::Pr(item) | Selector::Issue(item) | Selector::Ci(item) = &mut selector
        && item.repository.is_none()
    {
        let repository = resolve_current(
            daemon,
            Current::Repository,
            directory.map(ToOwned::to_owned),
        )
        .await?;
        let Selector::Repository(number) = repository.selector else {
            anyhow::bail!("r. resolved to {}", repository.selector);
        };
        item.repository = Some(number);
    }
    Ok(selector)
}

pub async fn labels_query(
    daemon: &impl Daemon,
    target: Option<&str>,
    directory: Option<&Directory>,
) -> Result<labels::Query> {
    let Some(path) = target else {
        return Ok(labels::Query::Count);
    };
    let mut steps = Vec::new();
    for step in path.split('/') {
        let name = step.split_once(':').map_or(step, |(name, _)| name);
        let Some(current) = Current::parse(name) else {
            steps.push(step.to_owned());
            continue;
        };
        let selector = current_name(daemon, current?, directory).await?;
        steps.push(format!("{selector}{}", &step[name.len()..]));
    }
    Ok(labels::Query::Target(steps.join("/")))
}

async fn current_name(
    daemon: &impl Daemon,
    current: Current,
    directory: Option<&Directory>,
) -> Result<String> {
    match current_selector(daemon, current, directory).await {
        Ok(selector) => Ok(selector.to_string()),
        // A standalone machine has no number.
        Err(error)
            if matches!(current, Current::Machine | Current::Innermost) && not_found(&error) =>
        {
            Ok("m.".to_owned())
        }
        Err(error) => Err(error),
    }
}
