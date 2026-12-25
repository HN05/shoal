//! The machine the start goes to registers one it lacks as it launches the
//! start. See `docs/design/hub.md` (Starting on another machine).
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, bail};
use shoal_ids::member_ids::MemberId;
use shoal_ids::repository_ids::RepositoryNumber;
use shoal_protocol::hub::{Machine, directory::ListedRepository};
use shoal_protocol::launches::{Launch, StartTarget};
use shoal_protocol::repository::{OriginKey, is_remote_url};
use shoal_selectors::Kind;

use crate::repository::NotRegistered;
use crate::scope::Caller;

#[derive(Debug, Clone)]
pub(super) struct Listed {
    pub machine: String,
    pub machine_id: MemberId,
    pub origin: Option<shoal_protocol::repository::OriginKey>,
    pub url: Option<String>,
    pub name: String,
    pub number: RepositoryNumber,
    pub shared: bool,
}

impl Listed {
    /// The repository `listed` on `machine`, whose origin the listing
    /// already gives as its key.
    fn of(machine: Machine, listed: &ListedRepository) -> Self {
        let repository = &listed.repository.repository;
        Self {
            machine: machine.name,
            machine_id: machine.id,
            origin: repository.origin.clone(),
            url: repository.url.clone(),
            name: repository.name.clone(),
            number: listed.repository.number,
            shared: listed.repository.shared,
        }
    }
}

impl Spaces {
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
                Some(Listed::of(
                    directory.machine(&listed.machine)?.into(),
                    listed,
                ))
            })
            .collect()
    }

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

pub(super) fn named_repository(launch: &Launch) -> Option<&str> {
    let positional = match &launch.target {
        Some(StartTarget::Repository(named)) => Some(named.as_str()),
        _ => None,
    };
    launch.repository.as_deref().or(positional)
}

/// A name that several origins carry names none of them, so the start names one
/// by its origin.
pub(super) fn named_elsewhere<'a>(named: &str, listed: &'a [Listed]) -> Result<Option<&'a Listed>> {
    let key = OriginKey::of(named);
    // Digits too many for a number name none, rather than a name.
    let digits = Kind::Repository.digits(named);
    let number = digits.and_then(|digits| digits.parse::<RepositoryNumber>().ok());
    let names = |listed: &Listed| match digits {
        Some(_) => Some(listed.number) == number,
        None => listed.name == named || listed.origin.as_ref() == Some(&key),
    };
    let named: Vec<&Listed> = (listed.iter())
        .filter(|listed| listed.url.is_some() && names(listed))
        .collect();
    let mut urls: Vec<&str> = named
        .iter()
        .filter_map(|listed| listed.url.as_deref())
        .collect();
    urls.sort_by_key(|url| OriginKey::of(url));
    urls.dedup_by_key(|url| OriginKey::of(url));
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
