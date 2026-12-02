//! The items linked to a space, as lists and its status show them.
use std::collections::HashSet;

use rusqlite::Connection;
use shoal_forge_types::items::link::ItemKind;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::among::Among;

use shoal_forge_types::items::reference::ItemRef;
use shoal_protocol::model::{IssueAssignee, LinkedItem, Relation, SpaceLinks};

use crate::issue::details::{self, Linked};

/// The space's links, as lists show them. An unreadable PR registration
/// lists no PRs.
pub fn space_links(db: &Connection, space_id: &SpaceId) -> rusqlite::Result<SpaceLinks> {
    let issues = (assigned_issues(db, space_id)?.into_iter())
        .map(|issue| LinkedItem {
            url: issue.url,
            title: issue.title,
        })
        .collect();
    let mut titles = crate::pr::titles::of_space(db, space_id)?;
    let prs = (crate::pr::watched_prs(db, space_id)?.into_iter())
        .map(|url| LinkedItem {
            title: titles.remove(url.url()),
            url,
        })
        .collect();
    Ok(SpaceLinks {
        issues,
        prs,
        opened: recorded_items(db, space_id, Relation::Opened)?,
        related: recorded_items(db, space_id, Relation::Related)?,
        assignees: assignees_of(db, space_id)?,
    })
}

/// The forge assignees the space `id`'s assigned issues stand for, in the
/// order the issues were assigned: the user's login it stands for, and the
/// agent account for each issue an agent assigned it.
pub fn assignees_of(db: &Connection, id: &SpaceId) -> rusqlite::Result<Vec<IssueAssignee>> {
    let linked = details::of_space(db, id)?;
    let urls: Vec<_> = linked.iter().map(|linked| &linked.key).collect();
    let added = crate::issue::assignees::shoal_assignments(db, &urls)?;
    Ok(crate::issue::decide::assignees(linked, &added))
}

/// An issue assigned to a space, as its row records it.
pub struct AssignedIssue {
    pub url: ItemRef,
    pub title: Option<String>,
    pub error: Option<String>,
}

/// The space's assigned issues in the order they were assigned.
pub fn assigned_issues(
    db: &Connection,
    space_id: &SpaceId,
) -> rusqlite::Result<Vec<AssignedIssue>> {
    Ok((details::of_space(db, space_id)?.into_iter())
        .map(|Linked { key, details }| AssignedIssue {
            url: key,
            title: details.title,
            error: details.error,
        })
        .collect())
}

/// The workspace's items with a recorded relation, oldest first.
pub fn recorded_items(
    db: &Connection,
    workspace_id: &SpaceId,
    relation: Relation,
) -> rusqlite::Result<Vec<LinkedItem>> {
    let items = crate::records::items::of_space(db, workspace_id)?.into_iter();
    Ok((items.filter(|item| item.relation == relation))
        .map(|item| LinkedItem {
            url: item.url,
            title: item.title,
        })
        .collect())
}

/// Take `title`, which the forge reports for the item at `url`, as each
/// title the space records for it, so its links show the item's current
/// title.
pub fn refresh_titles(db: &Write<'_>, id: &SpaceId, url: &str, title: &str) -> anyhow::Result<()> {
    details::amend(db, id, url, |details| {
        details.title = Some(title.to_owned())
    })?;
    crate::records::retitle(db, id, url, title)?;
    crate::pr::titles::refresh(db, id, url, title)
}

/// The issues that a space not done, a workspace or a chat, links as
/// assigned.
pub fn issues_in_work(db: &Connection) -> anyhow::Result<HashSet<ItemRef>> {
    Ok(db
        .prepare(
            "SELECT DISTINCT i.url FROM space_issue i JOIN spaces s ON s.id=i.space_id
             WHERE NOT EXISTS (SELECT 1 FROM space_completion c WHERE c.space_id=s.id)",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The URLs of the space's assigned issues in the order they were assigned.
pub fn assigned_urls(db: &Connection, id: &SpaceId) -> rusqlite::Result<Vec<ItemRef>> {
    let issues = assigned_issues(db, id)?.into_iter();
    Ok(issues.map(|issue| issue.url).collect())
}

/// The spaces `among` covers that are assigned an issue.
pub fn with_assigned_issues(db: &Connection, among: &Among) -> rusqlite::Result<HashSet<SpaceId>> {
    let sql = format!(
        "SELECT space_id FROM space_issue WHERE {}",
        Among::condition("space_id")
    );
    db.prepare_cached(&sql)?
        .query_map([among], |row| row.get(0))?
        .collect()
}

/// The workspace's assigned issues and PRs, of `kind` or every kind.
pub fn assigned_items(
    db: &Connection,
    id: &SpaceId,
    kind: Option<ItemKind>,
) -> anyhow::Result<Vec<ItemRef>> {
    let mut items = Vec::new();
    if kind != Some(ItemKind::Issue) {
        // An unreadable registration fails the read rather than passing
        // for watching nothing, which would let completion and cleanup go on.
        let registration = crate::pr::registration(db, id)?;
        items.extend_from_slice(crate::pr::watched_urls(registration.as_ref()));
    }
    if kind != Some(ItemKind::Pr) {
        items.extend(assigned_urls(db, id)?);
    }
    Ok(items)
}
