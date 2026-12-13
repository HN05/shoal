//! The background poll of spaces' linked items, which queues what changed
//! on each space's watch cursor.
pub(crate) mod history;
pub(super) mod pass;
mod seen;
mod sweep;

pub use sweep::SpacePoll;

use shoal_store::{Read, Write, spaces};
use std::collections::HashMap;

use anyhow::{Context, Result};
use shoal_daemon_base::events;
use shoal_forge::updates::Snapshot;
use shoal_forge_types::{
    items::{link::Selection, reference::ItemRef},
    updates::{SnapshotState, UpdateKind},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{space_names::SpaceName, time::UnixTime};
use shoal_store::tree::OwnAgents;

use super::{
    activity::{Delivery, Polled},
    branch_report::BranchReport,
    conflict_cancels::Conflict,
    followed::{followed_items, observed_item, opened_open_prs},
    merge_lookups::{MergeTarget, follow_merge, followed_pr},
    pr_ends::PrEnd,
    records::{ObservedWriter, StoredObserved},
    sharing::Record,
    starts::PollStart,
};
use crate::{Links, daemon::Daemon, follow_ups::FollowUps, head_statuses::PolledHead};
use seen::{PolledSpace, Seen};

impl Links {
    /// Queue `observations` on the workspace's cursor, so its agent receives
    /// them without a running watch.
    /// The cursor drops those of items the space's watch does not follow,
    /// such as the opened PRs read only for their merges.
    pub async fn queue_background_updates(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        observations: Vec<(String, Snapshot)>,
        start: PollStart,
    ) -> Result<()> {
        (self.queue_polled_updates(daemon, id, observations, start, HashMap::new())).await
    }

    /// Queue `observations` as [`Self::queue_background_updates`] does,
    /// those of the items in `taken` from the other reads they were taken
    /// from, which began at the given times.
    async fn queue_polled_updates(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        observations: Vec<(String, Snapshot)>,
        start: PollStart,
        taken: HashMap<String, UnixTime>,
    ) -> Result<()> {
        let polled = Polled {
            selection: &Selection::default(),
            // A background poll checks the branch only beside a linked PR.
            report: BranchReport::ChangedOnBothSides,
            start,
            taken,
            delivery: Delivery::Queued,
        };
        (self.record_poll(daemon, id, observations, polled).await).map(drop)
    }

    /// Record what changed since the last poll.
    pub async fn record_background_activity(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        observations: Vec<(String, Snapshot)>,
    ) -> Result<FollowUps> {
        (self.record_polled_baseline(daemon, id, observations, &HashMap::new())).await
    }

    /// Record `observations` on the baseline as
    /// [`Self::record_background_activity`] does, those of the items in
    /// `taken` from the other reads they were taken from, which began at the
    /// given times. A taken read the baseline recorded the item since is
    /// left out: it is checked under the space's claim, which a watch start
    /// establishing a baseline holds as well.
    async fn record_polled_baseline(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        mut observations: Vec<(String, Snapshot)>,
        taken: &HashMap<String, UnixTime>,
    ) -> Result<FollowUps> {
        let _claim = self.claims.space_items([id]).await?;
        let began = |url: &String| taken[url];
        let recorded = (self.observed).recorded_since(id, Record::Baseline, taken.keys(), began);
        observations.retain(|(url, _)| !recorded.contains(url));
        let recorded_at = UnixTime::now();
        let observed: Vec<String> = observations.iter().map(|(url, _)| url.clone()).collect();
        // The baseline sees a merge whatever the cursor still delivers.
        let merges = self.merge_target(daemon, id, &observations).await?;
        let agents = daemon.agents().own_agents().await?;
        let owned = id.to_owned();
        let follow_ups = self
            .store
            .write(move |tx| record_baseline(tx, &owned, observations, merges.as_ref(), &agents))
            .await?;
        (self.observed).note(id, Record::Baseline, observed.iter(), recorded_at);
        Ok(follow_ups)
    }
}

/// Record `observations` on the background baseline of the space `id`, one
/// of each item it polls, journaling what changed of the items it follows,
/// and following the merges they show into `merges`' branch. What the
/// space acts on of what changed follows the commit.
fn record_baseline(
    tx: &Write<'_>,
    id: &SpaceId,
    observations: Vec<(String, Snapshot)>,
    merges: Option<&MergeTarget>,
    agents: &OwnAgents,
) -> Result<FollowUps> {
    shoal_store::require_ready_space(&tx.state(), id)?;
    let state = tx.state();
    let linked = followed_items(&state, id, None)?;
    let opened = opened_open_prs(&state, id)?;
    let mut seen = Seen::default();
    for (url, snapshot) in observations {
        let Some((item, followed)) = polled_item(&linked, &opened, &url) else {
            continue;
        };
        let observed = Observed {
            url: &url,
            item,
            followed,
            snapshot,
        };
        record_baseline_item(tx, id, observed, merges, &mut seen)?;
    }
    Ok(seen.follow_ups(&polled_space(&tx.read(), id, agents)?))
}

/// What the space `id` records of itself that its follow-ups depend on.
fn polled_space(db: &Read<'_>, id: &SpaceId, agents: &OwnAgents) -> Result<PolledSpace> {
    let facts = spaces::facts(db.state(), id).with_context(|| format!("no space {id}"))?;
    let workspace = spaces::find_workspace(db.state(), id)?;
    Ok(PolledSpace {
        id: id.clone(),
        name: SpaceName::from(facts.name),
        repository: facts.repository,
        branch: workspace.is_some_and(|workspace| workspace.branch().is_some()),
        own_agent: agents.has(id),
    })
}

/// The polled item at `url`, among the `linked` items the space follows
/// and the `opened` PRs read only for their merges, and whether the space
/// follows it.
fn polled_item<'a>(
    linked: &'a [ItemRef],
    opened: &'a [ItemRef],
    url: &str,
) -> Option<(&'a ItemRef, bool)> {
    let find = |items: &'a [ItemRef]| items.iter().find(|item| item.url() == url);
    (find(linked).map(|item| (item, true))).or_else(|| find(opened).map(|item| (item, false)))
}

