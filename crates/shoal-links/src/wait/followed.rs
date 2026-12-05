//! The items a space's watches, background polls and views follow.
use std::collections::HashSet;

use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use shoal_forge::updates::Snapshot;
use shoal_forge_types::{
    items::{
        link::{ItemKind, LinkKind},
        reference::ItemRef,
    },
    updates::SnapshotState,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Relation;
use shoal_refs::CommitId;

use super::{cursor::cursor_record, records::ObservedItem};
use shoal_store::records::Json;

/// The workspace's items of a kind, or of every kind, that one use of its
/// links covers.
pub type LinkedItems =
    fn(&rusqlite::Connection, &SpaceId, Option<LinkKind>) -> Result<Vec<ItemRef>>;

/// The items a watch of `kind`, or of every kind, and the background poll
/// follow: the assigned issue and PRs, and every linked run, finished or
/// not, since a rerun starts a new attempt of the same run. Lookups of an
/// item whose activity ended stop apart from this, as
/// [`Snapshot::activity_ended`] decides.
pub fn followed_items(
    db: &rusqlite::Connection,
    id: &SpaceId,
    kind: Option<LinkKind>,
) -> Result<Vec<ItemRef>> {
    let mut items = match kind {
        None => crate::linked::assigned_items(db, id, None)?,
        Some(kind) => match kind.item() {
            Some(kind) => crate::linked::assigned_items(db, id, Some(kind))?,
            None => Vec::new(),
        },
    };
    if matches!(kind, None | Some(LinkKind::Ci)) {
        items.extend(linked_runs(db, id)?);
    }
    Ok(items)
}

/// The items `shoal view` shows for `kind`, or every kind: every linked
/// item, the assigned issue and PRs first.
pub fn shown_items(
    db: &rusqlite::Connection,
    id: &SpaceId,
    kind: Option<LinkKind>,
) -> Result<Vec<ItemRef>> {
    let links = crate::linked::space_links(db, id)?;
    Ok((links.items().into_iter())
        .filter(|item| kind.is_none_or(|kind| item.kind() == kind))
        .map(|item| item.url)
        .collect())
}

/// Every run the workspace links, oldest first.
fn linked_runs(db: &rusqlite::Connection, id: &SpaceId) -> Result<Vec<ItemRef>> {
    let items = crate::records::items::of_space(db, id)?.into_iter();
    Ok((items.filter(|item| item.kind == LinkKind::Ci))
        .map(|item| item.url)
        .collect())
}

/// Whether the workspace watches a PR that no poll has seen merged or
/// closed, so its activity is still to come.
pub fn watches_open_pr(db: &rusqlite::Connection, id: &SpaceId) -> Result<bool> {
    Ok(!open_prs(db, id)?.is_empty())
}

/// Whether the space links a CI run that no poll has seen finish, so its
/// result is still to come.
pub fn watches_unfinished_run(db: &rusqlite::Connection, id: &SpaceId) -> Result<bool> {
    for url in linked_runs(db, id)? {
        if observed_item(db, id, url.url())?.is_none_or(|snapshot| !snapshot.run_finished()) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether the space `id` awaits the activity of what it follows: it
/// watches an open PR or a CI run that has not finished, or looks up the
/// runs its own merge started.
pub fn awaits_activity(db: &rusqlite::Connection, id: &SpaceId) -> Result<bool> {
    Ok(watches_open_pr(db, id)?
        || watches_unfinished_run(db, id)?
        || super::merge_lookups::awaits_merge_runs(db, id)?)
}

/// The spaces that await the activity of what they follow, as
/// [`awaits_activity`] reads each.
pub fn awaiting_activity(db: &rusqlite::Connection) -> Result<HashSet<SpaceId>> {
    let mut awaiting = HashSet::new();
    for space in shoal_store::spaces::all_facts(db)? {
        if awaits_activity(db, &space.id)? {
            awaiting.insert(space.id);
        }
    }
    Ok(awaiting)
}

/// The PRs the workspace watches that no poll has seen merged or closed.
fn open_prs(db: &rusqlite::Connection, id: &SpaceId) -> Result<Vec<ItemRef>> {
    let mut open = Vec::new();
    for url in crate::linked::assigned_items(db, id, Some(ItemKind::Pr))? {
        if observed_item(db, id, url.url())?.is_none_or(|snapshot| !snapshot.concluded()) {
            open.push(url);
        }
    }
    Ok(open)
}

/// The PRs the space `id` links as opened, and does not watch, that no
/// background poll has seen merged or closed. The poll reads them only to
/// follow their merges and to cancel CI on their conflicts.
pub fn opened_open_prs(db: &rusqlite::Connection, id: &SpaceId) -> Result<Vec<ItemRef>> {
    let watched = crate::linked::assigned_items(db, id, Some(ItemKind::Pr))?;
    let mut open = Vec::new();
    for item in crate::linked::recorded_items(db, id, Relation::Opened)? {
        let url = item.url;
        if url.kind() != LinkKind::Pr || watched.contains(&url) {
            continue;
        }
        if observed_item(db, id, url.url())?.is_none_or(|snapshot| !snapshot.concluded()) {
            open.push(url);
        }
    }
    Ok(open)
}

/// The item as the workspace's last poll saw it, if one has.
pub(crate) fn observed_item(
    db: &rusqlite::Connection,
    id: &SpaceId,
    url: &str,
) -> Result<Option<Snapshot>> {
    let stored: Option<(Option<SnapshotState>, Json<ObservedItem>)> = db
        .query_row(
            "SELECT state,record FROM space_item_activity WHERE space_id=?1 AND url=?2",
            params![id, url],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(stored.map(|(state, record)| record.into_inner().with_state(state)))
}

/// What the last polls saw of each item, by the space that follows it.
pub fn observed_items(db: &rusqlite::Connection) -> Result<Vec<(SpaceId, String, Snapshot)>> {
    let rows = db
        .prepare("SELECT space_id,url,state,record FROM space_item_activity")?
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<Vec<(SpaceId, String, Option<SnapshotState>, Json<ObservedItem>)>>>()?;
    let observed = rows
        .into_iter()
        .map(|(space, url, state, record)| (space, url, record.into_inner().with_state(state)));
    Ok(observed.collect())
}

/// Whether a space's background poll reported the PR `pull` conflicting
/// with its base at the head `head`. A poll that saw the PR merge or close
/// reads it no more, so its last report no longer counts. The PR matches by
/// identity: `pull` may take another forge's route than the poll's link,
/// as one built from a GitHub Enterprise run's link takes `/pulls/`.
pub fn conflict_reported(
    db: &rusqlite::Connection,
    pull: &ItemRef,
    head: &CommitId,
) -> Result<bool> {
    let repository = pull.repository();
    let under = format!("%://{}/{}/%", repository.host, repository.path);
    let records = db
        .prepare("SELECT url,state,record FROM space_item_activity WHERE url LIKE ?1")?
        .query_map([under], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<Vec<(String, Option<SnapshotState>, Json<ObservedItem>)>>>()?;
    let identity = pull.identity();
    let observed = (records.into_iter())
        .filter(|(url, ..)| {
            url.parse::<ItemRef>()
                .is_ok_and(|item| item.identity() == identity)
        })
        .map(|(_, state, record)| record.into_inner().with_state(state));
    Ok((observed.filter(|snapshot| !snapshot.concluded()))
        .any(|snapshot| snapshot.conflict_reported_at(head)))
}

/// The item's state as the space `id` last saw it: the background poll's
/// observation, which is current, else its watch cursor's, which waits for
/// its deliveries to be read; `None` before either read it.
pub fn seen_state(
    db: &rusqlite::Connection,
    id: &SpaceId,
    url: &str,
) -> Result<Option<SnapshotState>> {
    Ok(db.query_row(
        "SELECT COALESCE(
            (SELECT state FROM space_item_activity WHERE space_id=?1 AND url=?2),
            (SELECT state FROM pr_activity WHERE space_id=?1 AND url=?2))",
        params![id, url],
        |row| row.get(0),
    )?)
}

/// The item's labels as the space `id` last saw them: the background
/// poll's observation, else its watch cursor's; none before either read
/// its details.
pub fn seen_labels(db: &rusqlite::Connection, id: &SpaceId, url: &str) -> Result<Vec<String>> {
    let seen = match observed_item(db, id, url)? {
        Some(observed) => Some(observed),
        None => recorded_activity(db, id, url)?,
    };
    Ok(seen
        .map(|snapshot| snapshot.labels().to_vec())
        .unwrap_or_default())
}

/// The item's activity as the space's watch cursor last recorded it.
pub fn recorded_activity(
    db: &rusqlite::Connection,
    id: &SpaceId,
    url: &str,
) -> Result<Option<Snapshot>> {
    Ok(cursor_record(db, id, url)?.map(|record| record.snapshot))
}

/// Who polls an item, which decides whose records of its activity must show
/// it ended before the polls stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Follower {
    /// The space's watch, which reads its cursor alone: an explicit watch
    /// follows an item no baseline records.
    Watch,
    /// The background poll, which records the end on the baseline, where
    /// it is logged and told to the coordinator, and on the cursor, which
    /// takes it only once its pending delivery is acknowledged.
    Background,
}

impl Follower {
    /// Whether the poll still looks up an item whose activity the cursor
    /// recorded as `watched` and the baseline as `baseline`, as
    /// [`Snapshot::activity_ended`] decides once the assignment is `done`
    /// or not.
    pub fn looks_up(
        self,
        watched: Option<&Snapshot>,
        baseline: Option<&Snapshot>,
        done: bool,
    ) -> bool {
        let ended = |read: Option<&Snapshot>| read.is_some_and(|read| read.activity_ended(done));
        match self {
            Self::Watch => !ended(watched),
            Self::Background => !(ended(watched) && ended(baseline)),
        }
    }
}

/// Whether the space `id` follows the item at `url`.
pub fn follows(db: &rusqlite::Connection, id: &SpaceId, url: &str) -> Result<bool> {
    Ok(followed_items(db, id, None)?
        .iter()
        .any(|followed| followed.url() == url))
}

#[cfg(test)]
mod tests;
