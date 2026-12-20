use std::collections::HashMap;

use anyhow::{Result, ensure};
use shoal_daemon_base::signals::Wake;
use shoal_forge::updates::{ReviewSync, Snapshot};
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
    starts::{CursorRead, PollStart},
    synced::synced_activity,
};
use crate::{
    Links,
    daemon::{Daemon, Records},
    follow_ups::FollowUps,
};

impl Links {
    pub fn record_received_change(
        &self,
        db: &Write<'_>,
        id: &SpaceId,
        change: OwnChange<'_>,
        agents: &OwnAgents,
    ) -> Result<()> {
        record_received_change(&*self.records, db, id, change, agents)
    }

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

    pub(super) async fn record_poll(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        mut observations: Vec<(String, Snapshot)>,
        polled: Polled<'_>,
    ) -> Result<Vec<Update>> {
        if observations.is_empty() {
            return (self.check_unobserved(daemon, id, polled.selection)).await;
        }
        (self.settle_forge_conflicts(daemon, id, &mut observations)).await;
        let recorded_at = UnixTime::now();
        let _claim = self.claims.space_items([id]).await?;
        let merges = self.merge_target(daemon, id, &observations).await?;
        let poll = Poll {
            selection: polled.selection.clone(),
            report: polled.report,
            start: polled.start,
            taken: polled.taken,
            delivery: polled.delivery,
            merges,
            synced: synced_activity(daemon, id, &observations),
        };
        let (owned, records, guards) = (id.to_owned(), self.records.clone(), self.cursor_guards());
        let agents = daemon.agents().own_agents().await?;
        let (recorded, follow_ups) = self
            .store
            .write(move |tx| {
                let observations = guards.fresh(&owned, observations, poll.start, &poll.taken);
                let (recorded, follow_ups) =
                    record_observations(&*records, tx, &owned, observations, &poll, &agents)?;
                guards.took(&owned, &poll.reads(&recorded.applied), recorded_at);
                Ok((recorded, follow_ups))
            })
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(recorded.updates)
    }

    /// It records nothing, so it claims nothing: it only refuses what
    /// recording would, in a read.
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
                shoal_store::require_ready_space(db.state(), &id)?;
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
                shoal_store::require_ready_space(&tx.state(), &id)?;
                let delivered = records.tree().receiving_paths(&tx.read(), &id, &agents)?;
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

pub(super) struct Polled<'a> {
    pub selection: &'a Selection,
    pub report: BranchReport,
    pub start: PollStart,
    pub taken: HashMap<String, UnixTime>,
    pub delivery: Delivery,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Delivery {
    Caller,
    Queued,
}

struct Poll {
    selection: Selection,
    report: BranchReport,
    start: PollStart,
    /// The time each read began; an item taken from another read is observed
    /// at that read's time instead.
    taken: HashMap<String, UnixTime>,
    delivery: Delivery,
    merges: Option<MergeTarget>,
    /// What the review sync delivers of each PR, by its URL.
    synced: HashMap<String, ReviewSync>,
}

impl Poll {
    fn reads(&self, urls: &[String]) -> Vec<(String, CursorRead)> {
        (urls.iter())
            .map(|url| (url.clone(), self.read_of(url)))
            .collect()
    }

    fn read_of(&self, url: &str) -> CursorRead {
        match self.taken.get(url) {
            Some(began) => CursorRead::Taken(*began),
            None => CursorRead::Own(self.start),
        }
    }
}

fn record_observations(
    records: &dyn Records,
    tx: &Write<'_>,
    id: &SpaceId,
    observations: Vec<(String, Snapshot)>,
    poll: &Poll,
    agents: &OwnAgents,
) -> Result<(Recorded, FollowUps)> {
    shoal_store::require_ready_space(&tx.state(), id)?;
    let followed = recorded_urls(records, tx, id, poll, agents)?;
    let mut updates = Vec::new();
    let mut applied = Vec::new();
    for (url, snapshot) in observations {
        let unfollowed = (followed.as_ref()).is_some_and(|followed| !followed.contains(&url));
        if unfollowed {
            continue;
        }
        let observed_at = (poll.taken.get(&url).copied()).unwrap_or(poll.start.at);
        let mut record = cursor_record(&tx.state(), id, &url).unwrap_or_default();
        if super::start::shoal_changing(&tx.state(), &url) {
            record.own_change_running(observed_at);
        }
        // Updates still pending are observed again, not anew.
        let replayed = !record.pending.is_empty();
        if let Some(synced) = poll.synced.get(&url) {
            record.snapshot.adopt_synced(&snapshot, synced);
        }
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

struct Recorded {
    updates: Vec<Update>,
    /// Leaves out the observations the cursor dropped and those it held back
    /// behind pending updates.
    applied: Vec<String>,
}

/// `None` for a watch of an explicit item, which records every observation.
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
    // A PR assigned or unassigned since the poll changes what the branch
    // reports, and a completion recorded since ends its check; a chat works
    // on none.
    let branch = if watches_branch(selection) && branch_report(&db.state(), id) == poll.report {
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

fn checked_branch(db: &Write<'_>, records: &dyn Records, id: &SpaceId) -> Result<Option<String>> {
    if records.spaces().space_done(&db.state(), id) {
        return Ok(None);
    }
    let workspace = shoal_store::spaces::find_workspace(&db.state(), id)?;
    Ok(workspace.and_then(|workspace| Some(workspace.branch()?.as_str().to_owned())))
}

/// A space below with an agent of its own still hears about it. The caller
/// holds the item claims of these spaces from before the change.
pub(crate) fn record_received_change(
    records: &dyn Records,
    db: &Write<'_>,
    id: &SpaceId,
    change: OwnChange<'_>,
    agents: &OwnAgents,
) -> Result<()> {
    for child in records.tree().delegated(&db.read(), id, agents)? {
        if follows(&db.state(), &child.id, change.url)? {
            record_own_change(db, &child.id, change.clone())?;
        }
    }
    record_own_change(db, id, change)
}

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
