use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;

use crate::daemon::Daemon;

pub(super) async fn registered_by_origin(
    daemon: &dyn Daemon,
    origin: &shoal_protocol::repository::OriginKey,
) -> Result<Option<RepositoryId>> {
    let repositories = daemon.registrations().repositories().await?;
    let registered = crate::repository::with_origin(&repositories, origin);
    Ok(registered.map(|repository| repository.id.clone()))
}

pub(super) async fn repository_origin(
    daemon: &dyn Daemon,
    id: &RepositoryId,
) -> Result<Option<shoal_protocol::repository::OriginKey>> {
    let repositories = daemon.registrations().repositories().await?;
    let Some(repository) = repositories.iter().find(|repository| &repository.id == id) else {
        return Ok(None);
    };
    Ok(repository.origin_key())
}

#[cfg(test)]
mod tests;
