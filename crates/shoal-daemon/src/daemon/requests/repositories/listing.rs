use anyhow::Result;

use shoal_protocol::{
    hub::{
        directory::HubView,
        repository_listing::{RepositoryElsewhere, RepositoryListing},
    },
    model::Repository,
    repository::{OriginKey, by_origin::by_origin},
};

use super::super::super::{Manager, scope::Caller};

pub(super) async fn listing(manager: &Manager, caller: &Caller) -> Result<RepositoryListing> {
    let coordination = &manager.coordination;
    let here = coordination.visible_repositories(manager, caller).await?;
    let here = keyed_here(here);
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

fn keyed_here(here: Vec<Repository>) -> Vec<(Repository, Option<OriginKey>)> {
    (here.into_iter())
        .map(|repository| {
            let key = repository.origin_key();
            (repository, key)
        })
        .collect()
}

fn keyed_elsewhere(view: Option<&HubView>) -> Vec<(RepositoryElsewhere, Option<OriginKey>)> {
    (view.iter())
        .flat_map(|view| view.repositories_elsewhere())
        .map(|other| {
            let key = other.registered.repository.origin.clone();
            (other, key)
        })
        .collect()
}

fn this_machine(view: &HubView) -> Option<String> {
    let machine = view.directory.machine(&view.machine)?;
    Some(machine.name.clone())
}
