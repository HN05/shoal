//! The items a space's watches, background polls and views follow.
use std::collections::HashSet;

use anyhow::Result;
use shoal_forge::updates::Snapshot;
use shoal_forge_types::items::{
    link::{ItemKind, LinkKind},
    reference::ItemRef,
};
use shoal_forge_types::updates::{SnapshotState, UpdateKind};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Relation;
use shoal_refs::CommitId;

use super::{
    cursor::cursor_record,
    records::{CursorKind, ObservedKind, PendingKind, StoredCursor, StoredObserved, key},
};
use shoal_store::State;

/// The workspace's items of a kind, or of every kind, that one use of its
/// links covers.
pub type LinkedItems = fn(&State, &SpaceId, Option<LinkKind>) -> Result<Vec<ItemRef>>;

pub fn followed_items(state: &State, id: &SpaceId, kind: Option<LinkKind>) -> Result<Vec<ItemRef>> {
    let followed = followed_links(state, id, kind)?;
    Ok(followed.into_iter().map(|(_, url)| url).collect())
}

pub(super) fn followed_links(
    state: &State,
    id: &SpaceId,
    kind: Option<LinkKind>,
) -> Result<Vec<(Relation, ItemRef)>> {
    let assigned = match kind {
        Some(LinkKind::Ci) => Vec::new(),
        _ => crate::linked::assigned_items(state, id, kind.and_then(LinkKind::item))?,
    };
    let mut links: Vec<_> = assigned
        .into_iter()
        .map(|url| (Relation::Assigned, url))
        .collect();
    if kind.is_none_or(|kind| kind == LinkKind::Issue)
        && let Some(subject) = crate::records::items::subject(state, id)
    {
        links.push((Relation::Related, subject.parse()?));
    }
    if kind != Some(LinkKind::Issue) {
        let recorded = crate::records::items::of_space(state, id)?;
        links.extend(
            recorded
                .into_iter()
                .filter(|item| kind.is_none_or(|kind| kind == item.kind))
                .filter(|item| item.kind == LinkKind::Ci || related_pr(item.relation, item.kind))
                .map(|item| (item.relation, item.url)),
        );
    }
    Ok(links)
}

pub(crate) fn related_pr(relation: Relation, kind: LinkKind) -> bool {
    relation == Relation::Related && kind == LinkKind::Pr
}

/// The items `shoal view` shows for `kind`, or every kind: every linked
/// item, the assigned issue and PRs first.
pub fn shown_items(state: &State, id: &SpaceId, kind: Option<LinkKind>) -> Result<Vec<ItemRef>> {
    let links = crate::linked::space_links(state, id)?;
    Ok((links.items().into_iter())
        .filter(|item| kind.is_none_or(|kind| item.kind() == kind))
        .map(|item| item.url)
        .collect())
}

pub fn watches_open_pr(state: &State, id: &SpaceId) -> Result<bool> {
    let prs = followed_items(state, id, Some(LinkKind::Pr))?;
    Ok(prs
        .iter()
        .any(|pr| observed_item(state, id, pr.url()).is_none_or(|read| !read.concluded())))
}

