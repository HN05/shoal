//! The items linked to a space, as lists and its status show them.
use std::collections::HashSet;

use rusqlite::{Connection, Row};
use shoal_forge_types::items::link::ItemKind;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use shoal_forge_types::items::reference::ItemRef;
use shoal_protocol::model::{Assigner, IssueAssignee, LinkedItem, Relation, SpaceLinks};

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
    db.prepare_cached(
        "SELECT url,?2,EXISTS(SELECT 1 FROM issue_assignments a
             WHERE a.url=s.url AND a.login=s.assignee), rowid
         FROM space_issue s WHERE space_id=?1 AND assignee IS NOT NULL
         UNION ALL SELECT url,linked_by,0,rowid FROM space_issue
         WHERE space_id=?1 AND linked_by=?3 ORDER BY 4",
    )?
    .query_map(
        rusqlite::params![id, Assigner::User, Assigner::Agent],
        |row| {
            Ok(IssueAssignee {
                url: row.get(0)?,
                account: row.get(1)?,
                added: row.get(2)?,
            })
        },
    )?
    .collect()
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
    db.prepare_cached("SELECT url,title,error FROM space_issue WHERE space_id=?1 ORDER BY rowid")?
        .query_map([space_id], |row| {
            Ok(AssignedIssue {
                url: row.get(0)?,
                title: row.get(1)?,
                error: row.get(2)?,
            })
        })?
        .collect()
}

/// The workspace's items with a recorded relation, oldest first.
pub fn recorded_items(
    db: &Connection,
    workspace_id: &SpaceId,
    relation: Relation,
) -> rusqlite::Result<Vec<LinkedItem>> {
    db.prepare_cached(
        "SELECT kind,url,title FROM space_items WHERE space_id=?1 AND relation=?2
         ORDER BY created_at,rowid",
    )?
    .query_map(rusqlite::params![workspace_id, relation], |row| {
        Ok(LinkedItem {
            url: linked_url(row)?,
            title: row.get(2)?,
        })
    })?
    .collect()
}

/// The URL of a linked item's row, read as the kind the row records.
fn linked_url(row: &Row<'_>) -> rusqlite::Result<ItemRef> {
    let url: String = row.get(1)?;
    ItemRef::parse_kind(row.get(0)?, &url).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, error.into())
    })
}

/// Take `title`, which the forge reports for the item at `url`, as each
/// title the space records for it, so its links show the item's current
/// title.
pub fn refresh_titles(db: &Write<'_>, id: &SpaceId, url: &str, title: &str) -> anyhow::Result<()> {
    for table in ["space_issue", "space_items"] {
        db.execute(
            &format!(
                "UPDATE {table} SET title=?3 WHERE space_id=?1 AND url=?2 AND title IS NOT ?3"
            ),
            rusqlite::params![id, url, title],
        )?;
    }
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
