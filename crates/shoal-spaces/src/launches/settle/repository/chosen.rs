//! The repository a start goes in, as its steps find it: whether the
//! arguments name one, whether the caller registers or picks one, and the
//! one the machine that settles the rest takes.
use anyhow::{Result, bail};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::launches::{Launch, settling::OpenChoice};

use super::super::step::{Asks, Step};
use super::options::RepositoryOptions;
use shoal_core::launches;

/// Whether `launch` names its repository, by `--repo` or positionally.
pub(in crate::launches::settle) fn names_repository(launch: &Launch) -> Result<bool> {
    use shoal_protocol::launches::StartTarget::Repository;
    let positional = launches::decided_target(launch)?;
    Ok(launch.repository.is_some() || matches!(positional, Some(Repository(_))))
}

/// The repository the launch names, links or inherits, as a step found it.
#[derive(Debug)]
pub(in crate::launches::settle) enum Found {
    Repository(Option<RepositoryId>),
    /// One only other machines of the hub register, by the URL of its
    /// origin.
    Elsewhere(String),
    /// A checkout or URL it names that no registered repository is,
    /// refused with `refusal`.
    Unregistered {
        source: String,
        refusal: anyhow::Error,
    },
}

/// The repository a start goes in, as its caller's machine settles it
/// before the machine it goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::launches::settle) enum Chosen {
    /// This machine's.
    Here(RepositoryId),
    /// One only other machines register, by the URL of its origin, which
    /// the machine the start goes to registers where it has none.
    Elsewhere(String),
}

/// A caller that registers repositories is asked whether to register an
/// unregistered one.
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

/// The repository of a start that `needs` one and found none, which the
/// caller picks among `options` where it `picks`, so its answer names it in
/// the launch. A start that `stays` on the caller's machine may be made in a
/// checkout instead.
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

/// The repository a start that `needs` one goes in on the machine that
/// settles the rest: the one it found, else the one it carries by its
/// origin, which this machine registers as it launches the start. It never
/// looks for one of its own.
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