/// Whether the space links a CI run that no poll has seen finish, so its
/// result is still to come.
pub fn watches_unfinished_run(state: &State, id: &SpaceId) -> Result<bool> {
    for url in followed_items(state, id, Some(LinkKind::Ci))? {
        if observed_item(state, id, url.url()).is_none_or(|snapshot| !snapshot.run_finished()) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether the space `id` awaits the activity of what it follows: it
/// watches an open PR or a CI run that has not finished, or looks up the
/// runs its own merge started.
pub fn awaits_activity(state: &State, id: &SpaceId) -> Result<bool> {
    Ok(watches_open_pr(state, id)?
        || watches_unfinished_run(state, id)?
        || super::merge_lookups::awaits_merge_runs(state, id))
}

/// The spaces that await the activity of what they follow, as
/// [`awaits_activity`] reads each.
pub fn awaiting_activity(state: &State) -> Result<HashSet<SpaceId>> {
    let mut awaiting = HashSet::new();
    for space in following(state) {
        if awaits_activity(state, &space)? {
            awaiting.insert(space);
        }
    }
    Ok(awaiting)
}

/// The spaces that may await the activity of what they follow: those that
/// watch a PR, link a run or look up the runs of a merge.
fn following(state: &State) -> HashSet<SpaceId> {
    let watching = crate::pr::registered(state);
    let linking = crate::records::items::spaces(state);
    let merging = super::merge_lookups::looking_spaces(state);
    watching.chain(linking).chain(merging).collect()
}

/// The PRs the space `id` links as opened, and does not watch, that no
/// background poll has seen merged or closed. The poll reads them only to
/// follow their merges and to cancel CI on their conflicts.
pub fn opened_open_prs(state: &State, id: &SpaceId) -> Result<Vec<ItemRef>> {
    let watched = crate::linked::assigned_items(state, id, Some(ItemKind::Pr))?;
    let mut open = Vec::new();
    for item in crate::linked::recorded_items(state, id, Relation::Opened)? {
        let url = item.url;
        if url.kind() != LinkKind::Pr || watched.contains(&url) {
            continue;
        }
        if observed_item(state, id, url.url()).is_none_or(|snapshot| !snapshot.concluded()) {
            open.push(url);
        }
    }
    Ok(open)
}

/// The item as the workspace's last poll saw it, if one has.
pub fn observed_item(state: &State, id: &SpaceId, url: &str) -> Option<Snapshot> {
    let observed = state.get::<ObservedKind>(&key(id, url))?;
    Some(observed.snapshot.clone().with_state(observed.state))
}

/// What the last polls saw of each item, by the space that follows it.
pub fn observed_items(state: &State) -> Vec<(SpaceId, String, Snapshot)> {
    (state.all::<ObservedKind>())
        .map(|observed| {
            let snapshot = observed.snapshot.clone().with_state(observed.state);
            (observed.space_id.clone(), observed.url.clone(), snapshot)
        })
        .collect()
}

/// A GitHub Enterprise run can name the same PR by a different route.
pub fn conflict_reported(state: &State, pull: &ItemRef, head: &CommitId) -> bool {
    let identity = pull.identity();
    let observed = (state.all::<ObservedKind>())
        .filter(|observed| {
            (observed.url.parse::<ItemRef>()).is_ok_and(|item| item.identity() == identity)
        })
        .map(|observed| observed.snapshot.clone().with_state(observed.state));
    (observed.filter(|snapshot| !snapshot.concluded()))
        .any(|snapshot| snapshot.conflict_reported_at(head))
}

pub(super) fn pending_or_held(state: &State, id: &SpaceId, url: &str, kind: UpdateKind) -> bool {
    let item = key(id, url);
    let Some(pending) = state.get::<PendingKind>(&item) else {
        return false;
    };
    if pending.updates.iter().any(|update| update.kind == kind) {
        return true;
    }
    state
        .get::<ObservedKind>(&item)
        .is_some_and(|observed| held_result(state.get::<CursorKind>(&item), observed) == Some(kind))
}

fn held_result(cursor: Option<&StoredCursor>, observed: &StoredObserved) -> Option<UpdateKind> {
    use SnapshotState::{Cancelled, Failed, Finished, Merged};
    let changed = cursor.and_then(|cursor| cursor.state) != observed.state;
    match observed.state? {
        Merged if changed => Some(UpdateKind::Merged),
        Failed | Finished | Cancelled => {
            let rerun = cursor
                .is_some_and(|cursor| cursor.record.snapshot.finish_changed(&observed.snapshot));
            (changed || rerun).then_some(UpdateKind::CiCompleted)
        }
        _ => None,
    }
}

/// The item as the space `id` last saw it: the background poll's
/// observation, which is current, else its watch cursor's, which waits for
/// its deliveries to be read; `None` before either recorded it.
pub fn seen_item(state: &State, id: &SpaceId, url: &str) -> Option<Snapshot> {
    observed_item(state, id, url).or_else(|| recorded_activity(state, id, url))
}

/// Whether an assigned PR of the space `id` merged with `head` as its
/// head, as the space last saw it.
pub fn merged_at(state: &State, id: &SpaceId, head: &CommitId) -> Result<bool> {
    let pulls = crate::linked::assigned_items(state, id, Some(ItemKind::Pr))?;
    Ok((pulls.iter())
        .filter_map(|pull| seen_item(state, id, pull.url()))
        .any(|snapshot| snapshot.merged_at(head)))
}

/// The item's labels as the space `id` last saw them, none before a read
/// of its details.
pub fn seen_labels(state: &State, id: &SpaceId, url: &str) -> Vec<String> {
    (seen_item(state, id, url))
        .map(|snapshot| snapshot.labels().to_vec())
        .unwrap_or_default()
}

/// The item's activity as the space's watch cursor last recorded it.
pub fn recorded_activity(state: &State, id: &SpaceId, url: &str) -> Option<Snapshot> {
    cursor_record(state, id, url).map(|record| record.snapshot)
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
pub fn follows(state: &State, id: &SpaceId, url: &str) -> Result<bool> {
    Ok(followed_items(state, id, None)?
        .iter()
        .any(|followed| followed.url() == url))
}

#[cfg(test)]
mod tests;
