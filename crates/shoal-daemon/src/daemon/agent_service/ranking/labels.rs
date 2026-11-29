//! The labels ranking reads of a space's issues and PRs, as the background
//! poll, or else a watch, last read them.
use anyhow::Result;
use rusqlite::Connection;

use crate::forge::items::reference::ItemRef;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_links::pr::watched_prs;

/// Work of a repository with the labels that rank it.
pub(super) struct Labelled<Id> {
    pub id: Id,
    pub repository: RepositoryId,
    pub labels: Vec<String>,
}

/// The labels of the issues assigned to the space `id`.
pub(super) fn of_issues(db: &Connection, id: &SpaceId) -> Result<Vec<String>> {
    let issues = shoal_links::linked::assigned_issues(db, id)?.into_iter();
    of_items(db, id, issues.map(|issue| issue.url))
}

/// The labels of the issues and PRs assigned to the space `id`.
pub(super) fn of_issues_and_prs(db: &Connection, id: &SpaceId) -> Result<Vec<String>> {
    let mut labels = of_issues(db, id)?;
    labels.extend(of_items(db, id, watched_prs(db, id)?)?);
    Ok(labels)
}

/// The labels of the space `id`'s `items`.
fn of_items(
    db: &Connection,
    id: &SpaceId,
    items: impl IntoIterator<Item = ItemRef>,
) -> Result<Vec<String>> {
    let mut labels = Vec::new();
    for url in items {
        labels.extend(of_item(db, id, &url)?);
    }
    Ok(labels)
}

/// The labels of the space `id`'s item `url`; none before they are read.
fn of_item(db: &Connection, id: &SpaceId, url: &ItemRef) -> Result<Vec<String>> {
    shoal_links::wait::followed::seen_labels(db, id, url.url())
}
