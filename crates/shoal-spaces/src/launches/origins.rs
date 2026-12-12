//! The repositories a start may go in that only other machines of the hub
//! register, which the start names by the URL of their origin. The machine
//! the start goes to registers one it lacks as it launches the start. See
//! `docs/design/hub.md` (Starting on another machine).
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, bail};
use shoal_ids::member_ids::MemberId;
use shoal_ids::repository_ids::RepositoryNumber;
use shoal_protocol::launches::{Launch, StartTarget};
use shoal_protocol::repository::{is_remote_url, url_key};
use shoal_selectors::Kind;

use crate::repository::NotRegistered;
use crate::scope::Caller;

/// A repository another machine registers, as the hub lists it.
#[derive(Debug, Clone)]
pub(super) struct Listed {
    pub machine: String,
    pub machine_id: MemberId,
    /// The key machines match its origin by.
    pub origin: Option<String>,
    /// The URL its origin is fetched from.
    pub url: Option<String>,
    pub name: String,
    /// The number the hub gave it.
    pub number: RepositoryNumber,
    pub shared: bool,
}

impl Spaces {
    /// The repositories the other machines register that `caller` sees, as
    /// `shoal repo ls` lists them; none while the hub cannot be asked.
    pub(super) async fn listed_elsewhere(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
    ) -> Vec<Listed> {
        let coordination = daemon.coordination();
        let visible =
            coordination.visible_repositories_elsewhere(daemon.coordination_daemon(), caller);
        let Ok(Some(view)) = visible.await else {
            return Vec::new();
        };
        let directory = &view.directory;
        (directory.repositories.iter())
            .filter(|listed| listed.machine != view.machine)
            .filter_map(|listed| {
                let machine = directory.machine(&listed.machine)?;
                let repository = &listed.repository.repository;
                Some(Listed {
                    machine: machine.name.clone(),
                    machine_id: machine.id.clone(),
                    origin: repository.origin.as_deref().map(url_key),
                    url: repository.url.clone(),
                    name: repository.name.clone(),
                    number: listed.repository.number,
                    shared: listed.repository.shared,
                })
            })
            .collect()
    }

    /// The URL of the origin of the repository the launch names, where
    /// this machine has not registered it: the one of the other machine's
    /// repository it names by name or origin, else the URL it names.
    pub(super) async fn origin_elsewhere(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Option<String>> {
        let Some(named) = named_repository(launch) else {
            return Ok(None);
        };
        let repositories = daemon.repositories().all().await?;
        let directory = launch.directory.as_deref();
        // A name several registrations here carry stays refused.
        let registered = match crate::repository::named_in(named.to_owned(), directory) {
            Ok(selector) => {
                match crate::repository::select(&repositories, selector, &shoal_git::origins())
                    .await
                {
                    Ok(_) => true,
                    Err(error) if NotRegistered::refused(&error) => false,
                    Err(error) => return Err(error),
                }
            }
            Err(_) => false,
        };
        if registered {
            return Ok(None);
        }
        let listed = self.listed_elsewhere(daemon, caller).await;
        if let Some(listed) = named_elsewhere(named, &listed)? {
            return Ok(listed.url.clone());
        }
        let url = is_remote_url(named) || named.contains("://");
        Ok(url.then(|| named.to_owned()))
    }
}

/// With `--repo` or as its positional argument.
pub(super) fn named_repository(launch: &Launch) -> Option<&str> {
    let positional = match &launch.target {
        Some(StartTarget::Repository(named)) => Some(named.as_str()),
        _ => None,
    };
    launch.repository.as_deref().or(positional)
}

/// The one among `listed`, other machines' repositories, that `named`
/// names by its number, its name or its origin's URL. A name that several
/// origins carry names none of them, so the start names one by its origin.
pub(super) fn named_elsewhere<'a>(named: &str, listed: &'a [Listed]) -> Result<Option<&'a Listed>> {
    let key = url_key(named);
    // Digits too many for a number name none, rather than a name.
    let digits = Kind::Repository.digits(named);
    let number = digits.and_then(|digits| digits.parse::<RepositoryNumber>().ok());
    let names = |listed: &Listed| match digits {
        Some(_) => Some(listed.number) == number,
        None => listed.name == named || listed.origin.as_deref() == Some(key.as_str()),
    };
    let named: Vec<&Listed> = (listed.iter())
        .filter(|listed| listed.url.is_some() && names(listed))
        .collect();
    let mut urls: Vec<&str> = named
        .iter()
        .filter_map(|listed| listed.url.as_deref())
        .collect();
    urls.sort_by_key(|url| url_key(url));
    urls.dedup_by_key(|url| url_key(url));
    if let [_, _, ..] = urls.as_slice() {
        bail!(
            "multiple repositories on other machines share that name ({}). Specify the repository's origin URL",
            urls.join(", ")
        );
    }
    Ok(named.into_iter().next())
}

#[cfg(test)]
mod tests;
