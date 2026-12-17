use std::collections::HashSet;

use anyhow::Result;
use shoal_forge_types::items::link::ItemKind;
use shoal_ids::space_ids::SpaceId;
use shoal_store::among::Among;
use shoal_store::{Read, State, Write};

use shoal_forge_types::items::reference::ItemRef;
use shoal_protocol::model::{IssueAssignee, LinkedItem, Relation, SpaceLinks};

use crate::issue::details::{self, Linked};

pub fn space_links(state: &State, space_id: &SpaceId) -> Result<SpaceLinks> {
    let issues = (assigned_issues(state, space_id)?.into_iter())
        .map(|issue| LinkedItem {
            url: issue.url,
            title: issue.title,
        })
        .collect();
    let mut titles = crate::pr::titles::of_space(state, space_id);
    let prs = (crate::pr::watched_prs(state, space_id).into_iter())
        .map(|url| LinkedItem {
            title: titles.remove(url.url()),
            url,
        })
        .collect();
    Ok(SpaceLinks {
        issues,
        prs,
        opened: recorded_items(state, space_id, Relation::Opened)?,
        subject: crate::records::items::subject(state, space_id)
            .map(str::parse)
            .transpose()?,
        related: recorded_items(state, space_id, Relation::Related)?,
        assignees: assignees_of(state, space_id)?,
    })
}

pub fn assignees_of(state: &State, id: &SpaceId) -> Result<Vec<IssueAssignee>> {
    let linked = details::of_space(state, id)?;
    let urls: Vec<_> = linked.iter().map(|linked| &linked.key).collect();
    let added = crate::issue::assignees::shoal_assignments(state, &urls);
    Ok(crate::issue::decide::assignees(linked, &added))
}

pub struct AssignedIssue {
    pub url: ItemRef,
    pub title: Option<String>,
    pub error: Option<String>,
}

pub fn assigned_issues(state: &State, space_id: &SpaceId) -> Result<Vec<AssignedIssue>> {
    Ok((details::of_space(state, space_id)?.into_iter())
        .map(|Linked { key, details }| AssignedIssue {
            url: key,
            title: details.title,
            error: details.error,
        })
        .collect())
}

pub fn recorded_items(
    state: &State,
    workspace_id: &SpaceId,
    relation: Relation,
) -> Result<Vec<LinkedItem>> {
    let items = crate::records::items::of_space(state, workspace_id)?.into_iter();
    Ok((items.filter(|item| item.relation == relation))
        .map(|item| LinkedItem {
            url: item.url,
            title: item.title,
        })
        .collect())
}

pub fn refresh_titles(tx: &Write<'_>, id: &SpaceId, url: &str, title: &str) -> Result<()> {
    details::amend(tx, id, url, |details| {
        details.title = Some(title.to_owned())
    });
    crate::records::retitle(tx, id, url, title)?;
    crate::pr::titles::refresh(tx, id, url, title);
    Ok(())
}

pub fn issues_in_work(read: &Read, done: &HashSet<SpaceId>) -> Result<HashSet<ItemRef>> {
    let mut worked = HashSet::new();
    for (space, url) in
        details::all(read.state()).chain(crate::issue::subjects::plans(read.state()))
    {
        if !worked.contains(url)
            && !done.contains(space)
            && shoal_store::spaces::exists(read.state(), space)
        {
            worked.insert(url);
        }
    }
    worked.into_iter().map(|url| url.parse()).collect()
}

pub fn assigned_urls(state: &State, id: &SpaceId) -> Result<Vec<ItemRef>> {
    let issues = assigned_issues(state, id)?.into_iter();
    Ok(issues.map(|issue| issue.url).collect())
}

pub fn with_assigned_issues(state: &State, among: &Among) -> HashSet<SpaceId> {
    (among.ids().iter())
        .filter(|id| details::links_any(state, id))
        .cloned()
        .collect()
}

pub fn assigned_items(state: &State, id: &SpaceId, kind: Option<ItemKind>) -> Result<Vec<ItemRef>> {
    let mut items = Vec::new();
    if kind != Some(ItemKind::Issue) {
        // An unreadable registration fails the read rather than passing
        // for watching nothing, which would let completion and cleanup go on.
        let registration = crate::pr::registration(state, id)?;
        items.extend_from_slice(crate::pr::watched_urls(registration.as_ref()));
    }
    if kind != Some(ItemKind::Pr) {
        items.extend(assigned_urls(state, id)?);
    }
    Ok(items)
}
