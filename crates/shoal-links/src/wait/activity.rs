//! Recording activity on watch cursors, and acknowledging the updates
//! delivered from them.
use std::collections::HashMap;

use anyhow::{Result, ensure};
use shoal_daemon_base::signals::Wake;
use shoal_forge::updates::Snapshot;
use shoal_forge_types::{
    items::{
        link::{LinkKind, Selection},
        reference::ItemRef,
    },
    updates::Update,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{space_names::SpaceSelector, time::UnixTime};
use shoal_store::tree::OwnAgents;
use shoal_store::{Read, Write};

use super::{
    branch_report::{BranchReport, branch_report, watches_branch},
    changes::{OwnChange, acknowledge_deliveries, pending_on_cursor, record_own_change},
    cursor::{cursor_record, save_cursor_record},
    followed::{followed_items, follows},
    merge_lookups::{MergeTarget, follow_reported_merge},
    selection::NO_LINKED_ITEMS,
    sharing::Record,
    starts::{CursorRead, PollStart},
};
use crate::{
    Links,
    daemon::{Daemon, Records},
    follow_ups::FollowUps,
};

impl Links {
    /// Record `change`, which the space `id` made, on its cursor and on
    /// those of the spaces below it whose activity its agent receives and
    /// that follow the item, within the caller's transaction, so none of
    /// its deliveries reports the change back.
    pub fn record_received_change(
        &self,
        db: &Write<'_>,
        id: &SpaceId,
        change: OwnChange<'_>,
        agents: &OwnAgents,
    ) -> Result<()> {
        record_received_change(&*self.records, db, id, change, agents)
    }

    /// Record `observations` from a poll that began at `start`, which
    /// checked the branch for `report`, returning the updates for the wait
    /// that polled.
    pub async fn record_observed(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        observations: Vec<(String, Snapshot)>,
        selection: &Selection,
        report: BranchReport,
        start: PollStart,
    ) -> Result<Vec<Update>> {
        let polled = Polled {
            selection,
            report,
            start,
            taken: HashMap::new(),
            delivery: Delivery::Caller,
        };
        self.record_poll(daemon, id, observations, polled).await
    }

    /// Record `observations` from `polled`, returning the updates its
    /// watch reports, and note the items whose observations the space's
    /// cursor took.
    pub(super) async fn record_poll(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        observations: Vec<(String, Snapshot)>,
        polled: Polled<'_>,
    ) -> Result<Vec<Update>> {
        if observations.is_empty() {
            return (self.check_unobserved(daemon, id, polled.selection)).await;
        }
        let recorded_at = UnixTime::now();
        let _claim = self.claims.space_items([id]).await?;
        let merges = self.merge_target(daemon, id, &observations).await?;
        let urls = observations.iter().map(|(url, _)| url);
        let mut stale = (self.watch_starts()).stale(id, urls, polled.start, &polled.taken);
        // Checked again under the space's claim, which every recording on
        // its cursor holds, so a watch's recording meanwhile counts.
        let taken = polled.taken.keys();
        let began = |url: &String| polled.taken[url];
        stale.extend((self.observed).recorded_since(id, Record::Cursor, taken, began));
        let poll = Poll {
            selection: polled.selection.clone(),
            report: polled.report,
            start: polled.start,
            taken: polled.taken,
            delivery: polled.delivery,
            merges,
            stale,
        };
        // Noted before the write: a wait that times out drops this future,
        // but the write it started still commits.
        (self.watch_starts()).took(id, poll.reads(&observations));
        let (owned, records) = (id.to_owned(), self.records.clone());
        let agents = daemon.agents().own_agents().await?;
        let (recorded, follow_ups) = self
            .store
            .write(move |tx| {
                record_observations(&*records, tx, &owned, observations, &poll, &agents)
            })
            .await?;
        let applied = recorded.applied.iter();
        (self.observed).note(id, Record::Cursor, applied, recorded_at);
        self.follow_up(daemon, follow_ups).await;
        Ok(recorded.updates)
    }

    /// A poll of the space `id` for `selection` that observed nothing
    /// records nothing, so it claims nothing: it only refuses what recording
    /// would, in a read.
    async fn check_unobserved(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        selection: &Selection,
    ) -> Result<Vec<Update>> {
        let (id, selection, records) = (id.to_owned(), selection.clone(), self.records.clone());
        let agents = daemon.agents().own_agents().await?;
        (self.store)
            .read(move |db| {
                shoal_store::require_ready_space(db, &id)?;
                selected_items(&*records, db, &id, &selection, &agents)?;
                Ok(Vec::new())
            })
            .await
    }

    pub async fn pending_activity(&self, id: &SpaceId, urls: &[String]) -> Result<Vec<Update>> {
        Ok(pending_on_cursor(&self.store.state(), id, urls))
    }

    pub async fn acknowledge_pr_updates(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        deliveries: Vec<String>,
    ) -> Result<()> {
        // A chat without a repository has no checkout, but its own deliveries.
        let id = daemon.spaces().space(selector).await?.id.to_owned();
        // Without the item claim: an agent's hook acknowledges within its timeout.
        // One transaction removes exactly the acknowledged deliveries, so
        // whatever a poll or a split queues meanwhile stays pending. A chat's
        // watch shares its delivery with the chat's hooks.
        let (waits, records) = (self.waits().clone(), self.records.clone());
        let agents = daemon.agents().own_agents().await?;
        let follow_ups = self
            .store
            // The commit happens inside `with_unwatched`, so no wait starts
            // before the acknowledgement lands.
            .write_committing(move |tx| {
                shoal_store::require_ready_space(&tx, &id)?;
                // The agent also received the updates of the spaces below it
                // that it works on.
                let delivered = records.tree().receiving_paths(&tx, &id, &agents)?;
                // A delivering wait has ended, so a wait running in one of
                // these spaces, or in one receiving their activity above them,
                // whatever its kind, started after it and must report their
                // updates as well.
                waits.with_unwatched(&delivered, |unwatched| {
                    let follow_ups = acknowledge_deliveries(&tx, unwatched, &deliveries)?;
                    tx.commit()?;
                    Ok(follow_ups)
                })
            })
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }
}

/// A poll whose observations a watch records, as its caller describes it.
pub(super) struct Polled<'a> {
    pub selection: &'a Selection,
    /// What the poll's check of the workspace branch reports.
    pub report: BranchReport,
    pub start: PollStart,
    /// When the read of each item the poll took from another read began,
    /// by this machine's clock, by the item's URL.
    pub taken: HashMap<String, UnixTime>,
    pub delivery: Delivery,
}

