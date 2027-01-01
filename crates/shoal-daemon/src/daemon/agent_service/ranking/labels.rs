use anyhow::Result;
use shoal_store::State;

use crate::forge::items::reference::ItemRef;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_links::pr::watched_prs;

pub(super) struct Labelled<Id> {
    pub id: Id,
    pub repository: RepositoryId,
    pub labels: Vec<String>,
}

pub(super) fn of_issues(state: &State, id: &SpaceId) -> Result<Vec<String>> {
    let issues = shoal_links::linked::assigned_issues(state, id)?.into_iter();
    Ok(of_items(state, id, issues.map(|issue| issue.url)))
}

pub(super) fn of_issues_and_prs(state: &State, id: &SpaceId) -> Result<Vec<String>> {
    let mut labels = of_issues(state, id)?;
    labels.extend(of_items(state, id, watched_prs(state, id)));
    Ok(labels)
}

fn of_items(state: &State, id: &SpaceId, items: impl IntoIterator<Item = ItemRef>) -> Vec<String> {
    (items.into_iter())
        .flat_map(|url| shoal_links::wait::followed::seen_labels(state, id, url.url()))
        .collect()
}