struct Observed<'a> {
    url: &'a str,
    item: &'a ItemRef,
    /// Whether the space follows the item's activity, which the space's log
    /// records, rather than only its merge.
    followed: bool,
    snapshot: Snapshot,
}

/// Record `observed` on the space `id`'s baseline, adding what changed
/// since the last read to `seen`. The first read establishes the baseline,
/// unless [`start_baseline`] did when the space's watch started.
fn record_baseline_item(
    tx: &Write<'_>,
    id: &SpaceId,
    observed: Observed<'_>,
    merges: Option<&MergeTarget>,
    seen: &mut Seen,
) -> Result<()> {
    let (url, mut snapshot) = (observed.url, observed.snapshot);
    let previous = observed_item(&tx.state(), id, url);
    if previous.is_none() && snapshot.unread() {
        return Ok(());
    }
    let now = UnixTime::now();
    snapshot.normalize(previous.as_ref().unwrap_or(&Snapshot::default()), now);
    // A first read that shows the merge follows it, as a watch's first does.
    let merged = |read: &Snapshot| read.state() == Some(SnapshotState::Merged);
    if let Some(target) =
        merges.filter(|_| merged(&snapshot) && !previous.as_ref().is_some_and(merged))
    {
        follow_merge(tx, id, url, &snapshot, target, now)?;
    }
    if let Some(previous) = previous {
        seen.changed_draft |= previous.draft_changed(&snapshot);
        seen.lost_assignee |= previous.assignee_removed(&snapshot);
        for update in previous.changes(&snapshot, url) {
            seen.merged |= update.kind == UpdateKind::Merged;
            if update.kind == UpdateKind::MergeConflict {
                seen.conflicts
                    .extend(owned_conflict(&tx.state(), id, url, &snapshot)?);
            }
            if observed.followed {
                let kind = observed.item.kind();
                events::record_item_activity(tx, id, kind, url, &update)?;
                let ended = PrEnd::of(kind, update.kind);
                seen.ended.extend(ended.map(|end| (url.to_owned(), end)));
            }
        }
    }
    seen.heads.extend(PolledHead::of(observed.item, &snapshot));
    save_observation(tx, id, url, &snapshot)
}

/// The conflict of the PR at `url` at the head `snapshot` shows, when the
/// space `id` is assigned the PR or opened it, and so owns it.
fn owned_conflict(
    state: &shoal_store::State,
    id: &SpaceId,
    url: &str,
    snapshot: &Snapshot,
) -> Result<Option<Conflict>> {
    let Some(head) = snapshot
        .head()
        .filter(|head| snapshot.conflict_reported_at(head))
    else {
        return Ok(None);
    };
    let pr = followed_pr(state, id, url)?;
    Ok(pr.map(|pr| Conflict {
        pr,
        head: head.clone(),
    }))
}

/// Establish the background baseline of the item at `url` for the space
/// `id` from `snapshot`, which its watch read as it started, unless a poll
/// already did: an end between the link and the first background read is
/// then a change the baseline sees. An item that ended before is left to
/// the first background read, which follows its merge. Returns whether it
/// established the baseline.
pub fn start_baseline(
    db: &Write<'_>,
    id: &SpaceId,
    url: &str,
    snapshot: &Snapshot,
) -> Result<bool> {
    if snapshot.unread() || snapshot.concluded() || observed_item(&db.state(), id, url).is_some() {
        return Ok(false);
    }
    let mut snapshot = snapshot.clone();
    snapshot.normalize(&Snapshot::default(), UnixTime::now());
    save_observation(db, id, url, &snapshot)?;
    Ok(true)
}

/// Store `snapshot` as the background poll's observation of the item at
/// `url` for the space `id`, taking the title it shows as the item's.
pub fn save_observation(
    tx: &Write<'_>,
    id: &SpaceId,
    url: &str,
    snapshot: &Snapshot,
) -> Result<()> {
    let observed = StoredObserved {
        space_id: id.clone(),
        url: url.to_owned(),
        state: snapshot.state(),
        snapshot: snapshot.kept(),
    };
    tx.put(&ObservedWriter::new(), observed);
    if let Some(title) = snapshot.title() {
        crate::linked::refresh_titles(tx, id, url, title)?;
    }
    Ok(())
}

/// Forget the background poll's observation of the item at `url` for the
/// space `id`.
pub(crate) fn forget_observation(tx: &Write<'_>, id: &SpaceId, url: &str) {
    tx.remove(&ObservedWriter::new(), &super::records::key(id, url));
}

#[cfg(test)]
mod tests;