/// Who receives the updates a poll records.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Delivery {
    /// The wait that polled, which returns them.
    Caller,
    /// The watches that wait for them, which the poll wakes.
    Queued,
}

/// What a poll whose observations a watch records looked at.
struct Poll {
    selection: Selection,
    /// What the poll's check of the workspace branch reports.
    report: BranchReport,
    start: PollStart,
    /// When the read of each item taken from another read began, which it
    /// was observed at instead.
    taken: HashMap<String, UnixTime>,
    delivery: Delivery,
    /// Where the merges the poll saw are followed, when they are.
    merges: Option<MergeTarget>,
    /// The observed items whose cursor took a read that began after the
    /// poll's, which it may show them before.
    stale: Vec<String>,
}

impl Poll {
    /// The reads of `observations` that the cursor may take: all but the
    /// stale ones, each by where it came from.
    fn reads<'a>(
        &'a self,
        observations: &'a [(String, Snapshot)],
    ) -> impl Iterator<Item = (&'a String, CursorRead)> {
        (observations.iter())
            .map(|(url, _)| url)
            .filter(|url| !self.stale.contains(url))
            .map(|url| (url, self.read_of(url)))
    }

    /// The read the poll's observation of the item at `url` came from.
    fn read_of(&self, url: &str) -> CursorRead {
        match self.taken.get(url) {
            Some(began) => CursorRead::Taken(*began),
            None => CursorRead::Own(self.start),
        }
    }
}

/// Record `observations` from `poll` on the cursor of the space `id` in one
/// transaction, and return the updates its watch reports, waking the
/// watches that wait for those it queues. Observations of items the watch
/// no longer follows are dropped.
fn record_observations(
    records: &dyn Records,
    tx: &Write<'_>,
    id: &SpaceId,
    observations: Vec<(String, Snapshot)>,
    poll: &Poll,
    agents: &OwnAgents,
) -> Result<(Recorded, FollowUps)> {
    shoal_store::require_ready_space(tx, id)?;
    let followed = recorded_urls(records, tx, id, poll, agents)?;
    let mut updates = Vec::new();
    let mut applied = Vec::new();
    for (url, snapshot) in observations {
        let unfollowed = (followed.as_ref()).is_some_and(|followed| !followed.contains(&url));
        if unfollowed || poll.stale.contains(&url) {
            continue;
        }
        let observed_at = (poll.taken.get(&url).copied()).unwrap_or(poll.start.at);
        let mut record = cursor_record(&tx.state(), id, &url).unwrap_or_default();
        // Recorded as the spaces' own once changed.
        if super::start::shoal_changing(&tx.state(), &url) {
            record.own_change_running(observed_at);
        }
        // Updates still pending are observed again, not anew.
        let replayed = !record.pending.is_empty();
        record.observe(snapshot, &url, observed_at);
        // A cursor with updates pending keeps its snapshot, not this one.
        if !replayed {
            applied.push(url.clone());
        }
        if let Some(target) = poll.merges.as_ref().filter(|_| !replayed) {
            follow_reported_merge(tx, id, &url, &mut record, target, UnixTime::now())?;
        }
        updates.extend(record.pending.iter().cloned());
        save_cursor_record(tx, id, &url, &record)?;
    }
    let queued = poll.delivery == Delivery::Queued && !updates.is_empty();
    let follow_ups = FollowUps::wake_if(queued, Wake::ItemUpdates);
    Ok((Recorded { updates, applied }, follow_ups))
}

