//! `shoal repo ls`'s listing: the repositories the caller sees on the hub's
//! machines, one entry per repository.
use std::time::Duration;

use anyhow::Result;
use futures_util::future::join_all;
use shoal_protocol::{
    hub::{
        directory::HubView,
        repository_listing::{RepositoryElsewhere, RepositoryListing},
    },
    model::Repository,
    repository::by_origin::by_origin,
};

use super::super::super::{Manager, scope::Caller};

/// How long the listing waits on a checkout's origin, as on a volume that
/// stopped answering, before listing the repository on its own.
const ORIGIN_READ_LIMIT: Duration = Duration::from_secs(3);

/// This machine's repositories and the other machines', each matched to
/// this machine's of its origin. While the hub cannot list them, the
/// listing says why it leaves the other machines' out.
pub(super) async fn listing(manager: &Manager, caller: &Caller) -> Result<RepositoryListing> {
    let coordination = &manager.coordination;
    let here = coordination.visible_repositories(manager, caller).await?;
    let here = keyed_here(here).await;
    let (view, left_out) = match coordination
        .visible_repositories_elsewhere(manager, caller)
        .await
    {
        Ok(view) => (view, None),
        Err(error) => (None, Some(format!("{error:#}"))),
    };
    Ok(RepositoryListing {
        machine: view.as_ref().and_then(this_machine),
        entries: by_origin(here, keyed_elsewhere(view.as_ref())),
        left_out,
    })
}

/// This machine's repositories, each with the key of its origin, all read
/// at once. One whose origin cannot be read within [`ORIGIN_READ_LIMIT`]
/// matches no other machine's.
async fn keyed_here(here: Vec<Repository>) -> Vec<(Repository, Option<String>)> {
    let keys = join_all(here.iter().map(|repository| origin_key(&repository.source))).await;
    here.into_iter().zip(keys).collect()
}

/// The key of the origin of `source`, a checkout or a URL; none where it
/// has none or it cannot be read in time.
async fn origin_key(source: &str) -> Option<String> {
    let read = shoal_core::repository::identity(source);
    match tokio::time::timeout(ORIGIN_READ_LIMIT, read).await {
        Ok(Ok(key)) => key,
        _ => None,
    }
}

/// The other machines' repositories in `view`, each with the key of its
/// origin, which their machines report already keyed.
fn keyed_elsewhere(view: Option<&HubView>) -> Vec<(RepositoryElsewhere, Option<String>)> {
    (view.iter())
        .flat_map(|view| view.repositories_elsewhere())
        .map(|other| {
            let key = other.registered.repository.origin.clone();
            (other, key)
        })
        .collect()
}

/// This machine's name at the hub.
fn this_machine(view: &HubView) -> Option<String> {
    let machine = view.directory.machine(&view.machine)?;
    Some(machine.name.clone())
}
