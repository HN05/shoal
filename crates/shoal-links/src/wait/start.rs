//! Starting a space's watches from a read made now, so that they report
//! only what changes after it.
use anyhow::Result;

use shoal_daemon_base::claims::{self, ClaimKind};
use shoal_daemon_base::{log, signals::Wake};
use shoal_forge::updates::Snapshot;
use shoal_forge_types::{items::reference::ItemRef, updates::UpdateKind};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;
use shoal_store::{State, Write};
use tokio::sync::watch;

use super::{
    cursor::{cursor_record, save_cursor_record},
    followed::{followed_items, follows},
    merge_lookups::{MergeTarget, follow_merge, follow_reported_merge},
    starts::{CursorRead, PollStart},
};
use crate::{
    Links,
    daemon::{Daemon, Records},
    follow_ups::FollowUps,
};

/// A read of a space's items, made for their watches to start from.
pub struct StartRead {
    pub start: PollStart,
    pub reads: Vec<(String, Snapshot)>,
}

/// Which of a space's watches a read starts.
#[derive(Clone, Copy)]
pub enum Start {
    /// Those that never read their item, as a link's read starts.
    Unread,
    /// Every one, as an agent's new session starts them.
    Every,
}

impl Links {
    /// Start the watches of `items`, which the space `id` just linked, from
    /// a read of each, unless one already read its item, for a caller
    /// holding the space's item claim. An item the forge does not read in full
    /// is left to the next poll.
    pub(crate) async fn start_linked_watches_gated(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        items: Vec<ItemRef>,
    ) {
        let read = self.read_for_start(items).await;
        if let Err(error) = self
            .record_watch_start(daemon, id, read, Start::Unread)
            .await
        {
            log!("watches of {id}'s linked items not started: {error:#}");
        }
    }

    /// Start each watch of the space `id` again from a read of its items, as
    /// for an agent that begins a new session there. It reads them holding
    /// the space's item claim, so no poll records them meanwhile and the read
    /// is the latest when recorded. A `stop` asked for while it waits for the
    /// gate or reads, as by a removal that holds the gate, ends it; once it
    /// has read, it records the read and the read's place among the polls in
    /// full, which later polls depend on.
    pub async fn restart_watches(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        mut stop: watch::Receiver<bool>,
    ) -> Result<()> {
        let gated = async {
            let gate = self.claims.space_items([id]).await?;
            anyhow::Ok((gate, self.read_followed(id).await?))
        };
        let (_gate, read) = tokio::select! {
            gated = gated => gated?,
            _ = stop.wait_for(|stop| *stop) => return Ok(()),
        };
        self.record_watch_start(daemon, id, read, Start::Every)
            .await
    }

    /// Read each item the space `id` follows, for its watch to start again
    /// from.
    async fn read_followed(&self, id: &SpaceId) -> Result<StartRead> {
        let items = followed_items(&self.store.state(), id, None)?;
        Ok(self.read_for_start(items).await)
    }

    /// A read of `items` made now, leaving out those the forge does not read
    /// in full.
    async fn read_for_start(&self, items: Vec<ItemRef>) -> StartRead {
        let start = self.poll_start();
        let reads = self.complete_reads(items).await;
        StartRead { start, reads }
    }

    /// Start the watches `start` selects of the space `id` from `read`, and
    /// note the read they started from, for a caller holding the space's item
    /// claim.
    pub async fn record_watch_start(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        read: StartRead,
        start: Start,
    ) -> Result<()> {
        let StartRead {
            start: began,
            reads,
        } = read;
        if reads.is_empty() {
            return Ok(());
        }
        let recorded_at = UnixTime::now();
        let starting = Starting {
            read_at: began.at,
            start,
            merges: self.merge_target(daemon, id, &reads).await?,
        };
        let (owned, records, guards) = (id.to_owned(), self.records.clone(), self.cursor_guards());
        let follow_ups = self
            .store
            .write(move |tx| {
                let (started, follow_ups) =
                    start_followed(&*records, tx, &owned, reads, &starting)?;
                let watched = started.watches.into_iter();
                let reads: Vec<_> = watched.map(|url| (url, CursorRead::Own(began))).collect();
                guards.took(&owned, &reads, recorded_at);
                guards.baselines_took(&owned, &started.baselines, recorded_at);
                Ok(follow_ups)
            })
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }
}

/// What a read that starts a space's watches looked at.
struct Starting {
    read_at: UnixTime,
    start: Start,
    /// Where the merges the read saw are followed, when they are.
    merges: Option<MergeTarget>,
}

/// Start the watches `starting` selects of the space `id` from `reads`, of
/// the items it still follows, following the merges they newly report as a
/// poll's do. Returns the URL of each started watch, and wakes the watches
/// that wait for the updates the starts queued.
fn start_followed(
    records: &dyn Records,
    tx: &Write<'_>,
    id: &SpaceId,
    reads: Vec<(String, Snapshot)>,
    starting: &Starting,
) -> Result<(Started, FollowUps)> {
    // A workspace links its issue while it is set up.
    records.spaces().ensure_accepts_links(&tx.read(), id)?;
    let (mut started, mut queued) = (Started::default(), false);
    for (url, snapshot) in reads {
        if !follows(&tx.state(), id, &url)? {
            continue;
        }
        // Before the skip: a watch of the item before it was linked, such
        // as an explicit one, read it without starting the baseline.
        if super::background::start_baseline(tx, id, &url, &snapshot)? {
            started.baselines.push(url.clone());
        }
        let mut record = cursor_record(&tx.state(), id, &url).unwrap_or_default();
        if matches!(starting.start, Start::Unread) && record.has_read() {
            if let Some(target) = &starting.merges {
                follow_merge(tx, id, &url, &snapshot, target, UnixTime::now())?;
            }
            continue;
        }
        if shoal_changing(&tx.state(), &url) {
            record.own_change_running(starting.read_at);
        }
        let replayed = (record.pending.iter()).any(|update| update.kind == UpdateKind::Merged);
        record.start_from(snapshot, &url, starting.read_at);
        if let Some(target) = starting.merges.as_ref().filter(|_| !replayed) {
            follow_reported_merge(tx, id, &url, &mut record, target, UnixTime::now())?;
        }
        save_cursor_record(tx, id, &url, &record)?;
        queued |= !record.pending.is_empty();
        started.watches.push(url);
    }
    Ok((started, FollowUps::wake_if(queued, Wake::ItemUpdates)))
}

/// What a read that starts a space's watches started.
#[derive(Debug, Default)]
struct Started {
    /// The URLs of the items whose watches it started.
    watches: Vec<String>,
    /// The URLs of the items whose background baselines it established.
    baselines: Vec<String>,
}

/// Whether Shoal is changing the assignees, dependencies or blocker
/// sections of the item `url` on its own, as the poll or read recording it
/// commits: a change that claims it later comes after the read, and one
/// that released it was recorded first.
pub(super) fn shoal_changing(state: &State, url: &str) -> bool {
    // Dependency and section changes claim the item by its identity, which
    // every URL of it shares.
    let identity = (url.parse::<ItemRef>()).map_or_else(|_| url.to_owned(), |item| item.identity());
    claims::records::held(state, ClaimKind::IssueAssignees, url)
        || claims::records::held(state, ClaimKind::IssueDependencies, &identity)
        || claims::records::held(state, ClaimKind::BlockerSections, &identity)
}

#[cfg(test)]
mod tests;