/// What recording a poll's observations on a cursor did.
struct Recorded {
    /// The updates the cursor's watch reports.
    updates: Vec<Update>,
    /// The URLs of the observations the cursor took, which leaves out
    /// those it dropped and those it held back behind pending updates.
    applied: Vec<String>,
}

/// The URLs whose observations a watch of `poll`'s selection records on the
/// cursor of the space `id`: the items it follows, and the workspace branch
/// when it watches that. `None` for a watch of an explicit item, which
/// records every observation.
fn recorded_urls(
    records: &dyn Records,
    db: &Write<'_>,
    id: &SpaceId,
    poll: &Poll,
    agents: &OwnAgents,
) -> Result<Option<Vec<String>>> {
    let selection = &poll.selection;
    let Some(items) = selected_items(records, &db.read(), id, selection, agents)? else {
        return Ok(None);
    };
    // A PR linked or unlinked since the poll changes what the branch
    // reports, and a completion recorded since ends its check; a chat works
    // on none.
    let branch = if watches_branch(selection) && branch_report(&items) == poll.report {
        checked_branch(db, records, id)?
    } else {
        None
    };
    Ok(Some(
        items
            .into_iter()
            .map(|url| url.to_string())
            .chain(branch)
            .collect(),
    ))
}

/// The items of the space `id` that a watch of `selection` follows, or
/// `None` for a watch of an explicit item. Refuses a selection of a kind
/// that neither the space nor a space below it whose activity it receives
/// links.
fn selected_items(
    records: &dyn Records,
    read: &Read,
    id: &SpaceId,
    selection: &Selection,
    agents: &OwnAgents,
) -> Result<Option<Vec<ItemRef>>> {
    if selection.input.is_some() {
        return Ok(None);
    }
    let items = followed_items(read.state(), id, selection.kind)?;
    if items.is_empty() {
        ensure!(
            links_kind(records, read, id, selection.kind, agents)?,
            "{NO_LINKED_ITEMS}"
        );
    }
    Ok(Some(items))
}

/// The branch of the workspace `id` while its conflicts are checked: none
/// for a chat, a workspace at a commit and one whose assignment is done.
fn checked_branch(db: &Write<'_>, records: &dyn Records, id: &SpaceId) -> Result<Option<String>> {
    if records.spaces().space_done(&db.state(), id) {
        return Ok(None);
    }
    let workspace = shoal_store::spaces::find_workspace(db, id)?;
    Ok(workspace.and_then(|workspace| Some(workspace.branch()?.as_str().to_owned())))
}

/// Record `change`, which the space `id` made, on its cursor and on those of
/// the spaces below it whose activity its agent receives and that follow the
/// item, so none of its deliveries reports the change back. A space below
/// with an agent of its own still hears about it. The caller holds the item
/// claims of these spaces from before the change.
pub(crate) fn record_received_change(
    records: &dyn Records,
    db: &Write<'_>,
    id: &SpaceId,
    change: OwnChange<'_>,
    agents: &OwnAgents,
) -> Result<()> {
    for child in records.tree().delegated(db, id, agents)? {
        if follows(&db.state(), &child.id, change.url)? {
            record_own_change(db, &child.id, change.clone())?;
        }
    }
    record_own_change(db, id, change)
}

/// Whether the workspace, or a child workspace whose activity its agent
/// receives, links an item of `kind`; every workspace has items of no kind.
pub(crate) fn links_kind(
    records: &dyn Records,
    read: &Read,
    id: &SpaceId,
    kind: Option<LinkKind>,
    agents: &OwnAgents,
) -> Result<bool> {
    if kind.is_none() || !followed_items(read.state(), id, kind)?.is_empty() {
        return Ok(true);
    }
    for child in records.tree().delegated(read, id, agents)? {
        if !followed_items(read.state(), &child.id, kind)?.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests;
