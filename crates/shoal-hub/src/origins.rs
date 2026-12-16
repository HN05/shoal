use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;

use crate::daemon::Daemon;

pub(super) async fn registered_by_origin(
    daemon: &dyn Daemon,
    origin: &str,
) -> Result<Option<RepositoryId>> {
    let repositories = daemon.registrations().repositories().await?;
    Ok(
        crate::repository::with_origin(&repositories, origin, &shoal_git::origins())
            .await
            .map(|repository| repository.id.clone()),
    )
}

pub(super) async fn repository_origin(
    daemon: &dyn Daemon,
    id: &RepositoryId,
) -> Result<Option<String>> {
    let repositories = daemon.registrations().repositories().await?;
    let Some(repository) = repositories.iter().find(|repository| &repository.id == id) else {
        return Ok(None);
    };
    Ok(shoal_git::origins()
        .identity(&repository.source)
        .await
        .unwrap_or_default())
}
