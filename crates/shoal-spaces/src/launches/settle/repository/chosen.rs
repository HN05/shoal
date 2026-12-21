use anyhow::{Result, bail};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::launches::{Launch, settling::OpenChoice};

use super::super::step::{Asks, Step};
use super::options::RepositoryOptions;
use shoal_core::launches;

pub(in crate::launches::settle) fn names_repository(launch: &Launch) -> Result<bool> {
    use shoal_protocol::launches::StartTarget::Repository;
    let positional = launches::decided_target(launch)?;
    Ok(launch.repository.is_some() || matches!(positional, Some(Repository(_))))
}

#[derive(Debug)]
pub(in crate::launches::settle) enum Found {
    Repository(Option<RepositoryId>),
    Elsewhere(String),
    Unregistered {
        source: String,
        refusal: anyhow::Error,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::launches::settle) enum Chosen {
    Here(RepositoryId),
    Elsewhere(String),
}

pub(in crate::launches::settle) fn registration(
    found: Found,
    asks: Asks,
) -> Result<Step<Option<Chosen>>> {
    match found {
        Found::Repository(found) => Ok(Step::Settled(found.map(Chosen::Here))),
        Found::Elsewhere(url) => Ok(Step::Settled(Some(Chosen::Elsewhere(url)))),
        Found::Unregistered { source, refusal } if asks.registers => {
            let refusal = format!("{refusal:#}");
            Ok(Step::Open(OpenChoice::Registration { source, refusal }))
        }
        Found::Unregistered { refusal, .. } => Err(refusal),
    }
}

/// The caller's answer names the repository in the launch. A start that `stays`
/// on the caller's machine may be made in a checkout instead.
pub(super) fn repository(
    found: Option<Chosen>,
    (needs, picks, stays): (bool, bool, bool),
    options: RepositoryOptions,
) -> Result<Step<Option<Chosen>>> {
    if found.is_some() || !needs {
        return Ok(Step::Settled(found));
    }
    if picks {
        return Ok(Step::Open(OpenChoice::Repository {
            options: options.here,
            elsewhere: options.elsewhere,
        }));
    }
    match stays {
        true => bail!(
            "no current registered repository; pass --repo <repository> or a forge URL, or run it in a registered checkout"
        ),
        false => bail!("name the repository with --repo <repository>"),
    }
}

/// The machine that settles the rest never looks up a repository of its own; it
/// takes the one the start found or the one its origin carries.
pub(in crate::launches::settle) fn needed_repository(
    found: Option<RepositoryId>,
    needs: bool,
    carries_origin: bool,
) -> Result<Option<RepositoryId>> {
    anyhow::ensure!(
        found.is_some() || !needs || carries_origin,
        "name the repository with --repo <repository>"
    );
    Ok(found)
}

#[cfg(test)]
mod tests;
