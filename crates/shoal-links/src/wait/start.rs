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

pub struct StartRead {
    pub start: PollStart,
    pub reads: Vec<(String, Snapshot)>,
}

#[derive(Clone, Copy)]
pub enum Start {
    Unread,
    Every,
}

impl Links {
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

    /// It reads holding the space's item claim, so no poll records the items
    /// meanwhile and the read is the latest when recorded. A `stop` asked for
    /// while it waits for the gate or reads, as by a removal that holds the
    /// gate, ends it; once it has read, it records the read and the read's
    /// place among the polls in full, which later polls depend on.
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

    async fn read_followed(&self, id: &SpaceId) -> Result<StartRead> {
        let items = followed_items(&self.store.state(), id, None)?;
        Ok(self.read_for_start(items).await)
    }

    async fn read_for_start(&self, items: Vec<ItemRef>) -> StartRead {
        let start = self.poll_start();
        let reads = self.complete_reads(items).await;
        StartRead { start, reads }
    }

    pub async fn record_watch_start(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        read: StartRead,
        start: Start,
    ) -> Result<()> {
        let StartRead {
            start: began,
            mut reads,
        } = read;
        if reads.is_empty() {
            return Ok(());
        }
        (self.settle_forge_conflicts(daemon, id, &mut reads)).await;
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

struct Starting {
    read_at: UnixTime,
    start: Start,
    merges: Option<MergeTarget>,
}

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

#[derive(Debug, Default)]
struct Started {
    watches: Vec<String>,
    baselines: Vec<String>,
}

/// The poll or read recording the item commits under this answer: a change
/// that claims it later comes after the read, and one that released it was
/// recorded first.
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
